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
  sed 's/opens a fresh MCP session when the broker no longer knows the link, without repeating the call/holds a call until the configured deadline, ignores a late reply and continues/' >"$file"
cat >>"$file" <<'CASE'
    const startWait = Date.now();
    await waitFor(()=>expect(shimOutput(dir).some(r=>r.id===2)).toBe(true));
    const elapsed = Date.now()-startWait;
    send({jsonrpc:"2.0",id:lost.id,result:{content:[{type:"text",text:"late"}]}});
    await Bun.sleep(150);
    const replies=shimOutput(dir).filter(r=>r.id===2);
    const copies=frames(messages).filter(f=>f.params?.method==="tools/call").length;
    send("mcp:call");
    const fresh=await nextFrame(messages,f=>f.params?.method==="tools/call" && f.id!==lost.id);
    send({jsonrpc:"2.0",id:fresh.id,result:{content:[{type:"text",text:"fresh"}]}});
    await waitFor(()=>expect(shimOutput(dir).filter(r=>r.id===2)).toHaveLength(2));
    const followUp=shimOutput(dir).filter(r=>r.id===2)[1].result.content[0].text;
    process.stdout.write(JSON.stringify({configuredMs:450,elapsedSinceObservedMs:elapsed,errors:replies.map(r=>r.error?.code),copiesBeforeNextCall:copies,followUp})+"\n");
    expect(replies.map(r=>r.error?.code)).toEqual([-32000]);
    expect(copies).toBe(1);
    expect(followUp).toBe("fresh");
  });
});
CASE
env -i HOME="$scratch/home" PATH="$PATH" NORI_ORG=local NORI_ACP_MCP_CALL_TIMEOUT_MS=450 bun test --max-concurrency 1 "./$file" -t 'holds a call'
