# nori-tui

Path: `nori-rs/tui`

## Purpose

`nori-tui` is the Ratatui frontend of the Nori CLI. It owns terminal input and
rendering, presentation state, pickers and overlays, approvals, and the
terminal lifecycle. One `App` serves two entries. `run_main` serves plain
`nori`, `nori resume`, and `nori cloud`; it owns a private host for its whole
run. `run_joined_app` serves `nori attach`; it joins sessions on another host
and never owns them. The crate also builds
the standalone `nori-tui` binary, which runs the same `run_main`. Using the
TUI (sessions, keys, slash commands) is owned by
[`docs/tui.md`](../../docs/tui.md). Terms follow
[`GLOSSARY.md`](../../GLOSSARY.md). The UI lists **sessions** (ACP sessions);
UI strings keep that word.

## Main modules

| Module | Role |
|---|---|
| `lib.rs` | `run_main`: config, onboarding, automatic worktree, `nori_host_runtime::launch`, `App::run`; `run_joined_app`: `App::run_joined` on a running host |
| `app/` | `App`: main `select!` loop (`run_loop.rs`), session deck, session lifecycle and resume, delegation, `host_link.rs` (owned or joined host link), joined session view (`joined_sessions.rs`, `joined_feed.rs`), `agent_registry.rs` (opens, refreshes and saves the `/registry` checklist) |
| `chatwidget/` | `ChatWidget`: one session's view, composer submit, approvals, goals, pickers, queue list and recall (a host session's queue is resumed and reclaimed through the host, `queue_host.rs`; its prompt history is recorded, recalled and searched on the host, `history_host.rs`; its custom prompts are listed from the host and their scripts run there, `prompts_host.rs`; its goal is read when the session comes on screen and changed on the host, `goal_host.rs`; `/compact` asks its host to compact it, `compact_host.rs`; `!` commands run on its host when this terminal is local to it, a remote terminal gets the gray `-32018` hint instead, and every `user_shell` event, live or replayed, shows as a `Ran` command cell with its output, `shell_host.rs`; its `/context` report and footer usage come from the host, `context_host.rs`) |
| `bottom_pane/` | Composer, footer, popups, approval overlay |
| `harness_subagents/` | `HarnessSubagentStrip`: the per-turn summary of subagents the agent's harness starts (detection from tool-call fields in `detect.rs`, drawing in `render.rs`) |
| `presentation/` | Private projection of ACP updates into display items |
| `history_cell/`, `exec_cell/`, `client_tool_cell.rs`, `markdown*`, `diff_render.rs` | History cells and their rendering |
| `host_client/` | Client of a `nori host`: connection, reconnect, reply matching; `drive` (WebSocket) and `drive_pipe` (owned host); `AttachOptions`; `HostEndpoint` keeps the local token and presents it on every reconnect; `HostError` carries the JSON-RPC `code` and `data`; `HostFeatures` and the host's agent list read from its `initialize` capabilities |
| `program_status/` | OSC 7501 terminal status: `ProgramStatusTracker` (fold over one session's events) and `ProgramStatusReporter` (encode and write) |
| `nori/` | Nori pickers (agent, agent registry, config, fork, resume, skillset, hotkey, MCP), agent sign-in panel, onboarding, session header, exit card, update prompt |
| `resume_picker/`, `session_*.rs`, `viewonly_transcript.rs` | Resume picker, session preview and stats, view-only transcripts |
| `tui.rs`, `frame_scheduler.rs`, `custom_terminal.rs`, `insert_history.rs`, `render/` | Terminal setup, frame scheduling, inline viewport, scrollback insertion |
| `style.rs`, `color.rs`, `terminal_palette.rs`, `shimmer.rs` | Styles and terminal colors |
| `storybook` (feature `storybook`) | Production view specimens for `examples/` |

```text
nori / nori-tui                          nori attach
      |                                       |
 run_main                                 run_joined_app
      |  nori_host_runtime::launch            |  ManagedClient (WebSocket, token)
      v                                       v
 App::run --HostLink::start--> OwnedHost  App::run_joined --HostLink::join-->
   |  manager  -> ChatWidgets               host_client::drive --> running nori host
   |  pipe     -> host_client::drive_pipe     |  JoinedFeed -> parked ChatWidgets
   v                                          v
 SessionEvent::{Acp, Nori} --presentation--> history cells, bottom pane
```

## Dependency direction

```text
nori-cli --> nori-tui --> nori-host-runtime --> nori-harness --> nori-acp-host
                 \------> nori-harness, nori-config, nori-protocol,
                          nori-tui-components, nori-skillsets, nori-installed,
                          nori-auth-providers, codex-* support crates
```

`nori-tui` must not depend on `nori-cli`. Wire mechanics stay in
`nori-acp-host`; the TUI adds no protocol vocabulary of its own.

## Invariants

- The [update prompt](src/nori/update_prompt.rs) displays the same
  [update action](src/nori/update_action.rs) that the [CLI](../cli/src/main.rs)
  runs on exit. Both packages share executable aliases, so the
  [launcher](../../nori-cli/bin/nori.js) supplies the package name from its
  manifest. Only a recognized package and manager select an install command.
  Other installations get a link to GitHub releases.
- Never construct a `SessionManager` here. Sessions belong to the owned host,
  so they end when it stops.
- Only `run_main` builds an `OwnedHost`. A joined App never holds the
  in-process half and never ends a session when its terminal closes.
- The App has two entries that share one loop: `App::run` on an owned host
  (plain `nori`, `SessionManager` in-process) and `App::run_joined`
  (`run_joined_app` in `lib.rs`) on a host it joined, with no
  `SessionManager`, `HarnessHandle`, or `ForegroundConfig`
  (`session_manager` and `foreground_config` are `Option`).
- `HostLink` either owns its host (`start`, over the in-process pipe) or
  joins a running one (`join`, over `host_client::drive`). For an owned host,
  the App sends `initialize` before it reads UI events; a refused initialize
  or a stopped pipe ends the loop with an error, and `stop_or_leave` stops
  every session after the loop, even on error.
- A joined link re-sends `initialize` on every connection, takes its role
  from the reply, and lists sessions every second while connected as the
  heartbeat. A session event that is a delegation change, a notice, or an
  agent request also lists at once (unless a list is pending), so Alt+Down
  reaches a child as soon as the parent's notice names it. Disconnects, role
  changes, stops, and a refused initialize become `HostUpdate`s that never
  end the loop; a stop or refused initialize ends the connection for good. Calls made while
  disconnected or after a stop are refused at once; calls unanswered when
  the connection drops fail as possibly applied. Leaving a joined host only
  closes the connection; its sessions keep running.
- Joined session view: every listed session gets a parked widget
  (`ChatWidget::from_host_feed`). `JoinedFeed` applies `_nori/session/event`
  envelopes once each, in seq order per conversation, and follows forks. A
  gap is reported once; that conversation then applies nothing more until it
  is resubscribed from its cursor. The connection's single subscription
  follows the session on screen and is re-sent after every reconnect and
  every switch, so it replays exactly what this terminal has not applied.
  Events up to the list's `replay_cursors` entry for a session are its
  history: an end there, for a session the host still lists as open (its
  agent changed in place, or it resumed), does not close it on screen, so
  a terminal that attaches later keeps the running session and its draft.
  Parked sessions take status, title, and preview from the 1 s list. Feed
  events take the same delivery path as `AppEvent::SessionEvent`.
- In joined mode, leaving (Ctrl+D, `/detach`, `/quit`) sends no `Shutdown`
  and closes no session; prompts and session actions go through host calls
  (`_nori/session/*`). Actions that need an in-process session show "This
  needs a session running in this terminal's own host." A host session that
  ends with reason Shutdown is treated as closed, not as the end of the
  terminal; the next session or a placeholder comes on screen, and only
  "Session ended…" prints. Esc-backtrack is off: the joined transcript pager
  (PgUp in `app/joined_pager.rs`, or Ctrl+T) opens with
  `TranscriptOverlay::without_edits`, offers only "q/esc to quit", and Esc
  closes it.
- A joined App starts on the alternate screen; `/screen` and Ctrl+L switch to
  the inline view and back. Leaving from the alternate screen prints no
  transcript and no exit summary.
- `ChatWidget` holds the joined link's `HostConnection` (none for an owned
  host) and picks its command `Surface` from it: `Owned` without one,
  `Joined` with one. `Joined` refuses host commands it has no screen for
  with "not available in nori attach yet" and in-process-only commands with
  "not available on this host yet". `HostConnection.features` gates what the
  host serves, such as folders for `/new` and `find_paths` completion.
  In-process commands the host serves a method for run joined once the host
  advertises it (`command_availability::served_by_host`): `/goal` with
  `goal`, `/context` with `context`, `/compact` with `compact`, `/agent` with
  `agents`, `/model` and `/config` with `session_config`, `/mention` with
  `find_paths` (watchers too). Older hosts keep the refusal. Joined `/agent` (`chatwidget/host_agents.rs`)
  lists `HostConnection.agents`, read from the host's `initialize`
  `nori/preparedAgent` `agentOption` (`host_client/agents.rs`); a row whose
  description is not "Installed" cannot start. It starts a session with the
  agent (`_nori/session/new` with `agent`), or, before the first prompt,
  changes the session's agent through `session/set_config_option` `agent`
  and ignores the old agent's `Shutdown` it asked for (`AgentChange`).
  `slash_command::builtin_named` resolves aliases such as `/agents`; the
  command popup matches them but lists the builtin once.
  Joined `/model` and `/config` (`chatwidget/host_config.rs`) open from the
  widget's tracked `agent_config`, leave out the host-owned `agent` (category
  `_nori_agent`) and permission-mode options, and offer no curated or custom
  models. A choice is `HostCall::SetConfigOption`; only the host's answer
  (`AppEvent::HostSessionConfigSet`, routed to the widget of the session it
  was made in) merges the reported options over the last ones, keeping adapter
  mode options the host omits. Joined widgets also silently adopt journaled
  set answers, load/resume answers that report options (even empty), and
  `ConfigSnapshot`s as they are, replacing the options, so watchers and late
  joiners see the agent's own mode changes and removals. After an in-place
  agent change, the new agent's `SessionStarted` sets the options, in
  whichever order it and the host's receipt arrive; the receipt, which
  leaves out the agent's own mode, only names the new agent. A joined
  `SessionStarted` with no options clears the previous agent's. Nothing is written to
  `[default_models]`.
  A refused builtin command stays in the composer as `/command`; a command
  the composer does not know goes to the agent as a prompt. With no session
  on screen, `@` asks a joined host that serves `find_paths` to search its own
  folder and searches nothing on one that does not (`app/file_mentions.rs`
  `Searcher`); otherwise it searches the session on screen. A joined
  composer (`joined_host`) inserts a picked image match as its host path
  instead of attaching a local file of that name.
  Both searchers (`host_client/file_search.rs`, `file_search.rs`) skip a query
  only while the same one is still in flight or scheduled; once it lands, the
  same text asked again is searched again, so a popup reopened on unchanged
  text gets an answer. The composer reports a query only when its file popup
  needs one (a new popup or changed text), not on Up/Down through matches. A
  joined watcher's submission is refused with the draft kept, and Alt+T sends
  `AppEvent::TakeHostControl`. Ctrl+C goes to `ChatWidget::joined_ctrl_c`
  first: only a connected controller cancels, including a turn another
  terminal started, and never resends a pending cancel (an empty prompt then
  detaches). A watcher or a reconnecting terminal sends no cancel on Ctrl+C
  or Esc; during a turn either key prints the refusal and keeps the draft. On
  a stopped host Ctrl+C clears the draft or detaches. A `/new` session refused while another was being set up is retried
  at the next list.
