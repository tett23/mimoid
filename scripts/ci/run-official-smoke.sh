#!/bin/sh
# Run official smoke tests, building mimoid-<lang> only when not already present (ADR 0480 I4).
# usage: run-official-smoke.sh <lang>
set -eu

if [ "$#" -ne 1 ]; then
  echo "usage: run-official-smoke.sh <lang>" >&2
  exit 2
fi

lang=$1
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=${MIMOID_REPO_ROOT:-$(CDPATH='' cd -- "$script_dir/../.." && pwd)}

bin_name=$lang
[ "$lang" != "haskell" ] || bin_name=hs

bin_path="$repo_root/languages/$lang/target/debug/mimoid-$bin_name"
if [ ! -x "$bin_path" ]; then
  CARGO_INCREMENTAL=0 cargo +stable build --manifest-path "$repo_root/languages/$lang/Cargo.toml" --bin "mimoid-$bin_name"
fi

MIMOID_REPO_ROOT="$repo_root" sh "$repo_root/scripts/run-official-tests.sh" --mode smoke --lang "$lang" --timeout 60
