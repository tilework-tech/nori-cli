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
4. `FPS=20 HOLD_LAST=0.6 ./render.sh out/raw.cast out/agg.gif <cut> 0.1`:
   strips OSC (agg drops output after ESC-\ terminated OSC), merges
   synchronized-output blocks, renders.
5. `palette.py` re-encodes with one exact global palette; `verify.py` checks
   every frame's composer fill and right edge; `gifcheck.py` reports tables
   and loop.
