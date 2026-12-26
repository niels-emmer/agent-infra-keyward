//! HTTP + MCP router for keyward: /healthz, /openapi.json, /mcp, /v1/whoami, /v1/backends, /v1/audit.

use crate::server::{caps_allow_backend, token_available, BackendConfig, KeywardServer};
use crate::store::{Principal, Store};
use agent_infra_kit::http;
use agent_infra_kit::mcp::RequestAuth;
use agent_infra_kit::openapi::build_openapi;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{any, get};
use axum::{middleware, Router};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::StreamableHttpService;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Instant;
use tower::Service;
use tower_http::limit::RequestBodyLimitLayer;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Store>,
    pub token: Arc<String>,
    pub started: Instant,
    pub openapi: Arc<Value>,
    pub backends: Arc<Vec<BackendConfig>>,
    pub mcp: StreamableHttpService<KeywardServer, LocalSessionManager>,
}

impl AppState {
    /// Authenticate a request: the service token maps to the `default` principal with `*`;
    /// otherwise look the bearer token up as a principal token.
    pub fn authenticate(&self, headers: &HeaderMap) -> Option<Principal> {
        let bearer = agent_infra_kit::token::bearer_from_headers(headers)?;
        if agent_infra_kit::token::token_matches(&bearer, &self.token) {
            return Some(Principal {
                name: "default".to_string(),
                capabilities: vec!["*".to_string()],
            });
        }
        match self.store.authenticate_token(&bearer) {
            Ok(principal) => principal,
            Err(err) => {
                tracing::warn!(%err, "principal auth lookup failed");
                None
            }
        }
    }
}

pub fn build_state(
    store: Arc<Store>,
    token: String,
    backends: Arc<Vec<BackendConfig>>,
    public_base_url: &str,
) -> AppState {
    let server_store = store.clone();
    let server_backends = backends.clone();
    let mcp = StreamableHttpService::new(
        move || {
            Ok(KeywardServer::new(
                server_store.clone(),
                server_backends.clone(),
            ))
        },
        Arc::new(LocalSessionManager::default()),
        http::streamable_config(&[]),
    );
    let openapi = build_openapi(
        "keyward",
        VERSION,
        "Capability gateway for the agent-infra MCP servers. MCP (Streamable HTTP, JSON-RPC 2.0) at POST /mcp; everything except GET /healthz requires a bearer token. Aggregated tool names are <backend>__<tool> and depend on the principal's capabilities.",
        public_base_url,
        &KeywardServer::meta_tool_defs(),
        api_paths(),
    );
    AppState {
        store,
        token: Arc::new(token),
        started: Instant::now(),
        openapi: Arc::new(openapi),
        backends,
        mcp,
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/openapi.json", get(openapi_handler))
        .route("/", get(root))
        .route("/mcp", any(mcp_handler))
        .route("/v1/whoami", get(whoami))
        .route("/v1/backends", get(backends_handler))
        .route("/v1/audit", get(audit_handler))
        .layer(RequestBodyLimitLayer::new(1024 * 1024))
        .layer(middleware::from_fn(http::security_headers))
        .with_state(state)
}

fn api_paths() -> Value {
    json!({
        "/v1/whoami": {
            "get": {"summary": "Authenticated principal and capabilities", "responses": {"200": {"description": "Principal"}}}
        },
        "/v1/backends": {
            "get": {"summary": "Configured backends, token availability and your access", "responses": {"200": {"description": "Backends"}}}
        },
        "/v1/audit": {
            "get": {"summary": "Audit log (query: principal, since epoch seconds, limit)", "responses": {"200": {"description": "Audit rows"}}}
        }
    })
}

async fn healthz(State(st): State<AppState>) -> Json<Value> {
    Json(http::health_json(VERSION, st.started.elapsed()))
}

async fn openapi_handler(State(st): State<AppState>, headers: HeaderMap) -> Response {
    if st.authenticate(&headers).is_none() {
        return http::unauthorized();
    }
    Json((*st.openapi).clone()).into_response()
}

async fn root(State(st): State<AppState>, headers: HeaderMap) -> Response {
    if st.authenticate(&headers).is_none() {
        return http::unauthorized();
    }
    Json(json!({
        "service": "keyward",
        "version": VERSION,
        "description": "Capability gateway for the agent-infra MCP servers",
        "docs": "https://github.com/niels-emmer/agent-infra-keyward/blob/main/API.md",
        "mcp": "/mcp",
        "openapi": "/openapi.json",
        "health": "/healthz"
    }))
    .into_response()
}

async fn mcp_handler(
    State(st): State<AppState>,
    headers: HeaderMap,
    mut req: axum::extract::Request,
) -> Response {
    let Some(principal) = st.authenticate(&headers) else {
        return http::unauthorized();
    };
    req.extensions_mut().insert(RequestAuth(principal.name));
    let mut service = st.mcp.clone();
    match service.call(req).await {
        Ok(resp) => resp.into_response(),
        Err(err) => {
            tracing::error!(%err, "mcp service error");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "internal error"})),
            )
                .into_response()
        }
    }
}

async fn whoami(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let Some(principal) = st.authenticate(&headers) else {
        return http::unauthorized();
    };
    Json(json!({
        "principal": principal.name,
        "capabilities": principal.capabilities
    }))
    .into_response()
}

async fn backends_handler(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let Some(principal) = st.authenticate(&headers) else {
        return http::unauthorized();
    };
    let backends: Vec<Value> = st
        .backends
        .iter()
        .map(|b| {
            json!({
                "name": b.name,
                "url": b.url,
                "token_available": token_available(&b.token_file),
                "allowed": caps_allow_backend(&principal.capabilities, &b.name)
            })
        })
        .collect();
    let count = backends.len();
    Json(json!({"backends": backends, "count": count})).into_response()
}

#[derive(Deserialize)]
struct AuditQuery {
    principal: Option<String>,
    since: Option<i64>,
    limit: Option<u64>,
}

async fn audit_handler(
    State(st): State<AppState>,
    Query(q): Query<AuditQuery>,
    headers: HeaderMap,
) -> Response {
    if st.authenticate(&headers).is_none() {
        return http::unauthorized();
    }
    match st
        .store
        .list_audit(q.principal.as_deref(), q.since, q.limit)
    {
        Ok(value) => Json(value).into_response(),
        Err(err) => {
            tracing::error!(%err, "audit query failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "internal error"})),
            )
                .into_response()
        }
    }
}
