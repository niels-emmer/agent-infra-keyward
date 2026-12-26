# Deployment — homeserver

Target: `homeserver` (`ssh homeserver`, 192.168.101.252, user `zaph0d`, amd64).
Compose dir: `/home/zaph0d/docker/agent-infra-keyward/`.
URL: `http://192.168.101.252:8791` — LAN only, never behind nginx-proxy-manager.

## Build

Verified 2026-12-26 the host reaches docker.io/crates.io/GitHub → build natively on the host:

```sh
rsync -a --delete --include '.env.example' --exclude '.env' --exclude '.env.*' \
  --exclude '.git' --exclude 'target' ./ homeserver:/home/zaph0d/docker/agent-infra-keyward/
ssh homeserver 'cd /home/zaph0d/docker/agent-infra-keyward && docker build -t agent-infra-keyward:latest . && docker compose up -d --no-build'
```

Fallback: build `linux/amd64` on the Mac (`docker buildx build --platform linux/amd64 --load`), `docker save | gzip`, rsync, `docker load`.

## Backend token directory (secrets — the most sensitive part of the suite)

`/home/zaph0d/docker/agent-infra-tokens/` (dir 0755, files 0644 — the container runs as uid 10001 and must read the read-only mount; `/home/zaph0d` is 0750 zaph0d so other local users cannot reach it), mounted into keyward at `/run/secrets:ro`:

| File | Content |
| --- | --- |
| `claimd_token` | claimd `MCP_TOKEN` (`/home/zaph0d/docker/agent-infra-claimd/.env`) |
| `atlas_token` | atlas `MCP_TOKEN` (`.../agent-infra-atlas/.env`) |
| `signalhub_token` | added when signalhub is deployed |
| `blackbox_token` | added when blackbox is deployed |

Create without echoing values:

```sh
ssh homeserver 'mkdir -p /home/zaph0d/docker/agent-infra-tokens && chmod 755 /home/zaph0d/docker/agent-infra-tokens'
ssh homeserver 'set -a; . /home/zaph0d/docker/agent-infra-claimd/.env; set +a; umask 077; printf "%s" "$MCP_TOKEN" > /home/zaph0d/docker/agent-infra-tokens/claimd_token'
ssh homeserver 'set -a; . /home/zaph0d/docker/agent-infra-atlas/.env; set +a; umask 077; printf "%s" "$MCP_TOKEN" > /home/zaph0d/docker/agent-infra-tokens/atlas_token'
ssh homeserver 'chmod 644 /home/zaph0d/docker/agent-infra-tokens/*_token'
```

When signalhub/blackbox are deployed, add their `<name>_token` files; keyward picks them up on
the next `tools/list` call (60 s cache) — no restart needed.

## Host `.env`

`/home/zaph0d/docker/agent-infra-keyward/.env` (mode 600, created once):

```
MCP_TOKEN=<64 hex from `openssl rand -hex 32`>
PORT=8791
PUBLIC_BASE_URL=http://192.168.101.252:8791
```

## What runs

- `agent-infra-keyward` — one container, image `agent-infra-keyward:latest`.
- Port `192.168.101.252:${PORT:-8791}:8791` (LAN IP only).
- Volume `agent-infra-keyward-data:/data` (SQLite). Bind mount `~/docker/agent-infra-tokens:/run/secrets:ro`.
- Network `agent-infra-keyward-net`. Hardening: uid 10001, read_only, tmpfs /tmp 64 MB, cap_drop ALL, no-new-privileges, mem 256m, pids 128, healthcheck `keyward healthcheck`.

## Verification checklist

```sh
ssh homeserver 'docker ps --filter name=agent-infra-keyward --format "{{.Names}} {{.Status}} {{.Ports}}"'
ssh homeserver 'ss -tlnp | grep 8791'                    # 192.168.101.252:8791 only
curl -fsS http://192.168.101.252:8791/healthz
curl -s -o /dev/null -w '%{http_code}\n' -X POST http://192.168.101.252:8791/mcp -H 'Content-Type: application/json' -d '{}'   # 401
```

With the default token: `tools/list` shows meta tools + `claimd__*` + `atlas__*`; a proxied call
(`claimd__list_leases`) returns the claimd result; `/v1/whoami` = default/`*`; `/v1/backends`
shows claimd/atlas token_available=true (signalhub/blackbox false until deployed). Scoped
principal: `docker exec agent-infra-keyward keyward principal add reader --cap 'claimd:*'` → its
`tools/list` shows only claimd tools; `atlas__list_services` is denied + audited.

## Rollback

Record previous image id, `docker tag <prev> agent-infra-keyward:latest && docker compose up -d --no-build`.
Schema is additive-only.
