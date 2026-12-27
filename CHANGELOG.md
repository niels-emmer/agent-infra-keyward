# Changelog

## [Unreleased]

- Added the `browser-qa-mcp` backend (port 8794) — keyward now fronts all six suite MCP servers; compose `KEYWARD_BACKENDS` URLs and the token-dir mount interpolate `${LAN_IP}` / `${KEYWARD_TOKENS_DIR}`.

## [0.1.0] — 2026-12-26

- Initial release: capability gateway fronting the sibling suite MCP servers (claimd, atlas,
  signalhub, blackbox). Aggregated `<backend>__<tool>` tools, per-principal capability tokens
  (hashed), server-side upstream token injection, audit log, REST `/v1/*`, CLI, hardened container.
