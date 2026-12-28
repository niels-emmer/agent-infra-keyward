//! MCP server for keyward: meta tools + aggregated `<backend>__<tool>` proxying.

use crate::store::Store;
use agent_infra_kit::args::Args;
use agent_infra_kit::mcp::{auth_of, err_json, ok_json, schema, tool};
use agent_infra_kit::mcp_client::McpClient;
use rmcp::model::*;
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HELP: &str = r#"# keyward — capability gateway for agent-infra MCP servers

One front door to the sibling suite MCP servers (claimd, atlas, signalhub, blackbox).
Keyward injects the real upstream bearer token server-side; agents never hold it.

## When to use
- WHENEVER a task needs another backend, an API key, or a connector: first call `keyward_whoami` (your principal + capabilities) and `keyward_backends` (allowed backends + token availability).
- Prefer the proxied tools `<backend>__<tool>` — tokens stay server-side and every call is audited.
- Capability denied or token missing: report the exact `keyward_backends` entry and ask the operator for a scoped principal; never read token files.

## Tool naming
- Meta tools: `help`, `keyward_whoami`, `keyward_backends`.
- Proxied tools: `<backend>__<tool>` — e.g. `claimd__claim`, `atlas__list_services`.
  They exist only for backends your principal is allowed to use.

## Capabilities
Principal token → capabilities:
- `*` — everything (the service token's default principal).
- `<backend>:*` — every tool of one backend.
- `<backend>:<tool>` — one exact tool.
Ask the operator for a scoped principal (`keyward principal add <name> --cap 'claimd:*'`).

## Audit
Every proxied call is recorded (principal, backend, tool, ok, latency_ms, error).
`GET /v1/audit` (or `keyward audit-list`) shows the tail.

## Notes
- Only `GET /healthz` is unauthenticated.
- Backends whose token file is missing are skipped from tools/list and fail on call.
"#;

/// One upstream MCP server. `token_file` holds the backend's bearer token.
#[derive(Debug, Clone, Deserialize)]
pub struct BackendConfig {
    pub name: String,
    pub url: String,
    pub token_file: String,
}

/// Read a token file (trimmed, non-empty). Returns None when missing/unreadable/blank.
pub fn read_token_file(path: &str) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// True when the backend token file exists and is readable.
pub fn token_available(path: &str) -> bool {
    read_token_file(path).is_some()
}

/// True when `caps` allow any tool on `backend`.
pub fn caps_allow_backend(caps: &[String], backend: &str) -> bool {
    caps.iter()
        .any(|c| c == "*" || c.starts_with(&format!("{backend}:")))
}

/// True when `caps` allow one exact tool on `backend`.
pub fn caps_allow_tool(caps: &[String], backend: &str, tool: &str) -> bool {
    let wildcard = format!("{backend}:*");
    let exact = format!("{backend}:{tool}");
    caps.iter()
        .any(|c| c == "*" || c == &wildcard || c == &exact)
}

/// Per-backend tool-list cache: backend name -> (fetched_at, raw tools).
type ToolCache = Arc<Mutex<HashMap<String, (Instant, Vec<Value>)>>>;

#[derive(Clone)]
pub struct KeywardServer {
    pub store: Arc<Store>,
    pub backends: Arc<Vec<BackendConfig>>,
    cache: ToolCache,
}

impl KeywardServer {
    pub fn new(store: Arc<Store>, backends: Arc<Vec<BackendConfig>>) -> Self {
        Self {
            store,
            backends,
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Static meta tools (also used for `/openapi.json`).
    pub fn meta_tool_defs() -> Vec<Tool> {
        vec![
            tool(
                "help",
                "Usage guide, including when to use keyward.",
                schema(json!({}), &[]),
            ),
            tool(
                "keyward_whoami",
                "Use first when you need a key, backend, or connector: shows your principal and capabilities.",
                schema(json!({}), &[]),
            ),
            tool(
                "keyward_backends",
                "Use to see which backends are allowed and have tokens available before calling a proxied tool.",
                schema(json!({}), &[]),
            ),
        ]
    }

    fn capabilities_for(&self, principal: &str) -> Option<Vec<String>> {
        if principal == "default" {
            return Some(vec!["*".to_string()]);
        }
        match self.store.principal_caps(principal) {
            Ok(caps) => caps,
            Err(err) => {
                tracing::warn!(%err, "principal lookup failed");
                None
            }
        }
    }

    async fn fetch_backend_tools(&self, backend: &BackendConfig) -> Option<Vec<Value>> {
        if let Ok(cache) = self.cache.lock() {
            if let Some((at, tools)) = cache.get(&backend.name) {
                if at.elapsed() < Duration::from_secs(60) {
                    return Some(tools.clone());
                }
            }
        }
        let token = read_token_file(&backend.token_file)?;
        let client = McpClient::new(backend.url.clone(), token);
        if client.initialize().await.is_err() {
            return None;
        }
        let result = client.list_tools().await.ok()?;
        let tools = result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(backend.name.clone(), (Instant::now(), tools.clone()));
        }
        Some(tools)
    }

    fn aggregate_tool(backend: &str, raw: &Value) -> Option<Tool> {
        let name = raw.get("name").and_then(Value::as_str)?;
        if name.is_empty() || name.contains("__") {
            return None;
        }
        let desc = raw.get("description").and_then(Value::as_str).unwrap_or("");
        let input = raw
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({"type": "object"}));
        let obj = input.as_object().cloned().unwrap_or_default();
        Some(Tool::new(
            format!("{backend}__{name}"),
            format!("[{backend}] {desc} Proxied through keyward (token injected server-side)."),
            Arc::new(obj),
        ))
    }

    /// The tools visible to one principal: meta tools + allowed backends' tools.
    pub async fn list_tools_for(&self, principal: &str) -> Vec<Tool> {
        let Some(caps) = self.capabilities_for(principal) else {
            return Vec::new();
        };
        let mut out = Self::meta_tool_defs();
        for backend in self.backends.iter() {
            if !caps_allow_backend(&caps, &backend.name) {
                continue;
            }
            if let Some(raw_tools) = self.fetch_backend_tools(backend).await {
                for raw in &raw_tools {
                    let raw_name = raw.get("name").and_then(Value::as_str).unwrap_or("");
                    if !caps_allow_tool(&caps, &backend.name, raw_name) {
                        continue;
                    }
                    if let Some(tool) = Self::aggregate_tool(&backend.name, raw) {
                        out.push(tool);
                    }
                }
            }
        }
        out
    }

    fn audit(
        &self,
        principal: &str,
        backend: Option<&str>,
        tool: &str,
        ok: bool,
        latency_ms: i64,
        error: Option<&str>,
    ) {
        if let Err(err) = self
            .store
            .record_audit(principal, backend, tool, ok, latency_ms, error)
        {
            tracing::warn!(%err, "audit write failed");
        }
    }

    async fn proxy_call(
        &self,
        backend: &BackendConfig,
        tool: &str,
        args: &Args,
    ) -> Result<Value, String> {
        let token = read_token_file(&backend.token_file)
            .ok_or_else(|| format!("backend '{}' token unavailable", backend.name))?;
        let client = McpClient::new(backend.url.clone(), token);
        client
            .initialize()
            .await
            .map_err(|e| format!("backend '{}' initialize: {e}", backend.name))?;
        client
            .call_tool(tool, Value::Object(args.clone()))
            .await
            .map_err(|e| format!("backend '{}' tools/call: {e}", backend.name))
    }

    fn to_call_tool_result(result: Value) -> CallToolResult {
        match serde_json::from_value::<CallToolResult>(result.clone()) {
            Ok(parsed) => parsed,
            Err(_) => match result.get("structuredContent").cloned() {
                Some(v) => CallToolResult::structured(v),
                None => CallToolResult::structured(result),
            },
        }
    }

    /// Dispatch one tool call for a principal. Public so tests can exercise it directly.
    pub async fn dispatch(&self, principal: &str, name: &str, args: &Args) -> CallToolResult {
        let Some(caps) = self.capabilities_for(principal) else {
            return err_json(format!("unknown or revoked principal: {principal}"));
        };
        match name {
            "help" | "keyward_help" => ok_json(json!({"help": HELP})),
            "keyward_whoami" => ok_json(json!({
                "principal": principal,
                "capabilities": caps
            })),
            "keyward_backends" => {
                let backends: Vec<Value> = self
                    .backends
                    .iter()
                    .map(|b| {
                        json!({
                            "name": b.name,
                            "url": b.url,
                            "token_available": token_available(&b.token_file),
                            "allowed": caps_allow_backend(&caps, &b.name)
                        })
                    })
                    .collect();
                let count = backends.len();
                ok_json(json!({"backends": backends, "count": count}))
            }
            other => {
                let Some((backend_name, tool_name)) = other.split_once("__") else {
                    return err_json(format!("unknown tool: {other}"));
                };
                let Some(backend) = self.backends.iter().find(|b| b.name == backend_name) else {
                    return err_json(format!("unknown backend: {backend_name}"));
                };
                if !caps_allow_backend(&caps, backend_name)
                    || !caps_allow_tool(&caps, backend_name, tool_name)
                {
                    let started = Instant::now();
                    let msg =
                        format!("capability denied for {principal}: {backend_name}__{tool_name}");
                    self.audit(
                        principal,
                        Some(backend_name),
                        tool_name,
                        false,
                        started.elapsed().as_millis() as i64,
                        Some(&msg),
                    );
                    return err_json(msg);
                }
                let started = Instant::now();
                match self.proxy_call(backend, tool_name, args).await {
                    Ok(result) => {
                        self.audit(
                            principal,
                            Some(backend_name),
                            tool_name,
                            true,
                            started.elapsed().as_millis() as i64,
                            None,
                        );
                        Self::to_call_tool_result(result)
                    }
                    Err(err) => {
                        self.audit(
                            principal,
                            Some(backend_name),
                            tool_name,
                            false,
                            started.elapsed().as_millis() as i64,
                            Some(&err),
                        );
                        err_json(err)
                    }
                }
            }
        }
    }
}

impl ServerHandler for KeywardServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("keyward", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Capability gateway for the agent-infra MCP servers. Call `help` first. Use WHENEVER a task needs another backend, an API key, or a connector: check keyward_whoami and keyward_backends, then call proxied tools named <backend>__<tool>. Tokens are injected server-side and every call is audited. Never read token files.",
            )
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let principal = auth_of(&context).unwrap_or_default();
        Ok(ListToolsResult::with_all_items(
            self.list_tools_for(&principal).await,
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let principal = auth_of(&context).unwrap_or_default();
        let args = request.arguments.unwrap_or_default();
        let result = self.dispatch(&principal, &request.name, &args).await;
        Ok(result.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_matching() {
        let caps = vec!["claimd:*".to_string(), "atlas:list_services".to_string()];
        assert!(caps_allow_backend(&caps, "claimd"));
        assert!(caps_allow_tool(&caps, "claimd", "claim"));
        // A single-tool capability still makes the backend visible (tools are filtered per tool),
        // so `atlas` is "allowed" but only list_services is callable.
        assert!(caps_allow_backend(&caps, "atlas"));
        assert!(!caps_allow_backend(&caps, "signalhub"));
        assert!(caps_allow_tool(&caps, "atlas", "list_services"));
        assert!(!caps_allow_tool(&caps, "atlas", "register_service"));
        let all = vec!["*".to_string()];
        assert!(caps_allow_backend(&all, "anything"));
        assert!(caps_allow_tool(&all, "anything", "whatever"));
    }
}
