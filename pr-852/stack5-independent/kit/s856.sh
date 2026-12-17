#!/bin/bash
# usage: s856.sh <label> <outdir>
T=${TUI_SCRIPTS:?path to tui-puppeteering-with-tmux}
K=$HOME/org/workspace/cli/.worktrees/s5v-kit
label=$1; out=$2; D=/tmp/s5v/p856-$label
B=$HOME/org/workspace/cli/.worktrees/s5v-bins/$label
rm -rf $D $out; mkdir -p $D/home $D/project/hooks $D/work-a $D/work-b $out
P=$(cd $D && pwd -P)
cat > $D/hook.sh <<H
#!/bin/bash
echo "\${NORI_HOOK_EVENT:-<unset>}|conv=\${NORI_HOOK_CONVERSATION_ID-<unset>}|acp=\${NORI_HOOK_ACP_SESSION_ID-<unset>}|cwd=\${NORI_HOOK_CWD-<unset>}|pwd=\$(pwd -P)" >> $P/hooks.log
H
cat > $D/project/hooks/rel.sh <<H
#!/bin/bash
echo "REL \${NORI_HOOK_EVENT:-<unset>}|pwd=\$(pwd -P)" >> $P/hooks.log
H
chmod +x $D/hook.sh $D/project/hooks/rel.sh
cat > $D/home/config.toml <<TOML
agent = "mock-model"

[projects."$P/project"]
trust_level = "trusted"
[projects."$P/work-a"]
trust_level = "trusted"
[projects."$P/work-b"]
trust_level = "trusted"

[hooks]
session_start = ["$P/hook.sh"]
pre_user_prompt = ["$P/hook.sh", "hooks/rel.sh"]
post_user_prompt = ["$P/hook.sh"]
post_agent_response = ["$P/hook.sh"]
async_post_agent_response = ["$P/hook.sh"]
session_end = ["$P/hook.sh"]
TOML
export NORI_HOME=$D/home CODEX_HOME=$D/home PATH=$B:$PATH MOCK_AGENT_RESPONSE="Synthetic answer." MOCK_AGENT_DELAY_MS=6000
(cd $D/project; timeout 30 $B/nori --agent mock-model host --port 0 </dev/null > $out/host-start.log 2>&1)
for s in a b; do
  S=p856-$label-$s; $T/tui-stop $S >/dev/null 2>&1
  $T/tui-start $S "RUN_CWD=$D/work-$s $K/run.sh $label $D nori --agent mock-model attach" >/dev/null
  $T/tmux-isolated resize-window -t $S -x 100 -y 30
  $T/tui-assert $S "Sessions" 20 >/dev/null; sleep 0.4; $T/tui-send $S --keys Escape; sleep 0.4
  $T/tui-send $S "/new"; sleep 0.3; $T/tui-send $S --keys Enter
  $T/tui-assert $S "ready" 20 >/dev/null; sleep 1
  $T/tui-send $S "synthetic question from $s"; sleep 0.2; $T/tui-send $S --keys Enter
  $T/tui-assert $S -E "esc to interrupt|Working|[0-9]s" 10 >/dev/null; sleep 0.5
  $T/tui-capture $S > $out/client-$s-turn-running.txt; $T/tui-capture $S -e > $out/client-$s-turn-running.ansi
  if [ $s = a ]; then $T/tui-send $S --keys C-d; sleep 1; $T/tui-capture $S > $out/client-a-detached.txt; $T/tui-stop $S >/dev/null; fi
done
(cd $D/project; timeout 30 $B/nori --agent mock-model host ls </dev/null > $out/host-ls-during.txt 2>&1)
sleep 8
(cd $D/project; timeout 30 $B/nori --agent mock-model host ls </dev/null > $out/host-ls.txt 2>&1)
S=p856-$label-b; $T/tui-capture $S > $out/client-b.txt; $T/tui-capture $S -e > $out/client-b.ansi
sleep 1
(cd $D/project; timeout 30 $B/nori --agent mock-model host stop </dev/null >/dev/null 2>&1)
sleep 1
for s in a b; do $T/tui-stop p856-$label-$s >/dev/null; done
sed "s#$P#<tmp>#g" $P/hooks.log > $out/hooks.log
sed -i "s#$P#<tmp>#g" $out/host-ls*.txt
