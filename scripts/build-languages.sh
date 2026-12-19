#!/bin/sh
# Build reproducible per-language Rust compiler projects under languages/ (ADR 0023).
set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)

sh "$script_dir/fetch-libpeghs.sh"
libpeghs_dir=${LIBPEGHS_DIR:-"${LIBPEGHS_CACHE_DIR:-$repo_root/languages/.libpeghs/758ba17}"}

langs="haskell scala3 ocaml fsharp koka idris2 emet"
if [ "$#" -gt 0 ]; then
  langs="$*"
fi

for lang in $langs; do
  manifest="$repo_root/languages/$lang/Cargo.toml"
  if [ ! -f "$manifest" ]; then
    echo "error: missing language crate manifest '$manifest'" >&2
    exit 1
  fi
  echo "=== Building languages/$lang ==="
  sh "$script_dir/fetch-lang-libs.sh" "$lang"
  LIBPEGHS_DIR="$libpeghs_dir" CARGO_INCREMENTAL=0 \
    cargo build --locked --release --manifest-path "$manifest"
done

echo "All language compilers built successfully:"
for lang in $langs; do
  bin_name=$lang
  [ "$lang" != haskell ] || bin_name=hs
  ls -lh "${CARGO_TARGET_DIR:-$repo_root/languages/$lang/target}/release/mimoid-$bin_name"
done
