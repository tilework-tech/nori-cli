# Title text flashing in the composer in Coder's web terminal

Diagnostic for Cliff's report: in a Coder web terminal, outside tmux, the
`agent · project · session` title flashes in the composer while a turn runs.
Inside tmux the title and composer look correct. No product code changed.

## Conclusion

The cause is GNU `screen`, which Coder's agent puts between the PTY and the
browser. Combined with nori's braille spinner in the title, this produces the
flash. Coder's terminal itself and OSC 7501 are not the cause.

1. On Linux, Coder's reconnecting PTY uses the `screen` backend whenever
   `screen` is on `PATH` (`coder/coder` `agent/reconnectingpty/reconnectingpty.go`,
   `New`; config in `screen.go`). The browser therefore receives screen's
   redraw of nori, not nori's own bytes.
2. Screen 4.9 re-emits nori's `OSC 0` title as `OSC 2` and keeps only the low
   byte of each spinner glyph (U+28xx). Frame `⠇` (U+2807) becomes `0x07`
   (BEL), which ends the OSC. The rest of the title is then printed as text at
   the cursor, which nori leaves in the composer.
3. The spinner advances every 100 ms over 10 frames, so this happens about
   once a second while a turn runs. The next frame of nori usually clears the
   text right away, so it shows only when the browser paints between the two
   writes. That makes it intermittent.
4. Inside tmux, tmux consumes nori's title (no `set-titles`), so screen never
   receives a braille title and nothing leaks.

Other spinner frames also corrupt the tab title: they show as `9`, `8`, `<`,
`4`, `&` or `'`, or disappear (`0x0b`, `0x19`, `0x0f`).

## Evidence

All runs use published `nori-ai-cli 0.30.0-next.26` (`main` at `0fc20658d`
has the same title code; spinner frames and `ESC ] 0 ; … ESC \` have been
unchanged since before 0.30.0, and #731 only changed the title text). Each run
uses a synthetic ACP agent (`scripts/synth-agent.mjs`) in a real 100x30 PTY,
with project `harbor-ledger`, session `Synthetic flake hunt` and a draft
typed during the turn.

### Byte and grid matrix (`results/summary.json`)

Replay in `@xterm/headless` 5.5.0, the parser and buffer core of
`@xterm/xterm` 5.5.0 that Coder's `site/package.json` pins. Each recorded PTY
read is passed as one `write`.

| Path | program_status | animations | Title cut by BEL | Title text in composer row |
|---|---|---|---|---|
| direct PTY | on/off | on | 0 | never |
| direct PTY | on/off | off (static) | 0 | never |
| screen (Coder config) | on | on | 6 | 6 per run |
| screen (Coder config) | off | on | 6 | 5 |
| screen (Coder config) | on/off | off (static) | 0 | never |
| screen + Debian `/etc/screenrc` | on | on | 12 | 6 |
| tmux inside screen | on/off | on/off | 0 | never |
| tmux alone | on/off | on/off | 0 | never |

The tmux rows put the title only on tmux's own status line (row 29, default
`status-right`), never in the composer.

- `program_status` has no effect. Screen drops OSC 7501 (0 reports reach the
  outer stream), and the direct path ignores it.
- A static title (`[tui] animations = false`) never leaks, because without the
  spinner the title is plain text that screen re-emits intact.

### Per-frame isolation (`results/frames.json`, `results/lead-bytes.txt`)

Each exact title frame was sent through screen 4.9.0 with Coder's config, and
each lead byte screen emitted was fed to xterm.js 5.5.0. Only `⠇` → `0x07`
puts text in the grid. The other frames corrupt or drop the spinner in the
title.

### Real browser paint (`results/paint-1.json`, `results/paint-2.json`)

`@xterm/xterm` 5.5.0 in Chrome 158, replayed at the recorded timing. Each
`onRender` checked the composer row.

- screen, animated: 2–6 painted frames with title text in the composer per
  ~13 s run (10 of 10 runs).
- direct, static, and tmux inside screen: 0 painted frames.

## Approximations and unknowns

- **Screen version.** Tested Debian bookworm screen 4.9.0. 4.9.1 and 5.0.x
  were not run (their binaries need a newer glibc). Screen's UTF-8 hardstatus
  and title handling has long-standing upstream bug reports.
- **Renderer.** Coder loads `addon-webgl` 0.19.0, but this Chrome had no
  WebGL2, so xterm.js used its DOM renderer. The grid state is
  renderer-independent; the chance that a paint happens between two writes may
  differ.
- **Transport.** This harness feeds one PTY read per `write`. Coder's
  agent-to-websocket path may merge or split reads differently, which changes
  how often the flash is painted but not the bytes.
- **Cliff's environment.** Not yet confirmed: whether his workspace has
  `screen` (inside the web terminal, `echo $STY` is non-empty under screen).
- No customer deployment was accessed.

## Reproduce

```bash
# published nori, xterm.js, and a GNU screen 4.9 binary
npm i nori-ai-cli@0.30.0-next.26 @xterm/headless@5.5.0 @xterm/xterm@5.5.0 @xterm/addon-webgl@0.19.0
export NORI=$PWD/node_modules/nori-ai-cli/vendor/x86_64-unknown-linux-musl/nori/nori
export SCREEN_BIN=/usr/bin/screen XTERM_HEADLESS=$PWD/node_modules/@xterm/headless
mkdir -m 700 -p /tmp/screens
bash scripts/matrix.sh                                   # records /tmp/coder-title-work/runs
python3 -I scripts/summarize.py /tmp/coder-title-work/runs summary.json
SCREENDIR=/tmp/screens SYSSCREENRC=/nonexistent python3 -I scripts/frames.py "$SCREEN_BIN" scripts/coder-screen.conf
node scripts/lead-bytes.mjs
# browser paint: XTERM_MODULES=$PWD/node_modules/ node scripts/serve.mjs, then scripts/paint.mjs over CDP
```

`scripts/coder-screen.conf` is the exact settings list from Coder's
`screen.go`. Raw recordings are in `results/runs/*.jsonl.gz`, one
`{"t", "b64"}` per PTY read.

## Possible fixes (not implemented)

- Keep the title ASCII-safe: no spinner in the OSC title, or an ASCII spinner.
  This is the smallest change that removes both the composer flash and the
  corrupted tab title under screen.
- Leave the spinner out of the title when `STY` is set (running under screen).
  This is narrower, but it misses screen nested inside another program.
