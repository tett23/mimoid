#!/bin/sh
# Compare formal/HaskellThreads.tla with threads.c and Conc.hs (root ADR 0475). `cargo test` leaves
# this out, because most machines do not have TLC 2.19: the jar in TLA2TOOLS_JAR, or the `tlc` in
# PATH. The programs are in Haskell, so this needs what scripts/fetch-libpeghs.sh fetches.
set -eu

usage() {
  cat <<'EOF'
usage: check-threads-model.sh [--threads 2|3]

Checks formal/HaskellThreads.tla against the runtime of Haskell threads in both directions.
  --threads <n>   replay all transitions of the model with this many threads (default: 2)
EOF
}

threads=2
while [ "$#" -gt 0 ]; do
  case "$1" in
    --threads)
      case "${2-}" in
        2 | 3) threads=$2 ;;
        *) usage >&2; exit 2 ;;
      esac
      shift 2
      ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
done

if [ -n "${TLA2TOOLS_JAR:-}" ]; then
  [ -f "$TLA2TOOLS_JAR" ] || {
    echo "check-threads-model: TLC 2.19 is not installed: $TLA2TOOLS_JAR is not a file" >&2
    exit 1
  }
elif ! command -v tlc >/dev/null 2>&1; then
  echo "check-threads-model: TLC 2.19 is not installed: set TLA2TOOLS_JAR, or put its tlc in PATH" >&2
  exit 1
fi

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
manifest=$repo_root/languages/haskell/Cargo.toml
start=$(date +%s)
cargo test --locked --manifest-path "$manifest" --features tla-tests --test adr0475_tla --no-run
built=$(date +%s)
echo "check-threads-model: built in $((built - start)) s"
# One at a time: each uses all processors.
MIMOID_THREADS_MODEL=$threads cargo test --locked --manifest-path "$manifest" --features tla-tests \
  --test adr0475_tla -- --nocapture --test-threads=1
echo "check-threads-model: $threads threads, checked in $(($(date +%s) - built)) s"
