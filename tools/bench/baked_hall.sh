#!/usr/bin/env bash
# Copyright 2026 The Platypus Authors
# SPDX-License-Identifier: Apache-2.0
#
# Builds examples/baked-hall and runs its benchmark at 720p and 4K with the release host, printing
# the summary tables (see examples/baked-hall/README.md). Run from the repository root:
#   bash tools/bench/baked_hall.sh [label]
set -e
export PATH="$HOME/.cargo/bin:$PATH"
label="${1:-run}"
(cd tools && cargo run -q -p platypus_build -- build ../examples/baked-hall >/dev/null)
mkdir -p tests/output
for size in 1280x720 3840x2160; do
  out="tests/output/baked-hall-$label-$size.json"
  ./build/release/platypus-app.exe examples/baked-hall --bench \
    --bench-input tools/bench/inputs/baked-hall.json --bench-out "$out" \
    --fixed-dt 0.016666667 --size "$size" >/dev/null 2>&1
  echo "== $label $size"
  python -I tools/bench/baked_hall_summary.py "$out"
done
