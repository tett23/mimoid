#!/bin/sh
# Check formal/mcore and run the tests of root ADR 0471 that need Lean v4.36.0. `cargo test`
# leaves them out, because most machines do not have that version. The programs are in Haskell and
# Koka, so this needs what scripts/fetch-libpeghs.sh and `scripts/fetch-lang-libs.sh koka` fetch.
#   usage: check-mcore-proofs.sh
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
MIMOID_LEAN_BIN=${MIMOID_LEAN_BIN:-${ELAN_HOME:-$HOME/.elan}/toolchains/leanprover--lean4---v4.36.0/bin}
# leanexport uses the `lean` in PATH.
PATH=$MIMOID_LEAN_BIN:$PATH
export MIMOID_LEAN_BIN PATH
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# proof_test MANIFEST [ARG...]
proof_test() {
  manifest=$repo_root/$1; shift
  cargo test --locked --manifest-path "$manifest" "$@" -- --nocapture
}

examples=$repo_root/formal/mcore/examples
cargo run --quiet --locked --manifest-path "$repo_root/languages/haskell/Cargo.toml" \
  --bin mimoid-hs -- "$examples/Totals.hs" -o "$tmp/totals.mcor" --emit mcor
cargo run --quiet --locked --manifest-path "$repo_root/Cargo.toml" -p mimoid-proof -- \
  export "$tmp/totals.mcor" --proofs "$examples/proofs.tsv" --out "$tmp/lean"
sh "$repo_root/formal/mcore/check.sh" "$tmp/lean/Prog.lean"

proof_test Cargo.toml -p mimoid-proof --features lean-tests --lib --test adr0471_lean
proof_test languages/common/Cargo.toml --no-default-features --features lean-tests \
  --test adr0471_lean
proof_test languages/haskell/Cargo.toml --features lean-tests --test adr0471_lean
proof_test languages/koka/Cargo.toml --features lean-tests --test adr0471_lean
