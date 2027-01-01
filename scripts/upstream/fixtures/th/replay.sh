#!/usr/bin/env bash
# Run only these reviewed local fixtures. The prototype is not an isolation boundary.
set -euo pipefail
fixtures=$(cd "$(dirname "$0")" && pwd)
if (( $# != 1 )); then
    printf 'usage: %s MIMOID_HS\n' "$0" >&2
    exit 2
fi
mimoid_hs=$1
if [[ $(ghc --numeric-version) != 9.14.1 || $(uname -s)/$(uname -m) != Darwin/arm64 ]]; then
    printf '%s\n' 'The replay requires GHC 9.14.1 and arm64 macOS.' >&2
    exit 2
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

libdir=$(ghc --print-libdir)
ghc -v0 -dynamic -package ghc -outputdir "$work" "$fixtures/Expand.hs" -o "$work/expand"

for fixture in Capture SpliceGroup; do
    "$work/expand" "$libdir" "$fixtures/$fixture.hs" "$work" "$work/$fixture.expanded.hs"
    ghc -v0 -dynamic -fforce-recomp -outputdir "$work" "$fixtures/$fixture.hs" -o "$work/reference"
    ghc -v0 -dynamic -fforce-recomp -outputdir "$work" "$work/$fixture.expanded.hs" -o "$work/ghc"
    "$mimoid_hs" "$work/$fixture.expanded.hs" --emit exe --target aarch64-apple-darwin -o "$work/mimoid"
    "$mimoid_hs" "$work/$fixture.expanded.hs" --emit exe --target wasm32-wasip1 -o "$work/mimoid.wasm"
    want=$("$work/reference")
    ghc_got=$("$work/ghc")
    mimoid_got=$("$work/mimoid")
    wasm_got=$(wasmtime run "$work/mimoid.wasm")
    test "$want" = 42
    test "$ghc_got" = "$want"
    test "$mimoid_got" = "$want"
    test "$wasm_got" = "$want"
    printf '%s original GHC: %s\n%s expanded GHC: %s\n%s expanded Mimoid native: %s\n%s expanded Mimoid Wasm: %s\n' \
        "$fixture" "$want" "$fixture" "$ghc_got" "$fixture" "$mimoid_got" "$fixture" "$wasm_got"
done

result=0
"$work/expand" "$libdir" "$fixtures/SpliceNoGroup.hs" "$work" "$work/unexpected.hs" > "$work/no-group.log" 2>&1 || result=$?
test "$result" = 1
test ! -e "$work/unexpected.hs"
printf 'reify without declaration boundary exit=%s\n' "$result"
rg -m1 'not in the type environment at a reify' "$work/no-group.log"

result=0
"$work/expand" "$libdir" "$fixtures/Unqualified.hs" "$work" "$work/unresolved.hs" > "$work/unresolved.log" 2>&1 || result=$?
test "$result" = 1
test ! -e "$work/unresolved.hs"
printf 'unresolved generated name exit=%s\n' "$result"
rg -m1 'unresolved generated name: local' "$work/unresolved.log"
