#!/bin/sh
# Run unpacked test binaries directly without invoking cargo (ADR 0479).
# usage: run-lang-test-binaries.sh <lang> [--unit] [--targets "<space-sep>"] [--all]
set -eu

if [ "$#" -lt 2 ]; then
  echo "usage: run-lang-test-binaries.sh <lang> [--unit] [--targets \"...\"] [--all]" >&2
  exit 2
fi

lang=$1
shift

run_unit=0
run_all=0
targets=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --unit) run_unit=1 ;;
    --all) run_all=1 ;;
    --targets)
      shift
      targets=${1-}
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      exit 2
      ;;
  esac
  shift
done

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=${MIMOID_REPO_ROOT:-$(CDPATH='' cd -- "$script_dir/../.." && pwd)}
lang_dir="$repo_root/languages/$lang"
dest_debug="$lang_dir/target/debug"
tsv="$dest_debug/executables.tsv"

if [ ! -f "$tsv" ]; then
  echo "error: executables.tsv not found at $tsv" >&2
  exit 1
fi

if [ "$lang" != "emet" ] || [ "${LIBPEGHS_REQUIRE_SHARED:-0}" = "1" ]; then
  . "$script_dir/libpeghs-env.sh"
fi

CARGO_MANIFEST_DIR="$lang_dir"
export CARGO_MANIFEST_DIR

run_exe() {
  exe="$dest_debug/$1"
  if [ ! -x "$exe" ]; then
    echo "error: test binary not executable: $exe" >&2
    exit 1
  fi
  (cd "$lang_dir" && "$exe")
}

if [ "$run_all" -eq 1 ]; then
  while IFS='	' read -r kind name rel; do
    case "$kind" in
      lib_test|bin_test|test)
        echo "Running $kind $name"
        run_exe "$rel"
        ;;
    esac
  done < "$tsv"
  exit 0
fi

if [ "$run_unit" -eq 1 ]; then
  while IFS='	' read -r kind name rel; do
    case "$kind" in
      lib_test|bin_test)
        echo "Running $kind $name"
        run_exe "$rel"
        ;;
    esac
  done < "$tsv"
fi

for target in $targets; do
  rel=$(awk -F '\t' -v t="$target" '$1 == "test" && $2 == t { print $3; exit }' "$tsv")
  if [ -z "$rel" ]; then
    echo "error: no compiled test binary for target '$target' in $tsv" >&2
    exit 1
  fi
  echo "Running test $target"
  run_exe "$rel"
done
