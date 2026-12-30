# Using the TUI

This guide explains how to use the Nori terminal UI. The second half is a
reference: every slash command and every key. Terms follow
[GLOSSARY.md](../GLOSSARY.md) and the monorepo glossary
(`nori-monorepo: GLOSSARY.md`).

Related documents:

- Commands and flags (`nori`, `nori resume`, `nori attach`, `nori host`):
  [commands.md](commands.md)
- `[tui]`, `[tui.hotkeys]`, and every other setting:
  [configuration.md](configuration.md)
- Turns, the prompt queue, steering, goals, and delegation:
  [turns.md](turns.md)
- Approval modes and `/approvals`: [permissions.md](permissions.md)
- Transcripts, history, and logs on disk: [storage.md](storage.md)
- The host wire that `nori attach` speaks:
  `nori-monorepo: docs/specs/nori-cli/host-contract.md`

## Start the TUI

```bash
nori                       # default agent
nori --agent codex         # choose an agent
nori --agent-command "goose acp"  # run a local ACP agent once
nori "summarize README"    # start with a prompt
nori -C ../other-repo      # work in another folder
```

The first launch shows the animated onigiri welcome above a short setup form;
one Enter accepts it:

- **Default agent** (required). Prefilled with the first agent Nori can see a
  sign-in for; each agent shows "signed in", "not signed in", or "sign-in not
  checked". Saved as `agent`.
- **Permissions**, prefilled with Agent. Ask saves `approval_policy =
  "untrusted"` and Approve all saves `"never"`; Agent saves nothing, so each
  folder's trust decides.
- **Usage stats**, prefilled with Share. Don't share sets `opt_out` in
  `$NORI_HOME/.nori-install.json`. Only counts are sent; never prompts, code,
  file paths or sessions.

The screen fits the terminal height:

- **Full form** (every agent listed) when the welcome above it still has room
  for the full intro, about 33 rows and up with eight agents.
- **Compact form**: three agents at a time, with `↑ N more` / `↓ N more`
  where agents are scrolled out of view, while the mini onigiri fits above it.
- **Tight form**: the compact form without blank rows, under a one-line
  header. It needs at least 40x9; smaller terminals show a note asking for a
  bigger one, and keys other than `q` and `Ctrl+C` do nothing.

When the intro plays, the form unrolls downwards once the ball lands (about
1.7 s in); otherwise it shows at once. A key pressed
before the form is fully drawn shows it at once and is otherwise ignored, so
an early Enter never submits answers you have not seen.

`↑`/`↓` move, `←`/`→` or `Space` change an answer, `q` quits.

When a folder has no trust answer yet (see
[configuration](configuration.md)), the trust form follows under the same
welcome; on first launch it replaces the setup form and unrolls at once
while the ball and the i dot hop once, otherwise the intro plays and it
unrolls when the ball lands. The welcome keeps its size when the trust form
replaces the setup form; the screen is laid out again only when the terminal
is resized. One Enter accepts it:

- **Permissions** for the folder, asked exactly as the setup form asks
  them: Ask, Agent, or Approve all, prefilled with Agent. Ask saves the
  project's `trust_level = "untrusted"`; Agent saves `"trusted"`; Approve all
  saves `"trusted"` and the project's `approval_policy = "never"`. The header
  notes whether the folder is in Git.
- **Tool output**, asked only while Nori would show full tool output. It shows
  Full; `c`/`f` or `←`/`→` pick Compact or Full, which is saved as the
  project's `tool_output`. Left untouched, nothing is saved and the folder
  keeps following `[tui] tool_output`.

Both answers are saved for the Git project root, or for the folder outside
Git.

At startup the welcome card's title is Jiro's face, `〉_ ▐`, all in green. It
blinks while the agent session starts, then winks and types the wordmark
`〉nori CLI` and its version once the session is ready. You can type from the
first frame; nothing waits for the animation. The composer prompt is the same
`〉`. Set `[tui] animations = false` to show the wordmark at once. On a
terminal that draws ambiguous-width characters wide, the closed-eye frame can
shift by a cell. With `[tui] branding = false` (or `-c tui.branding=false`),
the title is the agent's name in bold, with no face, wordmark, or animation;
`/status` uses the same title.

