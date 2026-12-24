# Debugging the Nori CLI

This runbook covers where Nori logs, how to turn up logging, how to record the
ACP wire, how to troubleshoot `nori host`, and how to run the PTY end-to-end
tests. All paths are under `NORI_HOME`, which defaults to `~/.nori/cli`. The
full file list is in [../storage.md](../storage.md).

## Logs

| File | Written by | Contents |
|---|---|---|
| `log/nori-acp.YYYY-MM-DD.log` | Every `nori` process: TUI, `nori exec`, `nori host`, `nori attach` | The main log. A new file each day. |
| `log/nori-tui.log` | The TUI | TUI-only log, mode `0600`. Stays empty when the TUI runs through `nori`, because `nori` already set up `nori-acp.*.log`. |
| `log/session-<UTC time>.jsonl` | The TUI, when `CODEX_TUI_RECORD_SESSION` is set | A record of UI events, mode `0600`. |
| `host/host.log` | A background host started by `nori host` | The host process's stdout and stderr. Appended on every start. |
| `acp-wire/*.jsonl` | Each agent process, when wire recording is on | Raw ACP messages. See [Record the ACP wire](#record-the-acp-wire). |

What to look for in `nori-acp.*.log`:

- `ACP agent stderr: ...` lines carry the agent's own stderr, at `WARN`. A
  failed agent start usually explains itself here. Nori also shows the last
  20 stderr lines to the user when an agent dies, when it does not answer
  ACP `initialize` within 15 s, and when the session does not start within
  38 s.
- `<Agent> is not signed in` at session start comes from the agent's own
  ACP `auth/status` answer. Sign in to the agent (for Claude Code: run
  `claude`, then `/login`).
- A credential that Nori passed to the agent is redacted from stderr lines.

### Log levels and `RUST_LOG`

`RUST_LOG` sets the filter for `nori-acp.*.log`. It uses the
`tracing-subscriber` `EnvFilter` syntax. Setting it replaces the default, so
keep a base level.

| Build | Default filter |
|---|---|
| Release | `warn,nori_tui=info,acp=info` |
| Debug (`cargo run`) | `debug` |

Useful targets:

| Target | What it logs | Level to set |
|---|---|---|
| `nori_tui` | The TUI | `info`, `debug` |
| `nori_harness` | The session runtime: sessions, turns, the queue, delegation | `debug` |
| `nori_acp_host` | Agent launch, ACP connections, the host wire | `debug` |
| `nori_host_runtime` | `nori host` and the private host | `debug` |
| `codex_rmcp_client` | MCP client and MCP OAuth | `info`, `debug` |
| `acp_event_flow` | Every ACP event as the session runtime reduces it | `debug` |
| `nori_resume` | How resume finds and loads transcripts | `info` |
| `nori_context_profile` | The opt-in context profiler | `debug` |

Examples:

```bash
RUST_LOG=warn,nori_harness=debug,nori_acp_host=debug nori
RUST_LOG=warn,acp_event_flow=debug nori exec "hello"
RUST_LOG=warn,nori_resume=info nori resume --last
tail -f ~/.nori/cli/log/nori-acp.$(date +%F).log
```

A background host keeps the environment of the `nori host` command that
started it. To change its filter, stop it and start it again with the new
`RUST_LOG`.

### See what an agent's error contained

With `nori_tui` at `debug`, the TUI prints the agent's JSON-RPC error under
the message, as a quoted block of JSON:

```bash
RUST_LOG=warn,nori_tui=debug nori
```

Debug builds do this by default. The payload is what the agent sent, so check
it for private data before you share it.

### UI event log

```bash
CODEX_TUI_RECORD_SESSION=1 nori
CODEX_TUI_RECORD_SESSION=1 CODEX_TUI_SESSION_LOG_PATH=/tmp/ui.jsonl nori
```

`CODEX_TUI_RECORD_SESSION` accepts `1`, `true`, `TRUE`, `yes`, or `YES`.
Without `CODEX_TUI_SESSION_LOG_PATH`, the file is
`$NORI_HOME/log/session-<YYYYMMDDTHHMMSSZ>.jsonl`. The first record holds the
folder and the agent.

### Context profiler

`NORI_CONTEXT_PROFILE_DIR=<dir>` measures instruction discovery and token
counts and writes JSONL to that folder and to the terminal.
`NORI_CONTEXT_ENFORCE_BUDGET` makes the profiler enforce its budget.

## Record the ACP wire

Wire recording saves every JSON-RPC message between Nori and each agent
process.

Turn it on in one of two ways:

- In the TUI, open `/agent` and press Shift+Tab. The picker footer shows
  "rec on" or "rec off". Nori saves the choice.
- In `config.toml`:

  ```toml
  [acp_proxy]
  enabled = true
  ```

Rules:

- Recording applies to agent processes started after it is turned on. An agent
  that is already running is not recorded. Start a new session.
- A background host reads `config.toml` when it starts. Restart it to change
  recording.
- Each agent process gets one file:
  `$NORI_HOME/acp-wire/<unix-ms>-<child-pid>-<agent>.jsonl`.
- Each line is one message:
  `{"ts_ms", "direction", "agent", "child_pid", "message"}`. `direction` is
  `client_to_agent` or `agent_to_client`. A line that is not JSON is stored as
  `raw_line` with a `parse_error`.
- A message that contains the credential Nori passed to the agent is stored as
  `"[redacted]"`.
- The files hold prompts, file contents, and tool output. Turn recording off
  when you are done, and treat the files as private.

## Host

`nori host` runs a background host. Its files are in `$NORI_HOME/host/`. The
discovery files and their contract are owned by
`nori-monorepo: docs/specs/nori-cli/host-contract.md`.

| File | Purpose |
|---|---|
| `lock` | OS lock. Held while a host runs. Never deleted. |
| `host.json` | Discovery record: endpoint, token, PID, instance ID, version, contract, who started it. |
| `state.json` | Endpoint and PID. |
| `token` | Bearer token. New on every start. |
| `local-token` | Proves a client runs on this machine, so it may run `!` commands. New on every start. Never copy it. |
| `host.log` | The host's stdout and stderr. |

Plain `nori` never uses these files. Its private host lives in the `nori`
process.

### Check the state

```bash
nori host                # starts a host, or prints "Host already running (pid N)  <endpoint>"
nori host ls             # lists sessions; fails when no host answers
cat ~/.nori/cli/host/host.json
tail -n 100 ~/.nori/cli/host/host.log
```

### Problems and fixes

| Symptom | Cause | Fix |
|---|---|---|
| `host startup failed; check .../host.log: host exited before publishing readiness` | The host process failed before it reported ready. | Read `host.log`. A common cause is a port in use (default `7420`; `--port 0` picks a free one). |
| `host startup failed; check .../host.log: host startup timed out` | The host did not report ready within 15 s. `nori` killed it. | Read `host.log`. |
| `timed out waiting for another host operation` | Another `nori` held `start.lock` for 15 s while it started or checked the host. | Run the command again. If it repeats, read `host.log`. |
| `a host owns this home but did not confirm readiness` | A process holds `lock` but does not answer the lifecycle probe. | Read `host.log`. Find the process with the PID from `state.json`. |
| `another host is already starting or running` | Another process holds `lock`. | Use the running host, or stop it with `nori host stop`. |
| `the running host (pid N, nori V, contract C) does not serve this nori's contract C2; ...` | The running host comes from a different `nori` version with an incompatible host contract. | `nori host stop`, then `nori host`. Or run a second host in another home: `NORI_HOME=<dir> nori host`. |
| `no host running; start one with \`nori host\`` | No process holds `lock`. | Start a host. Leftover `host.json` or `state.json` from a crash does not matter; the next start replaces them. |
| `host did not answer` | The host did not reply to `initialize` within 3 s. | Check `host.log`. Stop and start the host. |
| `host path must be owned by this user with owner-only permissions: ...` | A file or `host/` has group or other permissions, or another owner. | `chmod 700 ~/.nori/cli/host && chmod 600 ~/.nori/cli/host/*`, or fix the owner. |
| `host directory must not be a symlink` | `host/` is a symlink. | Replace it with a real folder. |
| `background hosts require Unix owner-only file permissions on this platform` | Not a Unix system. | Use plain `nori`. |
| HTTP `401`: `A valid host bearer token is required.` | Missing or old token. The token changes on every host start. | Local: run the command again; it rereads `token`. Remote (`--host`): copy the new token into the `--token-file`. |
| HTTP `426` | A plain HTTP request, not a WebSocket upgrade. | Connect with a WebSocket client. |
| HTTP `503`: `This nori host already serves N clients, its limit. ...` | `[host] max_clients` (default 16) clients are connected. | Close a client, or raise `[host] max_clients` and restart the host. |
| Attach shows `Host restarted; sessions were lost. Re-run nori attach.` | The host instance ID changed. | Run `nori attach` again. |
| Attach shows `Authentication failed; host may have restarted. Re-run nori attach.` | The token was rejected and could not be refreshed. | Run `nori attach` again. |
| Attach shows `Host identity unavailable; cannot safely resume. Re-run nori attach.` | The host sent no instance ID. | Run `nori attach` again. |
| Attach shows `Host stopped responding` | No message for 10 s. Attach reconnects every 750 ms. | Check that the host process runs; read `host.log`. |
| `!cmd` shows the gray hint `Remote shell commands are not yet supported.` | The client is remote to the host: `--host`/`--token-file` attach, a stdio client, or a local attach whose `local-token` was missing or wrong. | Run `nori attach` without `--host` on the host's machine, or use plain `nori`. |
| Attach shows `Read-only: take control with alt+t ...` | This client is a watcher. | Press `alt+t`. |

### How `nori host stop` works

1. If no process holds `lock`, it prints `No host running.`
2. It connects on the host's reserved lifecycle connection, which works at
   the client limit. It checks that the host is the instance recorded in
   `host.json` and `state.json`, and fails with `retry stop` when it is not.
3. It sends `_nori/host/stop`.
4. It waits up to 30 s for the host to release `lock`, then prints
   `Host stopped.` Otherwise it fails with
   `host is still shutting down; check .../host.log`.

Stopping the host ends every session it owns. If `stop` timed out, check
`host.log`, then find the process with the PID from `state.json`.

## PTY end-to-end tests

The `tui-pty-e2e` crate runs the real `nori` binary in a pseudo-terminal
against `mock-acp-agent`, a scripted ACP agent. It checks the screen with
snapshots.

Run every test from the repo root:

```bash
just test e2e
```

This builds `nori`, `nori-tui`, and `mock_acp_agent`, then runs
`cargo test -p tui-pty-e2e`. Arguments after `e2e` go to `cargo test`:

```bash
just test e2e --test host_attach
just test e2e --test multi_session -- some_test_name
```

Environment:

| Variable | Effect |
|---|---|
| `MOCK_ACP_AGENT_BIN` | Path to `mock_acp_agent`. Without it, Nori looks next to its own binary in `target/`. CI sets it. |
| `DEBUG_TUI_PTY` | Any value prints the harness's debug output. |
| `NO_COLOR` | Turns off color in that debug output. |

Each test runs with a temporary `NORI_HOME`, `TERM=xterm-256color`,
`NORI_SYNC_SYSTEM_INFO=1`, and
`RUST_LOG=codex_core=info,nori_tui=info,codex_rmcp_client=info,nori_harness=debug,nori_acp_host=debug`.

Terminals do not render OSC 7501 status reports. `program_status_reports(raw)`
in `tui-pty-e2e` returns the body of each report in `raw_output()` in order
(for example `state=working:app=nori`).

Write each step as one action that waits for its own observable effect:

- Start with `wait_until_ready()`: it waits for the composer and the first
  session's options banner (or, in `nori cloud`, the model on the header's
  agent row). Do not wait for a bare `〉`; the welcome header draws one before
  the composer and the session exist. The harness's own tests fail if
  `wait_for_text("〉", ..)` appears in `tests/`.