- Composer hints (`bottom_pane/composer_hints.rs`) are a footer segment,
  drawn by `bottom_pane/footer.rs`. `ChatWidget` pushes its session facts
  (watcher, own turn, paused queue, host shell and path search, guarded
  steering from the agent's `initialize` reply) into `ChatComposer` on every render and
  height query, so hints never go stale. Popups, Ctrl+C and Esc reminders, and
  footer hint overrides replace the row. A watcher or reconnecting terminal
  gets no send keys. While hints show, the composer draws no placeholder tip.
  On a narrow row, hints drop whole from the end before the right group sheds.
- Match `SessionEvent::Acp` and `SessionEvent::Nori` first, then project. Keep
  display inference private in `presentation/`. Never add a public normalized
  ACP enum for rendering.
- Replace the active widget only through `shutdown_current_conversation` and
  then `install_active_widget`. A direct assignment to `App.chat_widget` loses
  or leaks a session.
- Session-scoped `AppEvent`s that can arrive late carry a `SessionGeneration`.
  Act on that generation, not on "the active widget".
- A `Closed` or `Done` session stays in the deck. Filter with
  `SessionStatus::is_closed()`; a check for `Closed` alone misses finished
  delegated children.
- History from a widget reaches `App` through its session-scoped sender. Do not
  print a parked session's history directly.
- [Local startup](src/app/host_candidate.rs) checks the prepared agent's
  catalog for a [replay request](../../docs/agents.md#request-history-replay-at-startup).
  A match follows the same saved-session path as a picker selection.
  A held prompt waits for activation. Explicit `/new` and `/resume` during
  preparation override the agent's request.
- The [`/registry` checklist](src/nori/registry_picker.rs) opens from the
  registry copy on disk and never waits for the network.
  [The app](src/app/agent_registry.rs) refreshes an old copy in the background
  and updates the open view. The update keeps what the user has checked. If the
  checklist is no longer the top view, the answer is dropped.
- Saving `/registry` writes `config.toml` first, then replaces the process-wide
  selection and `App.config.agent_picker` together. A failed write changes
  neither. `App::agent_listings` leaves out agents that only this run knows
  (`--agent-command`, `nori cloud`), so their IDs are never saved.
- `/registry` is refused in a joined terminal, because `/agent` there shows the
  list the host sent when the terminal connected. Its keys and wording are in
  [`docs/tui.md`](../../docs/tui.md#choose-which-agents-agent-lists).
- The [sign-in panel](src/nori/agent_sign_in.rs) runs an agent's own sign-in
  command for `/login`; today that is Antigravity's
  ([`docs/auth.md`](../../docs/auth.md#sign-in-to-the-agent-itself)). The
  command lives only while the panel is open: closing the panel kills its
  process group. Output is relayed, not interpreted, so a new question from
  the command needs no change here. Only links are picked out, and printed
  to the transcript on their own lines so the terminal can open or copy them
  whole. What the user enters goes only to the command.
- Run `download_agent` (`app/session_setup.rs`) before a timed agent
  preparation. It shows the download line in history and keeps a first
  download out of the preparation timeout.
- An `--agent-command` agent exists only in its run. `App` does not save it as
  the `agent` key, and the resume commands it gives (on exit and after a
  fork) repeat the flag, because no config entry has the command.
- The startup welcome card (`ChatWidget::take_welcome_card`) is not written
  to history at once. `StartupHeader` (`app/startup_header.rs`) holds it at
  the top of the inline viewport, outside `transcript_cells`, while
  `StartupFace` (`nori/session_header/startup_face.rs`, a pure timeline)
  animates its title. The startup `SessionStarted` branch in
  [event handling](src/app/event_handling.rs) signals readiness. The composer,
  config, and input never wait for the face. The card is written through
  `append_history_cell` in the same draw that shrinks the viewport, so rows do
  not move. Other history before readiness freezes the face open and writes
  the card first, so a failed start never winks. History during the finale
  is shown under the card and written with it, unless it does not fit. A
  consolidated stream, the full-screen view, exit, or a header taller than the
  free rows settle it at once; an overlay only pauses it.
- Only that startup card has the face. Cards written at `SessionStarted`
  (resume, agent switch, cloud) and `tui.animations = false` show the static
  wordmark `〉nori CLI vX`, as do `/status` and the post-compaction header.
  With `tui.branding = false` there is no face: these headers take
  `StatusViewModel.unbranded_title` (the agent's display name), and the exit
  card's `ExitCardModel.unbranded` heads it `Session ended`.
  User messages in history echo the composer's `〉` (two cells, like the
  `› ` it replaced); the green `›` stays the selection pointer in lists.
- While a candidate agent is preparing, [the session overview](src/app/session_overview.rs)
  shows `NoriConfig::loading_message_for` above the prompt, else
  `Preparing {name}…`. It is viewport-only and never reaches history.
- Only the foreground widget writes or clears the [OSC 0 tab title](src/terminal_title.rs).
  On a [session switch](src/app/session_view.rs), the outgoing widget loses
  ownership before the next one takes over, so dropping the old widget cannot
  clear the new title. [Activation](src/chatwidget/helpers.rs) resets the title cache
  and writes the current title. With animations enabled, both local tasks and
  agent-started turns drive the spinner independently of input and cancellation
  controls. See [tab title limits](../../docs/tui.md#terminal-tab-title).
- `ProgramStatusTracker` is a pure fold over one session's `SessionEvent`s.
  It settles a turn from the prompt's own response, matched by request ID.
  Every `ChatWidget`, parked ones included, folds its events, so a session
  brought forward already knows its state. `App` reports only `chat_widget`'s
  status after each main-loop event; background sessions never write. A
  joined App reports the same way.
- A host operation's error reaches its widget as a typed `HostError`, so a
  widget can branch on the JSON-RPC code. `shell_host.rs` does: `-32018`
  shows `history_cell::new_hint_event` (dark gray) rather than a red error.
  Either way the refused `!cmd` goes back to the prompt.
- `ProgramStatusReporter` writes only when the bytes change, never when
  stdout is not a TTY, and clears once if it ever reported.
- `frame_scheduler.rs` keeps at least 8 ms between draws: a lone request
  draws at once, a burst of requests draws a few frames, not one per request.
- The full-screen view (`TranscriptRows` in `app/full_screen_frame.rs`)
  renders each cell once, again only on a width change or a generation bump. Consolidating a finished agent reply into one
  Markdown cell goes through `TranscriptCells::replace_tail`, so only the
  replaced cells re-wrap; bumping the transcript generation instead re-wraps
  the whole history and made a long `nori attach` replay crawl.
- [PendingThought](src/history_cell/thought.rs) keeps consecutive thought
  chunks in the viewport until other output or turn completion. It retains
  the text even when hidden, so a [settings change](src/app/thought_setting.rs)
  can reveal the whole block without writing to scrollback. At the boundary,
  [ChatWidget](src/chatwidget/event_handlers.rs) commits one visible block
  or discards the hidden block. [View-only replay](src/app/session_setup.rs)
  applies the current setting before inserting separators.
- `streaming/controller.rs` renders streamed answer Markdown only on a commit tick
  or at finalize, where lines become visible; a chunk with a newline just
  marks a line finished. Live output is unchanged (one line per tick, a
  partial line waits for its newline), and a replay burst that finishes a
  reply between ticks renders it once instead of once per chunk.
- Streamed lines reach history only once later text cannot change them
  (`markdown_stream/settled.rs`). The last 8 lines of the trailing
  paragraph, tight list item or quote wait (a later line could close an
  emphasis, code span or link they open, or underline them into a setext
  heading), until a blank line or a new block closes it. Earlier lines of a
  longer paragraph settle as they arrive, whatever they hold, so streaming
  stays incremental and linear. An emphasis, code span or link whose closer
  has already arrived settles whole, from the line it opens on. A line
  ending in a hard-break backslash settles once the next line continues the
  paragraph, and is rendered without the backslash, as in the final render.
  Waiting lines show below the history (`StreamController::preview`, at
  most the newest 10 rows) once every settled line is out. A cell from
  outside the answer (a hook's output, a warning) first drains the settled
  lines, so it lands between paragraphs. Lines in history are never
  rewritten, so these cases still differ from the final render until the
  reply is reflowed:
  - an emphasis, code span or link closed more than 8 lines after it
    opens, or an underline after a paragraph of more than 8 lines;
  - a `[label]` used before its `[label]: url` definition arrives stays
    literal. At a narrow width, where the resolved link wraps onto more
    rows than the literal text, a line after it can also print twice.
- An `agent_message_chunk` whose `messageId` differs from the streaming
  answer's (`active_answer_message_id`, both present) first finishes that
  answer, even mid-line, so separate messages that end without a newline
  never run together. This applies to every agent. Otherwise a trailing
  line without a newline stays held until the next boundary (new
  `messageId`, completion cell, tool cell, or turn end).
- `transcript_reflow::agent_message_consolidation` replaces a reply's cells
  only when the trailing run reaches the reply's first cell. If another cell
  (such as a plan update) cut into the stream, the cells stay as streamed, so
  the inline reprint after Ctrl+L or `/screen` repeats no text.
- The session list view asks for a redraw only when its rows change, not on
  every frame while it is open; otherwise the full-screen view repaints
  continuously.
- Approval and sandbox policy come from `nori-config`. ACP session config
  options stay ACP schema values.
- `app/session_fork.rs` reads recorded turn boundaries and conversation
  lineage for `nori/fork_picker.rs`. A fork includes the selected answer.
  Rewind in `app_backtrack.rs` stops before a user message and prefills it.
- "Queue" and "pause" in user-facing text mean the prompt queue only.
- `-p` belongs to the top-level CLI as `--print`; the TUI flag set must not
  claim it.
- The library denies `print_stdout`, `print_stderr`, and the methods listed in
  `nori-rs/clippy.toml`.

## Styles

- Headers: bold. Primary text: default foreground. Secondary text: `dim`.
- Use ANSI colors only. `Color::Rgb` and `Color::Indexed` are disallowed by
  `clippy.toml`; `shimmer.rs` is the exception, because it only adjusts the
  default colors.
- Green: pointers and focus (row pointer, shortcut key, focused border,
  overlay rail), success, and additions. Keep selected text in the default
  foreground.
- Cyan: targeted information accents (a marker, key, value, status). Do not
  color whole paragraphs.
- Red: errors, failures, and deletions.
- Agent identity colors only on explicitly typed category tabs or cells:
  yellow or orange for Claude, white for Codex, blue for Gemini and
  Antigravity, green for Nori. The status block uses `#ff9e64` on the Claude
  agent name only.
- Avoid `black`, general-purpose `white`, `blue`, and `yellow` foregrounds.
  Use `reset` for the default. Identity, warning, and contrast over a fixed
  background are the exceptions.
- Interactive screens request terminal foreground and background colors while
  they own the input stream. Rendering uses the terminal default until each
  reply arrives. Release the input reader before exposing the shell or editor.
- Shared pickers get their styles from `nori-tui-components` through
  `component_theme` in `style.rs`.
- Every large list marks its focused row the same way: green `▏ ▕` rails at
  both edges, a green `›` pointer in its own column, and a shaded background
  when the terminal reports its background and true color. Without shading,
  the pointer and rails are bold. Row numbers and the `○`/`●` multiple-choice
  dots sit in their own columns after the pointer and never replace it. The
  shared `Picker` and `OverlayMenu` draw this; see `tui-components/src/focus.rs`.
  Short prompts in `ListSelectionView` (tool permission, delegation,
  approval and API key confirmations) use the same marks through
  `render_focused_rows`. Completion popups (`/`, `@`, `$`) keep their own
  highlight.
- File diffs (`diff_render.rs`) tint added and removed lines. In a hunk, a
  run of removed lines followed by a run of added lines is paired in order,
  and each pair is diffed by word (`diff_render/emphasis.rs`): the changed
  words get a stronger tint, or bold underline on 16-color terminals. A pair
  that shares less than 40% of its text, and any line without a partner,
  keeps the plain line tint.
- Lines written to terminal history (`insert_history.rs`, `wrapping.rs`)
  style each span as the viewport does: the line's style first, then the
  span's own style on top. So a span's color or tint, such as a changed
  word in a diff, survives in scrollback.
- `(current)` marks the chosen value in a list and is the only spelling.
  `/sessions` and the attach list mark the session on screen with
  `(on screen)`. On/off settings show only `(on)` or `(off)`.

## Notices

`history_cell/notice/` is the one cell for information that is not part of
the conversation: CLI and ACP adapter updates, adapter stderr, the star
invitation, and feature tips. The star invitation and the tips are shown today.

- `Notice` is an inset quote-rail cell: a dim `▎` rail two columns in, a bold
  source with a dim kind, a short wrapped message, and, while active, one
  optional action hint. It uses only bold and dim, no hues.
- `Notice::from_stderr` makes adapter output inert: escape sequences,
  control characters, and bidi and zero-width format characters are removed,
  tabs expanded, and a bare carriage return starts a new row. Output over five
  lines keeps four plus a `+N more lines` row; a line over 200 characters is
  cut with `+N more characters`. It never carries an action, and output with
  no visible text makes no notice. It is not wired to adapters yet.
- `NoticeSlot` queues notices; the first is active. `BottomPane` owns one and
  renders the active notice above the status row (`bottom_pane/notices.rs`).
  `ChatWidget::handle_key_event` asks it first, after the queue list. Only on
  an empty, idle prompt (`PromptState`: no running turn, popup, view, paste
  burst, or vim insert-mode Esc) does the notice handle plain Esc or Tab.
  Esc removes the active notice without adding it to history. If the notice
  has an action, Tab records the notice in history and invokes the action.
  Other keys pass through. Sending a prompt adds all waiting notices to
  history first.
- Notices belong to the terminal, not the session: `App::install_active_widget`
  and `show_session` move waiting notices to the widget that comes on screen.
- Actions are ids handled in `chatwidget/notices.rs`. Opening the repo sends
  `AppEvent::OpenUrlInBrowser`, which the app runs with `webbrowser`;
  drafting the star prompt only fills the composer.
- `nori/launch_notices/` counts interactive launches in
  `NORI_HOME/notices.json` and decides what each launch offers: the star
  invitation (`star.rs`) on every fifth launch until the user presses Esc or
  Tab on it (`AppEvent::NoticeDismissed`, which the app records), and the
  next unseen feature tip (`tips.rs`) on every even launch that is not a
  multiple of ten. A tip marked `only_without_skillsets` (the
  `npx nori-skillsets init` setup tip) is skipped and stays unseen while
  `skillsets_installed()` finds `nori-skillsets` or `nori-ai` on `PATH`; the
  welcome header itself carries no setup hint. An unreadable file is left
  alone and nothing is offered.
  The tip is offered at once; for the invitation the app checks
  `gh auth token` off the UI thread and then sends `AppEvent::OfferNotice`.
  With `gh` signed in, Tab drafts `STAR_PROMPT` into the composer for the user
  to send; otherwise Tab opens the repo. The `notice_storybook` `tips` scene
  lists every tip.
- A notice with an id (`Notice::with_id`) reports Esc and Tab through
  `AppEvent::NoticeDismissed`; settling by sending a prompt does not.
- Fixtures (`NoticeSpecimen` in `notice/fixtures.rs`) are synthetic and
  compiled only for tests and the `storybook` feature. The `notice_storybook`
  example has `--scene gallery|tips|startup`; the scripts in
  `examples/notice_storybook/` run with `bash` and capture with asciinema and
  agg, because Ghostty Web renders `▎` and `〉` blank.

## Harness subagents

`harness_subagents/` draws the per-subagent live listing described in
[`docs/tui.md`](../../docs/tui.md#harness-subagents) and emits
`SubagentCompletionCell` (`completion_cell.rs`) when a child reaches a
terminal state; per-adapter support is in
[`docs/acp-support.md`](../../docs/acp-support.md#harness-subagents).

```text
BottomPane (no view open), top to bottom:
  notices -> status indicator -> harness subagent strip -> queued messages -> composer
```

- `ChatWidget::handle_acp_event` passes every raw `session/update` to
  `BottomPane::observe_harness_update` before normalization, except during
  transcript replay (`replay_source`). Launch and lifecycle tool calls
  claimed by `harness_subagents` suppress their raw `ClientToolCell` (and
  discard any pending placeholder cell, such as OpenCode 1.x's initial empty
  `task` call) so each finished subagent produces exactly one
  `SubagentCompletionCell` with no duplicate. A Claude child's
  `SubagentHandback` call is suppressed the same way and ends that child
  once with its `rawInput.message` report (a failed hand-back is shown).
  Foreground children's tool calls stay plain transcript cells; background
  children's tool calls are suppressed and only drive the row ticker.
  Child-attributed `AgentMessageChunk` and `AgentThoughtChunk` updates drive
  the row's live ticker without streaming into the parent's assistant
  message.
- Before inserting `SubagentCompletionCell`s (from `observe_harness_update`
  or `settle_turn_harness_subagents`), `ChatWidget` flushes the parent's
  streamed answer, so a completion cell lands after the parent text so far,
  never inside it (such as between list items).
- A call that reports a subagent's end before it finishes (Codex's
  "Complete subagent" call, sent `in_progress` then `completed`) stays
  suppressed through its own `completed` update, so each Codex completion
  prints once.
- The strip keeps a merged copy of each tool call announced that may still
  report on a subagent (reusing `presentation::tool_details::merge_meta`),
  holding only kind, title, status, `rawInput`, `_meta`, and
  `rawOutput.metadata`; content and full output are read on the fly during
  `classify` and never retained. Finished ordinary calls and completed
  subagents are dropped immediately. A child call's owner is remembered
  from its first tagged event so later untagged updates still reach it.
- `detect::classify` and `detect::classify_chunk` read structured fields
  only (`_meta`, `rawInput`, `rawOutput`, `kind`, status). Titles and text
  are never used to detect. The shape table is the module comment in
  `detect.rs`.
- Per-child rows stay in stable insertion (start-time) order, display
  client-measured `m:ss` elapsed time from `BottomPane`'s injected
  `answer_guard::Clock` (except `ChildState::Launched` rows), cap at 5 rows
  (or 4 oldest + `+N more` at 6+), and shed the ticker first, then shorten
  task, then shorten type on narrow widths.
- Invariant: `BottomPane::hide_status_indicator` (turn end/cancel/failure)
  and `ChatWidget::start_task_presentation` (turn start) call
  `on_turn_boundary`, which silently drops all foreground children whose
  outcome was unreported (never printing `✓`) while keeping background
  children (Claude `run_in_background` or an async-launch acknowledgement,
  OpenCode background) alive until their final update arrives.
- Invariant: legacy `claude-agent-acp` holds a prompt turn open until the
  background subagents it launched settle, and sends no per-child end
  event. So when a turn completes neither cancelled nor failed,
  `ChatWidget` calls `BottomPane::settle_turn_harness_subagents`
  (`HarnessSubagentStrip::settle_turn`) before the boundary, ending the
  children marked `settles_with_turn` and launched in that turn as
  `ChildState::Unreported` (no `✓`, no duration). Children carried over
  from a cancelled turn are no longer "launched this turn" and stay live
  until a hand-back.
- Invariant: a steered or queued prompt can end a held turn early, so a
  child settled by `settle_turn` may still run. The strip keeps it in
  `settled` (`harness_subagents/settled.rs`): its later tool calls stay
  suppressed through `call_parents`, and a delivered hand-back prints a
  normal completion cell with the true elapsed time.
- Invariant: only a live report (working or launched) from a call announced
  by `tool_call` in the current turn adds a subagent. Late updates to earlier
  calls, and done, failed, or cancelled reports, only change subagents already
  shown. Codex collaboration states are read only from events carrying
  `rawInput`, and a timed-out `wait` whose children are still `"running"`
  keeps their rows without printing a completion cell.
- Antigravity `invoke_subagent`'s `"completed"` update means launched, never
  finished, so its children are `ChildState::Launched`: live until the turn
  boundary, and drawn without a spinner or elapsed time, because Nori cannot
  tell whether they still run.
- State is per `ChatWidget`, so a parked session keeps its own strip. Harness
  subagents are never added to `SessionManager`, the session deck, or host
  lists, and the strip and completion cells avoid delegated-session marks
  (`↳`, switch hints).
- Row spinners reuse `exec_cell::spinner` and schedule frames at most every
  32 ms while a child works and animations are on; the header itself never
  moves while elapsed time ticks.
- Fixtures in `tests/fixtures/harness_subagents/` are sanitized
  `session/update` lines; their `README.md` names each adapter version and
  source. The PTY test replays `claude_parallel.jsonl` through
  `mock-acp-agent` (`MOCK_AGENT_REPLAY_UPDATES`, `MOCK_AGENT_REPLAY_HOLD=1`)
  alongside a `/delegate` CLI child session, and replays
  `claude_background_handback.jsonl`, whose `{"mockDelayMs": N}` lines make
  `mock-acp-agent` pause the replay for N ms. It also replays the live
  `claude_live_staggered.jsonl` (parent messages show between completions,
  never run together) and `codex_live_staggered.jsonl` (each completion
  prints once, no raw "Complete subagent" cell). The same live fixtures
  drive `chatwidget/tests/harness_subagents/live.rs`.

## Tests

| What | Where | Run |
|---|---|---|
| Unit and render tests, `insta` snapshots | `#[cfg(test)]` modules, `src/**/snapshots/` | `cargo test -p nori-tui` |
| vt100 emulator suite | `tests/all.rs`, `tests/suite/` | `cargo test -p nori-tui --features vt100-tests` |
| Real binary in a PTY | `nori-rs/tui-pty-e2e` | `just test e2e` (repository root) |
| Visual specimens | `examples/` | `cargo run -p nori-tui --features storybook --example <name>_storybook` (`context`, `status_card`, `notice`, `exit_card`) |

Run commands from `nori-rs/` unless noted. Review snapshot changes with
`cargo insta pending-snapshots -p nori-tui`, then
`cargo insta accept -p nori-tui`. Any user-visible UI change needs snapshot
coverage.

## Where `main` differs

- c06: Approve all in `/approvals` still opens the full-access
  confirmation behind `notices.hide_full_access_warning`, and
  `codex_common::approval_presets` remains for the Windows sandbox prompt.
- c04: goal commands and status use "pause" (`/goal pause`, "paused").
