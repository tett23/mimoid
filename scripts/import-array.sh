#!/bin/sh
# Makes the array modules of the Haskell base library from the sources of GHC (ADR 0205).
#
# usage: scripts/import-array.sh [CACHE_DIR]
#
#   CACHE_DIR  where the source archives are kept (default: a temporary directory)
#
# It writes GHC/Ix.hs, GHC/Arr.hs, GHC/IOArray.hs, Data/Array.hs and the modules in Data/Array
# under languages/haskell/lib, and runs without a compiler. The licenses are in languages/haskell/lib/NOTICE. After a change, make
# the syntax trees again with `cargo run --example gen_base_trees` in languages/haskell.
set -eu

ARRAY=array-0.5.8.0
ARRAY_SHA=3a022dd6ac608d678f404db0b44fc9849c67dea19702eb3b82f358744f65e66b
INTERNAL=ghc-internal-9.1003.0
INTERNAL_SHA=30f27e5331d1bcc0dc666234538937719020f03aa190346b144dfaad81e6c48c

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-import-array.XXXXXX")
trap 'rm -rf "$work"' EXIT
cache=${1:-$work}

# fetch NAME SHA256
fetch() {
  archive=$cache/$1.tar.gz
  [ -f "$archive" ] || curl -sSfL -o "$archive" "https://hackage.haskell.org/package/$1/$1.tar.gz"
  if command -v sha256sum >/dev/null; then sum=$(sha256sum "$archive"); else sum=$(shasum -a 256 "$archive"); fi
  if [ "${sum%% *}" != "$2" ]; then
    echo "import-array: $archive has the SHA-256 ${sum%% *}, not $2" >&2
    exit 1
  fi
  tar -xzf "$archive" -C "$work"
}

# take SOURCE TARGET: a copy without the documentation, the notes and the rewrite rules
take() {
  mkdir -p "$(dirname "$work/out/$2")"
  perl -0777 -pe '
    s/\{-(?!#).*?-\}//sg;
    s/\{-#\s*(RULES|SPECIALI[SZ]E|OPTIONS_HADDOCK).*?#-\}//sg;
    s/^[ \t]*--(?!.*Copyright).*\n//mg;
    s/[ \t]+-- [|^].*$//mg;
    s/[ \t]+$//mg;
    s/\n{3,}/\n\n/g;
  ' "$work/$1" >"$work/out/$2"
}

fetch "$ARRAY" "$ARRAY_SHA"
fetch "$INTERNAL" "$INTERNAL_SHA"
take "$INTERNAL/src/GHC/Internal/Ix.hs" GHC/Ix.hs
take "$INTERNAL/src/GHC/Internal/Arr.hs" GHC/Arr.hs
take "$ARRAY/Data/Array.hs" Data/Array.hs
take "$INTERNAL/src/GHC/Internal/IOArray.hs" GHC/IOArray.hs
for m in Base IArray IO IO/Internals IO/Safe MArray MArray/Safe ST ST/Safe Unboxed Unsafe; do
  take "$ARRAY/Data/Array/$m.hs" "Data/Array/$m.hs"
done
(cd "$work/out" && patch -p1 --no-backup-if-mismatch <"$root/scripts/array.patch")
cp -R "$work/out/." "$root/languages/haskell/lib/"
