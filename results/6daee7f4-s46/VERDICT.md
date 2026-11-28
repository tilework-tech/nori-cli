# #811 program status on by default at `6daee7f4`: approve, no blocking findings

Independent verification, 2026-11-28. PR head `6daee7f4008ae4bda9af13bceb6f9006237831e0`, base `main` `78b7d8a9db92875bcb7d75b6b131903bff846c02` (the PR's parent). Linux: real tmux 3.3 terminals running the debug `nori` builds of both commits, the synthetic `lantern_adapter.py` agent server, and synthetic homes and folders. This run did not use the PR's mock agent or its proof scripts. Each pane's raw output was recorded with `pipe-pane`, and every OSC 7501 report was read from those bytes.

**Bytes, not rendering.** tmux 3.3 (Linux) and 3.6b (macOS) both drop OSC 7501, so no terminal displayed a status here. These checks prove which bytes nori writes to its terminal, not how kitty, iTerm2 or any other emulator shows them.

## Requirements → result

| Requirement | Scenario | Head `6daee7f4`, Linux, 3 rounds | Base `78b7d8a9` |
|---|---|---|---|
| Missing key, plain nori: full turn, approval, `/quit` | S46a | `idle → working → done → working → blocked → working → done → clear` | no bytes (off) |
| Missing key, attach controller + watcher | S46b | both `idle … blocked … done … working → clear` on each Ctrl+D; session survives | no bytes (off) |
| Explicit `program_status = false`, plain + controller + watcher, through an approval turn | S46c | zero `]7501` bytes | zero |
| `false` plus `program_status_approval_titles = true` | S46c2 | zero bytes | zero |
| Explicit `true`, plain / attach | S46d, S46d2 | same as the missing key | same (unchanged) |
| Generic approval text by default | S46a, S46b, S46d | `msg` = `Approval needed`; "Paint the boathouse" never on the wire | — |
| Separate opt-in title: titles key alone | S46e | reports on; blocked `msg` = "Paint the boathouse" | no bytes (off) |
| Plain foreground switch at once, background silent | S46f | Alt+, / Alt+. report the shown session; background streaming or a background permission writes nothing | no bytes |
| Attach session-list switch, background silent | S46g | `working` 0.13 s after Enter; background silent | no bytes |
| Error, cancel, recovery, Ctrl+C clears | S46h | `error`, `idle`, `working → done`, `clear` | no bytes |
| Stdout redirected | S46r | `nori > f`, `nori \| cat`, `nori attach > f`: exit 1, `stdout is not a terminal`, 0 bytes of stdout, 0 OSC 7501 | same |
| Non-TUI commands redirected | S46r | `host new`, `host ls`, `--help`, `-p`, `exec`: 0 OSC 7501; `exec` on a terminal also writes none | same |
| Stderr redirected only | S46r | reports reach the terminal (`idle … clear`); stderr file empty | stderr empty; no reports (off) |
| Piped stdin, terminal stdout | S46r | reports flow and `/quit` clears | no reports (off) |
| Stated limits: Ctrl+Z, host stop; agent-started turn | S45i, S45j, S45k | unchanged from #772: last state stays while suspended or after `host stop`; client exit clears | — |

Head S46 total: 126/126 checks in each of 3 rounds. Base runs the same scenarios: 88/115 (with S45a). Every failure is a reporting check under the missing key or the titles key alone, as expected for the old default. S46b stops early with an index error because the report list is empty. S45a (the #772 "off by default" scenario) passes at base. At head, all three of its silence checks (plain, controller, watcher) fail, because the missing key now means on (`results/6daee7f4-s45a-control`).

## Regressions

- Existing matrix subset (S01 S02 S03a S03b S08 S20a S21b S25a S25b S28a S28b S37c S42a S42b S42d S42e S42j S42k S43a S43e): base 137/148, head 137/148, with identical outcomes check by check. The 11 failures at both are harness drift since #772: the composer glyph `〉`, hint-row copy, attach `tick 3` timing, and S43 Ctrl+L expectations.
- OSC 0 tab titles: identical at base and head in all 22 regression terminals once spinner frames are collapsed. Head writes 107 OSC 7501 reports across them; base writes 0. No report carries `title` or `id`.
- The repo's own tests on Linux at head: `nori-config` 173/173, `nori-tui` program_status 36/36, `program_status` PTY + the `host_attach` controller/watcher test, 3 rounds, 24/24.

## Native macOS (Darwin arm64, macOS 15.7.4, tmux 3.6b, Python 3.14)

- Run 46185688458 (`verify/pr-811-6daee7f4-native-host`, pinned to `6daee7f4`, `nori-rs` tree checked): program_status unit 36/36, `nori-config` 173/173; the PR's PTY tests with the Linux gate lifted, 5 rounds, **0 failed of 40**. The S46 raw-byte harness under tmux: 114/116 and 120/122. The failures were `wait_composer` still waiting for the old `›` glyph (fixed in the harness) and the piped-stdin stall below.
- Run 46186876771 (`verify/pr-811-6daee7f4-native-ab`, builds both commits): S46f and S46h pass 3/3 at head after the harness fix. S46r passes every redirect check at head. Its piped-stdin step stalls at base, at head, and at head with `program_status = false` (S46r0).

## Non-blocking findings

1. **Pre-existing, not caused by #811: on macOS, `echo … | nori` stalls at startup inside tmux.** Nori writes `ESC[?2004h ESC[>7u ESC[?1004h ESC[6n` and nothing else for 20 s. The bytes are the same at base `78b7d8a9` and at head with status off. Linux is unaffected. Probably the cursor-position reply is not read from `/dev/tty` on macOS. Checked only inside tmux; no issue filed.
2. **By design:** with only `program_status_approval_titles = true`, reports are now on and carry real titles. That follows from the PR (the missing key means on), and the user explicitly asked for titles.
3. Attach still reports after each burst of host events, as in #772. A fast turn can skip `working`. Final states were correct in every round.
4. No terminal detection. The PR relies on terminals ignoring unknown OSC sequences, as the protocol requires. Emulators that print unknown OSC sequences were not tested.

## Not covered

The PR's docs commit was not reviewed for wording (Cliff approves docs content). Windows was not tested and is not shipped. No terminal emulator rendering was tested.
