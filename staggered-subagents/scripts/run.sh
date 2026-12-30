#!/bin/bash
# usage: run.sh <run-name> <nori-binary> <agent-id>   (runs inside tmux)
W=$HOME/org/workspace/.local/staggered; R=$W/runs/$1; BIN=$2; AGENT=$3
H=$R/home; mkdir -p $H/.codex $H/.gemini/antigravity-cli $H/nori
ln -sfn $HOME/.codex/auth.json $H/.codex/auth.json
echo '{"modelProvider":"gemini"}' > $H/.gemini/antigravity-cli/settings.json
printf 'agent = "%s"\n[acp_proxy]\nenabled = true\n' "$AGENT" > $H/nori/config.toml
[ "$AGENT" = codex ] && [ -f $W/codex-agents.toml ] && [[ $1 != main-codex ]] && cp $W/codex-agents.toml $H/.codex/config.toml
D=/tmp/staggered-demo; mkdir -p $D; cd $D
printf '# Tide table demo\n\nA tiny demo folder. It lists high and low tide for one imaginary harbor.\nNothing here is real, and no file needs editing.\n' > README.md
. $HOME/.nori/env.d/claude-oauth-token.sh; . $HOME/.nori/env.d/gemini.sh
AUTH=(); case $AGENT in claude-code) AUTH=(CLAUDE_CODE_OAUTH_TOKEN="$CLAUDE_CODE_OAUTH_TOKEN");; gemini) AUTH=(GEMINI_API_KEY="$GEMINI_API_KEY");; esac
export AGENT BIN
exec env -i HOME=$H NORI_HOME=$H/nori PATH=/usr/local/bin:/usr/bin:/bin:$HOME/.local/bin TERM=xterm-256color COLORTERM=truecolor LANG=C.UTF-8 "${AUTH[@]}" \
  asciinema rec -q --overwrite -c "$BIN --agent $AGENT --yolo --skip-trust-directory" $R/session.cast
