#!/bin/bash
# usage: run.sh <bin-label> <scenario-dir> <binary> [args...]
# Synthetic home + project; extra mock env comes from the caller's env.
label=$1; dir=$2; bin=$3; shift 3
B=$HOME/org/workspace/cli/.worktrees/s5v-bins/$label
mkdir -p "$dir/home" "$dir/project"
[ -f "$dir/project/hello.py" ] || echo "print('hello')" > "$dir/project/hello.py"
proj=$(cd "$dir/project" && pwd -P)
[ -f "$dir/home/config.toml" ] || printf 'agent = "mock-model"\n\n[projects."%s"]\ntrust_level = "trusted"\n%s' "$proj" "${EXTRA_TOML:-}" > "$dir/home/config.toml"
cd "${RUN_CWD:-$dir/project}"
export NORI_HOME=$dir/home CODEX_HOME=$dir/home NORI_NO_ANALYTICS=1 TERM=${S5V_TERM:-xterm-256color} PATH=$B:$PATH
unset NO_COLOR COLORTERM; [ -n "$S5V_COLORTERM" ] && export COLORTERM=$S5V_COLORTERM
exec "$B/$bin" "$@"
