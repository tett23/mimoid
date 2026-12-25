#!/usr/bin/env bash
# speed.sh <suspend_probe>: size, and time of 5 runs, of each program on the stack of the host and
# with frames on the heap at limits of 100, 30 and 1. Every output is compared with GHC 9.10.3.
set -uo pipefail
cd "$(dirname "$0")"
o=$(mktemp -d "${TMPDIR:-/tmp}/a2.XXXXXX"); status=0
echo "| program | mode | bytes | runs in ms | median ms |"
echo "| --- | --- | --- | --- | --- |"
for f in p/*.hs; do
  b=$(basename "$f" .hs)
  "$1" u "$o/$b" host,100,30,1 "$f" > "$o/sizes" || { echo "error: $b does not compile" >&2; cat "$o/sizes" >&2; status=1; continue; }
  # The modes take turns, so that a slow moment of the machine does not hit only one of them.
  for i in 1 2 3 4 5; do for m in host 100 30 1; do
    js=run.mjs; [ "$m" = host ] && js=big.mjs
    timeout 120 node "$js" "$o/$b.$m.wasm" > "$o/out" 2> "$o/err"
    if ! grep -v '^= ' "$o/out" | cmp -s - "g/$b.out"; then
      echo "error: $b $m run $i differs from GHC: $(head -c 300 "$o/out") $(head -c 300 "$o/err")" >&2; status=1
      echo - >> "$o/$b.$m.ms"
    else tail -1 "$o/err" | cut -d' ' -f1 >> "$o/$b.$m.ms"; fi
  done; done
  for m in host 100 30 1; do
    echo "| $b | $m | $(awk -v m="$m" '$1==m{print $2}' "$o/sizes") | $(tr '\n' ' ' < "$o/$b.$m.ms")| $(sort -n "$o/$b.$m.ms" | sed -n 3p) |"
  done
done
exit "$status"
