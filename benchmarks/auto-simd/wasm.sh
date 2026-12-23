#!/bin/sh
# Compare and judge the Wasm builds that run.sh has left in a directory.
#
# Usage: wasm.sh <output directory of run.sh> <suffix>
#
# <suffix> is "" for wasm32-unknown-unknown and "-wasip1" for wasm32-wasip1. Prints the table of
# wasm.mjs, times every loop over a limit again with ROUNDS=400, and fails when one stays over.
# Does so twice: with optimized code from the start, and as Node.js runs a module by default. V8
# decides differently in the two what to inline.
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
out=$(CDPATH='' cd -- "$1" && pwd)
suffix=$2
status=0

for mode in optimized default; do
  tag=$suffix-$mode
  flags=
  if [ "$mode" = optimized ]; then flags="--no-liftoff --no-wasm-tier-up"; fi

  compare() {
    # shellcheck disable=SC2086 # Two flags or none.
    node $flags "$here/wasm.mjs" \
      "$out/base/simd$suffix.wasm" "$out/head/simd$suffix.wasm" "$out/head/scalar$suffix.wasm" \
      "$out/head/names" 2>> "$out/wasm$tag.txt"
  }

  : > "$out/wasm$tag.txt"
  compare > "$out/wasm$tag.md"
  echo "### $mode"
  echo
  cat "$out/wasm$tag.md"
  echo
  if sh "$here/judge.sh" "$out/wasm$tag.md" > "$out/over$tag.txt"; then
    cat "$out/over$tag.txt"
    echo
    continue
  fi
  cat "$out/over$tag.txt"
  echo
  sed -n 's/^\([a-z0-9_]*\), n = \([0-9]*\):.*/\1 \2/p' "$out/over$tag.txt" | sort -u > "$out/again$tag.txt"
  while read -r name n; do
    LOOPS=$name SIZES=$n ROUNDS=400 compare
  done < "$out/again$tag.txt" > "$out/again$tag.md"
  cat "$out/again$tag.md"
  echo
  sh "$here/judge.sh" "$out/again$tag.md" || status=1
  echo
done
exit "$status"
