#!/usr/bin/env bash
set -euo pipefail
broker=$(realpath "$1")
scratch=$(mktemp -d "$PWD/adopt.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
mkdir -p home test/features/acp-middleman
ln -s "$broker"/{node_modules,src,tsconfig.json} .
ln -s "$broker/test/fixtures" test/fixtures
file=test/features/acp-middleman/adopt.test.ts
# Reuse the complete broker replacement and duplicate terminal response scenario.
python3 - "$broker/test/features/acp-middleman/proxy.test.ts" "$file" <<'PY'
import sys
s=open(sys.argv[1]).read()
s=s.replace("adoptedPrompt: {","workerSupportsMcpOverAcp: true, transcriptId: args.sessionId, adoptedPrompt: {",1)
start=s.index("test('a replacement middleman adopts")
end=s.index("test('an adopted agent error",start)
t=s[start:end].replace("await load({ ...observer, sessionId });","""
  const attach=()=>observer.connection.agent.request('session/load',{sessionId,cwd:'/client/machine',mcpServers:[{type:'acp',name:'added',serverId:'new-server'}]}).then(()=> 'accepted',e=>'error '+e.code)
  const busy=await attach()
  if(busy!=='accepted') await load({ ...observer, sessionId });
""").replace("expect(releases).toEqual([]);","""
  const idle=await attach()
  process.stdout.write(JSON.stringify({busy,idle,upstreamMethods:adoptionWire!.sent.map(m=>m.method),originalPrompts:upstreams.get(sessionId)!.prompts.length,terminalEvents:(await readEvents()).filter(event=>event.t==='turn.end').length})+'\\n')
  expect(idle!=='accepted'||adoptionWire!.sent.some(m=>['session/resume','session/load'].includes(m.method))).toBe(true)
  expect(busy).not.toBe('accepted')
""")
open(sys.argv[2],"w").write(s[:start]+t+s[end:])
PY
env -i HOME="$scratch/home" PATH="$PATH" NORI_ORG=local bun test --max-concurrency 1 "./$file" -t 'a replacement middleman adopts'
