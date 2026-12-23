#!/bin/sh
# Judge the tables of run.sh, positions.sh, and wasm.mjs by the limits of ADR 0171 (A2 and A3).
#
# Usage: judge.sh <table.md>...
#
# Compares the least time of the vectorized build with the least time of d1692b9 and of the scalar
# build, and nothing else: the other columns are records. Prints the loops over a limit and fails
# when there is one. Time those again on one machine: with positions.sh for x86_64, and with
# ROUNDS=400 for wasm.mjs. A loop that is still over the limit does not meet ADR 0171.
set -eu

awk -F ' *[|] *' '
  # The limits allow 2% for the noise of the clock.
  function over(what, ratio, least, difference, most) {
    if (ratio <= least * 1.02 && (most == "" || difference <= most * 1.02)) return
    printf "%s, n = %s: %.3f times %s, %+.2f ns\n", $2, $3, ratio, what, difference
    bad = 1
  }
  $3 !~ /^[0-9]+$/ { next }
  # These two loops stay scalar. run.sh compares their code instead.
  $2 == "b_i_sq" || $2 == "b_i_sq_up" { next }
  {
    judged++
    base = $4; head = $5; scalar = $6
    # Such a time comes from a clock that is too coarse, so there is no ratio to judge.
    if (base <= 0 || head <= 0 || scalar <= 0) {
      printf "%s, n = %s: a time is not above zero\n", $2, $3
      bad = 1
      next
    }
    if ($3 < 4) over("d1692b9", head / base, 1.10, head - base, 1)
    else over("d1692b9", head / base, 1.02, head - base, "")
    if ($3 < 8) over("scalar", head / scalar, 1.30, head - scalar, 4)
    else if ($3 < 33) over("scalar", head / scalar, 1.10, head - scalar, 2)
    else over("scalar", head / scalar, 1.02, head - scalar, "")
  }
  END {
    printf "%d loops judged\n", judged
    exit bad || !judged
  }
' "$@"
