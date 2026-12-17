#!/usr/bin/env bash
set -euo pipefail
broker=$(realpath "$1")
scratch=$(mktemp -d "$PWD/bridge-test.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
mkdir -p home test/fleet
ln -s "$broker"/{bootstrap,node_modules,src,tsconfig.json} .
file=test/fleet/disconnect.test.ts
# Reuse the bridge's real socket/shim fixture up to the first unanswered call.
sed '/^      id: lost.id,/,$d' "$broker/test/fleet/acp-bridge-mcp-over-acp.test.ts" | sed '$d' | sed '$d' |
  sed 's/opens a fresh MCP session when the broker no longer knows the link, without repeating the call/holds a call across a socket gap and fails it on broker replacement/' >"$file"
cat >>"$file" <<'CASE'
    const url = socket!.url;
    socket!.terminate()
    await Bun.sleep(500)
    const waiting = !shimOutput(dir).some(line=>line.id===2)
    const next:string[]=[]
    socket=new WebSocket(url)
    socket.on('message',data=>next.push(data.toString()))
    await waitFor(()=>expect(shimOutput(dir).some(line=>line.id===2)).toBe(true))
    await Bun.sleep(100)
    const responses=shimOutput(dir).filter(line=>line.id===2)
    const copies=frames([...messages,...next]).filter(f=>f.params?.method==='tools/call').length
    process.stdout.write(JSON.stringify({pendingAfter500ms:waiting,afterReplacement:responses.map(r=>r.error?.code),copies})+'\n')
    expect(responses).toHaveLength(1)
    expect(responses[0].error.code).toBe(-32000)
    expect(copies).toBe(1)
  })
})
CASE
env -i HOME="$scratch/home" PATH="$PATH" NORI_ORG=local bun test --max-concurrency 1 "./$file" -t 'holds a call'
