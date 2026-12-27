# Architecture

```
agent ──bearer (service token | kw_… principal token)──▶ axum app (src/app.rs)
                                                            ├─ /healthz (open)
                                                            ├─ /openapi.json · / · /v1/whoami · /v1/backends · /v1/audit
                                                            └─ /mcp → StreamableHttpService<KeywardServer>  (rmcp)
                                                                          │
                                                       KeywardServer (src/server.rs)
                                                       ├─ meta tools: help, keyward_whoami, keyward_backends
                                                       ├─ capabilities: * | <backend>:* | <backend>:<tool>
                                                       ├─ tools cache (60 s per backend)
                                                       └─ McpClient (kit feature client) ──▶ backend /mcp + Bearer <token_file>
                                                                                    claimd · atlas · signalhub · blackbox · browser-qa-mcp

SQLite /data/keyward.db: principals (name, token_hash, capabilities, revoked_at, last_used_at) · audit
```

- **Auth** (`AppState::authenticate`): bearer == service token → `default` with `*`; else SHA-256
  lookup in `principals` (revoked excluded) → `Principal`; unknown → 401. The principal name is
  put in `RequestAuth` and read via `auth_of(ctx)` inside the MCP handlers.
- **Aggregation**: `list_tools_for(principal)` = meta tools + for each allowed backend, its
  `tools/list` filtered per tool (`caps_allow_tool`), named `<backend>__<tool>`.
- **Proxy**: `dispatch` splits `<backend>__<tool>`, re-checks capabilities, reads the backend
  token file, runs `McpClient` (initialize → tools/call), audits, returns the backend's result
  (deserialized back into `CallToolResult`).
- **Token files**: `/run/secrets/<backend>_token` (host `~/docker/agent-infra-tokens`, `:ro`).
  Missing → backend skipped in `tools/list`, calls fail `token unavailable`.
- **Store**: one mutex'd SQLite connection (WAL); principals hashed with SHA-256 (random 256-bit
  tokens), `last_used_at` updated on auth; audit append-only with filters.