- Use `wait_for_composer()` only when the test means to type while the agent is
  still starting, for example with `MOCK_AGENT_STARTUP_DELAY_MS`.
- Type with `type_input` / `submit_input`, which wait for the composer to render
  the text.
- Send a key that more input follows with `press(key, until, what)`. `until`
  must be false before the key, for example "the list header is gone" rather
  than a status the open list also shows. An Escape written right before more
  bytes can be read as an Alt chord; `send_key(Key::Escape)` pauses 100 ms
  (`ESCAPE_GAP`) as a backstop, but only waiting for the effect is reliable.
- Read the screen for a snapshot or assertion with `settled_screen()`: it keeps
  reading until the screen has not changed for 300 ms and no synchronized
  frame is open. The screen only changes while the harness reads the PTY, so a
  `std::thread::sleep` before `screen_contents()` reads a stale screen. Use
  `settle(duration)` when a test checks that nothing happens for a while. The
  harness's own tests fail if a sleep directly precedes a screen read or
  snapshot in `tests/`.
- Wait for text only the expected state shows. A needle the previous state
  already contains, or the first line of a notice that wraps, matches early.
- In tests that relay the attached terminal's WebSocket (for example
  `nori-rs/tui-pty-e2e/tests/attached_external_cancel.rs`), keys reach the
  terminal over the PTY and host events over the socket, so the terminal can
  read a key before an event the test already relayed. Before a key whose
  meaning depends on host state (Ctrl+C, Esc, `/cancel`), wait for the screen
  to show that state change, not for the host frame. The status bar's "ready"
  shows the host session status and stays during an agent-started (external)
  turn, so it does not mean a turn ended.

