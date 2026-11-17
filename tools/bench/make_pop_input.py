# Copyright 2026 The Platypus Authors
# SPDX-License-Identifier: Apache-2.0

"""Writes a bench input of one-frame segments (see frame_diff.py): `python -I make_pop_input.py out.json [frames] [warmup]`,
optionally with keys pressed in the first segment: `--keys KeyX,KeyL`."""

import json
import sys

args = [a for a in sys.argv[1:] if not a.startswith("--")]
keys = []
if "--keys" in sys.argv:
    keys = sys.argv[sys.argv.index("--keys") + 1].split(",")
    args = [a for a in args if a != sys.argv[sys.argv.index("--keys") + 1]]
out = args[0]
frames = int(args[1]) if len(args) > 1 else 90
warmup = int(args[2]) if len(args) > 2 else 120
segments = []
for i in range(frames):
    seg = {"name": f"f{i:03d}", "warmup": warmup if i == 0 else 0, "frames": 1}
    if i == 0 and keys:
        seg["input"] = [{"frame": 2 * k, "kind": "key", "code": code, "hold": 1} for k, code in enumerate(keys)]
        seg["warmup"] = max(warmup, 2 * len(keys) + 4)
    segments.append(seg)
with open(out, "w") as f:
    json.dump({"warmup": 120, "segments": segments}, f)
