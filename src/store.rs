//! SQLite store for keyward: principals (hashed tokens + capabilities) and the audit log.

use agent_infra_kit::sqlite::Db;
use anyhow::{bail, Result};
use base64::Engine;
use rand::RngExt;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA: &[&str] = &["CREATE TABLE IF NOT EXISTS principals (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE,
        token_hash TEXT NOT NULL UNIQUE,
        capabilities TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        revoked_at INTEGER,
        last_used_at INTEGER
    );
    CREATE TABLE IF NOT EXISTS audit (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        at INTEGER NOT NULL,
        principal TEXT NOT NULL,
        backend TEXT,
        tool TEXT NOT NULL,
        ok INTEGER NOT NULL,
        latency_ms INTEGER,
        error TEXT
    );
    CREATE INDEX IF NOT EXISTS idx_audit_at ON audit(at);
    CREATE INDEX IF NOT EXISTS idx_audit_principal ON audit(principal);"];

pub const MAX_CAPS: usize = 50;
pub const MAX_CAP_LEN: usize = 100;
pub const MAX_NAME_LEN: usize = 32;

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// SHA-256 of a token, hex. Safe for high-entropy random tokens.
pub fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex(&h.finalize())
}

/// A personal principal token: `kw_` + 32 random bytes base64url (no padding).
pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill(&mut bytes);
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    format!("kw_{b64}")
}

fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        bail!("name must be 1-{MAX_NAME_LEN} characters");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
    {
        bail!("name may contain only lowercase ASCII letters, digits and _ -");
    }
    if name == "default" {
        bail!("'default' is reserved for the service token principal");
    }
    Ok(())
}

fn validate_caps(caps: &[String]) -> Result<Vec<String>> {
    if caps.is_empty() {
        bail!("at least one capability is required (e.g. 'claimd:*' or 'atlas:list_services')");
    }
    if caps.len() > MAX_CAPS {
        bail!("at most {MAX_CAPS} capabilities");
    }
    let mut out = Vec::with_capacity(caps.len());
    for cap in caps {
        let c = cap.trim();
        if c.is_empty() || c.len() > MAX_CAP_LEN {
            bail!("each capability must be 1-{MAX_CAP_LEN} characters");
        }
        if c != "*" {
            let Some((backend, tool)) = c.split_once(':') else {
                bail!("capability must be '*' or '<backend>:*' or '<backend>:<tool>': {c}");
            };
            let valid = |s: &str| {
                !s.is_empty()
                    && s.chars().all(|ch| {
                        ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '_' | '-')
                    })
            };
            if !valid(backend) {
                bail!("invalid backend in capability: {c}");
            }
            if tool != "*" && !valid(tool) {
                bail!("invalid tool in capability: {c}");
            }
        }
        out.push(c.to_string());
    }
    Ok(out)
}

/// An authenticated principal and its capabilities.
#[derive(Debug, Clone)]
pub struct Principal {
    pub name: String,
    pub capabilities: Vec<String>,
}

#[derive(Clone)]
pub struct Store {
    db: Db,
}

