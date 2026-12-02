import http from 'node:http'; import fs from 'node:fs'; import path from 'node:path';
const here = path.dirname(new URL(import.meta.url).pathname);
const roots = { '/x/': process.env.XTERM_MODULES || 'node_modules/', '/runs/': (process.env.WORK || '/tmp/coder-title-work') + '/runs/', '/': path.join(here, 'web/') };
http.createServer((q, s) => {
  const u = decodeURIComponent(q.url.split('?')[0]);
  const k = Object.keys(roots).find((p) => u.startsWith(p));
  let f = path.join(roots[k], u.slice(k.length) || 'index.html');
  fs.readFile(f, (e, d) => { if (e) { s.writeHead(404); return s.end(); }
    s.writeHead(200, { 'content-type': f.endsWith('.html') ? 'text/html' : f.endsWith('.css') ? 'text/css' : f.endsWith('.js') ? 'text/javascript' : 'text/plain', 'cache-control': 'no-store' }); s.end(d); });
}).listen(4173, '127.0.0.1');
