# Install keyward into your agent

## Ask your agent

Copy this prompt (replace `192.0.2.10` with your server's LAN address):

```
Install the agent-infra keyward MCP server for me.

Read these first:
- https://raw.githubusercontent.com/niels-emmer/agent-infra-keyward/main/INSTALL.md
- https://raw.githubusercontent.com/niels-emmer/agent-infra-keyward/main/API.md

Server: http://192.0.2.10:8791/mcp  (MCP Streamable HTTP)
Auth:   Authorization: Bearer $KEYWARD_MCP_TOKEN   (token in ~/.config/opencode/agent-infra.env)

Add it to my OpenCode MCP config as mcp.servers.keyward (type remote), then verify
with initialize + tools/list and call the `help` tool. Tell me what it can do.
```

## Manual steps

1. On the Mac, ensure `KEYWARD_MCP_TOKEN=<host MCP_TOKEN>` is in `~/.config/opencode/agent-infra.env` (mode 600; sourced from `~/.zshenv`).
2. Add to `~/.config/opencode/opencode.json` under `mcp.servers`:

   ```json
   "keyward": {
     "type": "remote",
     "url": "http://192.0.2.10:8791/mcp",
     "headers": { "Authorization": "Bearer {env:KEYWARD_MCP_TOKEN}" },
     "disabled": false
   }
   ```

3. Restart the OpenCode service from a fresh shell when convenient (`opencode service restart`).
4. Verify (with the bearer token from API.md): `initialize` + `tools/list` should show the
   3 meta tools plus `<backend>__<tool>` entries for each reachable backend (e.g.
   `claimd__claim`, `atlas__list_services`). `GET /healthz` is open; everything else 401 without a token.

## Scoped principals

Ask the operator for a principal token (do not use the `*` service token for agents that
only need a slice):

```sh
# on server
docker exec agent-infra-keyward keyward principal add reader --cap 'claimd:*' --cap 'atlas:list_services'
```

The `kw_…` token is shown once; it is stored only as a SHA-256 hash. Tools not covered by
its capabilities are **not listed** and calls are denied (audited).

## Notes for agents

- Only `GET /healthz` is unauthenticated.
- Tool names: `help`, `keyward_whoami`, `keyward_backends`, plus `<backend>__<tool>`.
- keyward injects the upstream token — never ask for or handle backend tokens.
- Every proxied call is audited (`/v1/audit`).
