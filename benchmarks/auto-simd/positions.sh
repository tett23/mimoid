#!/bin/sh
# Compare loops that run.sh has built at every position of the code in a cache line, on x86_64 Linux.
#
# Usage: positions.sh <output directory of run.sh> <name>:<n>...
#
# run.sh moves the code in steps of 16 bytes, so a loop can miss the positions where it is fast.
# This script moves it one byte at a time. Every round measures the three builds of a loop one after
# another. Writes each time to positions.txt with the offset of the scalar loop in its cache line,
# and prints a Markdown table of the least CPU time in ns per call. "aligned" is the time when the
# scalar loop of the build starts a cache line.
# The compiler puts the scalar loop behind a vector loop there. This script drops that alignment, so
# that "aligned head" is what users get and the other columns compare equal positions.
# ROUNDS (default 3) is the number of times each position is measured.
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
out=$(CDPATH='' cd -- "$1" && pwd)
shift
mkdir -p "$out/positions"

# Prints the offset of the last loop of a function: the highest target of a backward jump.
loop_offset() {
  objdump -d --no-show-raw-insn "$1" | awk -v start="<$2>:" '
    # The addresses are hexadecimal and the awk of the runner may lack strtonum.
    function hex(s,  i, v) {
      v = 0
      for (i = 1; i <= length(s); i++) v = v * 16 + index("0123456789abcdef", substr(s, i, 1)) - 1
      return v
    }
    / <.*>:$/ { inside = $2 == start; next }
    inside && $2 ~ /^j/ {
      at = $1
      sub(":", "", at)
      to = $3
      sub("^0x", "", to)
      if (hex(to) < hex(at) && hex(to) > most) most = hex(to)
    }
    END { if (most == "") exit 1; print most }
  '
}

for build in base/simd head/simd head/scalar; do
  flat=$(echo "$build" | tr / -)
  objcopy --set-section-alignment .text=1 "$out/$build.o" "$out/positions/$flat.o"
done
position=0
while [ "$position" -lt 64 ]; do
  printf '.text\n.p2align 6\n.space %d\n' "$((64 + position))" > "$out/positions/shift.s"
  cc -c -o "$out/positions/shift.o" "$out/positions/shift.s"
  for flat in base-simd head-simd head-scalar; do
    cc -O2 -Wall -Wextra -I "$out/${flat%-*}" -o "$out/positions/$flat-$position" \
      "$out/positions/shift.o" "$out/positions/$flat.o" "$here/driver.c"
  done
  position=$((position + 1))
done

results=$out/positions.txt
: > "$results"
for pair in "$@"; do
  name=${pair%:*}
  n=${pair#*:}
  case $name in
    # This one calls two loops of other names. The offset is that of the first.
    b_a_rec) loop=mimoid_map_add ;;
    *) loop=mimoid_f_${name#b_} ;;
  esac
  for flat in base-simd head-simd head-scalar; do
    loop_offset "$out/positions/$flat-0" "$loop" > "$out/positions/$flat.offset"
  done
  round=0
  while [ "$round" -lt "${ROUNDS:-3}" ]; do
    position=0
    while [ "$position" -lt 64 ]; do
      for flat in base-simd head-simd head-scalar; do
        measured=$("$out/positions/$flat-$position" "$name" "$n" 5) || measured="failed 1e9"
        offset=$((($(cat "$out/positions/$flat.offset") + position) % 64))
        echo "$name $n $flat $measured $offset" >> "$results"
      done
      position=$((position + 1))
    done
    round=$((round + 1))
  done
  echo "$(date -u +%T) $name $n" >&2
done

awk '
  {
    key = $1 " " $2
    if (!(key in seen)) { seen[key] = 1; order[++count] = key }
    id = key " " $3
    value[id] = $4
    if (!(id in least) || $5 < least[id]) least[id] = $5
    at = id " " $6
    if (!(at in best) || $5 < best[at]) best[at] = $5
  }
  function median(id,  i, j, t, v) {
    for (i = 0; i < 64; i++) v[i] = best[id " " i]
    for (i = 1; i < 64; i++) {
      t = v[i]
      for (j = i - 1; j >= 0 && v[j] > t; j--) v[j + 1] = v[j]
      v[j + 1] = t
    }
    return (v[31] + v[32]) / 2
  }
  END {
    print "| loop | n | base | head | scalar | head / base | head / scalar | median head / scalar | aligned head | aligned scalar | values |"
    print "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"
    for (i = 1; i <= count; i++) {
      key = order[i]
      split(key, part, " ")
      b = key " base-simd"; h = key " head-simd"; s = key " head-scalar"
      note = "same"
      if (value[b] != value[s]) note = "base is wrong"
      if (value[h] != value[s] || value[h] == "failed") { note = "HEAD IS WRONG"; bad = 1 }
      printf "| %s | %s | %.4f | %.4f | %.4f | %.3f | %.3f | %.3f | %.4f | %.4f | %s |\n", part[1], part[2], \
        least[b], least[h], least[s], least[h] / least[b], least[h] / least[s], \
        median(h) / median(s), best[h " 0"], best[s " 0"], note
    }
    exit bad
  }
' "$results"
