# keyward — working contract

Capability gateway for the agent-infra suite MCP servers. One front door; per-principal capabilities (`*`, `<backend>:*`, `<backend>:<tool>`); upstream bearer tokens injected server-side (agents never hold them); every proxied call audited. **MCP over Streamable HTTP + HTTP API, LAN-only.** No UI.

Suite context: `agent-infra` (https://github.com/niels-emmer/agent-infra); shared crate `agent-infra-kit` (feature `client` for the MCP HTTP client) pinned in `Cargo.toml`.

## Commands

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release --locked
cargo run -- serve          # needs MCP_TOKEN, KEYWARD_BACKENDS (defaults exist), DB_PATH
```

CLI (run inside the container: `docker exec agent-infra-keyward keyward …`):
`principal add <name> --cap 'claimd:*' --cap 'atlas:list_services'` (prints token once) · `principal list` · `principal revoke <name>` · `audit list [--limit]` · `backends list`.

## Architecture map

- `src/store.rs` — SQLite: `principals` (name, SHA-256 token hash, capabilities JSON, revoked_at, last_used_at), `audit`; token gen (`kw_` + 32 random bytes base64url), validation, `authenticate_token`, `list_audit`.
- `src/config.rs` — env config + `KEYWARD_BACKENDS` JSON parsing/validation (unique names `[a-z0-9_-]{1,32}`, no `__`, http(s) URL, non-empty token_file).
- `src/server.rs` — `KeywardServer`: meta tools (`help`, `keyward_whoami`, `keyward_backends`) + aggregated `<backend>__<tool>`; 60 s tools cache; `dispatch(principal, name, args)`; `McpClient` init+call; audit.
- `src/app.rs` — `AppState::authenticate` (service token → `default` principal with `*`; else principal-token hash lookup), router: `/healthz` (open), `/openapi.json`, `/`, `/mcp`, `/v1/whoami`, `/v1/backends`, `/v1/audit`.
- `src/main.rs` — clap CLI (nested `principal|audit|backends` subcommands) + `serve`.
- Tests: `tests/store.rs` (principals/audit), `tests/dispatch.rs` (mock MCP backends via axum; token injection asserted; capability denial; missing token), unit test for capability matching.
- `AGENT-USAGE.md` — the agent usage contract (when to use keyward, flow, rules), wrapped in `agent-infra:keyward:start`/`end` markers so it can be copied into any agent's global instructions.

## Invariants / traps

- **Auth on everything except `GET /healthz`** (including `/openapi.json`). Bearer may be the service token (`default` principal, caps `["*"]`) OR a principal token (`kw_…`, looked up by SHA-256 hash, revoked_at IS NULL). Never log tokens or headers.
- **Capability matching**: `*` = everything; `<backend>:*` = all tools of a backend; `<backend>:<tool>` = one tool. `list_tools_for` filters **per tool** (a principal with a single-tool cap only sees that tool); `dispatch` re-checks backend+tool before proxying. Denied calls are audited (`ok=false`).
- **Tool naming**: `<backend>__<tool>`. Backends may not contain `__`; backend tool names containing `__` are skipped by aggregation. Meta tools: `help`, `keyward_whoami`, `keyward_backends`.
- **Token files**: `/run/secrets/<backend>_token` (host `/home/deploy/docker/agent-infra-tokens`, mounted `:ro`; override the host path with `KEYWARD_TOKENS_DIR`). Backends: `claimd`, `atlas`, `signalhub`, `blackbox`, `browser-qa-mcp` (token file `browser-qa-mcp_token`). Missing/unreadable → backend skipped from `tools/list`, call fails with `token unavailable`, audited. NEVER return token values in any response (`keyward_backends` shows only `token_available`).
- **Proxy client**: `McpClient::initialize()` then `tools/list` / `tools/call` per request (stateless). Tools cache 60 s per backend (only successful fetches cached).
- **Audit**: every aggregated call (ok or not) writes (principal, backend, tool, ok, latency_ms, error). Meta calls are not audited.
- `GET /healthz` → `{"status":"ok","version":"<v>","uptime_s":N}`.
- Start scripts/README/API.md must stay true; update them in the same change that alters a tool, arg or endpoint.
- **Agent usage contract stays in sync:** the MCP server `instructions` (`src/server.rs` `with_instructions`), the `HELP` text, the tool descriptions (`meta_tool_defs`) and `AGENT-USAGE.md` must carry the same when-to-use triggers; change them together.
- Closed (v1) to the existing LAN MCPs (hamcp, mcp-todolist, …): only the suite backends.

## Deploy (summary — full runbook in `docs/DEPLOYMENT.md`)

Server (`ssh server`, 192.0.2.10, user `deploy`, internet available 2026-12-26): rsync repo (no `.env`), `docker build -t agent-infra-keyward:latest .`, `docker compose up -d --no-build`. Host `.env`: `MCP_TOKEN`, `PORT=8791`, `PUBLIC_BASE_URL`. Backend tokens in `/home/deploy/docker/agent-infra-tokens/<name>_token` (0644) for claimd, atlas, signalhub, blackbox, browser-qa-mcp. Compose `KEYWARD_BACKENDS` URLs interpolate `${LAN_IP}` and the token dir interpolates `${KEYWARD_TOKENS_DIR}`. LAN-only bind `${LAN_IP}:8791:8791`.

## Pointers

- API contract: `API.md` · Install prompt: `INSTALL.md` · Agent usage: `AGENT-USAGE.md` · Decisions: `docs/decision-log.md`
- Threat model: `docs/threat-models/keyward.md`
- Suite conventions: https://github.com/niels-emmer/agent-infra/blob/main/docs/CONVENTIONS.md
