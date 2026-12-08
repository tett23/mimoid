#!/bin/sh
set -eu

if [ "$#" -lt 2 ]; then
  echo "usage: $0 <input.emet> <output.wasm> [mimoid flags...]" >&2
  exit 2
fi

input="$1"
output="$2"
shift 2

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)
grammar="$repo_root/grammar/Emet.hpeg"

tmp_json=$(mktemp "${TMPDIR:-/tmp}/mimoid-ast.XXXXXX")
trap 'rm -f "$tmp_json"' EXIT

peg-hs parse "$grammar" "$input" > "$tmp_json"
cargo run --quiet --manifest-path "$repo_root/Cargo.toml" -- compile "$tmp_json" -o "$output" "$@"
