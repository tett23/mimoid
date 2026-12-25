#!/bin/sh
# Select the test files of a language that one CI job runs.
#   usage: language-tests.sh LANG languages|1|2|...   print the test files of one job
#          language-tests.sh --matrix '["koka","ocaml"]'   print the jobs of `language-tests`
#
# languages/LANG/test-seconds.txt splits the tests of a language. Its lines are:
#   @jobs N        the number of `language-tests` jobs, beside the job `languages`
#   @languages N   the seconds that `languages` needs more than the others, for the unit tests,
#                  the official tests, and the popular libraries
#   NAME N         the seconds of tests/NAME.rs on macos-15
#
# The files are those of tests/, so a new file goes to one of the jobs without a change here,
# and counts as 5 seconds. Each file, slowest first, goes to the job with the least expected
# time so far. A missing or old entry only makes the jobs less even.
set -eu

root=${MIMOID_LANGUAGES_DIR:-$(dirname -- "$0")/../../languages}

usage() {
  echo "usage: language-tests.sh LANG languages|JOB, or --matrix LANGUAGES_JSON" >&2
  exit 2
}

job_count() {
  awk '$1 == "@jobs" { print $2 }' "$root/$1/test-seconds.txt"
}

[ "$#" -eq 2 ] || usage

if [ "$1" = --matrix ]; then
  out=
  for lang in $(printf '%s' "$2" | tr -d '[]"' | tr ',' ' '); do
    [ -f "$root/$lang/test-seconds.txt" ] || continue
    count=$(job_count "$lang")
    job=1
    while [ "$job" -le "$count" ]; do
      out="$out${out:+,}{\"lang\":\"$lang\",\"job\":$job}"
      job=$((job + 1))
    done
  done
  printf '[%s]\n' "$out"
  exit 0
fi

lang=$1
job=$2
[ -f "$root/$lang/test-seconds.txt" ] || { echo "error: no languages/$lang/test-seconds.txt" >&2; exit 2; }
count=$(job_count "$lang")
case "$job" in
  languages) ;;
  '' | *[!0-9]*) usage ;;
  *) if [ "$job" -lt 1 ] || [ "$job" -gt "$count" ]; then usage; fi ;;
esac

for file in "$root/$lang"/tests/*.rs; do
  basename "$file" .rs
done | awk '
  FNR == NR { seconds[$1] = $2; next }
  { print (($1 in seconds) ? seconds[$1] : 5), $1 }
' "$root/$lang/test-seconds.txt" - | LC_ALL=C sort -k1,1nr -k2,2 |
  awk -v job="$job" -v count="$count" \
    -v start="$(awk '$1 == "@languages" { print $2 }' "$root/$lang/test-seconds.txt")" '
  BEGIN { sum["languages"] = start; for (i = 1; i <= count; i++) sum[i] = 0 }
  {
    to = "languages"
    for (i = 1; i <= count; i++) if (sum[i] < sum[to]) to = i
    sum[to] += $1
    if (to == job) print $2
  }
' | LC_ALL=C sort
