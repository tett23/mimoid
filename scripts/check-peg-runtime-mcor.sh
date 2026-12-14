#!/bin/sh
# Checks ADR 0049 A2: `mimoid-hs --emit mcor` exits with 0 on all the modules of
# peg-runtime's src, without the functions that write to files and standard output,
# together with the module that peg-hs generates from the Emet grammar.
#
# usage: scripts/check-peg-runtime-mcor.sh PEG_HS_REPO EMET_GRAMMAR [PEG_HS_BIN]
#
#   PEG_HS_REPO   a clone of peg-hs that has the commit $PEG_HS_REV
#   EMET_GRAMMAR  Emet's grammar/Emet.hpeg
#   PEG_HS_BIN    a peg-hs CLI built from $PEG_HS_REV (default: peg-hs on PATH)
#
# The only function of peg-runtime that writes to a file or standard output is
# hPutCbor of Peg/Runtime/Cbor.hs (with its import of System.IO); the check removes it.
set -eu

PEG_HS_REV=${PEG_HS_REV:-6643a4119444992d3e0ea0818041db06abeb0fe6}

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
fi
peg_hs_repo=$1
emet_grammar=$2
peg_hs_bin=${3:-peg-hs}

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)

work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-peg-runtime-mcor.XXXXXX")
trap 'rm -rf "$work"' EXIT

cargo build --release --quiet --manifest-path "$repo_root/languages/haskell/Cargo.toml"
mimoid_hs=$repo_root/languages/haskell/target/release/mimoid-hs

"$peg_hs_bin" gen "$emet_grammar" -o "$work/Grammar.hs" >/dev/null 2>&1

src=packages/peg-runtime/src
modules=$(git -C "$peg_hs_repo" ls-tree -r --name-only "$PEG_HS_REV" -- "$src" | grep '\.hs$')
inputs="$work/Grammar.hs"
for path in $modules; do
  out=$work/$(echo "${path#"$src"/}" | tr / _)
  git -C "$peg_hs_repo" show "$PEG_HS_REV:$path" >"$out"
  inputs="$inputs $out"
done

cbor=$work/Peg_Runtime_Cbor.hs
sed -e '/^  , hPutCbor$/d' -e '/^import System\.IO (Handle)$/d' -e '/^hPutCbor /d' \
  "$cbor" >"$cbor.tmp"
mv "$cbor.tmp" "$cbor"
if grep -q 'hPutCbor\|System\.IO' "$cbor"; then
  echo "FAIL: Cbor.hs still writes to a handle; the version of peg-runtime differs" >&2
  exit 1
fi

# shellcheck disable=SC2086 # the inputs are paths without spaces under $work
if "$mimoid_hs" $inputs --emit mcor -o "$work/out.mcor" >"$work/log" 2>&1; then
  echo "ok: mimoid-hs --emit mcor exits with 0 on $(echo "$modules" | wc -l | tr -d ' ') peg-runtime modules and Grammar.hs ($(wc -c <"$work/out.mcor" | tr -d ' ') bytes)"
else
  status=$?
  echo "FAIL: mimoid-hs exited with $status:" >&2
  head -c 2000 "$work/log" >&2
  echo >&2
  exit 1
fi
