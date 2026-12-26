#!/bin/sh
# Checks ADR 0184 A4: a program with the declarations of Golem.Font reads the same number of
# glyphs from each font of golem's tests when mimoid-hs and GHC compile it.
#
# usage: scripts/check-golem-font-glyphs.sh GOLEM_REPO [GHC]
#
#   GOLEM_REPO  a clone of golem where scripts/fetch-sofel.sh has run
#   GHC         default: ghc on PATH
set -eu

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
fi
golem=$1
ghc=${2:-ghc}
repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
font=$golem/modules/golem-font
sofel=
for dir in "$golem"/third_party/sofel/*/; do
  [ ! -f "$dir/lib/libsofel_capi.a" ] || sofel=$dir
done
if [ -z "$sofel" ]; then
  echo "FAIL: $golem/third_party/sofel has no libsofel_capi.a; run golem's scripts/fetch-sofel.sh" >&2
  exit 1
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-golem-font.XXXXXX")
trap 'rm -rf "$work"' EXIT
main=$repo_root/languages/haskell/tests/ffi/golem/Glyphs.hs

if [ -z "${MIMOID_HS:-}" ]; then
  cargo build --release --quiet --manifest-path "$repo_root/languages/haskell/Cargo.toml"
  MIMOID_HS=${CARGO_TARGET_DIR:-$repo_root/languages/haskell/target}/release/mimoid-hs
fi
"$MIMOID_HS" "$main" -o "$work/mimoid" --c-source "$font/cbits/golem/golem_font.c" \
  --c-include "$font/cbits/golem" --c-include "$sofel/include" \
  --link-arg "$sofel/lib/libsofel_capi.a"
"$ghc" -v0 -package bytestring -outputdir "$work/ghc-out" -o "$work/ghc" "$main" \
  "$font/cbits/golem/golem_font.c" "-I$font/cbits/golem" "-I$sofel/include" \
  "$sofel/lib/libsofel_capi.a"
"$work/mimoid" "$font"/test/fonts/*.[ot]tf >"$work/mimoid.out"
"$work/ghc" "$font"/test/fonts/*.[ot]tf >"$work/ghc.out"
if ! cmp -s "$work/ghc.out" "$work/mimoid.out"; then
  echo "FAIL: the outputs differ" >&2
  diff "$work/ghc.out" "$work/mimoid.out" >&2 || :
  exit 1
fi
echo "ok: the same glyph numbers for $(wc -l <"$work/ghc.out" | tr -d ' ') fonts"
