#!/bin/sh
# Count the instructions per call of loops that run.sh has built, on Linux.
#
# Usage: count.sh <output directory of run.sh> <name>:<n>...
#
# Prints a Markdown table for each of callgrind, perf, and steps.c that works here. Counts do not
# depend on where the code lies, unlike times. Fails when none of them works.
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
out=$(CDPATH='' cd -- "$1" && pwd)
shift
cc -O2 -Wall -Wextra -o "$out/steps" "$here/steps.c"

# Prints the instructions of a whole run of the driver.
total() {
  tool=$1
  shift
  case $tool in
    callgrind)
      valgrind --tool=callgrind --callgrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
        awk '/Collected/ { print $NF }'
      ;;
    perf)
      perf stat -x, -e instructions:u "$@" 2>&1 >/dev/null |
        awk -F, '/instructions/ && $1 ~ /^[0-9]+$/ { print $1 }'
      ;;
    steps) setarch -R "$out/steps" "$@" 2>&1 >/dev/null ;;
  esac
}

# Prints the instructions of one call, or nothing. The start of the program cancels out.
per_call() {
  few=$(total "$1" "$2" "$3" "$4" count 500) || return 0
  many=$(total "$1" "$2" "$3" "$4" count 1500) || return 0
  case $few$many in
    '' | *[!0-9]*) return 0 ;;
  esac
  [ -n "$few" ] && [ -n "$many" ] || return 0
  awk -v a="$few" -v b="$many" 'BEGIN { printf "%.1f", (b - a) / 1000 }'
}

worked=0
for tool in callgrind perf steps; do
  echo "### $tool"
  echo
  first=${1%:*}
  if [ -z "$(per_call "$tool" "$out/head/scalar-0" "$first" 16)" ]; then
    echo "Not available here."
    echo
    continue
  fi
  worked=1
  echo "| loop | n | base | head | scalar | head / base | head / scalar |"
  echo "| --- | --- | --- | --- | --- | --- | --- |"
  for pair in "$@"; do
    name=${pair%:*}
    n=${pair#*:}
    echo "$name $n $(per_call "$tool" "$out/base/simd-0" "$name" "$n")" \
      "$(per_call "$tool" "$out/head/simd-0" "$name" "$n")" \
      "$(per_call "$tool" "$out/head/scalar-0" "$name" "$n")"
  done | awk 'NF == 5 { printf "| %s | %d | %.1f | %.1f | %.1f | %.3f | %.3f |\n", $1, $2, $3, $4, $5, $4 / $3, $4 / $5; next }
    { print "| " $0 " | incomplete |" }'
  echo
done
[ "$worked" = 1 ]