While the agent starts (at startup, `/new`, or an agent switch), a dim line
above the prompt reads `Preparing {name}…`. A
[`loading_message`](configuration.md#tui) replaces it, keeping its line
breaks; long lines wrap. It clears when the session is ready and is never
written to history.

## Who owns the sessions

Plain `nori` starts a **private host** for the run. The host lives inside the
`nori` process:

- It has no socket, no token, no lock, and no discovery file.
- The TUI is its only client. The TUI is always the controller.
- No other terminal or app can attach to its sessions.
- When you quit, the host stops. Every session ends, including a session that
  is in the middle of a turn.

`nori resume` and `nori cloud` work the same way.

To keep sessions running after the terminal closes, or to watch them from a
second terminal, run them on a background host instead. See
[Attach from a second terminal](#attach-from-a-second-terminal).

## Sessions

One TUI runs many sessions at once. Each session has its own agent. One
session is on screen. The others are **parked**: they keep running and keep
their own history.

- `/new` starts a session beside the current one. The current one is parked.
- `/agent` picks an agent and starts a session with it.
- `/resume` starts a session beside the current one. A branch made with
  `/fork` takes the current session’s place. You can resume the original.
- The number of sessions that hold an agent process is limited by
  `[tui] max_sessions` (default 8). At the limit, Nori refuses to start
  another and names the setting.

### Move a conversation into a Git worktree

Run `/worktree` between turns in a local Git repository. The current chat
moves to a new branch and checkout under `.worktrees/`. Its transcript and
conversation ID stay the same. The checkout starts at HEAD. Uncommitted
changes and untracked files stay in the original checkout. The new checkout
starts with an empty `/undo` history.

Nori asks the agent to fork in the new directory. If the agent has no fork
support, Nori warns you and provides transcript context on your next prompt.
If the agent rejects the move, the original session stays active. Nori tries
to remove the unused checkout only when clean. You cannot create a nested
worktree or run this command in a cloud or attached session.

### Move between sessions

| Key | Action |
|---|---|
| `alt+,` / `alt+.` | Previous / next session. Wraps around and skips closed and done sessions. |
| `alt+down` | Next session that waits on you. Your draft stays with its session. |
| `alt+up` | From a delegated child, go to its parent. Does nothing elsewhere. |
| `alt+s`, or Left on an empty prompt, or `/sessions` | Open the session list. |

### The session list

Each row shows a status glyph, the title, the agent, the status, and context
use. A second line shows the latest reply or the pending request, the model,
and how long ago the session was active.

| Key | Action |
|---|---|
| Enter | Show the session. |
| Tab / Shift+Tab | Toggle the "waiting on you" filter. |
| Ctrl+D | Close the session. A working, waiting, or starting session needs a second press. On a closed or done row, Ctrl+D removes the row. |
| Ctrl+R | Resume a failed session. |
| Up/Down, j/k, Ctrl+P/Ctrl+N, PgUp/PgDn, Home/End | Move. |
| `/`, `f`, or Ctrl+F | Search. Esc ends the search. |
| Esc or Ctrl+C | Close the list. |

Status values: starting, working, waiting on you, ready, failed, closed, done.
A session that finished while it was off screen reads "ready · new". A parent
row shows the most urgent status of its family: waiting, then failed, working,
starting, ready, closed.

The title is the first one of: the agent's own title or prompt summary, the
first user message, the `/delegate` task, "new session".

### Close a session

- `/close` closes the session on screen. Another open session comes on screen.
- Closing the only open session is refused. Use `/quit` to leave Nori.
- Closing a session also closes its delegated children.

### Background sessions

A parked session keeps receiving output. When a top-level parked session needs
you or finishes, Nori sends a notification, `<title>: <message>`. Terminal and
OS notifications are settings in `/settings`.

## Agent thoughts

When the agent sends thoughts, Nori shows them as they arrive and leaves the
completed block expanded. During a turn, `/settings` opens just **Thoughts
in History**. Turn it off to see only a summary in the working indicator.

The setting takes effect immediately. Turn it back on midstream to see the
whole block so far. Earlier output stays as printed. When you reopen a
transcript, including with `/resume-viewonly`, Nori uses the current setting
for any thoughts in the replay.

## Harness subagents

When the agent's own harness starts subagents during a turn (for example
Claude Code's `Agent` tool), a per-subagent listing above the prompt shows
each running child under one header naming the harness:

```text
Claude Code subagents · 2 working · 1 done
⠋ Explore          Find ACP subagent wiring  1:12  Read harness/src/runtime.rs
⠙ general-purpose  Draft the migration plan  0:41  thinking…
+2 more
```

- The header names the agent and counts subagents that are working,
  launched, done, failed, or cancelled during the current turn (counts of
  zero are left out). The harness name appears only in the header, never in
  individual rows, and the header disappears once no live rows remain.
- Each live subagent gets one row in start-time order: working spinner,
  type/role, task, client-measured `m:ss` elapsed time, and a one-line
  live ticker (latest child message chunk, tool title, or `thinking…`)
  when width permits.
- Antigravity reports only that a subagent was launched, never that it ended.
  Its rows show a still dot, type, and role or task, with no elapsed time, and
  the header counts them as `launched`. They leave silently when the turn
  ends. A launch that fails prints a `✕` cell.
- Up to 5 live subagents show every row. At 6 or more, the 4 oldest
  (longest-running) rows are shown plus a `+N more` line; when a visible
  row finishes, the next oldest promotes into view.
- On narrow terminals, the ticker drops first, then the task is shortened,
  then the type; lines never wrap.
- When a subagent reaches a final state (done, failed, or cancelled), its
  live row drops and one completion history cell prints in the transcript
  with its status icon (`✓`/`✕`), task, elapsed time, and final reply or
  error (replacing the raw launch tool cell so there is no duplicate).
- Foreground subagents whose outcome was never reported are removed
  silently when the turn ends or a new turn starts — never shown as `✓`.
  Background subagents (Claude background agents, OpenCode background) stay
  live across parent turn boundaries until their final update arrives. A
  Claude background agent's launch acknowledgement (`Async agent
  launched…`) is never printed and never counts as done. Each session keeps
  its own strip while parked.
- A Claude background agent that never hands back its report ends when the
  turn that launched it ends normally, with a neutral cell (`• <type>
  <task> · no report when the turn ended`, no `✓`, no elapsed time). After
  a cancelled turn it stays live until it hands back. A steered or queued
  prompt can end that turn early; if the agent then hands back its report,
  a normal `✓` cell with the report follows.
- Foreground subagents' own tool calls still show in the transcript as
  usual. Background subagents' tool calls show only in their row's ticker,
  so they never split the parent's answer.

Harness subagents are not sessions: they never appear in the session list
and cannot be switched to, steered, or closed. Sessions you or the agent
start with `/delegate` or the `delegate` tool are child sessions
([turns.md](turns.md#delegation)). Which agents report subagents, and how
much: [acp-support.md](acp-support.md#harness-subagents).

## Resume a session

A resume reopens a conversation in a new session. Nori loads or resumes the
agent's own session when the agent supports it. Otherwise it starts a new
session with the transcript as context.

On local startup (`nori` or `nori --agent <id>`), an agent can
[request automatic replay](agents.md#request-history-replay-at-startup)
for the current folder. Your first prompt waits for the session to open.
If the load fails, Nori shows the error and returns the unsent text to the
composer. Use `/new` to start fresh or `/resume` to choose a session.

From the shell:

| Command | Behaviour |
|---|---|
| `nori resume` | Full-screen picker of sessions in this folder's project. |
| `nori resume --all` | Picker of sessions from every project. |
| `nori resume --last` | Resume the newest session in this folder without a picker. Starts fresh when there is none. |
| `nori resume <id>` | Resume that session, from any project. |

`nori resume` uses the agent that recorded the session. `--agent` with a
different agent is an error. Aliases of the same agent are accepted. A session
started with `--agent-command` needs the same `--agent-command` again.

Picker keys: Enter resumes, Esc starts a fresh session, Ctrl+C exits,
Up/Down or j/k move, PgUp/PgDn page, Home/End jump, `/`, `f`, or Ctrl+F
searches.

From inside the TUI:

- `/resume` lists sessions. When the agent supports ACP `session/list` and
  either `session/load` or `session/resume`, the list comes from the agent and
  has a "Start a new session" row. Otherwise the list comes from local
  transcripts for this project and agent.
- `/resume-viewonly` prints an earlier transcript into the current history,
  between "Viewing Previous Session" and "End of Transcript". It starts no
  session.
- In the session list, Ctrl+R resumes a failed session. It keeps the same
  conversation ID, slot, parent, and title.

When you quit, Nori prints the command that resumes the session on screen:
`nori resume <id>`, with `--agent-command` when the session was started with it.

## Fork and rewind

`/fork` opens **Fork conversation**. Branches share files. Use `/undo`
separately if you want to restore files.

- **Branch from current point** creates a child conversation and switches
  to it. The original stays saved.
- **Resume a conversation** shows the family tree. Indentation shows the
  parent, and T2 means the child split after turn 2. Select a relative to
  switch to it or resume it, then use `/fork` to branch there.
- **Branch after a turn** shows earlier completed turns, newest first.
  Pick T2 to keep the second answer and leave subsequent turns behind.
  When the agent cannot fork at that point, Nori warns you that it will
  use the saved transcript.
- **Rewind before a message** starts a separate chat from a summary of the
  earlier history and puts the selected message in the composer. Rewind
  needs a free session slot. Branching in the current process works at the cap.

Esc twice on an empty prompt also rewinds. The first Esc shows a hint. The
second opens the transcript at the newest user message. Each further Esc
steps to an older message. Enter confirms and any other key cancels. This
works only when no turn is running, no popup is open, and the prompt is
empty. Older chats without recorded turn boundaries still offer rewind.

## Turns, the queue, and approvals

- Enter sends a prompt. While a turn you started is running, Enter **steers**
  the message into that turn and Tab **queues** it for the next turn. When the
  agent cannot accept a steer, Nori queues the message and says so. Rules:
  [turns.md](turns.md).
- Esc or Ctrl+C cancels the running turn.
- Up on an empty prompt focuses the queue. In the queue, j/k move, Enter or
  `e` takes the message back into the prompt, Delete or `x` removes it, and
  Esc leaves the queue.
- After a cancelled or failed turn, the queue pauses. Enter on an empty prompt
  resumes it.
- A permission request opens an approval overlay. See
  [Approval overlay](#approval-overlay) for keys and
  [permissions.md](permissions.md) for modes.

## Attach from a second terminal

`nori host` runs a background host. It owns its sessions, so they survive
when a terminal closes. `nori attach` opens the same TUI as plain `nori`,
joined to that host instead of owning one.

```bash
nori host                         # start the host (or report the running one)
nori host new --agent codex       # start a session and print its ID
nori attach                       # open the session list
nori attach 3f2a                  # open a session by an ID prefix
nori host ls                      # list sessions
nori host stop                    # stop the host and all its sessions
```

Rules:

- There is at most one background host per `NORI_HOME`.
- Detaching never stops the host or its sessions.
- `nori attach` starts on the alternate screen. `/screen` or Ctrl+L switches
  to the inline view, printing the history once, and back. Leaving from the
  alternate screen prints no transcript and no exit summary. It skips the
  welcome, trust, update, and worktree steps.
- Without a session ID, the session list opens, even when the host has no
  sessions. If it closes with nothing open, the screen says "No session
  selected. Use /new…".
- When a session on the host ends, the terminal stays: it shows the next
  session, or "Session ended. Use /new…".
- `nori attach --host <ws-url> --token-file <path>` attaches to a host that is
  not the local one. Both flags are required together.

### Controller and watcher

Each client of a host is a **controller** or a **watcher**.

- The first client that connects becomes the controller. Later clients are
  watchers.
- Only the controller can prompt, start or change sessions, and answer
  permission requests. A watcher sees every update.
- `alt+t` takes control. The previous controller becomes a watcher.
- When the controller disconnects, no client is promoted. Work keeps running.

One hint row above the footer shows this terminal's standing (`controlling`,
`watching · read-only`, `RECONNECTING`, or `DISCONNECTED`), the session's
folder, agent, and host status, `Approvals: <mode>`, and the keys that apply
(`ctrl+d detach`, `alt+t take control`).

### Attach keys and commands

| Key or command | Action |
|---|---|
| Enter | Send. During a turn, steer. |
| Tab | During a turn, queue. In `/new`, complete a folder name. |
| Ctrl+C | As the controller, cancel the running turn, also one another terminal started; the draft is kept. Once that cancel is pending, Ctrl+C is not resent: it keeps a typed draft and on an empty prompt detaches. A watcher or a reconnecting terminal never cancels, with Ctrl+C or Esc: during a turn it prints why and keeps the draft. On a stopped host, or when nothing runs, clear the draft; on an empty prompt, detach. |
| Ctrl+D, `/quit`, `/exit`, `/detach` | Detach. In the session list, Ctrl+D closes the selected session; in an empty list it detaches. |
| `alt+t` | Take control. |
| `alt+s`, Left on an empty prompt, `/sessions` | Open the session list. |
| `alt+down` | Next session that waits on you. |
| `alt+up` | Go to the parent session. |
| Ctrl+R (in the list) | Resume a failed session. |
| PgUp, Ctrl+T | Open the transcript (PgUp: in the full-screen view, a page above the screen); Esc or q closes it. |
| `/new [folder] [agent]` | Start a session. Without a folder, it uses the folder of the session on screen. With no session, a local host uses the terminal's folder and a `--host` host uses its own folder. A host that lists paths resolves the folder and completes it on Tab. The new session comes on screen once the host lists it. |
| `/agent`, `/agents` | Pick one of the agents the host lists, each checked on the host's machine: a `--host` terminal sees the host's agents, not its own. With no session on screen, the host starts a session with it. A session with no prompts yet changes agent in place and keeps its ID. A prompted session keeps running and the agent starts in a new session beside it, in the same folder. A row the host cannot start shows the host's reason, and Enter keeps the picker open. Saved sessions are not offered. |
| `/model`, `/config` | As the controller, change the model or ACP options the session on screen advertised. Only advertised values are offered (no custom model), and `/config` leaves out the agent (`/agent`) and permission mode (`/approvals`). The choice goes to the host, and the screen changes only when the host answers. Nothing is saved to `[default_models]`. |
| `/mention` | Insert `@` to mention a file on the host (see `@` file mention in [Composer features](#composer-features)). A watcher can use it too. |
| `/delegate <agent> <task>` | Delegate a task from the session on screen. |
| `/close` | Close the session on screen. |
| `/approvals ask\|agent\|approve-all` | Set the permission mode of the session on screen. `approve-all` asks first. An unknown mode keeps the typed command. |
| `/cancel` | Cancel the turn on screen. |

Esc does not edit an earlier prompt in `nori attach`. Other commands are
greyed with "not available in nori attach yet" or "not available on this
host yet"; a typed one is refused as `/<command>: <reason>` and stays in the
prompt. A command this terminal does not know, such as an agent's `/review`,
is sent to the agent as a prompt.

Permission and delegation requests open the same overlays as in plain `nori`
(see [Approval overlay](#approval-overlay)); only the controller can answer.

### When the connection drops

- The client reconnects every 750 ms. Requests that were in flight are not
  sent again.
- If the host restarted, the terminal shows "Host restarted; sessions were
  lost." and stays `DISCONNECTED`. Detach and run `nori attach` again.
- On a 401 or 403 from the local host, attach rereads the token once.

Host troubleshooting: [runbooks/debugging.md](runbooks/debugging.md#host).

## nori cloud

`nori cloud` is the TUI with Handroll as its agent. Handroll connects to a
conversation on the Nori Sessions broker. Differences from plain `nori`:

- It opens a session picker first. `nori cloud --onboard` resumes the
  onboarding session.
- There is no welcome, trust, or worktree step.
- Steering and Tab-to-queue are not available. Enter during a turn queues the
  message for the next turn.
- `!` commands run on the cloud machine.
- Commands marked "local only" below are refused.
- `/close` releases the cloud session.
- Quitting leaves the cloud session running.

Handroll must be on `PATH`, or named by `NORI_HANDROLL_BIN`. Handroll's own
contract lives in the Handroll repo.

## Terminal tab title

On launch and after `/new`, an untitled session shows its project folder in
the tab, or the agent name if the folder has no name. Once a session has a
title or a prompt, the tab reads `agent · project · session`. The agent and
project labels take up to 12 and 16 terminal columns respectively.

The session label uses the first nonblank line of the agent's title (up to
60 columns). Until the agent supplies one, Nori previews the first nonblank
line of your first prompt (up to 24 columns, including the ellipsis).

The title follows the foreground session. With animations enabled, a spinner
appears before the title during turns started by you or the agent.

## Terminal status

Unless `[tui] program_status = false`, Nori tells the terminal what the
foreground session is doing, using the
[Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status)
(OSC 7501, rev 0.4). Terminals that support it, such as kitty and iTerm2, can
show the state as a tab indicator or notification. Other terminals ignore it.
Nori does not probe for support.

| State | When |
|---|---|
| `blocked` | A permission request or a delegation waiting for approval is open. The oldest one is reported. |
| `working` | A prompt turn is running or cancelling, or the agent runs a turn of its own. |
| `done` | The last turn ended with any stop reason except cancelled. |
| `error` | The prompt failed, or the session ended with a lost connection, a spawn failure, or a timeout. |
| `idle` | Before the first turn and after a cancelled turn. |

- `done` and `error` stay until the next prompt starts. Typing does not
  change them. A restored transcript starts at idle.
- A blocked report says "Approval needed". Set
  `[tui] program_status_approval_titles = true` to send the real approval
  title instead. The title is made single-line and cut to 2048 bytes.
- Only the foreground session reports. Switching sessions reports the new one
  at once. `/screen` does not change the report.
- The `program_status` setting is independent of the [tab title](#terminal-tab-title).
- `nori attach` reports the selected session the same way, in controller and
  watcher terminals.
- Nori clears the report on exit, on a `nori cloud` detach, on detach from
  `nori attach`, and on a panic.
- tmux 3.8 and earlier drop the sequence. Newer tmux forwards the active
  pane's report. Nori does not use DCS passthrough.
- A Ctrl+Z suspend keeps the last report until the TUI resumes. An attached
  terminal whose host stops keeps its last report until it exits.

## Notices

A notice is an inset note above the prompt, marked by a dim `▎` rail. Nori
offers two kinds, counted by interactive launch:

- A short feature tip on every even launch that is not a multiple of ten
  (2, 4, 6, 8, 12, 14, …), each tip once, in a fixed order. The first tip,
  how to set up skillsets with `npx nori-skillsets init`, is offered only
  while neither `nori-skillsets` nor the legacy `nori-ai` is on `PATH`.
- An invitation to star the public repository on every fifth launch, until
  you press Esc or Tab on it. Sending a prompt past it does not dismiss it for
  good. When the GitHub CLI (`gh`) is signed in, Tab puts a prompt in the
  composer that asks your agent to star the repository; read it and press
  Enter to send it. Otherwise Tab opens the repository in your browser.

While a notice is shown:

- Typing and sending work as usual. Sending a prompt moves the notice into the
  transcript above it.
- On an empty prompt with no running turn or open menu, Esc dismisses the
  notice without adding it to the transcript. If the notice offers an action,
  Tab runs it and adds the notice to the transcript. In vim insert mode, Esc
  still leaves insert mode.
- The notice stays on screen when you switch sessions.

The launch count, the dismissal, and the tips already shown are kept in `notices.json` (see [storage.md](storage.md)) and
never leaves the machine.

## Leave the TUI

`/quit`, `/exit`, the bare words `exit` or `quit`, Ctrl+D on an empty prompt,
or Ctrl+C when nothing is running. Nori prints a summary of the session on
screen and the `nori resume <id>` command. With `[tui] branding = false`, the
summary is headed `Session ended` instead of `〉nori CLI  session ended`.

## Choose which agents `/agent` lists

`/registry` shows every agent Nori can start, with a dot on the ones `/agent`
lists: the agents included with Nori, the ones from your `config.toml`, and the
rest of the official ACP registry.

| Key | Effect |
|---|---|
| Up, Down, `j`, `k` | Move |
| Space | Check or uncheck the agent, also during a search |
| `/` or `f` | Search by name or ID. Leave out spaces: `kimicode` finds Kimi Code. |
| Enter | Save the whole list |
| Esc | End the search, then leave without saving |

- The list opens at once from the copy on disk and updates when the registry
  answers. When it cannot be reached, the line under the title says how old the
  copy is.
- **Status** says what starting the agent takes: `installed`, `download` (an
  archive, on the first start), `npm` or `PyPI` (a package, through `npx` or
  `uvx`), `not installed`, or `not available` on this machine.
- Browsing and saving never install or start an agent.
- The choice applies to `/agent` at once and is saved in
  [`[agent_picker]`](configuration.md#agent_picker).
- Unchecking an agent only shortens the list. Its running chats go on, its saved
  sessions resume, and `--agent` still starts it. `/agent` lists the agent of
  the session on screen even when it is unchecked.

## Reference: slash commands

Type `/` to open the command popup. The popup lists commands in the order
below.

Columns:

- **During a turn:** whether the command runs while a turn you started is
  running. "beside" means it starts a new session and parks the busy one.
- **Scope:** "local only" commands are refused in `nori cloud`. "cloud" means
  the command has its cloud meaning only in `nori cloud`.

| Command | During a turn | Scope | What it does |
|---|---|---|---|
| `/agent` | beside | all | Pick an agent and start a session with it. Saves the choice as `agent`. In the picker, Shift+Tab turns ACP wire recording on or off, and the last row, "Browse registry…", opens [`/registry`](#choose-which-agents-agent-lists). `/agents` is an alias; the menu lists `/agent` once. |
| `/model` | no | all | Pick the agent's model, or enter a custom one. Saves it in `[default_models]`. In `nori attach`, see [Attach keys and commands](#attach-keys-and-commands). |
| `/config` | no | all | Change the agent's own ACP session options. Only model choices are saved. In `nori attach`, see [Attach keys and commands](#attach-keys-and-commands). |
| `/approvals` | no | all | Choose what Nori can do without approval, for this session. See [permissions.md](permissions.md). |
| `/settings` | yes | all | During a turn, toggle [Thoughts in History](#agent-thoughts). When idle, open all Nori settings, including hotkeys and footer segments. |
| `/vim` | no | all | Choose Vim mode and what Enter does. |
| `/screen` | yes | all | Switch between the inline and the full-screen view. |
| `/goal [text\|pause\|resume\|clear\|edit]` | yes | all | Show, set, replace, pause, resume, clear, or edit the session goal. See [turns.md](turns.md). |
| `/new` | beside | all | Start a session. |
| `/sessions` | yes | all | Open the session list. |
| `/delegate <agent> <task>` | yes | all | Start a child session for a task. Bare `/delegate` shows a pending approval again. |
| `/resume` | beside | all | Resume an earlier session. |
| `/resume-viewonly` | no | all | Print an earlier transcript, read-only. |
| `/close` | no | cloud | Local: close the session on screen. Cloud: release the session. |
| `/init` | no | all | Ask the agent to write an `AGENTS.md`. Skipped when one exists. |
| `/compact` | no | all | Summarize the conversation to free context. |
| `/undo` | no | all | Ask the agent to undo a turn. |
| `/browse` | yes | local only | Open the file manager set in `/settings`. |
| `/diff` | yes | local only | Show `git diff`, including untracked files. |
| `/mention` | yes | all | Insert `@` to mention a file. |
| `/status` | yes | all | Show the session configuration and context use. |
| `/context` | yes | all | Show context use and the instruction files the agent loads. For a session on a host, both come from the host, so the files are the ones in the session's folder on that machine. Does not prompt the agent. |
| `/memory` | yes | all | Show the contents of the active instruction files. |
| `/first-prompt` | yes | all | Show the first prompt of the session. |
| `/registry` | yes | all | [Choose which agents `/agent` lists](#choose-which-agents-agent-lists). Not in `nori attach`, where `/agent` lists the host's agents. |
| `/mcp` | no | all | Manage MCP servers. Changes apply to new sessions. See [mcp.md](mcp.md). |
| `/login [agent]` | no | all | Sign in to the agent. See [auth.md](auth.md#sign-in-to-the-agent-itself). |
| `/logout` | no | all | Show how to sign out of the agent. |
| `/api-key` | no | local only | Choose between the agent's own login and a saved API key. See [auth.md](auth.md). |
| `/quit`, `/exit` | yes | all | Leave Nori. Never disabled. |
| `/switch-skillset [name]` | no | local only | Switch skillsets. |
| `/fork` | no | all | Branch at a completed turn or resume a related chat. |
| `/worktree` | no | local only | Move the chat into a new Git worktree at HEAD. |
| `/browser` | no | local only | Unix only. Start a Chrome that the agent controls over CDP. |

Other popup entries:

- `/prompts:<name>`: a custom prompt from `$NORI_HOME/commands/`. A prompt is a
  Markdown template (`.md`) or a script (`.sh`, `.py`, `.js`). Templates fill
  `$1` to `$9`, `$ARGUMENTS`, and named `$NAME` placeholders. For a session on
  a host, the list comes from the host's own `$NORI_HOME/commands/`, so every
  terminal on that host, attached ones included, offers the same prompts.
  Templates are filled in by the terminal. Scripts run on the host, in the
  session's folder, and only the controller may run one.
- `/<prefix>:<name>`: a command the agent advertises. Nori sends it without the
  prefix.
- An agent command whose name matches a built-in is not shown.
- An unknown `/name` prints "Unrecognized command" and keeps the draft.

## Reference: keys

### Configurable keys

Set these in `[tui.hotkeys]`, or in `/settings` > Hotkeys. Format:
`[mod+[mod+]]key`, with at most two of `ctrl`, `alt`, `shift`. Keys include
named keys and `f1` to `f12`. `"none"` removes the binding. In the Hotkeys
view, Enter captures the next key, `r` resets, and choosing a key that is
already bound swaps the two.

| Action (`[tui.hotkeys]` key) | Default |
|---|---|
| `open_transcript` | `ctrl+t` (`ctrl+o` always works too) |
| `open_editor` | `ctrl+g` |
| `move_backward_char` | `ctrl+b` |
| `move_forward_char` | `ctrl+f` |
| `move_beginning_of_line` | `ctrl+a` |
| `move_end_of_line` | `ctrl+e` |
| `move_backward_word` | `alt+b` |
| `move_forward_word` | `alt+f` |
| `delete_backward_char` | `ctrl+h` |
| `delete_forward_char` | `ctrl+d` |
| `delete_backward_word` | `ctrl+w` |
| `kill_to_end_of_line` | `ctrl+k` |
| `kill_to_beginning_of_line` | `ctrl+u` |
| `yank` | `ctrl+y` |
| `history_search` | `ctrl+r` |
| `toggle_plan_drawer` | `alt+p` |
| `previous_session` | `alt+,` |
| `next_session` | `alt+.` |
| `next_waiting_session` | `alt+down` |
| `open_session_list` | `alt+s` |
| `parent_session` | `alt+up` |
| `toggle_screen` | `ctrl+l` |

`nori attach` uses the same keys.

### Fixed keys

| Key | Action |
|---|---|
| Enter | Send. During a turn you started, steer. |
| Tab | During a turn you started, queue the draft. Otherwise complete. |
| Shift+Enter, Alt+Enter, Ctrl+J | New line. |
| Esc | During a turn, cancel it. On an empty prompt, dismiss a [notice](#notices) if one is shown, otherwise start a rewind (press twice). |
| Ctrl+C | Close the open view; else clear the prompt; else cancel the turn; else quit. |
| Ctrl+D | On an empty prompt, quit. Otherwise delete forward. |
| Ctrl+V | Paste an image from the clipboard. |
| Shift+Tab | Cycle the agent's mode option. Not saved as a default; the session gets it back when reopened ([permissions.md](permissions.md#nori-host)). |
| Up on an empty prompt | Focus the queue. With no queue, recall history. |
| Up/Down, Ctrl+P/Ctrl+N | Recall prompt history. |
| Enter on an empty prompt | Resume a paused queue. |
| Left on an empty prompt | Open the session list. |
| `?` on an empty prompt | Show the shortcut overlay. |
| `!` at the start | Shell mode: run the line as a shell command on the session's host, in the session's folder. The command and its output show in the transcript, for every terminal following the session. `!!` keeps it from the agent. Only a local controller can run one. A watcher, or a terminal on another machine, gets the line back in its prompt. |
| `@` | Mention a file (fuzzy search). |
| `$` | Pick an agent skill or command. |
| Ctrl+Z | Suspend Nori. |

A dim row under the prompt shows the keys that work now: `/ commands · ! shell
· @ files · ? help` on an empty prompt (`!` and `@` only where they work, and
`Enter resume queue` first when the queue is paused), `Enter send ·
Shift+Enter newline` once text is typed, `Enter steer · Tab queue` or
`Enter queue` during a turn you started, and `Enter run` for a slash command
or `!` line. Turn it off with the `composer_hints` footer segment
([configuration](configuration.md#tuifooter_segments)).

In the transcript overlay, `q`, Ctrl+C, Ctrl+T, or Ctrl+O closes it.

In every picker: Up/Down or j/k move, PgUp/PgDn and Home/End page, and
typing filters only during a search. Lists with search (`/settings`,
`/sessions`, `/resume`, `/model`, skillsets) start one with `/`, `f`, or Ctrl+F,
show `/ search` in their footer, and Esc ends the search. Short lists such as
`/agent` and `/config` have no search.

### Approval overlay

The overlay asks "Would you like to allow ...?" and lists the agent's options.

| Key | Answer |
|---|---|
| `y` | Allow once |
| `a` | Allow always |
| `n` or Esc | Reject once (Esc falls back to reject always, then cancel, when the agent offers no reject-once option) |
| `d` | Reject always |
| Enter, digits | Choose from the list |
| Ctrl+A | Show the request full screen |
| Ctrl+C | Cancel this request and drop the other waiting requests |

Keys are ignored for 400 ms after a request appears, so a key typed for the
prompt does not answer it. When several requests wait, the newest shows first.

### Composer features

- **`@` file mention:** fuzzy search in the session's folder, on the host
  that runs it, following the session on screen. Without a host session, Nori
  searches the launch folder; in `nori attach`, a host that lists paths
  searches its own folder, and other hosts are not searched. Tab or Enter
  inserts the path, quoted if it contains spaces. An image file is attached;
  in `nori attach`, its host path is inserted as text instead.
- **History search:** Ctrl+R searches up to 500 earlier prompts from
  `$NORI_HOME/history.jsonl`. For a session on a host, that is the host's
  file, so Up and Ctrl+R also find prompts sent from another terminal on the
  same host. Up sees those after the next turn ends.
- **`!` shell commands:** `!cmd` runs `$SHELL -lc cmd` on the host that
  runs the session, in the session's folder, as the host's user, with no
  sandbox and no approval (see [permissions](permissions.md)). In `nori
  cloud` it runs on the cloud machine, never on your computer.
  - Output shows as it comes. The first 96 KiB and the last 32 KiB are kept.
  - Ctrl+C stops the newest running command when no turn is running. A command
    also stops after 30 minutes, and when its session closes. Up to four run at
    once per session.
  - Commands have no terminal and no input, so `vim` or `top` do not work.
    Background processes end with the command.
  - **The agent gets the command and its output with your next message**, so
    you can say "fix that". Running a command never starts or interrupts a
    turn. The agent gets at most 16 KiB per command and 64 KiB per message.
    Slash commands do not carry it. The chat does not show what was added.
  - **`!!cmd` keeps it private:** the agent is never told. The command and its
    output still show to everyone who can see the session, and are saved in
    its transcript.
  - On a host, only a *local* client may run one: plain `nori` (its in-process
    host), or `nori attach` that found the host through local discovery and so
    sends the host's private local token (see [storage](storage.md#host-files)).
    Every other client is remote: `nori attach --host URL --token-file F`, and
    every stdio client of an ordinary host (`nori host --stdio`, `nori exec
    --acp`, the join relay), which may be relayed from anywhere. A remote `!cmd`
    runs on neither machine; the TUI shows the gray hint "Remote shell commands
    are not yet supported." and puts the line back in the prompt.
  - In `nori cloud`, a machine that cannot run commands gets the gray hint
    "This cloud machine cannot run ! commands yet." and the line goes back to
    the prompt.
- **`_nori/session/shell`** {sessionId, command, operationId?, private?} is the
  host method. It replies once the command starts. `operationId` names the
  command in its events; a repeated ID runs nothing, so an ID must be unique
  across every client and process that uses the session. A watcher gets
  `-32016`; a remote controller then gets `-32018` with the message above, before
  the session is looked up; an empty command gets `-32602`, and an unknown
  session `-32002`. `_nori/session/shell/cancel` {sessionId, operationId?} stops
  one command, or all of them, under the same rules. The command, its output and
  its exit code arrive as that session's `user_shell` events, so every terminal
  following the session shows a `Ran` cell, also on replay. A failed command's
  bullet is red. `initialize` advertises `capabilities.nori_sessions.shell` per
  connection: `true` only for a local client. When a joined host does not offer
  `shell`, `nori attach` does not send the line: with `--host` it shows the gray
  hint above, and on a local host too old for `!` it says "not available on this
  host yet". Either way the line goes back to the prompt and never reaches the
  agent.
- **On a managed host** the same two methods are served to the binding's own
  connection, whose peer is the broker that already checked the caller. Events
  arrive as `_meta["nori/userShell"]` on `session_info_update`.
- **Paste:** a paste over 1000 characters shows as
  `[Pasted Content N chars]` and expands on send. A pasted image path becomes
  an attachment.
- **External editor:** Ctrl+G opens `$VISUAL`, then `$EDITOR`, then `vi`
  (`notepad` on Windows). Saving with exit code 0 replaces the draft.
- **Vim mode:** `/vim` chooses Off, Submit in NORMAL, Submit in INSERT, or
  Always Submit. Normal mode has motions, edits, and the `d`, `y`, `c`
  operators with text objects. Counts are not supported.

## Where `main` differs

- `/close` on the only open session closes it and opens the saved-session
  picker. Only Ctrl+D in the session list refuses to close the last open
  session.
- `/goal pause` and the goal status "paused" use "pause", which is reserved
  for the prompt queue.
- A closed session does not stay resumable: Ctrl+D removes a closed row, and
  Ctrl+R resumes only failed sessions.
