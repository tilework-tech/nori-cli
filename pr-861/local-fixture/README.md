# nori-cli #861: plain `nori cloud` defaults to the ACP transport

Local, synthetic evidence only. Real `nori` debug build of PR #861 (`feat/cloud-acp-default`), real stable Handroll release binaries (0.87.0 and 0.86.1, from the GitHub releases), launched from an ordinary non-git folder. The broker is the #847 loopback fake (`pr-847/review-7d789d321/broker.py`) with three additions: it logs every HTTP path, logs `session/new` `mcpServers`, and with `MIRROR_MCP_CHECK=1` copies the deployed broker's refusal of a non-empty `mcpServers` (sessions `broker-v0.157.0`, `broker/server/src/nori-acp-middleman/proxy/agent.ts:364`). Synthetic token, temporary HOME, proxies pointed at a dead port. No Dev, demo or customer traffic.

The fake broker only implements `/acp`. A `legacy` run therefore stops at the legacy session API (`/api/sessions`). That proves which transport Handroll picked, not that legacy works end to end.

| Run | `NORI_CLOUD_TRANSPORT` | Handroll | Broker paths | Result |
| --- | --- | --- | --- | --- |
| `unset-0.87.0` | unset | 0.87.0 | `/acp` | Picker lists 5 owned rows over 3 pages; `session/load tr-syn-target`; history replayed |
| `acp-0.87.0` | `acp` | 0.87.0 | `/acp` | Same as unset |
| `legacy-0.87.0` | `legacy` | 0.87.0 | `/api/sessions/acp-capabilities`, `/api/sessions` | Legacy path; no `/acp` dial |
| `unset-0.86.1` | unset | 0.86.1 | legacy paths | 0.86.1 ignores the variable and stays legacy |
| `acp-0.86.1` | `acp` | 0.86.1 | legacy paths | Same: no ACP before 0.87.0 |
| `mcp-unset-0.87.0` | unset, one stdio MCP server in config | 0.87.0 | `/acp` | `session/new` carries `mcpServers:[{"type":"stdio"}]`; mirror refuses: "Client MCP servers cannot be installed on the remote workspace" |
| `mcp-legacy-0.87.0` | `legacy`, same config | 0.87.0 | legacy paths | Rollback avoids `/acp` |

No run set `NORI_CLOUD_FORWARD_MCP`; the CLI does not set it.

## Replay

Requires Linux, tmux, jq and Python 3 with `websockets<11`.

```sh
./run.sh <nori> <nori-handroll> <unset|acp|legacy> <out dir> [mcp]
```
