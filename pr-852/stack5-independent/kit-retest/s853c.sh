#!/bin/bash
# usage: s853c.sh <label> <outdir> <ask:0|1> <mode:tc|256|16> <theme:dark|light>
T=/home/sprite/org/workspace/.claude/skills/tui-puppeteering-with-tmux
K=$HOME/org/workspace/cli/.worktrees/s5v-kit
label=$1; out=$2; ask=$3; mode=$4; theme=$5; cols=100; S=p853c-$label-$ask-$mode-$theme; D=/tmp/s5v/$S
rm -rf $D $out; mkdir -p $D/home $D/project/shop $out
proj=$(cd $D/project && pwd -P)
cat > $D/home/config.toml <<TOML
agent = "diffbot"

[projects."$proj"]
trust_level = "trusted"

[[agents]]
name = "Synthetic Diff Agent"
slug = "diffbot"

[agents.distribution.local]
command = "python3"
args = ["$K/diff_agent.py"]
TOML
case $mode in tc) envs="S5V_TERM=xterm-256color S5V_COLORTERM=truecolor";; 256) envs="S5V_TERM=xterm-256color";; 16) envs="S5V_TERM=xterm";; esac
[ "$ask" = 1 ] && envs="$envs DIFF_AGENT_ASK=1"
cap(){ $T/tui-capture $S > $out/$1.txt; $T/tui-capture $S -e > $out/$1.ansi; }
$T/tui-stop $S >/dev/null 2>&1
$T/tui-start $S "sleep 1; $envs $K/run2.sh $label $D nori" >/dev/null
$T/tmux-isolated resize-window -t $S -x $cols -y 34
[ "$theme" = light ] && $T/tmux-isolated set-option -t $S window-style 'fg=#202020,bg=#f0efeb' >/dev/null
$T/tui-assert $S "〉" 20 >/dev/null || { $T/tui-capture $S; $T/tui-stop $S; exit 1; }
sleep 0.5; $T/tui-send $S "update the shipping helper"; sleep 0.3; $T/tui-send $S --keys Enter
if [ "$ask" = 1 ]; then
  $T/tui-assert $S -E "Allow|allow|Yes" 20 >/dev/null; sleep 0.8; cap 1-approval
  $T/tui-send $S --keys Enter
fi
$T/tui-assert $S "Updated the synthetic shipping helper" 20 >/dev/null; sleep 1; cap 2-edit-cell
# push the cell further up with a second turn, then read terminal scrollback
$T/tui-send $S "again please"; sleep 0.3; $T/tui-send $S --keys Enter; sleep 4
$T/tui-capture $S -e -S 200 > $out/3-scrollback.ansi
$T/tui-stop $S >/dev/null
