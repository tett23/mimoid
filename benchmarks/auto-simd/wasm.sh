#!/bin/sh
# Compare and judge the Wasm builds that run.sh has left in a directory.
#
# Usage: wasm.sh <output directory of run.sh> <suffix>
#
# <suffix> is "" for wasm32-unknown-unknown and "-wasip1" for wasm32-wasip1. Prints the table of
# wasm.mjs, times every loop over a limit again with ROUNDS=400, and fails when one stays over.
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
out=$(CDPATH='' cd -- "$1" && pwd)
suffix=$2

compare() {
  node --no-liftoff --no-wasm-tier-up "$here/wasm.mjs" \
    "$out/base/simd$suffix.wasm" "$out/head/simd$suffix.wasm" "$out/head/scalar$suffix.wasm" \
    "$out/head/names" 2>> "$out/wasm$suffix.txt"
}

: > "$out/wasm$suffix.txt"
compare > "$out/wasm$suffix.md"
cat "$out/wasm$suffix.md"
echo
if sh "$here/judge.sh" "$out/wasm$suffix.md" > "$out/over$suffix.txt"; then
  cat "$out/over$suffix.txt"
  exit
fi
cat "$out/over$suffix.txt"
echo
sed -n 's/^\([a-z0-9_]*\), n = \([0-9]*\):.*/\1 \2/p' "$out/over$suffix.txt" | sort -u > "$out/again$suffix.txt"
while read -r name n; do
  LOOPS=$name SIZES=$n ROUNDS=400 compare
done < "$out/again$suffix.txt" > "$out/again$suffix.md"
cat "$out/again$suffix.md"
echo
sh "$here/judge.sh" "$out/again$suffix.md"
