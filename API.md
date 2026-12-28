# keyward — Agent API

Machine-readable spec: `GET /openapi.json` (bearer token required; `x-mcp-tools` covers the meta tools — aggregated tools are dynamic).

- **Base URL (LAN):** `http://192.0.2.10:8791`
- **MCP endpoint:** `POST http://192.0.2.10:8791/mcp` (MCP Streamable HTTP, stateless, JSON-RPC 2.0, JSON responses)
- **Auth:** `Authorization: Bearer <token>` on every path except `GET /healthz`. The service token maps to principal `default` (caps `*`); a principal token (`kw_…`) maps to that principal.
- **Liveness:** `GET /healthz` → `{"status":"ok","version":"0.1.0","uptime_s":123}` (no auth)

## Connect

OpenCode (`opencode.json`, `mcp.servers`):

```json
{
  "mcp": {
    "servers": {
      "keyward": {
        "type": "remote",
        "url": "http://192.0.2.10:8791/mcp",
        "headers": { "Authorization": "Bearer {env:KEYWARD_MCP_TOKEN}" },
        "disabled": false
      }
    }
  }
}
```

Token file: `~/.config/opencode/agent-infra.env` (`KEYWARD_MCP_TOKEN=...`).

### Raw JSON-RPC examples

```sh
TOKEN="$KEYWARD_MCP_TOKEN"
BASE="http://192.0.2.10:8791"
ACCEPT='Accept: application/json, text/event-stream'

curl -fsS "$BASE/mcp" -H "Authorization: Bearer $TOKEN" -H "$ACCEPT" -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"agent","version":"1.0"}}}'

curl -fsS "$BASE/mcp" -H "Authorization: Bearer $TOKEN" -H "$ACCEPT" -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'

# proxied call: <backend>__<tool>
curl -fsS "$BASE/mcp" -H "Authorization: Bearer $TOKEN" -H "$ACCEPT" -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"claimd__list_leases","arguments":{}}}'
```

## Tools

When to call these (the usage contract): [AGENT-USAGE.md](AGENT-USAGE.md) — also mirrored in the MCP server `instructions` and each tool description.

### Meta tools (always visible)
- `help` — usage guide (`{"help": "..."}`).
- `keyward_whoami` — `{principal, capabilities}`.
- `keyward_backends` — `{backends:[{name,url,token_available,allowed}], count}` (never exposes tokens).

### Aggregated tools (`<backend>__<tool>`)
For each backend allowed by the principal's capabilities whose token file is present, keyward
fetches `tools/list` (cached 60 s) and exposes `<backend>__<tool>` with the backend's
`inputSchema` and description prefixed `[<backend>]` and suffixed `Proxied through keyward (token injected server-side).`. Calling one proxies the call to the
backend with its real bearer token; the result is returned unchanged (structuredContent +
content). Only tools allowed by the principal's capabilities are listed; calls are re-checked.

Backends configured by default: `claimd` (8789), `atlas` (8790), `signalhub` (8792), `blackbox` (8793), `browser-qa-mcp` (8794).

## Capabilities

- `*` — everything (the `default` principal / service token).
- `<backend>:*` — every tool of one backend.
- `<backend>:<tool>` — one exact tool.

Create principals (operator, inside the container):
```sh
docker exec agent-infra-keyward keyward principal add reader --cap 'claimd:*' --cap 'atlas:list_services'
# prints a kw_… token once (stored only as SHA-256); give it to the agent
```

## REST API (bearer)

```sh
curl -fsS "$BASE/v1/whoami" -H "Authorization: Bearer $TOKEN"
curl -fsS "$BASE/v1/backends" -H "Authorization: Bearer $TOKEN"
curl -fsS "$BASE/v1/audit?principal=reader&since=1798300000&limit=100" -H "Authorization: Bearer $TOKEN"
```

`/v1/audit` rows: `{id, at, principal, backend, tool, ok, latency_ms, error}`, newest first.

## Errors / limits

- Body cap 1 MiB. Denied capability → `isError: true` `{"error":"capability denied for <principal>: <backend>__<tool>"}` (audited ok=false).
- Unknown/revoked principal → `isError: true` `{"error":"unknown or revoked principal: …"}`.
- Backend down / token missing → `isError: true` with a concise error (audited ok=false).
- Unknown tool/backend → `isError: true` `{"error":"unknown tool|backend: …"}`.
