#!/bin/sh
# Writes the outputs of GHC -O0 for the programs of ADR 0291: sh ghc.sh <ghc>.
set -eu
cd "$(dirname "$0")"
out=$(mktemp -d "${TMPDIR:-/tmp}/trace.XXXXXX")
trap 'rm -rf "$out"' EXIT
for source in *.hs; do
  name=${source%.hs}
  "$1" -v0 -O0 -XGHC2021 -outputdir "$out/$name" -o "$out/$name.exe" "$source"
  "$out/$name.exe" > "$name.out" 2> "$name.err"
done
