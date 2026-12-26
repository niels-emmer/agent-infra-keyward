# Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release --locked
```

Local server (with the two live suite backends):

```sh
cp .env.example .env
sed -i '' 's/^MCP_TOKEN=.*/MCP_TOKEN='"$(openssl rand -hex 32)"'/' .env
mkdir -p /tmp/keyward-tokens && chmod 700 /tmp/keyward-tokens
printf '%s' "$CLAIMD_MCP_TOKEN" > /tmp/keyward-tokens/claimd_token
printf '%s' "$ATLAS_MCP_TOKEN" > /tmp/keyward-tokens/atlas_token
set -a; . ./.env; set +a
KEYWARD_BACKENDS='[{"name":"claimd","url":"http://192.168.101.252:8789/mcp","token_file":"/tmp/keyward-tokens/claimd_token"},{"name":"atlas","url":"http://192.168.101.252:8790/mcp","token_file":"/tmp/keyward-tokens/atlas_token"}]' cargo run -- serve
```

CLI against the same DB (same env): `cargo run -- principal add reader --cap 'claimd:*'`, `principal list`, `audit list`, `backends list`.

Tests: `tests/store.rs` (principals + audit, real SQLite), `tests/dispatch.rs` (mock MCP backends
over axum — asserts upstream bearer injection, capability filtering/denial, revocation, missing
token), unit tests for capability matching.

Add a meta tool in `meta_tool_defs()` + `dispatch()`, update API.md/README. Aggregated tools are
dynamic — no code change needed when a backend adds tools.

Conventions: suite `docs/CONVENTIONS.md`. No secrets in repo or tests.
