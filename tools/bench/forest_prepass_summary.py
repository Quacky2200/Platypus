# Copyright 2026 The Platypus Authors
# SPDX-License-Identifier: Apache-2.0

"""Summarise tools/bench/forest_prepass.sh output: mean of each segment's median / p99 / max per mode."""
import json, sys, glob, os, re
from collections import defaultdict

rows = defaultdict(list)
for path in sorted(glob.glob(os.path.join(sys.argv[1], "*.json"))):
    m = re.match(r"(\d+x\d+)-prepass(\d)-", os.path.basename(path))
    if not m:
        continue
    data = json.load(open(path))
    for seg in data["segments"]:
        rows[(m[1], seg["name"], m[2])].append(
            (seg["medianMs"], seg["p99Ms"], seg.get("maxMs", 0.0))
        )

print(f"{'size':10} {'segment':28} {'pre':3} {'median':>7} {'p99':>7} {'max':>7}")
for (size, name, mode), v in sorted(rows.items()):
    n = len(v)
    print(
        f"{size:10} {name:28} {mode:3} {sum(x[0] for x in v)/n:7.2f} "
        f"{sum(x[1] for x in v)/n:7.2f} {sum(x[2] for x in v)/n:7.2f}"
    )
