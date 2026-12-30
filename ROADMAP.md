# Roadmap

```text
           done              now               next             later
────────────●─────────────────●─────────────────●─────────────────●────────────→
     • core loop       • 1.0 launch!     • sandbox at      • agent auth
     • local agent                         launch          • unstable ACP
       registry                          • side            • fork at a
     • session                             questions         message
       lifecycle                                           • host auto-
     • session                                               start
       forking
     • images/
       resources
     • message
       queue
     • session
       config
     • multi-
       session
     • reattach
     • steering
     • delegation
     • README
     • contributing
     • roadmap
     • ACP support
     • agent and
       provider
       tests
     • official
       agent
       registry
```

We’re preparing to launch Nori CLI 1.0. Next up are sandbox selection and side
questions. Items under `later` are candidates. We have no target dates.

Reviewed on 2026-12-15 against `main` at `12d6c0e95`.

To ask for something that is not here, open a feature request (see
[CONTRIBUTING.md](CONTRIBUTING.md)). ACP coverage is tracked separately in
[docs/acp-support.md](docs/acp-support.md).

## Shipped

### In `latest` (0.31.0)

- **Core loop.** Send a prompt, review tool requests, and see the reply as
  it arrives. Use [`nori exec`](docs/commands.md#nori-exec) to get an answer
  from a script or a pipe.
- **Local agent registry.** [Register a custom agent](docs/agents.md) in
  your configuration and choose it alongside the built-in agents.
- **Session lifecycle.** Start a conversation, list saved sessions, and
  resume one to pick up where you left off.
- **Session forking.** Use [`/fork`](docs/turns.md#fork-rewind-and-undo) to branch
  from the current point with the full conversation on supporting agents.
- **Images/resources.** Send an image or a resource link with a prompt.
  [Embedded resources](docs/acp-support.md#prompt-content-and-updates)
  and checks for image support are still open.
- **Session config.** Change the model and permission mode for the current
  session. The available settings depend on the agent.
- **Many sessions in one terminal.** Run several agent sessions side by side
  and switch between them, with live titles and reply previews (#649, #656).
- **Background host.** `nori host` keeps sessions running after the terminal
  closes. Use `nori attach` from another terminal to return (#652, #657).
- **Delegation.** Use [`/delegate`](docs/turns.md#delegation) to give another
  agent a task and see its progress in your session (#653, #654).
- **Steering and the queue.** Queue follow-ups, edit or remove queued
  messages, and steer a running turn on adapter versions Nori has checked
  (#672, #681).
- **Readable tool calls.** One line per tool call, full output by default, and
  a per-project compact option (#658, #668).
- **Context usage.** A context meter with turn checkpoints (#640).
- **Grok Build and Antigravity** as built-in agents (#691).
- **More agents.** OpenCode, Cursor Agent, Hermes Agent, and Pi (#693, #694,
  #695, #700), and pinned adapter versions (#718).
- **`nori host` speaks standard ACP v1.** List, load, resume, close, and delete
  sessions. Set the agent, model, and permission mode (#712, #713, #714).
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

### On `main`

- **Agent discovery.** Choose agents from the official ACP Registry with
  [`/registry`](docs/tui.md#choose-which-agents-agent-lists). Nori runs the
  program you have, or downloads the agent on its first start.
- **[README](README.md).** Install Nori, choose an agent, and start a chat.
- **[Contributing](CONTRIBUTING.md).** How to report bugs and request features.
- **Roadmap** (`ROADMAP.md`). What you can use today and what comes next.
- **[ACP support](docs/acp-support.md).** Which features work across agents
  and where support depends on the adapter.
- **Agent and token-provider tests.** We tested agent and token-provider
  combinations locally and in other systems.

## Now

**1.0 launch!**

## Next

Agreed work, in order.

1. **Sandbox choice at launch.** One place to choose a sandbox, shared by the
   terminal app, `nori exec`, and `nori host`.
2. **Side questions.** Ask a quick question in a side session without
   interrupting the main one (`/btw`).

## Candidates

Ideas we are weighing. They are not commitments, and may change or be dropped.

- Fork with full history up to an earlier message, undo conversation turns,
  and save conversation snapshots. Today,
  [rewind](docs/turns.md#fork-rewind-and-undo) uses a summary, and `/undo`
  restores files.
- Start a background host automatically, as an opt-in setting.
- Report status for background sessions, not only the foreground one.
- **Agent auth.** Let agents handle terminal sign-in and ACP logout.
  Today, `nori auth` checks sign-in and saves API keys.
- **Unstable ACP.** Evaluate experimental protocol features as they evolve.
  Other [gaps](docs/acp-support.md#gaps) include request cancellation and
  elicitation. Updating the ACP Rust SDK would help close them.
- Give agents a browser through the `nori-client` MCP server.
- Richer onboarding for Nori Cloud.
