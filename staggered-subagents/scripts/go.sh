#!/bin/bash
# go.sh <run> <bin> <agent> <secs>
W=$HOME/org/workspace/.local/staggered; S=$W/tui; cd $W
mkdir -p runs/$1
$S/tui-start $1 "sleep 1.5; bash $W/run.sh $1 $W/bin/$2 $3; sleep 5"
$S/tmux-isolated resize-window -t $1 -x 130 -y 45
nohup python3 sample.py $1 runs/$1/frames.jsonl $4 >/dev/null 2>&1 &
$S/tui-assert $1 "〉" 90 || { $S/tui-capture $1; exit 1; }
