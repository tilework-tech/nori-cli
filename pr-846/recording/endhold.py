"""endhold.py NEW_GIF [BASE_GIF]: the final frame must show for >= 5 s; with
BASE_GIF, every earlier frame must match it in pixels and duration."""
import sys
from PIL import Image, ImageChops

def frames(p):
    im = Image.open(p)
    out = []
    for i in range(im.n_frames):
        im.seek(i)
        out.append((im.convert("RGB"), im.info["duration"]))
    return out

new = frames(sys.argv[1])
ok = new[-1][1] >= 5000
print(f"{len(new)} frames, {sum(d for _, d in new)} ms, end hold {new[-1][1]} ms")
if len(sys.argv) > 2:
    base = frames(sys.argv[2])
    same = len(base) == len(new) and all(
        db == dn and ImageChops.difference(fb, fn).getbbox() is None
        for (fb, db), (fn, dn) in zip(base[:-1], new[:-1]))
    same = same and ImageChops.difference(base[-1][0], new[-1][0]).getbbox() is None
    print("earlier frames and final image identical to base:", same)
    ok = ok and same
sys.exit(0 if ok else 1)
