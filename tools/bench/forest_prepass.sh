#!/bin/bash
# Copyright 2026 The Platypus Authors
# SPDX-License-Identifier: Apache-2.0
#
# Forest flight with the experimental depth pre-pass off and on, at two sizes, A B B A.
# Usage: tools/bench/forest_prepass.sh <out dir>
set -e
cd "$(dirname "$0")/../.."
out=${1:-/tmp/prepass}
mkdir -p "$out"
exe=build/release/platypus-app.exe
for size in 1280x720 1920x1080; do
  for mode in 0 1 1 0; do
    n=$(ls "$out" | wc -l)
    PLATYPUS_DEPTH_PREPASS=$mode $exe examples/forest-flight --bench \
      --bench-input tools/bench/inputs/forest-prepass.json \
      --bench-out "$out/$size-prepass$mode-$n.json" --fixed-dt 0.016666667 --size $size >/dev/null 2>&1
  done
done
ls "$out"
