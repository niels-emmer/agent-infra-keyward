# Threat model — keyward

Scope: a LAN-only capability gateway holding the bearer tokens of the sibling suite MCP servers and injecting them server-side.

## Assets
- **Backend bearer tokens** (claimd/atlas/signalhub/blackbox) — full control of each backend if leaked.
- Service token (`MCP_TOKEN`) → `default` principal with `*`.
- Principal tokens (`kw_…`) → scoped capabilities.
- Audit log (who called what, when, ok).

## Trust boundaries
- Internet ↔ LAN: not exposed; compose binds `192.168.101.252:8791` only, no NPM.
- Agent ↔ keyward: bearer required on every path except `/healthz`.
- keyward ↔ `/run/secrets`: host `~/docker/agent-infra-tokens` mounted `:ro` (token files).
- keyward ↔ backends: outbound HTTP to fixed configured URLs with the backend's bearer token.
- keyward ↔ SQLite `/data` (hashed principal tokens, audit).

## STRIDE

| Threat | Vector | Mitigation |
| --- | --- | --- |
| Spoofing | Stolen principal/service token | 256-bit random tokens; only SHA-256 hashes stored for principals; constant-time compare for the service token; never logged. |
| Tampering | Agent calls tools it isn't allowed | Capability check on `tools/list` (per-tool filter) and again in `dispatch`; denied calls audited ok=false. |
| Repudiation | Who called what | Append-only audit table (principal, backend, tool, ok, latency, error) exposed via `/v1/audit` + CLI. |
| Information disclosure | Backend tokens leaked via responses/logs | Tokens read from files, used only in outbound `Authorization` headers; never logged; `keyward_backends` exposes only `token_available`; no token in error strings (reqwest errors don't include headers). |
| DoS | Repeated list/call amplification | 1 MiB body cap; 60 s tools cache per backend; 20 s reqwest timeout (kit client); mem/pids/cpu limits. No rate limit — AR-2. |
| Elevation | Token-file exfiltration via tool args | No tool takes file paths; backend URLs fixed in config (no SSRF from agent input); backend token files only readable by the process (ro mount; files 0644 so uid 10001 can read them — see AR-3). |

## Accepted risks
- **AR-1** — Single service token (`default`, `*`) is the main operator credential; a `*` token holder can call every backend tool. Scoped principals exist for agents that need less.
- **AR-2** — No rate limiting; a token holder can hammer `tools/list` (cache 60 s mitigates backend calls) / calls.
- **AR-3** — The token dir is 0755 and token files are 0644 so the container (uid 10001) can read the `:ro` mount. The host dir sits inside `/home/zaph0d` (0750, zaph0d) so only root and zaph0d can reach it on the host; there is no per-file 0600 protection.
- **AR-4** — Backend tool results are passed through verbatim (trusted backends).
- **AR-5** — Audit has no per-record integrity guarantee beyond the local SQLite file.
- **AR-6** — Aggregate name `<backend>__<tool>`: backend tool names containing `__` are skipped; backend names cannot contain `__`.

## Residual
One shared `*` token for the operator; per-agent tokens are opt-in. No rate limit.
