#!/bin/sh
set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)
out_dir="$repo_root/target/compiler"
gen_dir="$out_dir/gen"

mkdir -p "$out_dir" "$gen_dir/Emet"

# Locate peg-runtime sources (via PEG_RUNTIME_SRC or ghq).
if [ -n "${PEG_RUNTIME_SRC:-}" ]; then
  peg_rt="$PEG_RUNTIME_SRC"
elif command -v ghq >/dev/null 2>&1; then
  peg_repo=$(ghq list --full-path peg-hs | head -n 1 || true)
  peg_rt="$peg_repo/packages/peg-runtime/src"
else
  echo "error: set PEG_RUNTIME_SRC to peg-hs/packages/peg-runtime/src" >&2
  exit 1
fi

if [ ! -d "$peg_rt/Peg" ]; then
  echo "error: peg-runtime sources not found at '$peg_rt'" >&2
  exit 1
fi

# 1. Generate Emet.Parser from grammar/Emet.hpeg via peg-hs gen.
peg-hs gen "$repo_root/grammar/Emet.hpeg" -o "$gen_dir/Emet/Parser.hs"

# 2. Build standalone native parser binary (emet-parse).
ghc -O2 -Wall -outputdir "$out_dir/hs-build" \
  "-i$gen_dir" "-i$peg_rt" \
  -o "$out_dir/emet-parse" \
  "$repo_root/frontend/app/Main.hs"

# 3. Build standalone native mimoid backend binary.
cargo build --locked --release --manifest-path "$repo_root/Cargo.toml"
cp "$repo_root/target/release/mimoid" "$out_dir/mimoid"

# 4. Build mimoid compiler itself as WebAssembly (wasm32-wasip1).
cargo build --locked --release --target wasm32-wasip1 --manifest-path "$repo_root/Cargo.toml"
cp "$repo_root/target/wasm32-wasip1/release/mimoid.wasm" "$out_dir/mimoid.wasm"

# 5. Generate unified standalone compiler driver (emetc).
cat <<'EOF' > "$out_dir/emetc"
#!/bin/sh
set -eu

if [ "$#" -lt 3 ]; then
  echo "usage: emetc <input.emet> -o <output.wasm> [--wasm-compiler] [mimoid flags...]" >&2
  exit 2
fi

input="$1"
shift

if [ "$1" != "-o" ]; then
  echo "usage: emetc <input.emet> -o <output.wasm> [--wasm-compiler] [mimoid flags...]" >&2
  exit 2
fi
shift
output="$1"
shift

use_wasm_compiler=0
extra_flags=""
for arg in "$@"; do
  if [ "$arg" = "--wasm-compiler" ]; then
    use_wasm_compiler=1
  else
    extra_flags="$extra_flags $arg"
  fi
done

self_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)

if [ "$use_wasm_compiler" -eq 0 ]; then
  # shellcheck disable=SC2086
  "$self_dir/emet-parse" "$input" | "$self_dir/mimoid" compile - -o "$output" --source "$input" --parser "$self_dir/emet-parse" $extra_flags
else
  tmp_dir=$(mktemp -d "${TMPDIR:-/tmp}/emetc-wasi.XXXXXX")
  trap 'rm -rf "$tmp_dir"' EXIT
  "$self_dir/emet-parse" "$input" > "$tmp_dir/ast.json"
  WASM_MOD="$self_dir/mimoid.wasm" TMP_WORK="$tmp_dir" EXTRA_FLAGS="$extra_flags" node --no-warnings -e '
    const fs = require("fs");
    const { WASI } = require("node:wasi");
    const extra = (process.env.EXTRA_FLAGS || "").trim().split(/\s+/).filter(Boolean);
    const wasi = new WASI({
      version: "preview1",
      args: ["mimoid.wasm", "compile", "/work/ast.json", "-o", "/work/out.wasm", ...extra],
      preopens: { "/work": process.env.TMP_WORK },
    });
    const bytes = fs.readFileSync(process.env.WASM_MOD);
    WebAssembly.compile(bytes)
      .then((m) => WebAssembly.instantiate(m, wasi.getImportObject()))
      .then((inst) => wasi.start(inst));
  '
  cp "$tmp_dir/out.wasm" "$output"
fi
EOF
chmod +x "$out_dir/emetc"

echo "Generated Emet compiler artifacts in $out_dir:"
ls -lh "$out_dir/emet-parse" "$out_dir/mimoid" "$out_dir/mimoid.wasm" "$out_dir/emetc"
