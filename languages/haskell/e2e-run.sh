#!/usr/bin/env bash
# Run the tests of one haskell-e2e CI shard, two test processes at a time.
#   usage: e2e-run.sh <executables> < tests, one `<target>::<test>` per line
#
# <executables> holds one `<target><TAB><absolute path>` per line. The tests that must run alone
# (e2e-shard.sh) run first, then the others in two lanes. Every line of output starts with its
# lane. All tests run even after a failure; the script then names the failed targets and exits 1.
#
# The executables are run directly, because every `cargo test` on macOS replaces
# target/debug/mimoid-hs, which a test in the other lane may be running.
set -euo pipefail

executables=$1
here=$(cd "$(dirname "$0")" && pwd)
shard="$here/e2e-shard.sh"
tests=$(cat)
if [ -z "$tests" ]; then
  echo "error: no haskell-e2e tests to run" >&2
  exit 1
fi

# `cargo test` sets these for the libraries that libpeghs loads.
if [ -n "${LIBPEGHS_DIR:-}" ]; then
  export LD_LIBRARY_PATH="$LIBPEGHS_DIR/lib/shared${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
  export DYLD_FALLBACK_LIBRARY_PATH="$LIBPEGHS_DIR/lib/shared:$HOME/lib:/usr/local/lib:/usr/lib"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
: > "$tmp/failed"

# run_targets < tests: run the tests of each target in one process.
run_targets() {
  local list target exe name names code status=0
  list=$(cat)
  for target in $(printf '%s\n' "$list" | sed 's/::.*//' | LC_ALL=C sort -u); do
    names=()
    while IFS= read -r name; do
      names+=("$name")
    done < <(printf '%s\n' "$list" | sed -n "s/^${target}:://p")
    exe=$(awk -F'\t' -v target="$target" '$1 == target { print $2; exit }' "$executables")
    printf 'Running %s (%s tests)\n' "$target" "${#names[@]}"
    code=0
    if [ -n "$exe" ]; then
      (cd "$here" && exec "$exe" --exact "${names[@]}") < /dev/null || code=$?
    else
      code='no executable'
    fi
    if [ "$code" != 0 ]; then
      # A crash leaves the line of the running test open.
      printf '\nerror: %s failed (%s)\n' "$target" "$code"
      printf '%s (%s)\n' "$target" "$code" >> "$tmp/failed"
      status=1
    fi
  done
  return "$status"
}

# run_lane <lane> < tests
run_lane() {
  run_targets 2>&1 | while IFS= read -r line || [ -n "$line" ]; do
    printf '[%s] %s\n' "$1" "$line"
  done
}

status=0
printf '%s\n' "$tests" | sh "$shard" alone > "$tmp/alone"
printf '%s\n' "$tests" | sh "$shard" paired > "$tmp/paired"
if [ -s "$tmp/paired" ]; then
  sh "$shard" 0 2 < "$tmp/paired" > "$tmp/lane0"
  sh "$shard" 1 2 < "$tmp/paired" > "$tmp/lane1"
else
  : > "$tmp/lane0"
  : > "$tmp/lane1"
fi

run_lane alone < "$tmp/alone" || status=1
run_lane 0 < "$tmp/lane0" &
pid0=$!
run_lane 1 < "$tmp/lane1" &
pid1=$!
wait "$pid0" || status=1
wait "$pid1" || status=1

if [ "$status" != 0 ]; then
  echo "error: haskell-e2e failed:" >&2
  cat "$tmp/failed" >&2
fi
exit "$status"
