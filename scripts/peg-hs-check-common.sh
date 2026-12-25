# Shared by check-peg-hs-syntax.sh and check-peg-runtime-mcor.sh (ADR 0320). Source it after
# setting script_dir, work, peg_hs_repo and peg_hs_bin.
# shellcheck shell=sh

# Sets PEG_HS_REV, unless the environment has it, to the commit that fetch-libpeghs.sh pins.
read_peg_hs_rev() {
  PEG_HS_REV=${PEG_HS_REV:-$(sed -n 's/^PEG_HS_REV="\([0-9a-f]\{40\}\)"$/\1/p' "$script_dir/fetch-libpeghs.sh")}
  if [ -z "$PEG_HS_REV" ]; then
    echo "FAIL: scripts/fetch-libpeghs.sh has no PEG_HS_REV" >&2
    exit 1
  fi
  if ! git -C "$peg_hs_repo" cat-file -e "$PEG_HS_REV^{commit}" 2>/dev/null; then
    echo "FAIL: $peg_hs_repo does not have the commit $PEG_HS_REV; fetch it first" >&2
    exit 1
  fi
}

# Checks that the CLI generates the same module as $PEG_HS_REV. peg-hs --version does not tell
# the commit, so the check generates a module that peg-hs commits, and compares the two.
check_peg_hs_bin() {
  module=bench/Conformance/Bench/JsonRecover.hs
  mkdir -p "$work/cli/bench/Conformance/Bench"
  git -C "$peg_hs_repo" show "$PEG_HS_REV:conformance/bench/JsonRecover.hpeg" \
    >"$work/cli/bench/JsonRecover.hpeg"
  git -C "$peg_hs_repo" show "$PEG_HS_REV:conformance/$module" >"$work/cli/expected.hs"
  # The module records these paths, so peg-hs runs in the directory that they start from.
  case $peg_hs_bin in
    /*) ;;
    */*) peg_hs_bin=$PWD/$peg_hs_bin ;;
  esac
  if ! (cd "$work/cli" && "$peg_hs_bin" gen bench/JsonRecover.hpeg -o "$module") >"$work/cli/log" 2>&1 ||
    ! cmp -s "$work/cli/expected.hs" "$work/cli/$module"; then
    echo "FAIL: $peg_hs_bin does not generate the modules of peg-hs $PEG_HS_REV; pass a CLI built from it" >&2
    exit 1
  fi
}
