# Scenario helpers: drive the real nori binary in tmux with an isolated NORI_HOME.
T=$HOME/org/workspace/cli/.worktrees/target-851/debug
VD=$HOME/org/workspace/cli/.worktrees/retest
export NORI_BIN=$T/nori REAL_MOCK_BIN=$T/mock_acp_agent MOCK_ACP_AGENT_BIN=$VD/mock-tee.sh
export PATH=$HOME/.cargo/bin:$PATH
VD=$HOME/org/workspace/cli/.worktrees/retest
setup_home() { # $1 = scenario name
  export NH=$VD/run/$1/home CW=$VD/run/$1/cwd LOGS=$VD/run/$1/logs
  rm -rf $VD/run/$1; mkdir -p $NH $CW $LOGS
  CW=$(cd $CW && pwd -P); export MOCK_WIRE_LOG=$LOGS/mock-wire.jsonl
  cat > $NH/config.toml <<TOML
agent = "mock-model"

[projects."$CW"]
trust_level = "trusted"

[[agents]]
name = "ElizACP"
slug = "elizacp"

[agents.distribution.local]
command = "$VD/eliza-tee.sh"
args = ["$LOGS/eliza-wire.jsonl"]
TOML
}
start() { # $1 window name, rest = env assignments + args after nori
  local w=$1; shift
  tmux kill-session -t $w 2>/dev/null
  tmux new-session -d -s $w -x 120 -y 40 "cd $CW && env NORI_HOME=$NH CODEX_HOME=$NH TERM=xterm-256color PATH=$PATH REAL_MOCK_BIN=$REAL_MOCK_BIN MOCK_ACP_AGENT_BIN=$MOCK_ACP_AGENT_BIN MOCK_WIRE_LOG=$MOCK_WIRE_LOG $* ; echo; echo '[nori exited' \$?']'; sleep 600"
}
nori_cmd() { echo "$NORI_BIN"; }
send() { tmux send-keys -t $1 -l "$2"; sleep 0.4; tmux send-keys -t $1 Enter; }
key() { tmux send-keys -t $1 "$2"; }
screen() { tmux capture-pane -p -J -t $1; }
flat() { screen $1 | tr -s ' \n' '  '; }
wait_for() { # $1 window $2 fixed phrase $3 timeout s
  local end=$((SECONDS+${3:-30}))
  while [ $SECONDS -lt $end ]; do flat $1 | grep -qF -- "$2" && return 0; sleep 0.5; done
  echo "TIMEOUT waiting for [$2] in $1"; screen $1 | tail -25; return 1
}
snap() { tmux capture-pane -p -e -J -t $1 > $LOGS/$2.ansi; screen $1 > $LOGS/$2.txt; }
transcripts() { find $NH/transcripts -name '*.jsonl' | sort; }
sid() { basename $1 .jsonl; }
