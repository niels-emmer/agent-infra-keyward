# Install keyward into your agent

## Ask your agent

Copy this prompt (replace `192.0.2.10` with your server's LAN address):

```
Install the agent-infra keyward MCP server for me.

Read these first:
- https://raw.githubusercontent.com/niels-emmer/agent-infra-keyward/main/INSTALL.md
- https://raw.githubusercontent.com/niels-emmer/agent-infra-keyward/main/API.md
- https://raw.githubusercontent.com/niels-emmer/agent-infra-keyward/main/AGENT-USAGE.md

Server: http://192.0.2.10:8791/mcp  (MCP Streamable HTTP)
Auth:   Authorization: Bearer $KEYWARD_MCP_TOKEN   (token in ~/.config/opencode/agent-infra.env)

Add it to my OpenCode MCP config as mcp.servers.keyward (type remote), then verify
with initialize + tools/list and call the `help` tool. Tell me what it can do.

Then make the usage rules always-on: copy the block from AGENT-USAGE.md into my
agent's global instructions. For OpenCode, write it to
`~/.config/opencode/instructions/agent-infra-keyward.md` and add that path to the
`instructions` array in `~/.config/opencode/opencode.json`. For other hosts, append
the delimited block to my global `AGENTS.md` (or `CLAUDE.md` for Claude Code),
replacing any existing block between the `agent-infra:keyward:start`/`agent-infra:keyward:end`
markers. Confirm the instruction file is loaded and call `help`.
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
5. Install the usage rules so the agent asks keyward before searching for secrets or asking the user:
   - **OpenCode:** copy the block from `AGENT-USAGE.md` to `~/.config/opencode/instructions/agent-infra-keyward.md` and add that path to the `instructions` array in `~/.config/opencode/opencode.json`.
   - **Other hosts:** append the delimited block (`agent-infra:keyward:start` … `agent-infra:keyward:end`) to your global `AGENTS.md` (or `CLAUDE.md` for Claude Code), replacing any existing block between the markers.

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
- Usage contract: `AGENT-USAGE.md` (mirrored in MCP `instructions` and tool descriptions).

## Offboarding (removing the service)

1. **OpenCode:** remove `mcp.servers.keyward` from `~/.config/opencode/opencode.json`; delete the `KEYWARD_MCP_TOKEN` line from `~/.config/opencode/agent-infra.env`; restart the OpenCode service. Every `kw_…` principal token stops working with the service.
2. **NanoClaw:** `ncl groups config remove-mcp-server --id <group-id> --name keyward`; delete `keyward.token` from the group folder; sync `container.json`; restart the group.
3. **Keyward itself:** the service is being removed, so there is no entry to unregister.
4. **Atlas:** unregister the service (`DELETE /v1/services/{id}`).
5. **Host:** `cd /home/deploy/docker/agent-infra-keyward && docker compose down`; delete the deploy dir; `docker volume rm agent-infra-keyward-data` (principal hashes + audit log); `docker rmi agent-infra-keyward:latest`. The backend token directory `/home/deploy/docker/agent-infra-tokens/` is keyward-only and can be deleted; the backend `.env` files still hold their own `MCP_TOKEN`s.
6. **Usage rules:** delete `~/.config/opencode/instructions/agent-infra-keyward.md` and its path from the `instructions` array in `~/.config/opencode/opencode.json`, or delete the `agent-infra:keyward:start` … `agent-infra:keyward:end` block from your global `AGENTS.md` / `CLAUDE.md`.
7. **Bookkeeping:** remove the rows from gbrain `notes/home-lan-services` and the `agent-infra-keyward` entry from the environment snapshot. The other suite services stay directly reachable on their own ports.
