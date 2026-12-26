# Security

## Reporting

Report suspected vulnerabilities privately via GitHub's "Report a vulnerability" (Security → Advisories) rather than a public issue.

## Model

keyward is a **LAN-only** capability gateway. It holds the bearer tokens of the sibling suite MCP servers and injects them server-side; agents authenticate to keyward with a service token (default principal, `*`) or a personal principal token (`kw_…`, hashed at rest) scoped to particular backends/tools. Every proxied call is audited.

- Never expose to the public internet.
- Never commit tokens, `.env` or token files.
- The backend token dir (`/run/secrets`, host `~/docker/agent-infra-tokens`) is mounted read-only and is the most sensitive data in the suite — treat its host directory as secrets.
- Threat model: [docs/threat-models/keyward.md](docs/threat-models/keyward.md).