The harness emulator applies each synchronized-output frame
(`ESC[?2026h` … `ESC[?2026l`) at once, as a real terminal does, so a read never
sees a half-drawn frame. A frame left open for 1 s or past 4 MiB is applied
anyway.

Tests that need real agents and credentials are marked `#[ignore]`. Run them
with:

```bash
cd nori-rs && cargo test -p tui-pty-e2e -- --ignored
```

Snapshots live in `nori-rs/tui-pty-e2e/tests/snapshots/`. Review changes with
`cargo insta pending-snapshots -p tui-pty-e2e` and accept them with
`cargo insta accept -p tui-pty-e2e`.

CI (`.github/workflows/rust-ci.yml`) builds `mock-acp-agent` to
`target/mock-acp-out/`, sets `MOCK_ACP_AGENT_BIN`, and runs the suite with
`cargo nextest run --profile ci --cargo-profile ci-test` on Linux and macOS
for pull requests and pushes to `main`. The `ci` nextest profile in
`nori-rs/.config/nextest.toml` reports every failure and writes JUnit timings,
uploaded as the `junit-<target>` artifact. Doctests run separately with
`cargo test --doc`. Formatting and clippy run in separate lint jobs.

## Where `main` differs

- The TUI's own default filter (`nori_tui=info,codex_rmcp_client=info`) never
  applies when the TUI runs through `nori`; `nori-tui.log` stays empty.
- The UI event log uses the `CODEX_TUI_RECORD_SESSION` and
  `CODEX_TUI_SESSION_LOG_PATH` names, and the PTY harness still sets
  `CODEX_HOME`.
