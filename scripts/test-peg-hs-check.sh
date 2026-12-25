#!/bin/sh
# Tests the checks that need peg-hs with a small repository and a stand-in for the CLI (ADR 0320).
set -eu

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-test-peg-hs-check.XXXXXX")
trap 'rm -rf "$work"' EXIT
unset PEG_HS_REV

git init -q "$work/peg-hs"
mkdir -p "$work/peg-hs/conformance/bench/Conformance/Bench"
echo grammar >"$work/peg-hs/conformance/bench/JsonRecover.hpeg"
echo 'module of grammar' >"$work/peg-hs/conformance/bench/Conformance/Bench/JsonRecover.hs"
git -C "$work/peg-hs" add .
git -C "$work/peg-hs" -c user.name=test -c user.email=test@example.com -c commit.gpgsign=false \
  commit -q -m test
rev=$(git -C "$work/peg-hs" rev-parse HEAD)

# The stand-in is called as: gen GRAMMAR -o MODULE
printf '#!/bin/sh\necho "module of $(cat "$2")" >"$4"\n' >"$work/same"
printf '#!/bin/sh\necho "another module" >"$4"\n' >"$work/other"
chmod +x "$work/same" "$work/other"

# expect NAME STATUS OUTPUT PIN CLI: runs the shared checks with the text PIN as fetch-libpeghs.sh
expect() {
  mkdir -p "$work/scripts"
  printf '%s\n' "$4" >"$work/scripts/fetch-libpeghs.sh"
  rm -rf "$work/run"
  mkdir "$work/run"
  status=0
  output=$(
    exec 2>&1
    cd "$work"
    script_dir=$work/scripts
    peg_hs_repo=$work/peg-hs
    peg_hs_bin=$5
    work=$work/run
    . "$root/scripts/peg-hs-check-common.sh"
    read_peg_hs_rev
    check_peg_hs_bin
    echo "$PEG_HS_REV"
  ) || status=$?
  case $status:$output in
    "$2":*"$3"*) echo "PASS $1" ;;
    *)
      echo "FAIL $1: exit $status: $output" >&2
      exit 1
      ;;
  esac
}

expect "ADR 0320 I1: the pinned commit is used" 0 "$rev" "PEG_HS_REV=\"$rev\"" "$work/same"
PEG_HS_REV=$rev
export PEG_HS_REV
expect "ADR 0320 I1: the environment goes before the pin" 0 "$rev" "" "$work/same"
unset PEG_HS_REV
expect "ADR 0320 I1: a missing pin is an error" 1 "has no PEG_HS_REV" "" "$work/same"
expect "ADR 0320 I1: a missing commit is an error" 1 "does not have the commit" \
  'PEG_HS_REV="0123456789012345678901234567890123456789"' "$work/same"
expect "ADR 0320 I2: a relative path to the CLI works" 0 "$rev" "PEG_HS_REV=\"$rev\"" ./same
expect "ADR 0320 I2: a CLI with another output is an error" 1 "does not generate" \
  "PEG_HS_REV=\"$rev\"" "$work/other"
expect "ADR 0320 I2: a missing CLI is an error" 1 "does not generate" \
  "PEG_HS_REV=\"$rev\"" "$work/none"
