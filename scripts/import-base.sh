#!/bin/sh
# Makes modules of the Haskell base library from the sources of base (ADR 0203).
#
# usage: scripts/import-base.sh [CACHE_DIR]
#
#   CACHE_DIR  where the source archive is kept (default: a temporary directory)
#
# It writes Text/Printf.hs under languages/haskell/lib, and runs without a compiler. The license
# is in languages/haskell/lib/NOTICE. After a change, make the syntax trees again with
# `cargo run --example gen_base_trees` in languages/haskell.
set -eu

BASE=base-4.20.2.0
BASE_SHA=4940ec8314a295673248f8f6d9e007235a041773c748eeb25916522b095182bb

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-import-base.XXXXXX")
trap 'rm -rf "$work"' EXIT
cache=${1:-$work}

# fetch NAME SHA256
fetch() {
  archive=$cache/$1.tar.gz
  [ -f "$archive" ] || curl -sSfL -o "$archive" "https://hackage.haskell.org/package/$1/$1.tar.gz"
  if command -v sha256sum >/dev/null; then sum=$(sha256sum "$archive"); else sum=$(shasum -a 256 "$archive"); fi
  if [ "${sum%% *}" != "$2" ]; then
    echo "import-base: $archive has the SHA-256 ${sum%% *}, not $2" >&2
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

fetch "$BASE" "$BASE_SHA"
take "$BASE/src/Text/Printf.hs" Text/Printf.hs
(cd "$work/out" && patch -p1 --no-backup-if-mismatch <"$root/scripts/base-text-printf.patch")
cp -R "$work/out/." "$root/languages/haskell/lib/"
