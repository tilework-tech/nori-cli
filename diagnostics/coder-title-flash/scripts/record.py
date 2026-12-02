"""Run a command in a real PTY, drive a synthetic nori turn, record output chunks.

usage: python3 -I record.py OUT.jsonl COLS ROWS -- CMD...
Each line of OUT.jsonl is {"t": seconds, "b64": chunk} in arrival order.
"""
import base64, json, os, pty, select, sys, time, fcntl, termios, struct, re

out_path, cols, rows = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
cmd = sys.argv[sys.argv.index('--') + 1:]
pid, fd = pty.fork()
if pid == 0:
    os.execvp(cmd[0], cmd)
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack('HHHH', rows, cols, 0, 0))
t0 = time.monotonic(); log = open(out_path, 'w'); seen = b''

def answer_queries(data):
    # Minimal terminal replies so nori does not wait on its startup probes.
    if b'\x1b[6n' in data: os.write(fd, b'\x1b[1;1R')
    if b'\x1b[c' in data: os.write(fd, b'\x1b[?62;22c')
    if b'\x1b]11;?' in data: os.write(fd, b'\x1b]11;rgb:1414/1414/1414\x1b\\')
    if b'\x1b]10;?' in data: os.write(fd, b'\x1b]10;rgb:e0e0/e0e0/e0e0\x1b\\')
    if b'\x1b[?u' in data: pass

def pump(seconds):
    global seen
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        r, _, _ = select.select([fd], [], [], 0.02)
        if not r: continue
        try: data = os.read(fd, 65536)
        except OSError: return False
        if not data: return False
        log.write(json.dumps({'t': round(time.monotonic() - t0, 4), 'b64': base64.b64encode(data).decode()}) + '\n')
        seen += data; answer_queries(data)
    return True

def typ(s, gap=0.03):
    for ch in s:
        os.write(fd, ch.encode()); pump(gap)

pump(4.0)                       # startup
typ('find the flaky checkout test'); pump(0.3); os.write(fd, b'\r')
pump(1.2)                       # turn running, title spinner animating
typ('draft: next keep typing here', 0.08)
pump(float(os.environ.get('REC_TAIL', '6')))
os.write(fd, b'\x03'); pump(0.5); os.write(fd, b'\x03'); pump(1.0)
log.close()
