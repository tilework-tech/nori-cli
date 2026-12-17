#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
tmp=$(mktemp -d "$PWD/fresh.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
# Extend the replacement-broker fixture. Model an adopted bridge reporting
# alpha, an observer asking for beta, release and a fresh load of beta.
python3 - "$here/../independent-retest-a28d154a/adoption.sh" "$tmp/check.sh" <<'PY'
import sys
s=open(sys.argv[1]).read()
i=s.index("  const attach=")
j=s.index("  const busy=",i)
s=s[:i]+"""  const attach=(peer=observer)=>peer.connection.agent.request('session/load',{
    sessionId,cwd:'/fixture',mcpServers:[{type:'acp',name:'beta',serverId:'new-id'}]
  }).then(()=> 'accepted',e=>'error '+e.code+' '+e.message)
"""+s[j:]
i=s.index("  process.stdout.write")
j=s.index('\n""")',i)
s=s[:i]+r"""  expect(busy).toContain('error -32603')
  expect(idle).toContain('error -32603')
  expect(adoptionWire!.sent).toEqual([])
  await observer.connection.agent.request('session/close',{sessionId})
  expect(releases).toContain(sessionId)
  recoverOnLoad=false
  const fresh=await attach(await connect({clientId:'fresh'}))
  process.stdout.write(JSON.stringify({previous:'alpha',requested:'beta',busy,idle,released:releases.includes(sessionId),fresh,loaded,freshConnects,terminalEvents:(await readEvents()).filter(event=>event.t==='turn.end').length})+'\\n')
  expect(fresh).toBe('accepted')
  expect(loaded).toEqual(['beta'])
  expect(freshConnects).toBe(1)
"""+s[j:]
i=s.index('open(sys.argv[2]')
s=s[:i]+'''s=s[:start]+t+s[end:]
s="""const loaded:string[]=[]; let freshConnects=0;
const report=(id:string)=>['nori-mcp-'+new Bun.CryptoHasher('sha256')
  .update([id,'alice-uid','alpha'].join(String.fromCharCode(0))).digest('hex').slice(0,32)];
"""+s
s=s.replace("adoptedPrompt: {","workerMcpRoutes: report(args.sessionId), adoptedPrompt: {",1)
s=s.replace("label: 'middleman-test',","label: 'middleman-test', transcriptId:args.sessionId, workerSupportsMcpOverAcp:true,",1)
s=s.replace("    await upstream.acp.initialize();","""    await upstream.acp.initialize();
    if (args.intent === 'load') await upstream.acp.sessionLoad({sessionId:'native-'+args.sessionId});
""",1)
s=s.replace("    const application = agent({ name: 'scripted-upstream' })","""    const application = agent({ name: 'scripted-upstream' })
      .onRequest('session/load', async ({params})=>{
        for (const server of params.mcpServers) {
          loaded.push(server.name)
          await upstream.connection.client.request('mcp/connect',{serverId:server.serverId})
          freshConnects++
        }
        return {}
      })""",1)
'''+s[i:].replace("s[:start]+t+s[end:]","s")
open(sys.argv[2],"w").write(s)
PY
bash "$tmp/check.sh" "$1"
