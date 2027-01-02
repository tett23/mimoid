#!/bin/sh
# Run the tests of root ADR 0471 that need Lean v4.36.0 or TLC 2.19, which check formal/mcore too.
# `cargo test` leaves them out, because most machines do not have those versions. The programs are
# in Haskell and Koka, so this needs what scripts/fetch-libpeghs.sh and
# `scripts/fetch-lang-libs.sh koka` fetch. TLC is the jar in TLA2TOOLS_JAR, or the `tlc` in PATH.
#   usage: check-mcore-proofs.sh
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
MIMOID_LEAN_BIN=${MIMOID_LEAN_BIN:-${ELAN_HOME:-$HOME/.elan}/toolchains/leanprover--lean4---v4.36.0/bin}
# leanexport uses the `lean` in PATH.
PATH=$MIMOID_LEAN_BIN:$PATH
export MIMOID_LEAN_BIN PATH

# proof_test MANIFEST [ARG...]
proof_test() {
  manifest=$repo_root/$1; shift
  cargo test --locked --manifest-path "$manifest" "$@" -- --nocapture
}

proof_test Cargo.toml -p mimoid-proof --features lean-tests,tla-tests --lib --test adr0471_lean \
  --test adr0471_tla
proof_test languages/common/Cargo.toml --no-default-features --features lean-tests,tla-tests \
  --test adr0471_lean --test adr0471_tla
proof_test languages/haskell/Cargo.toml --features lean-tests,tla-tests --test adr0471_lean \
  --test adr0471_tla
proof_test languages/koka/Cargo.toml --features lean-tests --test adr0471_lean
