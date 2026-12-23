#!/bin/sh
# Compares two compilers: sh run.sh <before> <after> <directory for the outputs>
# Prints: program target version output user_ms peak_bytes instructions
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
before=$1 after=$2 out=$3
mkdir -p "$out"
gcd() { sed "s/TIMES/$2/; s/THREES/$3/; s/SEVENS/$4/" "$here/gcd.kk" > "$out/$1.kk"; }
gcd gcd8 40 323 182
gcd gcd64 40 2584 1459
gcd gcd128 10 5168 2918
both='small mul2 mul31 divshow20'
for p in $both; do cp "$here/$p.kk" "$out/"; done
both="$both gcd8"
for t in aarch64-apple-darwin wasm32-unknown-unknown; do
  for p in $both; do "$before" "$out/$p.kk" -o "$out/$p.$t.before" --target $t; done
  for p in $both gcd64 gcd128; do "$after" "$out/$p.kk" -o "$out/$p.$t.after" --target $t; done
done
for _ in 1 2 3 4 5 6 7; do
  for p in $both gcd64 gcd128; do
    for v in before after; do
      f=$out/$p.aarch64-apple-darwin.$v
      [ -f "$f" ] || continue
      /usr/bin/time -l "$f" 2>&1 | awk -v k="$p native $v" '
        NR == 1 { o = $1 } / real / { u = $3 * 1000 }
        /maximum resident/ { m = $1 } /instructions retired/ { n = $1 }
        END { print k, o, u, m, n }'
      node "$here/run.mjs" "$out/$p.wasm32-unknown-unknown.$v" | awk -v k="$p wasm $v" '
        NR == 1 { o = $1 } /user_ms/ { print k, o, $2, $4, "-" }'
    done
  done
done
