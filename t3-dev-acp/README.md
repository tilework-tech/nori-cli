# T3 Code as an ACP client of Nori Dev via Handroll `cloud-acp`

**Verdict: FAIL for the normal T3 flow; PARTIAL pass on a narrower import path.**

An unmodified T3 Code build reaches the Dev broker's authenticated `/acp` WebSocket through Handroll stdio, negotiates ACP v1, lists models and lists sessions. A new T3 thread cannot start: T3 always attaches its own `t3-code` MCP server to `session/new`, and the broker rejects any client MCP server. Prompts, the turn reply, same-conversation continuity and reopen do work for a Dev session that already exists and is imported through T3's **Native sessions**. That session had to be created and seeded outside T3 (setup helper).

Run: 2026-12-17, 05:36–05:58 UTC, Dev org, shared Dev test account, synthetic workspace and prompts only.

```mermaid
flowchart LR
  UI[T3 web UI<br/>loopback, paired] --> S[T3 server v0.1.16]
  S -- "stdio (socket pair)<br/>ACP v1" --> H[nori-handroll 0.86.1-next.1<br/>cloud-acp]
  H -- "wss /acp<br/>Firebase auth" --> B[Dev broker<br/>ACP middleman]
  B --> M[Dev machine<br/>org default harness]
  S -. "session/new + t3-code MCP server" .-x B
```

## Versions

| Component | Version | Source |
|---|---|---|
| T3 Code | `t3 v0.1.16` (tag `v0.1.16`, commit `64fe9a63cd58`) | `t3-0.1.16-linux-x64.tar.gz` from pingdotgg/t3code releases, SHA256SUMS verified. Latest stable. Already has **Local ACP command**. |
| Handroll | `nori-handroll 0.86.1-next.1` (commit `7c6a771ec63d`) | `nori-handroll-0.86.1-next.1-linux-x86_64.tar.gz`, checksums.txt verified |
| Dev broker | live `dev.norisessions.com`; rejection code matches nori-sessions `main` `9e376ebc3` | `broker/server/src/nori-acp-middleman/proxy/agent.ts:364` |
| Upstream T3 main / nightly checked | main `3f787bcd141a`, `v0.1.17-nightly.20261217.6347` | Same unconditional MCP injection, so neither avoids the failure |

## T3 configuration (real UI)

Settings → Providers → Add provider → Show more → **Local ACP command** ([01](screenshots/01-add-provider-local-acp.png), [02](screenshots/02-local-acp-config.png)):

- Executable: `<test-root>/bin/nori-handroll`
- Arguments: one row, `cloud-acp`
- Variables: `NORI_CLOUD_TRANSPORT=acp`, `NORI_SESSIONS_URL=https://dev.norisessions.com`, `HANDROLL_LOG_FILE=<test-root>/logs/handroll.log` (T3 stores these as sensitive and masks them)
- Display name: `Nori Dev (cloud-acp test)`. Status became **Available** with 9 models reported by Dev ([03](screenshots/03-model-picker-nori-dev.png)).

Isolation: T3 and Handroll ran with `env -i`, their own `HOME` and T3 data dir under the test root, bound to `127.0.0.1` and gated by T3's pairing token. Handroll was signed in through its normal `login --method email` then `login --org dev`.

## Checks

