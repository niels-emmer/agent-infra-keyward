//! MCP dispatch + capability gateway tests against mock MCP backends.

use agent_infra_kit::sqlite::Db;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use keyward::server::{BackendConfig, KeywardServer, HELP};
use keyward::store::Store;
use rmcp::model::CallToolResult;
use rmcp::ServerHandler;
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct MockState {
    seen_auth: Arc<Mutex<Vec<String>>>,
    tool: String,
}

async fn mock_handler(
    State(st): State<MockState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Json<Value> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    st.seen_auth.lock().unwrap().push(auth);
    let id = body.get("id").cloned().unwrap_or(Value::Null);
    let method = body.get("method").and_then(Value::as_str).unwrap_or("");
    let result = match method {
        "initialize" => json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "mock", "version": "0.1"}
        }),
        "tools/list" => json!({
            "tools": [{
                "name": st.tool,
                "description": "echo",
                "inputSchema": {
                    "type": "object",
                    "properties": {"msg": {"type": "string"}},
                    "required": ["msg"]
                }
            }]
        }),
        "tools/call" => {
            let args = body
                .get("params")
                .and_then(|p| p.get("arguments"))
                .cloned()
                .unwrap_or(json!({}));
            json!({
                "content": [{"type": "text", "text": args.to_string()}],
                "structuredContent": {"echo": args},
                "isError": false
            })
        }
        _ => json!({}),
    };
    Json(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

async fn spawn_mock(tool: &str) -> (String, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let st = MockState {
        seen_auth: seen.clone(),
        tool: tool.to_string(),
    };
    let app = Router::new()
        .route("/mcp", post(mock_handler))
        .with_state(st);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}/mcp"), seen)
}

struct Fixture {
    server: KeywardServer,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
    seen: Arc<Mutex<Vec<String>>>,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("keyward.db")).unwrap();
    let store = Arc::new(Store::new(db).unwrap());
    let (url, seen) = spawn_mock("echo").await;
    let token_file = dir.path().join("mock_token");
    std::fs::write(&token_file, "backend-token-0123456789\n").unwrap();
    let backend = BackendConfig {
        name: "mock".to_string(),
        url,
        token_file: token_file.display().to_string(),
    };
    let server = KeywardServer::new(store.clone(), Arc::new(vec![backend]));
    Fixture {
        server,
        store,
        _dir: dir,
        seen,
    }
}

fn as_args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn structured(result: CallToolResult) -> Value {
    result
        .structured_content
        .unwrap_or_else(|| json!({"error": "no structured content"}))
}

fn names(tools: &[rmcp::model::Tool]) -> Vec<String> {
    tools.iter().map(|t| t.name.to_string()).collect()
}

#[test]
fn usage_contract_triggers_are_present() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("keyward.db")).unwrap();
    let store = Arc::new(Store::new(db).unwrap());
    let server = KeywardServer::new(store, Arc::new(Vec::new()));
    let instructions = server
        .get_info()
        .instructions
        .expect("server instructions set");
    for phrase in [
        "WHENEVER a task needs another backend, an API key, or a connector",
        "keyward_whoami",
        "keyward_backends",
        "<backend>__<tool>",
        "Tokens are injected server-side",
        "every call is audited",
        "Never read token files",
    ] {
        assert!(
            instructions.contains(phrase),
            "instructions missing {phrase:?}: {instructions}"
        );
    }

    let defs = KeywardServer::meta_tool_defs();
    let desc = |name: &str| {
        defs.iter()
            .find(|t| t.name == name)
            .and_then(|t| t.description.as_deref())
            .unwrap_or("")
            .to_string()
    };
    assert!(desc("keyward_whoami").contains("Use first when you need a key, backend, or connector"));
    assert!(desc("keyward_backends").contains("before calling a proxied tool"));
    assert!(desc("help").contains("when to use keyward"));

    assert!(HELP.contains("## When to use"));
    assert!(HELP.contains("WHENEVER a task needs another backend"));
    assert!(HELP.contains("never read token files"));
}

#[tokio::test]
async fn proxied_tool_description_notes_keyward_proxy() {
    let fx = fixture().await;
    let tools = fx.server.list_tools_for("default").await;
    let echo = tools
        .iter()
        .find(|t| t.name == "mock__echo")
        .expect("mock__echo listed");
    let desc = echo.description.as_deref().unwrap_or("");
    assert!(desc.contains("[mock] echo"), "{desc}");
    assert!(
        desc.contains("Proxied through keyward (token injected server-side)."),
        "{desc}"
    );
}

