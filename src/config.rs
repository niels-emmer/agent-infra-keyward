//! Environment configuration for keyward.

use crate::server::BackendConfig;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;

pub const DEFAULT_PORT: u16 = 8791;
pub const DEFAULT_PUBLIC_BASE_URL: &str = "http://192.0.2.10:8791";
pub const DEFAULT_DB_PATH: &str = "/data/keyward.db";
pub const DEFAULT_BACKENDS: &str = r#"[
  {"name":"claimd","url":"http://192.0.2.10:8789/mcp","token_file":"/run/secrets/claimd_token"},
  {"name":"atlas","url":"http://192.0.2.10:8790/mcp","token_file":"/run/secrets/atlas_token"},
  {"name":"signalhub","url":"http://192.0.2.10:8792/mcp","token_file":"/run/secrets/signalhub_token"},
  {"name":"blackbox","url":"http://192.0.2.10:8793/mcp","token_file":"/run/secrets/blackbox_token"},
  {"name":"browser-qa-mcp","url":"http://192.0.2.10:8794/mcp","token_file":"/run/secrets/browser-qa-mcp_token"}
]"#;

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    pub bind: String,
    pub public_base_url: String,
    pub db_path: String,
    pub token: String,
    pub backends: Vec<BackendConfig>,
}

/// Parse and validate the `KEYWARD_BACKENDS` JSON array.
pub fn parse_backends(raw: &str) -> Result<Vec<BackendConfig>> {
    let list: Vec<BackendConfig> = serde_json::from_str(raw).map_err(|e| {
        anyhow!("KEYWARD_BACKENDS must be a JSON array of {{name,url,token_file}}: {e}")
    })?;
    let mut seen = HashSet::new();
    for backend in &list {
        let valid_name = !backend.name.is_empty()
            && backend.name.len() <= 32
            && backend
                .name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'));
        if !valid_name {
            bail!("invalid backend name: {}", backend.name);
        }
        if backend.name.contains("__") {
            bail!("backend name must not contain '__': {}", backend.name);
        }
        if !seen.insert(backend.name.clone()) {
            bail!("duplicate backend name: {}", backend.name);
        }
        if !(backend.url.starts_with("http://") || backend.url.starts_with("https://")) {
            bail!(
                "backend '{}' url must start with http:// or https://",
                backend.name
            );
        }
        if backend.token_file.trim().is_empty() {
            bail!("backend '{}' needs a token_file", backend.name);
        }
    }
    Ok(list)
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let port = agent_infra_kit::cli::port(DEFAULT_PORT);
        let bind = format!("{}:{}", agent_infra_kit::cli::bind_host(), port);
        let public_base_url = agent_infra_kit::cli::public_base_url(DEFAULT_PUBLIC_BASE_URL);
        let db_path = std::env::var("DB_PATH")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_DB_PATH.to_string());
        let token = agent_infra_kit::token::load_token()?;
        let raw =
            std::env::var("KEYWARD_BACKENDS").unwrap_or_else(|_| DEFAULT_BACKENDS.to_string());
        let backends = parse_backends(&raw)?;
        Ok(Self {
            port,
            bind,
            public_base_url,
            db_path,
            token,
            backends,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_backends_parse_and_include_browser_qa_mcp() {
        let backends = parse_backends(DEFAULT_BACKENDS).expect("defaults must parse");
        let names: Vec<&str> = backends.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["claimd", "atlas", "signalhub", "blackbox", "browser-qa-mcp"]
        );
        let b = backends
            .iter()
            .find(|b| b.name == "browser-qa-mcp")
            .expect("browser-qa-mcp backend present");
        assert_eq!(b.url, "http://192.0.2.10:8794/mcp");
        assert_eq!(b.token_file, "/run/secrets/browser-qa-mcp_token");
    }

    #[test]
    fn parse_backends_rejects_invalid_names() {
        for bad in [
            "UPPER",
            "has space",
            "double__name",
            "waytoolongname-abcdefghijklmnopqrstuvwxyz",
        ] {
            let raw = format!(r#"[{{"name":"{bad}","url":"http://x/mcp","token_file":"/t"}}]"#);
            assert!(parse_backends(&raw).is_err(), "{bad} should be rejected");
        }
    }
}
