// Synthetic ACP agent: names the session, then streams text for ~DUR ms per prompt.
import readline from 'node:readline';
const DUR = +(process.env.SYNTH_TURN_MS || 6000);
const send = (m) => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n');
const upd = (sessionId, update) => send({ method: 'session/update', params: { sessionId, update } });
const rl = readline.createInterface({ input: process.stdin });
rl.on('line', async (line) => {
  let msg; try { msg = JSON.parse(line); } catch { return; }
  if (msg.id === undefined || !msg.method) return;
  const p = msg.params || {};
  switch (msg.method) {
    case 'initialize':
      return send({ id: msg.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: false }, authMethods: [] } });
    case 'session/new':
      return send({ id: msg.id, result: { sessionId: 'synthetic-session-1' } });
    case 'session/prompt': {
      const sid = p.sessionId;
      upd(sid, { sessionUpdate: 'session_info_update', title: 'Synthetic flake hunt' });
      const end = Date.now() + DUR; let i = 0;
      while (Date.now() < end) {
        upd(sid, { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: `line ${i++} of synthetic output while the turn is active.\n` } });
        await new Promise((r) => setTimeout(r, 40));
      }
      return send({ id: msg.id, result: { stopReason: 'end_turn' } });
    }
    default:
      return send({ id: msg.id, error: { code: -32601, message: 'not supported' } });
  }
});
