// Feed screen's emitted title (lead byte + body) into @xterm/headless 5.5.0 and report title vs grid.
import { createRequire } from 'node:module';
const { Terminal } = createRequire(import.meta.url)(process.env.XTERM_HEADLESS || '@xterm/headless');
const BODY = 'Synth Agent · harbor-ledger · Synthetic flake hunt';
for (const b of [0x0b, 0x19, 0x39, 0x38, 0x3c, 0x34, 0x26, 0x27, 0x07, 0x0f]) {
  const t = new Terminal({ cols: 100, rows: 5, allowProposedApi: true }); let title = null;
  t.onTitleChange((x) => (title = x));
  t.write('〉draft');
  await new Promise((r) => t.write(`\x1b]2;${String.fromCharCode(b)} ${BODY}\x1b\\`, r));
  console.log(`0x${b.toString(16).padStart(2, '0')} title=${JSON.stringify(title)} row0=${JSON.stringify(t.buffer.active.getLine(0).translateToString(true))}`);
}
