# usage: bash run.sh <bin-dir> <session> <launches-before> <path> <out> <expect>
set -e
TUI=/home/sprite/org/workspace/.claude/skills/tui-puppeteering-with-tmux
CAP=/home/sprite/org/workspace/.claude/skills/tui-capture-with-ghostty-web/scripts/capture-session
h=$(mktemp -d); printf 'agent = "mock-model"\n\n[projects."/tmp/lantern-demo"]\ntrust_level = "trusted"\n' > $h/config.toml
[ "$3" != 0 ] && echo "{\"launches\":$3,\"star_invitation_dismissed\":false,\"tips_shown\":[]}" > $h/notices.json
$TUI/tui-start $2 "cd /tmp/lantern-demo && env -u NO_COLOR COLORTERM=truecolor PATH='$4' NORI_HOME=$h CODEX_HOME=$h $1/nori --skip-trust-directory"
$TUI/tui-assert $2 "Mock ACP options" 30
$TUI/tui-assert $2 -E "nori CLI v0\.0\.0 *$" 15
$CAP $2 $5 --cols 120 --rows 40 --expect "$6" --require-color >/dev/null
$TUI/tui-stop $2
echo "notices: $(cat $h/notices.json)"
