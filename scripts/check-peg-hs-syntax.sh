#!/bin/sh
# Checks ADR 0048 A1 and A2: mimoid-hs reads, without a syntax error, the module that
# peg-hs generates from the Emet grammar and peg-runtime's Peg/Runtime/Internal.hs.
#
# usage: scripts/check-peg-hs-syntax.sh PEG_HS_REPO EMET_GRAMMAR [PEG_HS_BIN]
#
#   PEG_HS_REPO   a clone of peg-hs that has the commit $PEG_HS_REV
#   EMET_GRAMMAR  Emet's grammar/Emet.hpeg
#   PEG_HS_BIN    a peg-hs CLI built from $PEG_HS_REV (default: peg-hs on PATH)
#
# Failures of the lowering after parsing (ADR 0049's missing library) are reported but
# do not fail the check.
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

work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-peg-hs-syntax.XXXXXX")
trap 'rm -rf "$work"' EXIT

cargo build --release --quiet --manifest-path "$repo_root/languages/haskell/Cargo.toml"
mimoid_hs=$repo_root/languages/haskell/target/release/mimoid-hs

"$peg_hs_bin" gen "$emet_grammar" -o "$work/Grammar.hs" 2>/dev/null
git -C "$peg_hs_repo" show "$PEG_HS_REV:packages/peg-runtime/src/Peg/Runtime/Internal.hs" \
  >"$work/Internal.hs"

status=0
for name in Grammar Internal; do
  if "$mimoid_hs" "$work/$name.hs" --emit mcor -o "$work/$name.mcor" >"$work/$name.log" 2>&1; then
    echo "ok: $name.hs parses and lowers"
  elif grep -q 'syntax error' "$work/$name.log"; then
    echo "FAIL: $name.hs has a syntax error:" >&2
    head -c 400 "$work/$name.log" >&2
    echo >&2
    status=1
  else
    echo "ok: $name.hs parses; lowering failed: $(head -n 1 "$work/$name.log")"
  fi
done
exit "$status"
