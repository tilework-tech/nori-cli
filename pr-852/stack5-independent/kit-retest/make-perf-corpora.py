#!/usr/bin/env python3
"""Write the synthetic perf corpora (B unclosed *, E pallet_count, F 4*6, G trailing-backslash run, A plain) to perf2/."""
import os
os.makedirs("perf2", exist_ok=True)
heads = {"B": "*an emphasis opener that never closes",
         "E": "The pallet_count field is updated nightly", "F": "Each crate holds 4*6 units"}
for n in (1000, 2000, 3000):
    for k, h in heads.items():
        open(f"perf2/{k}{n}.md", "w").write(h + "\n" + "".join(f"synthetic reply {i} about pallet counts\n" for i in range(n)) + "\nPERF-END\n")
    a = "Plain synthetic opener\n" if n == 3000 else ""  # as run: only A3000 has an opener line
    open(f"perf2/A{n}.md", "w").write(a + "".join(f"synthetic reply {i} about pallet counts\n" for i in range(n)) + "\nPERF-END\n")
    open(f"perf2/G{n}.md", "w").write("".join(f"synthetic reply {i} about pallet counts\\\n" for i in range(n)) + "last line\n\nPERF-END\n")
