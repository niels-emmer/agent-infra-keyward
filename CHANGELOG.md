# Changelog

## [Unreleased]

- Agent usage contract: MCP server `instructions`, `help` (`## When to use`) and the meta tool
  descriptions now state when to use keyward (whenever a task needs another backend, an API key or
  a connector: `keyward_whoami` → `keyward_backends` → `<backend>__<tool>`; never read token files);
  proxied tool descriptions carry "Proxied through keyward (token injected server-side)"; new
  `AGENT-USAGE.md` (delimited block) for always-on global instructions; `INSTALL.md` prompt and
  manual steps install it, offboarding removes it.
- Added the `browser-qa-mcp` backend (port 8794) — keyward now fronts all six suite MCP servers; compose `KEYWARD_BACKENDS` URLs and the token-dir mount interpolate `${LAN_IP}` / `${KEYWARD_TOKENS_DIR}`.

## [0.1.0] — 2026-12-26

- Initial release: capability gateway fronting the sibling suite MCP servers (claimd, atlas,
  signalhub, blackbox). Aggregated `<backend>__<tool>` tools, per-principal capability tokens
  (hashed), server-side upstream token injection, audit log, REST `/v1/*`, CLI, hardened container.
