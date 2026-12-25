#!/bin/sh
# Select the test files that one of the three CI jobs of OCaml runs.
#   usage: test-shard.sh languages|e2e-1|e2e-2
#
# `languages` is the job of ci.yml that also runs the unit tests, the official tests and the
# popular libraries. `e2e-1` and `e2e-2` are those of ocaml-e2e. The files are those of tests/, so a new file
# goes to one of the jobs without a change here. Each file, slowest first, goes to the job with
# the least expected time so far.
#
# The table holds the seconds on macos-15 in a CI run of 2026-12-25. Other files count as 6
# seconds. A missing or old entry only makes the jobs less even.
set -eu

case "${1-}" in
  languages | e2e-1 | e2e-2) job=$1 ;;
  *) echo "usage: test-shard.sh languages|e2e-1|e2e-2" >&2; exit 2 ;;
esac

weights='
adr0311 83
adr0256 48
adr0298 47
adr0285 32
adr0277 24
adr0286 23
adr0059 19
e2e 15
adr0314 14
adr0312 9
adr0064 9
shadowed_names 7
adr0279 7
format_print 6
char_ranges 6
adr0089 5
adr0258 5
adr0278 5
adr0287 5
adr0114 5
adr0081 4
adr0083 4
string_append 4
mutual_recursion 3
adr0082 3
adr0259 2
adr0107 1
adr0146 1
adr0196 1
adr0227 1
adr0229 1
'
# The unit tests (19 seconds) and the steps after the tests (35 seconds).
languages_load=54

for file in "$(dirname -- "$0")"/tests/*.rs; do
  basename "$file" .rs
done | awk -v weights="$(printf '%s' "$weights" | tr '\n' ' ')" '
  BEGIN { n = split(weights, w, " "); for (i = 1; i < n; i += 2) weight[w[i]] = w[i + 1] }
  { print (($1 in weight) ? weight[$1] : 6), $1 }
' | LC_ALL=C sort -k1,1nr -k2,2 | awk -v job="$job" -v start="$languages_load" '
  BEGIN { sum["languages"] = start; sum["e2e-1"] = 0; sum["e2e-2"] = 0 }
  {
    to = sum["e2e-1"] <= sum["e2e-2"] ? "e2e-1" : "e2e-2"
    if (sum["languages"] < sum[to]) to = "languages"
    sum[to] += $1
    if (to == job) print $2
  }
' | LC_ALL=C sort
