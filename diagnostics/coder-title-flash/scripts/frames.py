"""Send each exact nori title frame through GNU screen (Coder config) and show what screen emits."""
import os, pty, select, sys, time, re, json
screen, conf = sys.argv[1], sys.argv[2]
FRAMES = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"]
BODY = "Synth Agent · harbor-ledger · Synthetic flake hunt"
prog = ";".join(f"printf '\\033]0;{f} {BODY}\\033\\\\'; sleep 0.3" for f in FRAMES) + "; sleep 0.3"
pid, fd = pty.fork()
if pid == 0:
    os.execvp(screen, [screen, "-S", f"frames{os.getpid()}", "-UxRRqc", conf, "sh", "-c", prog])
buf = b""; end = time.time() + 6
while time.time() < end:
    r, _, _ = select.select([fd], [], [], 0.05)
    if r:
        try: d = os.read(fd, 65536)
        except OSError: break
        if not d: break
        buf += d
out = []
for f in FRAMES:
    sent = f"\x1b]0;{f} {BODY}\x1b\\".encode()
    cp = ord(f)
    m = re.search(rb"\x1b\][02];(.) " + re.escape(BODY.encode()), buf, re.S) if False else None
    out.append({"frame": f, "codepoint": f"U+{cp:04X}", "low_byte": f"0x{cp & 0xff:02x}",
                "sent": sent.hex(" ")[:30] + "…"})
emitted = re.findall(rb"\x1b\][02];(.) Synth", buf, re.S)
for o, e in zip(out, emitted):
    o["screen_emits_lead_byte"] = f"0x{e[0]:02x}"
    o["effect_in_xterm_js"] = "BEL ends OSC; rest of title printed at cursor" if e == b"\x07" else (
        "C0 control ignored inside OSC; title loses spinner" if e[0] < 0x20 else f"spinner shown as {e.decode()!r}")
print(json.dumps(out, ensure_ascii=False, indent=1))