#[tokio::test]
async fn default_principal_lists_and_calls_with_token_injection() {
    let fx = fixture().await;
    let tools = fx.server.list_tools_for("default").await;
    let n = names(&tools);
    assert!(n.contains(&"help".to_string()));
    assert!(n.contains(&"keyward_whoami".to_string()));
    assert!(n.contains(&"keyward_backends".to_string()));
    assert!(n.contains(&"mock__echo".to_string()), "{n:?}");

    let call = fx
        .server
        .dispatch("default", "mock__echo", &as_args(json!({"msg": "hi"})))
        .await;
    let out = structured(call);
    assert_eq!(out["echo"]["msg"], "hi", "{out}");

    // The backend received the injected bearer token from its token file.
    let seen = fx.seen.lock().unwrap().clone();
    assert!(
        seen.iter().any(|a| a == "Bearer backend-token-0123456789"),
        "seen: {seen:?}"
    );

    // Audit recorded for the call.
    let audit = fx.store.list_audit(Some("default"), None, None).unwrap();
    let rows = audit["audit"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["tool"] == "echo" && r["ok"] == true));

    let backends = structured(
        fx.server
            .dispatch("default", "keyward_backends", &as_args(json!({})))
            .await,
    );
    assert_eq!(backends["backends"][0]["name"], "mock");
    assert_eq!(backends["backends"][0]["token_available"], true);
    assert_eq!(backends["backends"][0]["allowed"], true);

    let who = structured(
        fx.server
            .dispatch("default", "keyward_whoami", &as_args(json!({})))
            .await,
    );
    assert_eq!(who["principal"], "default");
    assert_eq!(who["capabilities"][0], "*");
}

#[tokio::test]
async fn capability_scoping_hides_and_denies() {
    let fx = fixture().await;
    // A principal with a *different* backend capability cannot see or call mock__echo.
    let other = fx
        .store
        .add_principal("other", &["claimd:*".to_string()])
        .unwrap();
    let other_principal = fx.store.authenticate_token(&other).unwrap().unwrap();
    let tools = fx.server.list_tools_for(&other_principal.name).await;
    let n = names(&tools);
    assert!(!n.contains(&"mock__echo".to_string()), "{n:?}");
    assert!(n.contains(&"help".to_string()));

    let denied = fx
        .server
        .dispatch(
            &other_principal.name,
            "mock__echo",
            &as_args(json!({"msg": "x"})),
        )
        .await;
    assert_eq!(denied.is_error, Some(true));
    let out = structured(denied);
    assert!(out["error"]
        .as_str()
        .unwrap_or("")
        .contains("capability denied"));

    // Tool-level capability: mock:other allows the backend but not the echo tool.
    let narrow = fx
        .store
        .add_principal("narrow", &["mock:other".to_string()])
        .unwrap();
    let narrow_principal = fx.store.authenticate_token(&narrow).unwrap().unwrap();
    let n2 = names(&fx.server.list_tools_for(&narrow_principal.name).await);
    assert!(!n2.contains(&"mock__echo".to_string()), "{n2:?}");

    // Exact tool capability allows list + call.
    let exact = fx
        .store
        .add_principal("exact", &["mock:echo".to_string()])
        .unwrap();
    let exact_principal = fx.store.authenticate_token(&exact).unwrap().unwrap();
    let n3 = names(&fx.server.list_tools_for(&exact_principal.name).await);
    assert!(n3.contains(&"mock__echo".to_string()), "{n3:?}");
    let call = fx
        .server
        .dispatch(
            &exact_principal.name,
            "mock__echo",
            &as_args(json!({"msg": "y"})),
        )
        .await;
    assert_eq!(structured(call)["echo"]["msg"], "y");

    // Revoked principal: unknown/denied.
    fx.store.revoke_principal("exact").unwrap();
    let revoked = fx
        .server
        .dispatch("exact", "help", &as_args(json!({})))
        .await;
    assert_eq!(revoked.is_error, Some(true));
}

#[tokio::test]
async fn unknown_tools_and_backends_and_missing_tokens() {
    let fx = fixture().await;
    let unknown_tool = fx
        .server
        .dispatch("default", "nope", &as_args(json!({})))
        .await;
    assert_eq!(unknown_tool.is_error, Some(true));
    let unknown_backend = fx
        .server
        .dispatch("default", "ghost__echo", &as_args(json!({})))
        .await;
    assert_eq!(unknown_backend.is_error, Some(true));

    // Missing token file: backend is skipped from tools and calls fail.
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path().join("k2.db")).unwrap();
    let store = Arc::new(Store::new(db).unwrap());
    let (url, _seen) = spawn_mock("echo").await;
    let backend = BackendConfig {
        name: "mock".to_string(),
        url,
        token_file: dir.path().join("missing_token").display().to_string(),
    };
    let srv = KeywardServer::new(store, Arc::new(vec![backend]));
    let n = names(&srv.list_tools_for("default").await);
    assert!(!n.contains(&"mock__echo".to_string()));
    let call = srv
        .dispatch("default", "mock__echo", &as_args(json!({"msg": "z"})))
        .await;
    assert_eq!(call.is_error, Some(true));
    assert!(structured(call)["error"]
        .as_str()
        .unwrap_or("")
        .contains("token unavailable"));
}
