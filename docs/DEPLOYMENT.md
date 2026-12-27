# Deployment — server

Target: `server` (`ssh server`, 192.0.2.10, user `deploy`, amd64).

Placeholders: `server` = host alias, `deploy` = deploy user, `192.0.2.10` = host LAN IP.
Compose dir: `/home/deploy/docker/agent-infra-keyward/`.
URL: `http://192.0.2.10:8791` — LAN only, never behind nginx-proxy-manager.

## Build

Verified 2026-12-26 the host reaches docker.io/crates.io/GitHub → build natively on the host:

```sh
rsync -a --delete --include '.env.example' --exclude '.env' --exclude '.env.*' \
  --exclude '.git' --exclude 'target' ./ server:/home/deploy/docker/agent-infra-keyward/
ssh server 'cd /home/deploy/docker/agent-infra-keyward && docker build -t agent-infra-keyward:latest . && docker compose up -d --no-build'
```

Fallback: build `linux/amd64` on the Mac (`docker buildx build --platform linux/amd64 --load`), `docker save | gzip`, rsync, `docker load`.

## Backend token directory (secrets — the most sensitive part of the suite)

`/home/deploy/docker/agent-infra-tokens/` (dir 0755, files 0644 — the container runs as uid 10001 and must read the read-only mount; `/home/deploy` is 0750 deploy so other local users cannot reach it), mounted into keyward at `/run/secrets:ro`:

| File | Content |
| --- | --- |
| `claimd_token` | claimd `MCP_TOKEN` (`/home/deploy/docker/agent-infra-claimd/.env`) |
| `atlas_token` | atlas `MCP_TOKEN` (`.../agent-infra-atlas/.env`) |
| `signalhub_token` | added when signalhub is deployed |
| `blackbox_token` | blackbox `MCP_TOKEN` (`.../agent-infra-blackbox/.env`) |
| `browser-qa-mcp_token` | browser-qa-mcp `MCP_TOKEN` (`.../agent-infra-browser-qa-mcp/.env`) |

Create without echoing values:

```sh
ssh server 'mkdir -p /home/deploy/docker/agent-infra-tokens && chmod 755 /home/deploy/docker/agent-infra-tokens'
ssh server 'set -a; . /home/deploy/docker/agent-infra-claimd/.env; set +a; umask 077; printf "%s" "$MCP_TOKEN" > /home/deploy/docker/agent-infra-tokens/claimd_token'
ssh server 'set -a; . /home/deploy/docker/agent-infra-atlas/.env; set +a; umask 077; printf "%s" "$MCP_TOKEN" > /home/deploy/docker/agent-infra-tokens/atlas_token'
ssh server 'set -a; . /home/deploy/docker/agent-infra-blackbox/.env; set +a; umask 077; printf "%s" "$MCP_TOKEN" > /home/deploy/docker/agent-infra-tokens/blackbox_token'
ssh server 'set -a; . /home/deploy/docker/agent-infra-browser-qa-mcp/.env; set +a; umask 077; printf "%s" "$MCP_TOKEN" > /home/deploy/docker/agent-infra-tokens/browser-qa-mcp_token'
ssh server 'chmod 644 /home/deploy/docker/agent-infra-tokens/*_token'
```

Every backend has a `<name>_token` file in the tokens dir (`claimd`, `atlas`, `signalhub`, `blackbox`, `browser-qa-mcp`). Adding or changing a token file is picked up on the next `tools/list` call (60 s cache) — no restart needed.

## Host `.env`

`/home/deploy/docker/agent-infra-keyward/.env` (mode 600, created once):

```
MCP_TOKEN=<64 hex from `openssl rand -hex 32`>
LAN_IP=192.0.2.10
PORT=8791
PUBLIC_BASE_URL=http://192.0.2.10:8791
```

## What runs

- `agent-infra-keyward` — one container, image `agent-infra-keyward:latest`.
- Port `192.0.2.10:${PORT:-8791}:8791` (LAN IP only).
- Volume `agent-infra-keyward-data:/data` (SQLite). Bind mount `~/docker/agent-infra-tokens:/run/secrets:ro`.
- Network `agent-infra-keyward-net`. Hardening: uid 10001, read_only, tmpfs /tmp 64 MB, cap_drop ALL, no-new-privileges, mem 256m, pids 128, healthcheck `keyward healthcheck`.

## Verification checklist

```sh
ssh server 'docker ps --filter name=agent-infra-keyward --format "{{.Names}} {{.Status}} {{.Ports}}"'
ssh server 'ss -tlnp | grep 8791'                    # 192.0.2.10:8791 only
curl -fsS http://192.0.2.10:8791/healthz
curl -s -o /dev/null -w '%{http_code}\n' -X POST http://192.0.2.10:8791/mcp -H 'Content-Type: application/json' -d '{}'   # 401
```

With the default token: `tools/list` shows meta tools + `claimd__*` + `atlas__*`; a proxied call
(`claimd__list_leases`) returns the claimd result; `/v1/whoami` = default/`*`; `/v1/backends`
shows all five backends (`claimd`, `atlas`, `signalhub`, `blackbox`, `browser-qa-mcp`) token_available=true; `browser-qa-mcp__*` tools appear in `tools/list`. Scoped
principal: `docker exec agent-infra-keyward keyward principal add reader --cap 'claimd:*'` → its
`tools/list` shows only claimd tools; `atlas__list_services` is denied + audited.

## Rollback

Record previous image id, `docker tag <prev> agent-infra-keyward:latest && docker compose up -d --no-build`.
Schema is additive-only.
