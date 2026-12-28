# keyward

Capability gateway for the [agent-infra](https://github.com/niels-emmer/agent-infra) suite MCP servers. One front door to the sibling services (claimd, atlas, signalhub, blackbox, browser-qa-mcp): **keyward injects the real upstream bearer token server-side**, and each agent principal is scoped to the backends and tools it may use — with an audit log of every proxied call.

One small Rust service. MCP over Streamable HTTP (`POST /mcp`) + HTTP API. LAN-only, bearer-token protected, no UI.

Examples use `192.0.2.10` as a placeholder for your server's LAN address.

## How it works

- Backends are configured (`KEYWARD_BACKENDS`): `claimd`, `atlas`, `signalhub`, `blackbox`, `browser-qa-mcp`. Each has a URL and a `token_file` mounted read-only. The compose file builds the URLs from `${LAN_IP}` and the backend token dir from `${KEYWARD_TOKENS_DIR:-/home/deploy/docker/agent-infra-tokens}`.
- Tools from allowed backends are aggregated as **`<backend>__<tool>`** (e.g. `claimd__claim`, `atlas__list_services`).
- Meta tools: `help`, `keyward_whoami`, `keyward_backends`.
- Principals: the service token maps to `default` with capability `*`; additional principals are created with the CLI (`keyward principal add reader --cap 'claimd:*'`) and get a `kw_…` token (stored hashed). Capabilities: `*`, `<backend>:*`, `<backend>:<tool>`.
- Every proxied call is recorded in the audit log (principal, backend, tool, ok, latency_ms, error).

**When to use:** whenever a task needs another backend, an API key, or a connector — call `keyward_whoami` and `keyward_backends` first, then the proxied `<backend>__<tool>`; never read token files. The always-on contract is [AGENT-USAGE.md](AGENT-USAGE.md) (mirrored in the MCP `instructions` and tool descriptions).

## HTTP endpoints

| Method & path | Auth | Purpose |
| --- | --- | --- |
| `GET /healthz` | none (the only open path) | `{"status":"ok","version":"0.1.0","uptime_s":N}` |
| `POST /mcp` | Bearer (service or principal token) | MCP Streamable HTTP (stateless, JSON-RPC 2.0) |
| `GET /openapi.json`, `GET /` | Bearer | OpenAPI 3.1 + `x-mcp-tools`; service info |
| `GET /v1/whoami` · `GET /v1/backends` · `GET /v1/audit` | Bearer | Principal + capabilities; backend status; audit log |

Full contract: [API.md](API.md).

## Stack

Rust 1.91 · axum 0.8 · rmcp 3.17 · rusqlite (bundled SQLite, WAL) · shared [`agent-infra-kit`](https://github.com/niels-emmer/agent-infra/tree/main/kit) (`features = ["client"]` for the MCP HTTP client). One container, one SQLite file.

## Configuration

| Variable | Default | Notes |
| --- | --- | --- |
| `MCP_TOKEN` / `MCP_TOKEN_FILE` | — (required) | Default-principal (`*`) bearer token; `MCP_TOKEN_FILE` wins; fail-closed. |
| `LAN_IP` | `192.0.2.10` | Host LAN address the compose port binding publishes on; override in `.env`. |
| `PORT` | `8791` | Container listen port; compose maps `${PORT:-8791}` on `LAN_IP`. |
| `BIND_HOST` | `0.0.0.0` | Keep `0.0.0.0` in the container; LAN-only is enforced by compose `ports:`. |
| `PUBLIC_BASE_URL` | `http://192.0.2.10:8791` | Advertised in `/openapi.json`. |
| `DB_PATH` | `/data/keyward.db` | SQLite path (volume `agent-infra-keyward-data`). |
| `KEYWARD_BACKENDS` | claimd/atlas/signalhub/blackbox/browser-qa-mcp URLs | JSON array of `{name,url,token_file}`; `token_file` holds that backend's bearer token. Missing token file → backend skipped/fails closed. |

## Install into your agent

See [INSTALL.md](INSTALL.md). Or:

```json
{
  "mcp": { "servers": { "keyward": {
    "type": "remote",
    "url": "http://192.0.2.10:8791/mcp",
    "headers": { "Authorization": "Bearer {env:KEYWARD_MCP_TOKEN}" },
    "disabled": false
  } } }
}
```

## CLI (inside the container)

```sh
docker exec agent-infra-keyward keyward principal add reader --cap 'claimd:*' --cap 'atlas:list_services'
docker exec agent-infra-keyward keyward principal list
docker exec agent-infra-keyward keyward principal revoke reader
docker exec agent-infra-keyward keyward audit list --limit 20
docker exec agent-infra-keyward keyward backends list
```

`principal add` prints the token once (it is stored only as a SHA-256 hash).

## Testing

`cargo test` — 10 tests: store (4: principals, validation, revoke, audit), dispatch (5 against mock MCP backends via axum: aggregation + token injection, capability scoping/denial/revocation, unknown/missing-token, usage-contract trigger phrases, proxied-tool description), capability matching (1). CI: fmt, clippy `-D warnings`, tests, release build, `cargo audit` (one allowed unmaintained warning: `chrono`, transitive via `rmcp`).

## Deploy

Server LAN-only on `192.0.2.10:8791` (`docs/DEPLOYMENT.md`); backend tokens in `/home/deploy/docker/agent-infra-tokens/<name>_token` (0644 in a 0755 dir under the 0750 home, readable by uid 10001), mounted read-only.

## Licence

MIT — see [LICENSE](LICENSE).
