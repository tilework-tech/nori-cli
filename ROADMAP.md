# Roadmap

What the Nori CLI has shipped, what comes next, and what we are considering.
There are no dates: an item ships when it is ready and the maintainers choose
to release it.

Last reviewed: 2026-11-29, against `main` at `504eb0247`.

To ask for something that is not here, open a feature request (see
[CONTRIBUTING.md](CONTRIBUTING.md)). ACP coverage is tracked separately in
[docs/acp-support.md](docs/acp-support.md).

## Shipped

### In `latest` (0.30.0)

- **Many sessions in one terminal.** Run several agent sessions side by side
  and switch between them, with live titles and reply previews (#649, #656).
- **Background host.** `nori host` keeps sessions running after the terminal
  closes, in any folder; reattach later (#652, #657).
- **Delegation.** A session can hand tasks to child sessions and show their
  progress (#653, #654).
- **Steering and the queue.** Queue follow-ups, edit or remove queued
  messages, and steer a running turn on adapter versions Nori has checked
  (#672, #681).
- **Readable tool calls.** One line per tool call, full output by default, and
  a per-project compact option (#658, #668).
- **Context usage.** A context meter with turn checkpoints (#640).
- **Grok Build and Antigravity** as built-in agents (#691).

### In `next` only

These are on `main` and in the `next` channel, and reach `latest` with the next
stable release.

- **More agents.** OpenCode, Cursor Agent, Hermes Agent, and Pi (#693, #694,
  #695, #700), and pinned adapter versions (#718).
- **`nori host` speaks standard ACP v1.** List, load, resume, close, and delete
  sessions; agent, model, and permission mode as config options (#712, #713,
  #714).
- **`nori attach` on standard ACP.** Join a running host from another terminal
  with the same prompt history, custom prompts, goals, context, compaction, and
  `!` commands (#721, #776, #779–#785, #802–#804).
- **`nori auth`.** See which agents are signed in and save API keys (#719).
- **Plain `nori` runs on its own host.** Switch between inline and full-screen
  views without losing the session (#739, #750, #757).
- **Terminal app polish.** Terminal titles and status, an exit card with usage,
  key hints under the composer, one focus style for lists, and an animated face
  while the agent starts (#731, #772, #788, #794, #795, #801).
- **First launch.** An animated welcome with a setup form for choosing an
  agent, permissions as Ask, Agent, or Approve all, and a matching
  folder-trust form (#806–#809, #814, #818).
- **Terminal status on by default.** Nori reports the foreground session's
  status to the terminal without opting in (#811).
- **Launch tips.** Feature tips on some launches and an occasional invitation
  to star the repo (#815, #817).

## Next

Agreed work, in the order we plan to do it.

1. **Finish the docs rewrite.** Replace the remaining CLI docs one reviewed page
   at a time, including this roadmap,
   [docs/acp-support.md](docs/acp-support.md), and
   [CONTRIBUTING.md](CONTRIBUTING.md).
2. **Verified agent and token-provider pairs.** Test every built-in agent with
   every supported token provider, by hand, on the new CLI.
3. **Sandbox choice at launch.** One place to choose a sandbox, shared by the
   terminal app, `nori exec`, and `nori host`.
4. **Side questions.** Ask a quick question in a side session without
   interrupting the main one (`/btw`).

## Candidates

Ideas we are weighing. They are not commitments, and may change or be dropped.

- Fork a conversation at an earlier message, undo, and snapshots.
- Start a background host automatically, as an opt-in setting.
- Report status for background sessions, not only the foreground one.
- Move to the current ACP Rust SDK, and with it newer ACP features: request
  cancellation, elicitation, logout, and terminal sign-in. See the
  [gap list](docs/acp-support.md#gaps).
- Give agents a browser through the `nori-client` MCP server.
- Richer onboarding for Nori Cloud.
