#!/bin/sh
# Checks ADR 0320 A2: `mimoid-hs --emit mcor` exits with 0 on all the modules of
# peg-runtime's src, together with the module that peg-hs generates from the Emet grammar.
#
# usage: scripts/check-peg-runtime-mcor.sh PEG_HS_REPO EMET_GRAMMAR [PEG_HS_BIN]
#
#   PEG_HS_REPO   a clone of peg-hs that has the commit $PEG_HS_REV
#   EMET_GRAMMAR  Emet's grammar/Emet.hpeg
#   PEG_HS_BIN    a peg-hs CLI built from $PEG_HS_REV (default: peg-hs on PATH)
#
# PEG_HS_REV is the commit that scripts/fetch-libpeghs.sh pins, unless the environment sets it.
set -eu

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
fi
peg_hs_repo=$1
emet_grammar=$2
peg_hs_bin=${3:-peg-hs}

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)

work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-peg-runtime-mcor.XXXXXX")
trap 'rm -rf "$work"' EXIT

# shellcheck source=scripts/peg-hs-check-common.sh
. "$script_dir/peg-hs-check-common.sh"
read_peg_hs_rev
check_peg_hs_bin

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
