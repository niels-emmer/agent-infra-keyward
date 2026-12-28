# Decision log — keyward

## 2026-12-28 — agent usage contract (three layers)

- **Problem:** an agent only calls keyward if it knows *when* to — a connected MCP server is inert unless the model is told to ask keyward before searching for secrets or asking the user.
- **Layer 1 — MCP `instructions` + tool descriptions (universal).** The server `instructions` (`with_instructions`), the `help` text (`## When to use`) and the meta tool descriptions carry the trigger phrases ("WHENEVER a task needs another backend, an API key, or a connector", "never read token files"); proxied `<backend>__<tool>` descriptions keep the backend's own description plus "Proxied through keyward (token injected server-side)". Every MCP client sees these on connect, with no install step. Rejected: relying on `help` alone (the agent must call it first).
- **Layer 2 — `AGENT-USAGE.md` + INSTALL prompt (install-time always-on).** A repo-root block wrapped in `agent-infra:keyward:start`/`end` markers is copied into the host's global instructions (OpenCode `instructions` array, or `AGENTS.md`/`CLAUDE.md`), so the rule is present before the first tool call. Delimiters make re-install and offboarding idempotent. Rejected: editing the user's global config from the server (no write access, host-specific).
- **Layer 3 — no cross-service coupling.** keyward does not know about claimd/atlas/signalhub/blackbox/browser-qa-mcp; the suite-level combined contract lives in the `agent-infra` repo. Each service owns its own block.
- **Invariant:** the three surfaces (instructions, tool descriptions/help, `AGENT-USAGE.md`) must keep the same when-to-use triggers; a test asserts the key phrases.

## 2026-12-26 — initial design

- **Scope:** fronts the four sibling suite MCP servers only (claimd, atlas, signalhub, blackbox); existing LAN MCPs stay direct (v1). *Updated 2026-12-27: browser-qa-mcp added as a fifth suite backend — see the entry below.* Backends are URL + token_file config; missing token file → skipped, fail-closed on call.
- **Aggregation model:** one MCP endpoint; tools named `<backend>__<tool>`; meta tools `help`, `keyward_whoami`, `keyward_backends`. Tests call the real `McpClient` against mock axum MCP backends. Rejected: per-backend separate endpoints (more config for agents); token-issuer-only model (would require all services to validate Keyward tokens).
- **Principals:** service token (`MCP_TOKEN`) → `default` with `*`; personal principals via CLI `principal add` → `kw_` + 32 random bytes base64url, stored SHA-256 hash only, shown once; `revoke` blocks auth. Capabilities `*` / `<backend>:*` / `<backend>:<tool>`; **per-tool filtering in `tools/list`** and re-check in `dispatch`; denied calls audited.
- **Token storage for backends:** a dedicated host dir `/home/deploy/docker/agent-infra-tokens` (0755; files 0644 so container uid 10001 can read the `:ro` mount; host home is 0750 deploy) mounted `:ro` at `/run/secrets`; files `<backend>_token`. Rejected: mounting sibling `.env` (parse complexity, more exposure); baking tokens into Keyward env (leak surface).
- **Audit:** `audit` table (principal, backend, tool, ok, latency_ms, error); meta tools not audited; REST `/v1/audit` + CLI `audit list`.
- **Tools cache:** 60 s per backend in memory; failed fetches not cached. `McpClient` runs initialize + tools/call per request (stateless servers).
- **CLI:** nested subcommands `principal add|list|revoke`, `audit list`, `backends list` (clap kebab-case fix: first version exposed `principal-add`; rewritten to nested subcommands).
- **Kit:** `agent-infra-kit` `kit-v0.1.2` with feature `client` (reqwest MCP HTTP client).
- **Container:** rust 1.91 → debian-bookworm-slim, uid 10001, read_only rootfs, tmpfs /tmp, cap_drop ALL, no-new-privileges, LAN-only port, own bridge.
- **Validation:** backend names `[a-z0-9_-]{1,32}`, no `__`, unique; URLs http(s); token_file non-empty; `default` name reserved; caps validated.

## 2026-12-26 — security audit (2026-12-26)

@security-auditor: **PASSED** — no blocking findings. Verified auth coverage, constant-time service-token compare, SHA-256 principal token hashing, per-tool capability enforcement in list+call, no `__` parsing bypass, revoked-principal handling, cache safety, no token leakage, config-only SSRF, parameterised SQL, body cap, container hardening, CI permissions. Advisories (non-blocking): tag-pinned CI actions / unpinned cargo-audit install; `/v1/backends` exposes URLs+token availability to any authenticated principal; `last_used_at` write per auth; no rate limit (AR-2); token files 0644 (AR-3). Doc drift fixed (README 0644; threat-model AR-3 wording).

## 2026-12-27 — browser-qa-mcp backend added

- **Context:** browser-qa-mcp was fully integrated into the suite as its sixth member (repo `niels-emmer/agent-infra-browser-qa-mcp`, container `agent-infra-browser-qa-mcp`, port 8788 → 8794).
- **Decision:** add `{"name":"browser-qa-mcp","url":"http://<LAN_IP>:8794/mcp","token_file":"/run/secrets/browser-qa-mcp_token"}` to `DEFAULT_BACKENDS`, the compose `KEYWARD_BACKENDS`, and the token dir (`browser-qa-mcp_token`, 0644). Backend names allow `-` (validated `[a-z0-9_-]{1,32}`, no `__`), so tools appear as `browser-qa-mcp__<tool>` (e.g. `browser-qa-mcp__inspect_page`, `browser-qa-mcp__help`).
- **Compose:** backend URLs and the tokens-dir mount now interpolate `${LAN_IP}` / `${KEYWARD_TOKENS_DIR}` so the same compose file works with placeholder docs and a real host `.env` (no hardcoded example IPs in the base URL list).
- **Tests:** unit tests for the default backends (parse + hyphenated name + placeholder URL) and invalid-name rejection.
