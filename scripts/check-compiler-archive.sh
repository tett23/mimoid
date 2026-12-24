#!/bin/sh
set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: $0 ARCHIVE HOST" >&2
  exit 2
fi
archive=$1
host=$2
case "$(uname -s)/$(uname -m)/$host" in
  Darwin/arm64/aarch64-apple-darwin|Linux/x86_64/x86_64-unknown-linux-gnu) ;;
  *) echo "cannot run compilers for $host on $(uname -s)/$(uname -m)" >&2; exit 1 ;;
esac
work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-package-smoke.XXXXXX")
trap 'rm -rf "$work"' EXIT
tar -xzf "$archive" -C "$work"
name=$(basename "$archive" .tar.gz)
mv "$work/$name" "$work/relocated compilers"
bundle="$work/relocated compilers"
bin="$bundle/bin"
for compiler in emetc emet-parse mimoid mimoid-hs mimoid-scala3 mimoid-ocaml mimoid-fsharp mimoid-koka mimoid-idris2; do
  [ -x "$bin/$compiler" ]
done
for file in bin/mimoid.wasm LICENSE licenses/libpeghs.LICENSE licenses/peg-runtime.LICENSE \
  licenses/ocaml.LICENSE licenses/ocaml.NOTICE licenses/koka.LICENSE licenses/koka.NOTICE \
  licenses/fsharp.LICENSE licenses/fsharp.NOTICE licenses/scala3.LICENSE licenses/scala3.NOTICE \
  licenses/ocaml-stdlib/stdlib.ml licenses/ocaml-stdlib/sys.ml licenses/ocaml-stdlib/mimoid_printf.ml licenses/mimoid-hs-base.NOTICE RUN-REQUIREMENTS.md BUILD-COMMIT; do
  [ -s "$bundle/$file" ] || { echo "missing or empty in the archive: $file" >&2; exit 1; }
done
for tool in emet-parse mimoid mimoid-hs mimoid-scala3 mimoid-ocaml mimoid-fsharp mimoid-koka mimoid-idris2; do
  case "$host" in
    aarch64-apple-darwin)
      linkage=$(otool -L "$bin/$tool")
      printf '%s\n' "$linkage" | awk '
        NR > 1 && $1 !~ /^\/(usr\/lib|System\/Library)\// { print; bad = 1 }
        END { exit bad }
      '
      ;;
    x86_64-unknown-linux-gnu)
      linkage=$(readelf -d "$bin/$tool")
      printf '%s\n' "$linkage" | awk '
        $2 == "(RPATH)" || $2 == "(RUNPATH)" { print; bad = 1 }
        $2 == "(NEEDED)" && $NF !~ /^\[(lib(c|m|dl|pthread|rt|util)\.so\.[0-9]+|libgcc_s\.so\.1|libgmp\.so\.10|libffi\.so\.8|ld-linux-x86-64\.so\.2)\]$/ { print; bad = 1 }
        END { exit bad }
      '
      ;;
  esac
done
node_bin=$(command -v node)
node_dir=$(dirname "$node_bin")
cd "$work"

cat > Main.emet <<'SOURCE'
pub main :: Int
main = 40 + 2
SOURCE
cat > Main.hs <<'SOURCE'
module Main where
main :: IO ()
main = do
  print (40 + 2)
SOURCE
cat > Main.scala <<'SOURCE'
object Main:
  def main(args: Array[String]): Unit =
    println(40 + 2)
SOURCE
cat > Main.ml <<'SOURCE'
let () = print_endline (string_of_int (40 + 2))
SOURCE
cat > Main.fs <<'SOURCE'
module Main
[<EntryPoint>]
let main _ =
  printfn "%d" (40 + 2)
  0
SOURCE
cat > Main.kk <<'SOURCE'
module main
pub fun main(): <console,exn,div> ()
  println(40 + 2)
SOURCE
cat > Main.idr <<'SOURCE'
module Main
main : IO ()
main = do
  printLn (40 + 2)
SOURCE

run_isolated() {
  env -i HOME="$work" TMPDIR="$work" PATH="$node_dir:/usr/bin:/bin" "$@"
}

printf '%s\n' 'ADR 0036 I1, I2, A2: packaged compilers work after relocation'
run_isolated "$bin/emetc" Main.emet -o emet.wasm
run_isolated "$bin/emetc" Main.emet -o emet-hosted.wasm --wasm-compiler
cmp emet.wasm emet-hosted.wasm
result=$(run_isolated "$node_bin" -e '
  const fs = require("node:fs");
  const module = new WebAssembly.Module(fs.readFileSync(process.argv[1]));
  console.log(String(new WebAssembly.Instance(module).exports.main()));
' emet.wasm)
[ "$result" = 42 ] || { echo "Emet: expected 42, got $result" >&2; exit 1; }
printf 'Emet: %s\n' "$result"

for case_spec in hs:Main.hs scala3:Main.scala ocaml:Main.ml fsharp:Main.fs koka:Main.kk idris2:Main.idr; do
  lang=${case_spec%%:*}
  source_file=${case_spec#*:}
  run_isolated "$bin/mimoid-$lang" "$source_file" -o "$lang.wasm" --target wasm32-unknown-unknown --emit staticlib
  result=$(run_isolated "$node_bin" -e '
    const fs = require("node:fs");
    const module = new WebAssembly.Module(fs.readFileSync(process.argv[1]));
    let mem;
    const imports = {};
    for (const { module: from, name } of WebAssembly.Module.imports(module)) {
      (imports[from] ??= {})[name] = () => { throw new Error(`${from}.${name}`); };
    }
    imports.golem_host ??= {};
    imports.golem_host.rt_putstr = (ptr) => {
      const start = Number(ptr & 0xffffffffn);
      const len = new DataView(mem.buffer).getUint32(start + 8, true);
      process.stdout.write(new Uint8Array(mem.buffer, start + 16, len));
      return 0n;
    };
    imports.golem_host.rt_hput_bytes = (fd, ptr, len) => {
      const start = Number(ptr & 0xffffffffn) + 16;
      fs.writeSync(Number(fd), new Uint8Array(mem.buffer, start, Number(len)));
      return 0n;
    };
    const instance = new WebAssembly.Instance(module, imports);
    mem = instance.exports.memory;
    instance.exports.mimoid_entry();
  ' "$lang.wasm")
  [ "$result" = 42 ] || { echo "$lang: expected 42, got $result" >&2; exit 1; }
  printf '%s: %s\n' "$lang" "$result"
done