impl Store {
    pub fn new(db: Db) -> Result<Self> {
        db.migrate(SCHEMA)?;
        Ok(Self { db })
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Create a principal and return its plaintext token (shown once).
    pub fn add_principal(&self, name: &str, caps: &[String]) -> Result<String> {
        validate_name(name)?;
        let caps = validate_caps(caps)?;
        let caps_json = serde_json::to_string(&caps)?;
        let token = generate_token();
        let token_hash = hash_token(&token);
        let now = now_epoch();
        self.db.with(|conn| {
            let exists: Option<i64> = conn
                .query_row("SELECT id FROM principals WHERE name = ?1", params![name], |r| r.get(0))
                .optional()?;
            if exists.is_some() {
                bail!("principal '{name}' already exists");
            }
            conn.execute(
                "INSERT INTO principals (name, token_hash, capabilities, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![name, token_hash, caps_json, now],
            )?;
            Ok(())
        })?;
        Ok(token)
    }

    /// List principals (never returns tokens or hashes).
    pub fn list_principals(&self) -> Result<Value> {
        self.db.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT name, capabilities, created_at, revoked_at, last_used_at FROM principals ORDER BY name",
            )?;
            let iter = stmt.query_map([], |row| {
                let caps_json: String = row.get(1)?;
                let caps: Vec<String> = serde_json::from_str(&caps_json).unwrap_or_default();
                Ok(json!({
                    "name": row.get::<_, String>(0)?,
                    "capabilities": caps,
                    "created_at": row.get::<_, i64>(2)?,
                    "revoked_at": row.get::<_, Option<i64>>(3)?,
                    "last_used_at": row.get::<_, Option<i64>>(4)?,
                    "revoked": row.get::<_, Option<i64>>(3)?.is_some()
                }))
            })?;
            let mut out = Vec::new();
            for row in iter {
                out.push(row?);
            }
            let count = out.len();
            Ok(json!({"principals": out, "count": count}))
        })
    }

    /// Revoke a principal (idempotent). Returns true if a live principal was revoked.
    pub fn revoke_principal(&self, name: &str) -> Result<bool> {
        let now = now_epoch();
        self.db.with(|conn| {
            let changed = conn.execute(
                "UPDATE principals SET revoked_at = ?1 WHERE name = ?2 AND revoked_at IS NULL",
                params![now, name],
            )?;
            Ok(changed > 0)
        })
    }

    /// Capabilities of a live principal (None if unknown or revoked).
    pub fn principal_caps(&self, name: &str) -> Result<Option<Vec<String>>> {
        self.db.with(|conn| {
            let caps_json: Option<String> = conn
                .query_row(
                    "SELECT capabilities FROM principals WHERE name = ?1 AND revoked_at IS NULL",
                    params![name],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(caps_json.and_then(|j| serde_json::from_str::<Vec<String>>(&j).ok()))
        })
    }

    /// Authenticate a personal token (hash lookup over live principals).
    pub fn authenticate_token(&self, token: &str) -> Result<Option<Principal>> {
        let hash = hash_token(token);
        let now = now_epoch();
        self.db.with(|conn| {
            let row: Option<(String, String)> = conn
                .query_row(
                    "SELECT name, capabilities FROM principals WHERE token_hash = ?1 AND revoked_at IS NULL",
                    params![hash],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((name, caps_json)) = row else {
                return Ok(None);
            };
            conn.execute(
                "UPDATE principals SET last_used_at = ?1 WHERE name = ?2",
                params![now, name],
            )?;
            let capabilities: Vec<String> = serde_json::from_str(&caps_json).unwrap_or_default();
            Ok(Some(Principal { name, capabilities }))
        })
    }

    /// Record one proxied tool call.
    pub fn record_audit(
        &self,
        principal: &str,
        backend: Option<&str>,
        tool: &str,
        ok: bool,
        latency_ms: i64,
        error: Option<&str>,
    ) -> Result<()> {
        let now = now_epoch();
        self.db.with(|conn| {
            conn.execute(
                "INSERT INTO audit (at, principal, backend, tool, ok, latency_ms, error) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![now, principal, backend, tool, ok as i64, latency_ms, error],
            )?;
            Ok(())
        })
    }

    /// Audit log, newest first.
    pub fn list_audit(
        &self,
        principal: Option<&str>,
        since: Option<i64>,
        limit: Option<u64>,
    ) -> Result<Value> {
        let limit = limit.unwrap_or(100).min(1000) as i64;
        self.db.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, at, principal, backend, tool, ok, latency_ms, error FROM audit
                 WHERE (?1 IS NULL OR principal = ?1)
                   AND (?2 IS NULL OR at >= ?2)
                 ORDER BY at DESC, id DESC LIMIT ?3",
            )?;
            let iter = stmt.query_map(params![principal, since, limit], |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "at": row.get::<_, i64>(1)?,
                    "principal": row.get::<_, String>(2)?,
                    "backend": row.get::<_, Option<String>>(3)?,
                    "tool": row.get::<_, String>(4)?,
                    "ok": row.get::<_, i64>(5)? != 0,
                    "latency_ms": row.get::<_, Option<i64>>(6)?,
                    "error": row.get::<_, Option<String>>(7)?
                }))
            })?;
            let mut out = Vec::new();
            for row in iter {
                out.push(row?);
            }
            let count = out.len();
            Ok(json!({"audit": out, "count": count}))
        })
    }
}
