# Independent review: nori-cli #847 at 7d789d321 with Handroll #36 at 7ec4d28

Built locally (debug): CLI head `7d789d3214aeb03ce9214105c881496cdb9b4b5e`, CLI base `efeadd96479685b469cc70c5760bc2f02af0fee8`, Handroll `7ec4d281fcf96ed62cb4adeb8332105fd07ec385` with `NORI_CLOUD_TRANSPORT=acp`. Every run used a loopback fake broker, a synthetic token, a temporary HOME and dead-port proxies. No Dev or shared-org traffic. This harness is separate from the implementer's `pr-847/verify-7d789d321/verify.py`.

```mermaid
flowchart LR
    T["nori cloud TUI<br/>local dir ≠ remote ws"] -->|"session/list {} · cursor 2 · cursor 4"| H["cloud-acp #36"]
    H -->|"one /acp socket, Bearer token"| B["fake broker<br/>scopes rows by token"]
    B -->|"5 owned rows over 3 pages<br/>other user's row withheld"| T
    T -->|"session/load tr-syn-target"| H
    L["plain nori + local agent"] -->|"session/list {cwd: local dir}"| A["synthetic stdio agent"]
```

## Results

| Scenario | Base `efeadd964` | Head `7d789d321` |
| --- | --- | --- |
| Startup cloud picker from `local-checkout-xyz` | `session/list {cwd: local dir}` → 0 rows; search for the target finds nothing | 3 list calls, no `cwd`, cursor followed to page 3 → all 5 owned rows; other user's row absent |
| Select target | n/a | `session/load tr-syn-target`; both earlier turns replayed; prompt round-trips |
| Active `/resume` picker | n/a | Same 3 unfiltered pages; target listed |
| `/quit` | n/a | No `session/close`; WebSocket close 1000 |
| Relaunch from `second-dir-qrs`, reopen target | n/a | Same rows; `session/load tr-syn-target`; history replayed |
| `/close` | n/a | `session/close tr-syn-target`; picker reopens, re-listed without `cwd` |
| Plain `nori --agent syn-local`: startup and `/resume` | Both lists send local `cwd`; only the same-folder row shown | Identical to base |
| PR PTY tests (`cloud_mode`, `acp_resume_session_list`) | Head tests on base source: `test_cloud_entry_picker_resume_row_reattaches_live` fails; other 25 pass | 26/26 pass |

## Observations (non-blocking)

- `session/load` still sends the client's local directory as `cwd` (base and head). The broker must ignore it, as the Dev run shows it does. The local path also reaches the broker.
- Pre-existing on base and head: the goodbye card prints `nori resume <local id>` in cloud mode. That command can't reopen the cloud agent (base: `Unknown ACP agent: nori-cloud`; head: falls back to the agent selector).
- Attach-mode `ListPrepared` and the host's own `session/list` keep host-side `cwd`. This PR doesn't change them.

## Replay

Requires Linux, tmux and Python 3 with `websockets`.

```sh
./run.sh <nori> <nori-handroll> cloud out/head-cloud   # or: local
```
