"""Re-encode a GIF with one global palette and no dithering.

Colours are ranked by how many pixels use them across all frames. A colour
within a few RGB steps of a more common one is dropped, so encoder noise such
as (46, 49, 54) inside the (46, 49, 55) composer fill snaps back to the fill.
Identical consecutive frames are merged.
"""

import sys
from collections import Counter

import numpy as np
from PIL import Image, ImageChops

src, dst = sys.argv[1], sys.argv[2]
im = Image.open(src)
frames, durations = [], []
for i in range(im.n_frames):
    im.seek(i)
    frames.append(im.convert("RGB"))
    durations.append(im.info["duration"])

counts = Counter()
for f in frames:
    counts.update(f.get_flattened_data() if hasattr(f, "get_flattened_data") else f.getdata())

chosen = []
for colour, _ in counts.most_common():
    if all(sum((a - b) ** 2 for a, b in zip(colour, c)) > 12 for c in chosen):
        chosen.append(colour)
    if len(chosen) == 256:
        break

pal_img = Image.new("P", (1, 1))
flat = [v for c in chosen for v in c]
PALETTE = bytes(flat + flat[:3] * (256 - len(chosen)))
pal_img.putpalette(PALETTE)

chosen_arr = np.array(chosen, dtype=np.int32)
nearest = {}


def to_index(frame):
    a = np.asarray(frame, dtype=np.int32)
    keys = (a[..., 0] << 16) | (a[..., 1] << 8) | a[..., 2]
    uniq, inverse = np.unique(keys, return_inverse=True)
    lut = np.empty(len(uniq), dtype=np.uint8)
    for n, k in enumerate(uniq.tolist()):
        if k not in nearest:
            rgb = np.array([k >> 16, (k >> 8) & 255, k & 255])
            nearest[k] = int(((chosen_arr - rgb) ** 2).sum(1).argmin())
        lut[n] = nearest[k]
    img = Image.fromarray(lut[inverse].reshape(keys.shape), "P")
    img.putpalette(PALETTE)
    return img


out, out_d = [], []
for f, d in zip(frames, durations):
    q = to_index(f)
    if out and ImageChops.difference(q, out[-1]).getbbox() is None:
        out_d[-1] += d
        continue
    out.append(q)
    out_d.append(d)

out[0].save(dst, save_all=True, append_images=out[1:], duration=out_d, loop=0,
            optimize=False, disposal=1, palette=PALETTE)
print(f"{len(chosen)} colours, {len(out)} frames, {sum(out_d)} ms")
