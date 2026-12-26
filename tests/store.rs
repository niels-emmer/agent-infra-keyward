//! Principal + audit store tests against a real SQLite database.

use agent_infra_kit::sqlite::Db;
use keyward::store::Store;
use serde_json::json;

fn new_store() -> (Store, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = Db::open(dir.path().join("keyward.db")).expect("open db");
    (Store::new(db).expect("store"), dir)
}

#[test]
fn add_principal_returns_a_token_and_authenticates() {
    let (store, _dir) = new_store();
    let token = store
        .add_principal(
            "reader",
            &["claimd:*".to_string(), "atlas:list_services".to_string()],
        )
        .expect("add");
    assert!(token.starts_with("kw_"));
    let principal = store.authenticate_token(&token).unwrap().expect("auth");
    assert_eq!(principal.name, "reader");
    assert_eq!(
        principal.capabilities,
        vec!["claimd:*", "atlas:list_services"]
    );

    let listed = store.list_principals().unwrap();
    assert_eq!(listed["count"], 1);
    let text = listed.to_string();
    assert!(!text.contains(&token));
    assert!(!text.contains("token_hash"));
    assert!(listed["principals"][0]["last_used_at"].is_number());

    assert!(store
        .add_principal("reader", &["claimd:*".to_string()])
        .is_err());
    assert!(store.authenticate_token("kw_wrong").unwrap().is_none());
}

#[test]
fn rejects_invalid_names_and_caps() {
    let (store, _dir) = new_store();
    assert!(store.add_principal("", &["*".to_string()]).is_err());
    assert!(store
        .add_principal("Has Space", &["*".to_string()])
        .is_err());
    assert!(store.add_principal("default", &["*".to_string()]).is_err());
    assert!(store.add_principal("ok", &[]).is_err());
    assert!(store.add_principal("ok", &["nocolon".to_string()]).is_err());
    assert!(store
        .add_principal("ok", &["BadCap:tool".to_string()])
        .is_err());
    assert!(store.add_principal("ok", &["claimd:*".to_string()]).is_ok());
}

#[test]
fn revoke_blocks_authentication_and_caps() {
    let (store, _dir) = new_store();
    let token = store.add_principal("temp", &["*".to_string()]).unwrap();
    assert!(store.authenticate_token(&token).unwrap().is_some());
    assert!(store.principal_caps("temp").unwrap().is_some());
    assert!(store.revoke_principal("temp").unwrap());
    assert!(store.authenticate_token(&token).unwrap().is_none());
    assert!(store.principal_caps("temp").unwrap().is_none());
    assert!(!store.revoke_principal("temp").unwrap());
    assert!(!store.revoke_principal("nobody").unwrap());
}

#[test]
fn audit_roundtrip_and_filters() {
    let (store, _dir) = new_store();
    store
        .record_audit("default", Some("claimd"), "claim", true, 12, None)
        .unwrap();
    store
        .record_audit("reader", Some("atlas"), "list_services", true, 30, None)
        .unwrap();
    store
        .record_audit(
            "reader",
            Some("atlas"),
            "register_service",
            false,
            5,
            Some("capability denied"),
        )
        .unwrap();

    let all = store.list_audit(None, None, None).unwrap();
    assert_eq!(all["count"], 3);
    let reader = store.list_audit(Some("reader"), None, None).unwrap();
    assert_eq!(reader["count"], 2);
    let denied = store.list_audit(Some("reader"), None, None).unwrap();
    let rows = denied["audit"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["ok"] == false));
    let limited = store.list_audit(None, None, Some(1)).unwrap();
    assert_eq!(limited["count"], 1);

    let future = store.list_audit(None, Some(4_000_000_000), None).unwrap();
    assert_eq!(future["count"], 0);
    let _ = json!({});
}
