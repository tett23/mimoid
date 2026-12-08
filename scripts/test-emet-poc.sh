#!/bin/sh
set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)

peg-hs lint "$repo_root/grammar/Emet.hpeg"

tmp_wasm=$(mktemp "${TMPDIR:-/tmp}/mimoid-poc.XXXXXX.wasm")
trap 'rm -f "$tmp_wasm"' EXIT

sh "$repo_root/scripts/compile-emet-wasm.sh" "$repo_root/examples/showcase.emet" "$tmp_wasm" --stats

node -e '
const fs = require("fs");
const bytes = fs.readFileSync(process.argv[1]);
if (!WebAssembly.validate(bytes)) {
  throw new Error("WebAssembly.validate failed");
}
WebAssembly.instantiate(bytes).then(({ instance }) => {
  const e = instance.exports;
  const checks = [
    ["main()", e.main(), 89n],
    ["is_even(100000n)", e.is_even(100000n), 1n],
    ["is_even(100001n)", e.is_even(100001n), 0n],
    ["sum_down(100000n, 0n)", e.sum_down(100000n, 0n), 5000050000n],
    ["state_prog()", e.state_prog(), 42n],
    ["choice_prog()", e.choice_prog(), 30n],
  ];
  for (const [label, got, exp] of checks) {
    if (got !== exp) {
      throw new Error(`mismatch for ${label}: got ${got}, expected ${exp}`);
    }
    console.log(`PASS ${label} = ${got}`);
  }
});
' "$tmp_wasm"
