# README chat recording kit (PR #846)

Records the published CLI with a scripted local ACP agent, then renders a GIF.

1. `npm install --prefix ./npm @noriagentic/cli@<version>`; agg >= 1.6 in `bin/agg`
   (1.5 adds a cell after a wide `〉`); fonts in `fonts/`: JetBrains Mono,
   Noto Sans Mono CJK JP, DejaVu Sans Mono (for `↳`). A venv with pillow,
   numpy and asciinema 2.4.
2. `home/nori-cli` = a worktree of main; `home/.nori-home/config.toml` adds the
   `sample` agent (`python3 -I agent/sample_agent.py`, env `SAMPLE_GO_FILE`) and
   trusts the folder. `run-nori.sh` starts `nori` there with a clean env.
3. `./record.sh` (tmux 80x22, asciinema inside). It resets `notices.json`
   so no tip shows. Tab queues the follow-up.
4. `FPS=20 HOLD_LAST=5 ./render.sh raw.cast out/agg.gif 20 0.1`:
   strips OSC (agg drops output after ESC-\ terminated OSC), merges
   synchronized-output blocks, renders. `raw.cast` is the take in the PR;
   the cut (20 s) drops the exit after the last answer. `HOLD_LAST` is how
   long the final answer stays up before the loop restarts.
5. `palette.py` re-encodes with one exact global palette; `verify.py` checks
   every frame's composer fill and right edge; `gifcheck.py` reports tables
   and loop; `endhold.py GIF [BASE]` fails unless the last frame shows for
   at least 5 s (and, with BASE, earlier frames match it).
