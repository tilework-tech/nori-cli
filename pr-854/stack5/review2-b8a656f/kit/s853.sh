#!/bin/bash
# usage: s853.sh <label> <outdir> <ask:0|1> [cols] [colorterm, default truecolor; empty for 256 colors]
T=${TUI_SCRIPTS:?path to tui-puppeteering-with-tmux}
K=$HOME/org/workspace/cli/.worktrees/s5v-kit
label=$1; out=$2; ask=$3; cols=${4:-100}; ct=${5-truecolor}; S=p853-$label-$ask-$cols-${ct:-256}; D=/tmp/s5v/$S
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
cap(){ $T/tui-capture $S > $out/$1.txt; $T/tui-capture $S -e > $out/$1.ansi; }
$T/tui-stop $S >/dev/null 2>&1
envs="KIT_COLORTERM=$ct"; [ "$ask" = 1 ] && envs="$envs DIFF_AGENT_ASK=1"
$T/tui-start $S "$envs $K/run.sh $label $D nori" >/dev/null
$T/tmux-isolated resize-window -t $S -x $cols -y 34
$T/tui-assert $S "〉" 20 >/dev/null || { $T/tui-capture $S; $T/tui-stop $S; exit 1; }
sleep 0.5; $T/tui-send $S "update the shipping helper"; sleep 0.3; $T/tui-send $S --keys Enter
if [ "$ask" = 1 ]; then
  $T/tui-assert $S -E "Allow|allow|Yes" 20 >/dev/null; sleep 0.8; cap 1-approval
  $T/tui-send $S --keys Enter
fi
$T/tui-assert $S "Updated the synthetic shipping helper" 20 >/dev/null; sleep 1; cap 2-edit-cell
$T/tui-stop $S >/dev/null
