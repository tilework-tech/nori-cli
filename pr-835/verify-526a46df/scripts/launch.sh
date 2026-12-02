# usage: bash launch.sh <nori-bin-dir> <session> <nori-home> <extra-path-dir|-> <out-dir> <expect-regex>
set -e
TUI=<workspace>/.claude/skills/tui-puppeteering-with-tmux
CAP=<workspace>/.claude/skills/tui-capture-with-ghostty-web/scripts/capture-session
BIN=$1; S=$2; H=$3; EXTRA=$4; OUT=$5; EXPECT=$6
P="$BIN:/usr/local/bin:/usr/bin:/bin"; [ "$EXTRA" != - ] && P="$EXTRA:$P"
[ -f "$H/config.toml" ] || printf 'agent = "mock-model"\n\n[projects."/tmp/harbor-verify"]\ntrust_level = "trusted"\n' > "$H/config.toml"
$TUI/tui-start "$S" "cd /tmp/harbor-verify && env -i HOME=$HOME TERM=xterm-256color COLORTERM=truecolor PATH='$P' NORI_HOME=$H CODEX_HOME=$H $BIN/nori --skip-trust-directory"
$TUI/tui-assert "$S" "Mock ACP" 40 >/dev/null
$TUI/tui-assert "$S" -E "$EXPECT" 15 >/dev/null
sleep 1.5
mkdir -p "$(dirname "$OUT")"
$CAP "$S" "$OUT" --cols 120 --rows 40 --expect "Agent" --require-color >/dev/null
$TUI/tui-stop "$S" >/dev/null
echo "PATH=$P" > "$OUT/env.txt"
cp "$H/notices.json" "$OUT/notices.json"
echo "$OUT: $(cat $H/notices.json)"
