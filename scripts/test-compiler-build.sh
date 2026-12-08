#!/bin/sh
set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)
compiler_dir="$repo_root/target/compiler"

if [ ! -x "$compiler_dir/emetc" ]; then
  sh "$repo_root/scripts/build-compiler.sh"
fi

tmp_dir=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-compiler-test.XXXXXX")
trap 'rm -rf "$tmp_dir"' EXIT

# 1. Compile with standalone native compiler (emet-parse + mimoid).
"$compiler_dir/emetc" "$repo_root/examples/showcase.emet" -o "$tmp_dir/native.wasm" --stats

# 2. Compile with Wasm-hosted compiler (emet-parse + mimoid.wasm via WASI).
"$compiler_dir/emetc" "$repo_root/examples/showcase.emet" -o "$tmp_dir/wasi.wasm" --wasm-compiler

# 3. Verify byte-for-byte identical output.
cmp -s "$tmp_dir/native.wasm" "$tmp_dir/wasi.wasm"
echo "PASS native mimoid and mimoid.wasm produced identical output ($(wc -c < "$tmp_dir/native.wasm" | tr -d ' ') bytes)"

# 4. Validate and execute emitted Wasm on Node.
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
' "$tmp_dir/wasi.wasm"
