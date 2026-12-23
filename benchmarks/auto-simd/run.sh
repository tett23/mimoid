#!/bin/sh
# Compare the auto-vectorized loops of two checkouts on this machine.
#
# Usage: run.sh <base checkout> <output directory>
#
# Builds the generator of this directory against <base checkout> and against the checkout it is in,
# then alternates between the two. Prints a Markdown table of the least CPU time in ns per call.
# A run that crashes or takes over a minute counts as the value "failed". Fails when a vectorized
# loop of this checkout returns another value than its scalar form.
# ROUNDS (default 8, at least 4) is the number of alternations, SIZES (default "1 2 3 5 7 16 23 24 32
# 64 1000 100000") the lengths. judge.sh reads the table.
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
base=$(CDPATH='' cd -- "$1" && pwd)
mkdir -p "$2"
out=$(CDPATH='' cd -- "$2" && pwd)

mkdir -p "$out/base-gen/src"
cp "$here/src/main.rs" "$out/base-gen/src/"
cp "$here/Cargo.lock" "$out/base-gen/"
sed "s|path = \"../..\"|path = \"$base\"|" "$here/Cargo.toml" > "$out/base-gen/Cargo.toml"

build() {
  CARGO_TARGET_DIR="$out/target-$2" cargo build --release --manifest-path "$1/Cargo.toml"
  "$out/target-$2/release/auto-simd-bench" "$out/$2"
  sed 's/.*/X(&)/' "$out/$2/names" > "$out/$2/names.h"
  for tag in simd scalar; do
    for shift in $shifts; do
      cc -O2 -Wall -Wextra -I "$out/$2" -o "$out/$2/$tag-$shift" "$out/shift-$shift.o" \
        "$out/$2/$tag.o" "$here/driver.c"
    done
  done
}

# A loop whose code is the same in two builds can take a third longer in one of them, depending on
# where it lies in a cache line. Rounds therefore take turns at four positions of the code.
# Code with an aligned scalar loop on x86_64 stays at one position, while the scalar build gets the
# best of four. Judge a loop that seems slower with positions.sh.
shifts="0 16 32 48"
for shift in $shifts; do
  printf '.text\n.p2align 6\n.space %d\n' "$((64 + shift))" > "$out/shift.s"
  cc -c -o "$out/shift-$shift.o" "$out/shift.s"
done
build "$out/base-gen" base
build "$here" head

# Every other loop must be vectorized, or comparing it with its scalar form would say nothing.
if [ "$(tr '\n' ' ' < "$out/head/unvectorized")" != "b_i_sq b_i_sq_up " ]; then
  echo "unexpected scalar loops:" >&2
  cat "$out/head/unvectorized" >&2
  exit 1
fi

results=$out/results.txt
: > "$results"
for n in ${SIZES:-1 2 3 5 7 16 23 24 32 64 1000 100000}; do
  while read -r name; do
    round=0
    while [ "$round" -lt "${ROUNDS:-8}" ]; do
      shift=$((round % 4 * 16))
      for build in base/simd head/simd head/scalar; do
        measured=$("$out/$build-$shift" "$name" "$n" 5) || measured="failed 1e9"
        echo "$name $n $build $measured $shift" >> "$results"
      done
      round=$((round + 1))
    done
    echo "$(date -u +%T) $name $n" >&2
  done < "$out/head/names"
done

awk '
  {
    key = $1 " " $2
    if (!(key in seen)) { seen[key] = 1; order[++count] = key }
    id = key " " $3
    value[id] = $4
    if (!(id in least) || $5 < least[id]) least[id] = $5
    if (!(id in most) || $5 > most[id]) most[id] = $5
  }
  END {
    print "| loop | n | base | head | scalar | head / base | head / scalar | worst / best base | values |"
    print "| --- | --- | --- | --- | --- | --- | --- | --- | --- |"
    for (i = 1; i <= count; i++) {
      key = order[i]
      split(key, part, " ")
      b = key " base/simd"; h = key " head/simd"; s = key " head/scalar"
      note = "same"
      if (value[b] != value[s]) note = "base is wrong"
      if (value[h] != value[s] || value[h] == "failed") { note = "HEAD IS WRONG"; bad = 1 }
      printf "| %s | %s | %.4f | %.4f | %.4f | %.3f | %.3f | %.3f | %s |\n", part[1], part[2], \
        least[b], least[h], least[s], least[h] / least[b], least[h] / least[s], \
        most[b] / least[b], note
    }
    exit bad
  }
' "$results"
