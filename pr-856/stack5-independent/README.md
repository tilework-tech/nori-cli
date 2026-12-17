# #856 independent verification: hook session context

**Verdict: pass.** Verified head `6d88e35` against its parent `1f12765`.
The restack only moved this PR: `range-diff` against `d6d8823` shows the patches unchanged.

All data is synthetic. One `nori host` ran with the mock agent (6 s answer delay) and these hooks:
- `session_start`, `pre_user_prompt` (absolute path, plus relative `hooks/rel.sh`), `post_user_prompt`, `post_agent_response`, `async_post_agent_response`, `session_end`
- Each hook logs `event|conv|acp|NORI_HOOK_CWD|pwd`.

Session A was attached from `work-a`. Its prompt was sent, then the terminal detached while the turn was still running. Session B was attached from `work-b` and prompted, so the two turns overlapped in one host (`host-ls-during.txt` shows A and B with B `working`). `nori host stop` ended both.

```mermaid
sequenceDiagram
  participant A as session A (work-a)
  participant B as session B (work-b)
  participant H as hook script
  A->>H: session_start / pre_user_prompt: conv=A, cwd=work-a, runs in work-a
  B->>H: session_start / pre_user_prompt: conv=B, cwd=work-b, runs in work-b
  A->>H: post_agent_response / post_user_prompt (A's values)
  B->>H: post_agent_response / post_user_prompt (B's values)
  B->>H: session_end (B)
  A->>H: session_end (A)
```

| | Before (`1f12765`) | After (`6d88e35`) |
|---|---|---|
| Hook log | `855/hooks.log` | `856/hooks.log` |
| Session B terminal | ![](855/client-b.png) | ![](856/client-b.png) |

## Findings
- **Before:**
  - `session_start` and `session_end` get no `NORI_HOOK_EVENT`.
  - No hook gets a conversation ID, ACP session ID or folder.
  - Every hook, including the relative one, runs in the host's folder (`project`).
- **After:**
  - Every event for each session carries that session's conversation ID, which equals its `nori host ls` ID.
  - `NORI_HOOK_CWD` is set to that session's folder, and the hook runs there.
  - The relative `hooks/rel.sh` resolves and runs in the session folder.
- Plain `nori` without a host also gets the IDs and folder (`856-plain-nori/hooks.log`).

## Preexisting, not in scope
- `post_user_prompt` runs at the end of the turn, after the agent's answer, on both builds. `docs/configuration.md` says "After a prompt goes to the agent".
- The mock agent reports ACP session ID `0` for every session, so these runs tell sessions apart by conversation ID and folder only.

## Tests and CI
- CI passed all 5 checks on `6d88e35`.
- `hook_context.rs` fails on `1f12765` (see `kit/fail-on-parent.sh`).
- Full suites at `6d88e35`: nori-harness 560, nori-tui 2061, nori-acp-host 148, tui-pty-e2e 391. All passed.
