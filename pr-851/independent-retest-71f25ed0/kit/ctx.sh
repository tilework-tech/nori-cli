# usage: . ctx.sh s1  -- reattach helper vars to an existing scenario
source $HOME/org/workspace/cli/.worktrees/retest/lib.sh
export NH=$VD/run/$1/home CW=$(cd $VD/run/$1/cwd && pwd -P) LOGS=$VD/run/$1/logs MOCK_WIRE_LOG=$VD/run/$1/logs/mock-wire.jsonl
quit() { send $1 "/quit"; sleep 3; }
newest() { ls -t $(transcripts) | head -1; }
