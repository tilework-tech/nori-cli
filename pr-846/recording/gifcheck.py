"""Report GIF global/local colour tables, loop count and frame count."""
import sys
b = open(sys.argv[1], "rb").read()
assert b[:6] in (b"GIF87a", b"GIF89a")
flags = b[10]; pos = 13
gct = bool(flags & 0x80)
if gct: pos += 3 * 2 ** ((flags & 7) + 1)
frames = local = 0; loop = None
while pos < len(b):
    c = b[pos]
    if c == 0x3B: break
    if c == 0x21:
        label = b[pos + 1]; pos += 2
        start = pos
        while b[pos]: pos += b[pos] + 1
        if label == 0xFF and b[start + 1:start + 12] == b"NETSCAPE2.0":
            loop = int.from_bytes(b[start + 14:start + 16], "little")
        pos += 1
    elif c == 0x2C:
        frames += 1; f = b[pos + 9]; pos += 10
        if f & 0x80: local += 1; pos += 3 * 2 ** ((f & 7) + 1)
        pos += 1
        while b[pos]: pos += b[pos] + 1
        pos += 1
    else: raise SystemExit(f"bad block {c:#x} at {pos}")
print(f"global_table={gct} local_tables={local} frames={frames} loop={loop}")
