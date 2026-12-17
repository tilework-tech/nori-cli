import json, html, sys
d = json.load(open(sys.argv[1]))
def esc(s): return html.escape(str(s))
def panel(label, sub, c):
    n = c['notices'][0]
    decl = ''.join(f"<li><code>{esc(x['type'])}</code> {esc(x['name'] or '(no name sent)')}</li>" for x in c['declared'])
    up = ', '.join(esc(x['name']) for x in c['installedUpstream'])
    res = esc(c['toolResult']['content'][0]['text'].split(':',1)[1])
    return f"""<section class=panel><h2>{esc(label)}</h2><p class=sub>{esc(sub)}</p>
<div class=decl><span class=k>Offered</span><ul>{decl}</ul><span class=k>Given to the harness</span> <code>{up}</code></div>
<div class=thread>
<div class="msg user">use the synthetic tool</div>
<div class=notice><div class=ni>i</div><div><div class=nt>{esc(n['title'])}</div><div class=nd>{esc(n['description'])}</div></div></div>
<div class=tool><span class=dot></span><b>synthetic_echo</b> · completed · {c['toolCalls']} call reached the client<div class=tr>{res}</div></div>
<div class=end>turn ended · <code>{esc(c['stopReason'])}</code></div>
</div></section>"""
out = f"""<!doctype html><meta charset=utf-8><style>
body{{margin:0;background:#161616;color:#f2f4f8;font:14px/1.45 Inter,system-ui,sans-serif;padding:28px}}
h1{{font-size:18px;margin:0 0 4px}} .lede{{color:#8a8f98;margin:0 0 20px}}
.wrap{{display:grid;grid-template-columns:1fr 1fr;gap:20px}}
.panel{{background:#1c1c1c;border:1px solid #393939;border-radius:10px;padding:18px}}
h2{{font-size:15px;margin:0}} .sub{{color:#8a8f98;margin:2px 0 12px;font-size:12px}}
.decl{{background:#262626;border-radius:8px;padding:10px 12px;font-size:12px;margin-bottom:14px}}
.decl ul{{margin:4px 0 8px;padding-left:18px}} .k{{color:#8a8f98}}
code{{font-family:'JetBrains Mono',ui-monospace,monospace;font-size:12px;color:#dde1e6}}
.thread{{display:flex;flex-direction:column;gap:10px}}
.msg.user{{align-self:flex-end;background:#393939;border-radius:10px;padding:8px 12px}}
.notice{{display:flex;gap:10px;border:1px solid #525252;border-radius:8px;padding:10px 12px;background:#262626}}
.ni{{flex:none;width:18px;height:18px;border-radius:50%;border:1px solid #8a8f98;color:#c1c7cd;font-size:11px;text-align:center;line-height:17px}}
.nt{{font-weight:600}} .nd{{color:#c1c7cd;font-size:13px;margin-top:2px}}
.tool{{border:1px solid #393939;border-radius:8px;padding:8px 12px;font-size:13px}}
.dot{{display:inline-block;width:8px;height:8px;border-radius:50%;background:#42be65;margin-right:6px}}
.tr{{font-family:ui-monospace,monospace;font-size:12px;color:#8a8f98;margin-top:4px}}
.end{{color:#8a8f98;font-size:12px}}
.foot{{color:#8a8f98;font-size:11px;margin-top:16px}}
</style>
<h1>Skipped tool servers: one notice, shared tool still works</h1>
<p class=lede>Forwarding on (<code>NORI_CLOUD_FORWARD_MCP=1</code>). Each panel is one synthetic supplier's first turn.</p>
<div class=wrap>{panel('Client that sends names', 'Plain labels are shown', d['named'])}{panel('Through Handroll', 'Names stay on the client; counts by kind', d['handroll'])}</div>
<p class=foot>Notice text, tool result and stop reason are the exact frames captured from the broker test fixture (synthetic data). The layout is a Nori illustration of how a client shows them, not a T3 Code screenshot.</p>"""
open(sys.argv[2],'w').write(out)