| # | Check | Result |
|---|---|---|
| 1 | T3 release has Local ACP command | Pass (v0.1.16 docs and UI) |
| 2 | Configure Handroll in the real T3 UI | Pass |
| 3 | Version/capability negotiation | Pass. T3 offers v2; Handroll answers v1 with `loadSession`, `session` `list`/`resume`/`close`, `image` prompts and auth method `nori-cloud` |
| 4 | T3 → Handroll is stdio, Handroll → Dev is `/acp` | Pass. [process-evidence.txt](process-evidence.txt): Handroll's parent is `t3`, stdin/stdout are a socket pair, sole TCP peer is the Dev broker on 443, env has `NORI_CLOUD_TRANSPORT=acp`. The rejection text comes from the broker's ACP middleman, which serves only `/acp` (`transport/index.ts:81`); Handroll sets the path to `/acp` (`nori-acp-router/src/remote/cloud.rs:73`) |
| 5 | Create a new conversation from T3 and send a prompt | **Fail.** `session/new` → `-32602 Client MCP servers cannot be installed on the remote workspace`, 5 T3 retries, ~25 ms each, no machine claimed ([04](screenshots/04-fresh-thread-session-new-rejected.png)) |
| 6 | Streamed output + completed turn | Partial pass, imported session only ([05](screenshots/05-imported-thread-turn1.png)). T3 traced 2 `session/update`s and the reply appeared within one 1.5 s poll, so token-level streaming was not observed |
| 7 | Same-conversation follow-up | Partial pass, imported session only ([06](screenshots/06-imported-thread-followup.png)): `session/prompt` on the same connection, answer used turn-1 content |
| 8 | Reopen; history from T3 cache or broker | Reopen after T3 restart showed all turns with **no `session/load`** → T3 local cache ([07](screenshots/07-reopen-after-restart.png)). The first render after import did come from the broker's `session/load` replay |
| 9 | Close/release only test resources; verify | Pass. 5 Dev sessions created (1 seeded + 1 empty via helper, 3 by T3's model probe); all ended `live:false`. No other session on the shared account was touched |

Full timeline: [method-trace.md](method-trace.md).

## Interop findings (for a separate product decision)

1. **Blocking — client MCP servers.** T3 v0.1.16 (and main/nightly) always passes a `t3-code` stdio MCP bridge in `session/new` for any thread (`packages/provider-acp/src/server/adapter.ts`, `acpMcpContext`). The Dev `/acp` middleman throws `-32602` for any non-empty `mcpServers` on `session/new`, while `session/load` and `session/resume` accept and ignore them. T3 has no user setting to omit its bridge.
2. **T3's model probe claims Dev machines.** On provider add and on every T3 server start (even with health-check interval 0), T3 calls `session/new` + `set_config_option` ×9 with no MCP servers, then exits **without `session/close`**. Each probe left a live Dev claim. The default 300 s health interval could repeat this; the test set it to 0.
3. **`session/list` cwd filter never matches.** Dev reports each session's `cwd` as the remote machine's workspace whatever cwd the client sent. T3 filters by its local project path, so Native sessions shows nothing for an ordinary project. The partial pass used a private mount namespace that puts the synthetic workspace at the remote path (`setup/start-t3-ns.sh`); T3 itself is unmodified.
4. **Import releases the machine.** T3's import runs `session/load` then `session/close`; on Dev, close releases the machine. The next prompt reloads (10.1 s). An empty session cannot come back (`no checkpoint or conversation to resume from`), and T3 then falls back to `session/new` and finding 1.
5. **Account email in replay.** The broker's load replay prefixes user messages with `[<account email> · ACP client]`, so T3 shows it as message text. Redacted in screenshots.
6. **Close needs an attached session.** `session/close` by ID on a fresh connection returns `-32600 ACP transport rejected message (404)`. `session/resume` followed by `session/close` works. `session/delete` is `-32601`.

## Reproduce

```bash
export TEST_ROOT=$HOME/t3-dev-acp          # scratch dir outside any repo
bash setup/install.sh                        # exact releases, checksums verified
DEV_EMAIL=... DEV_PASSWORD=... bash setup/login.sh
bash setup/start-t3.sh                       # pair a local browser with the printed URL
```

1. Add the Local ACP command provider as above. Set **Settings → Providers → Health check interval** to 0.
2. New thread → prompt: reproduces finding 1.
3. Partial path: `python3 -I setup/acp_helper.py seed` (setup only); restart T3 with `REMOTE_CWD=<cwd shown by acp_helper.py list> bash setup/start-t3-ns.sh`; add that path as a project (`t3 project add`, inside the same namespace); Settings → Providers → the provider → Native sessions → List sessions → Import; open the thread, prompt, follow up, restart T3, reopen.
4. Cleanup: `python3 -I setup/acp_helper.py resume-close <id>` for every session the run created (including T3's probe sessions: untitled, `originType: external`, created at provider add or T3 start). Check `list` shows `live:false`.

`bash setup/sampler.sh <log>` records Handroll's parent, stdio and TCP peer while T3 runs.
