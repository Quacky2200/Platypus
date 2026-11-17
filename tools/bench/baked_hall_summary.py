# Copyright 2026 The Platypus Authors
# SPDX-License-Identifier: Apache-2.0

"""Summarises a `platypus-app examples/baked-hall --bench` result: segments of the same name
(the benchmark runs each state twice, in an A B B A order to cancel drift) are averaged, and the
spread between the two is shown, so a difference smaller than the spread is not a result.

    python -I tools/bench/baked_hall_summary.py out.json
"""

import json
import sys


def main(path: str) -> None:
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    groups: dict[str, list[dict]] = {}
    for seg in data["segments"]:
        groups.setdefault(seg["name"], []).append(seg)
    print(f"{'state':<20}{'median ms':>10}{'fps':>8}{'p99 ms':>9}{'spread':>9}")
    for name, segs in groups.items():
        med = [s["medianMs"] for s in segs]
        mean_med = sum(med) / len(med)
        p99 = sum(s["p99Ms"] for s in segs) / len(segs)
        spread = (max(med) - min(med)) / mean_med * 100 if len(med) > 1 else 0.0
        print(f"{name:<20}{mean_med:>10.3f}{1000 / mean_med:>8.0f}{p99:>9.2f}{spread:>8.0f}%")


if __name__ == "__main__":
    main(sys.argv[1])
