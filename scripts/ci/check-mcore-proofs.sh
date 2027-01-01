#!/bin/sh
# Run the tests of root ADR 0471 that need Lean v4.36.0. `cargo test` leaves them out, because
# most machines do not have that version.
#   usage: check-mcore-proofs.sh
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
cargo test --locked --manifest-path "$repo_root/Cargo.toml" -p mimoid-proof \
  --features lean-tests --test adr0471_lean
cargo test --locked --manifest-path "$repo_root/languages/common/Cargo.toml" \
  --no-default-features --features lean-tests --test adr0471_lean
