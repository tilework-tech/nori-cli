#!/usr/bin/env python3
"""Sample a tmux pane once per second: {ts, text, ansi} whenever the screen changed."""
import json, subprocess, sys, time
sess, out, secs = sys.argv[1], sys.argv[2], float(sys.argv[3])
T = ["$HOME/org/workspace/.local/staggered/tui/tmux-isolated", "capture-pane", "-p", "-t", sess]
last, end = None, time.time() + secs
with open(out, "a") as f:
    while time.time() < end:
        t = time.time()
        a = subprocess.run(T + ["-e"], capture_output=True, text=True)
        if a.returncode: break
        p = subprocess.run(T, capture_output=True, text=True).stdout
        if p != last:
            f.write(json.dumps({"ts": t, "text": p, "ansi": a.stdout}) + "\n"); f.flush(); last = p
        time.sleep(max(0, 1 - (time.time() - t)))
