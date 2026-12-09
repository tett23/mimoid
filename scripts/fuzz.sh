#!/bin/sh
# Build, smoke-run, or reproduce coverage-guided fuzz targets in fuzz/ (ADR 0026).
set -eu

repo_root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
TARGETS="fuzz_mcore_binary fuzz_mcore_structured fuzz_json_and_emet_ast fuzz_c_abi"

usage() {
  cat <<'EOF'
Usage:
  sh scripts/fuzz.sh build [target]
  sh scripts/fuzz.sh --smoke [seconds]
  sh scripts/fuzz.sh run <target> [libfuzzer-args...]
  sh scripts/fuzz.sh repro <target> <crash-file>
  sh scripts/fuzz.sh list
EOF
}

ensure_corpus_dir() {
  target=$1
  corpus_dir="$repo_root/fuzz/corpus/$target"
  mkdir -p "$corpus_dir"
  if [ -z "$(ls -A "$corpus_dir" 2>/dev/null || true)" ]; then
    case "$target" in
      fuzz_mcore_binary | fuzz_c_abi)
        printf 'MCOR\001\000\000\000\000\000\000\000\000' >"$corpus_dir/seed_empty_mcor"
        ;;
      fuzz_json_and_emet_ast)
        printf '{"name":"Main","decls":[]}' >"$corpus_dir/seed_empty_ast"
        printf '[[0]]' >"$corpus_dir/seed_nested"
        ;;
      fuzz_mcore_structured)
        printf '\000\000\000\000\001\001\000' >"$corpus_dir/seed_structured"
        ;;
    esac
  fi
}

cd "$repo_root"

cmd=${1:-build}
case "$cmd" in
  -h | --help | help)
    usage
    exit 0
    ;;
  list)
    printf '%s\n' $TARGETS
    exit 0
    ;;
  build)
    if [ "$#" -ge 2 ]; then
      shift
      exec cargo +nightly fuzz build "$@"
    fi
    exec cargo +nightly fuzz build
    ;;
  --smoke)
    seconds=${2:-5}
    case "$seconds" in
      '' | *[!0-9]*)
        printf 'fuzz.sh: invalid smoke seconds: %s\n' "$seconds" >&2
        exit 2
        ;;
    esac
    if [ "$seconds" -lt 1 ]; then
      printf 'fuzz.sh: smoke seconds must be >= 1\n' >&2
      exit 2
    fi
    for t in $TARGETS; do
      ensure_corpus_dir "$t"
      printf '==> Smoke fuzzing %s for %ss\n' "$t" "$seconds"
      cargo +nightly fuzz run "$t" "$repo_root/fuzz/corpus/$t" -- -max_total_time="$seconds"
    done
    ;;
  run)
    if [ "$#" -lt 2 ]; then
      usage >&2
      exit 2
    fi
    target=$2
    shift 2
    ensure_corpus_dir "$target"
    exec cargo +nightly fuzz run "$target" "$repo_root/fuzz/corpus/$target" -- "$@"
    ;;
  repro)
    if [ "$#" -ne 3 ]; then
      usage >&2
      exit 2
    fi
    target=$2
    artifact=$3
    exec cargo +nightly fuzz run "$target" "$artifact"
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac
