#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
tmp=$(mktemp -d "$PWD/route.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
# Exercise the original detached-turn fixture with a current bridge route report.
python3 - "$here/../independent-retest-a28d154a/adoption.sh" "$tmp/run.sh" <<'PY'
import sys
s=open(sys.argv[1]).read()
s=s.replace("workerSupportsMcpOverAcp: true,", "workerSupportsMcpOverAcp: true, workerMcpRoutes: reported(args.sessionId),")
i=s.index("  const attach=")
j=s.index("  if(busy",i)
s=s[:i]+"""  const attach=()=>observer.connection.agent.request('session/load',{
    sessionId,cwd:'/client/machine',
    mcpServers:declared.map(name=>({type:'acp',name,serverId:name}))
  }).then(()=> 'accepted',e=>'error '+e.code+' '+e.message)
  const busy=await attach()
"""+s[j:]
s=s.replace("{busy,idle,upstreamMethods","{mode,busy,idle,upstreamMethods")
s=s.replace("  expect(busy).not.toBe('accepted')","""  if(mode==='changed') {
    expect(busy).toContain('error -32603')
    expect(idle).toContain('error -32603')
  } else {
    expect([busy,idle]).toEqual(['accepted','accepted'])
  }""")
s=s.replace("  expect(idle!=='accepted'||adoptionWire!.sent.some(m=>['session/resume','session/load'].includes(m.method))).toBe(true)","")
s=s.replace('s[:start]+t+s[end:]', '''s[:start]+r"""
const mode = process.env.MODE;
const declared = mode === 'one' || mode === 'changed' ? ['alpha'] : ['alpha','beta'];
const reported = (sessionId:string) => {
  const names = mode === 'changed' ? [] : mode === 'reversed' ? [...declared].reverse() : declared;
  return names.map(name=>'nori-mcp-'+new Bun.CryptoHasher('sha256')
    .update([sessionId,'alice-uid',name].join(String.fromCharCode(0))).digest('hex').slice(0,32));
};
"""+t+s[end:]''')
s=s.replace('env -i HOME=', 'env -i MODE="$MODE" HOME=')
open(sys.argv[2],'w').write(s)
PY
rc=0
for mode in changed one same reversed; do
  MODE="$mode" bash "$tmp/run.sh" "$1" || rc=1
done
exit "$rc"
