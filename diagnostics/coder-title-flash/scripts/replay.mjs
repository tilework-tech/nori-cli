// Replay a recorded PTY stream through @xterm/headless 5.5.0 (the parser/buffer
// core of @xterm/xterm 5.5.0 that Coder's web terminal pins), one recorded
// chunk per write, and report where nori's title text shows up.
// usage: node replay.mjs RUN.jsonl [cols rows]
import fs from 'node:fs';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { Terminal } = require(process.env.XTERM_HEADLESS || '@xterm/headless');
const [file, cols = 100, rows = 30] = process.argv.slice(2);
const chunks = fs.readFileSync(file, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
const term = new Terminal({ cols: +cols, rows: +rows, allowProposedApi: true, scrollback: 0 });
const titles = []; term.onTitleChange((t) => titles.push(t));
const NEEDLES = ['Synth Agent ·', 'harbor-ledger ·', '· Synthetic flake'];
const write = (d) => new Promise((r) => term.write(d, r));
const screen = () => { const b = term.buffer.active, out = [];
  for (let y = 0; y < term.rows; y++) out.push(b.getLine(b.viewportY + y).translateToString(true)); return out; };
const hits = []; let composer = null; const spans = []; let open = null;
for (const c of chunks) {
  await write(Buffer.from(c.b64, 'base64'));
  const s = screen();
  s.forEach((line, y) => { if (NEEDLES.some((n) => line.includes(n))) hits.push({ t: c.t, row: y, line: line.trimEnd() }); });
  // Composer rows start with the 〉 prompt; tmux's own status bar (last row) is excluded.
  const any = s.some((l) => l.includes('〉') && NEEDLES.some((n) => l.includes(n)));
  if (any && !open) open = c.t; if (!any && open !== null) { spans.push(+(c.t - open).toFixed(4)); open = null; }
  const d = s.findIndex((l) => l.includes('draft:')); if (d >= 0) composer = { row: d, line: s[d].trimEnd() };
}
const spin = titles.filter((t) => /^[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏] /.test(t)).length;
console.log(JSON.stringify({ file, chunks: chunks.length, titleChanges: titles.length, spinnerTitles: spin,
  lastTitles: [...new Set(titles)].slice(-3), gridHitsWithTitleText: hits.length, hitRows: [...new Set(hits.map((h) => h.row))], flashes: spans.length + (open !== null ? 1 : 0), flashMs: spans.map((x) => Math.round(x * 1000)), stuckAtEnd: open !== null,
  firstHits: hits.slice(0, 4), lastComposer: composer }, null, 1));
