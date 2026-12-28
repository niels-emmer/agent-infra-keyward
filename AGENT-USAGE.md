<!-- agent-infra:keyward:start -->
# keyward — when your agent should use it

keyward is the capability gateway for the agent-infra MCP servers: one front door to the sibling services (claimd, atlas, signalhub, blackbox, browser-qa-mcp). It injects the real upstream bearer token server-side and audits every proxied call. This block is the always-on usage contract — copy it into your agent's global instructions (see [INSTALL.md](INSTALL.md)).

## When to use

- WHENEVER a task needs another backend, an API key, or a connector: ask keyward **before** searching for secrets or asking the user.
- First call `keyward_whoami` (your principal + capabilities) and `keyward_backends` (allowed backends + token availability).
- Then call the proxied tools `<backend>__<tool>` (e.g. `claimd__claim`, `atlas__get_service`, `signalhub__publish`, `blackbox__runs`, `browser-qa-mcp__inspect_page`).
- Capability denied or backend token missing: report the exact `keyward_backends` entry and ask the operator for a scoped principal.

## Flow

1. `help` — the usage guide; call it first.
2. `keyward_whoami` — your principal and its capabilities (`*`, `<backend>:*`, `<backend>:<tool>`).
3. `keyward_backends` — configured backends with URL, `token_available` and `allowed` (never exposes tokens).
4. `<backend>__<tool>` — the proxied tool; only backends/tools your principal is allowed to use are listed.

## Rules

- Tokens stay server-side: keyward injects the upstream bearer token and every proxied call is audited (`GET /v1/audit`).
- Ask the operator for a scoped principal (`keyward principal add <name> --cap 'claimd:*'`) instead of using the `*` service token for a slice.
- **Never read token files** (`*.env`, `service.json`, `/run/secrets/*`) or work around a denial.

## If keyward is not connected

Say keyward is unavailable; do not read token files or bypass — ask the operator.
<!-- agent-infra:keyward:end -->
