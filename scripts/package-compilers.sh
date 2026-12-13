#!/bin/sh
set -eu

if [ "$#" -ne 7 ]; then
  echo "usage: $0 TAG HOST COMMIT OUTPUT EMET_BIN_DIR LANGUAGE_BIN_DIR LIBPEGHS_DIR" >&2
  exit 2
fi
tag=$1
host=$2
commit=$3
out=$4
emet_bin=$5
languages_bin=$6
libpeghs=$7
: "${PEG_RUNTIME_LICENSE:?set PEG_RUNTIME_LICENSE to the fixed peg-runtime source tarball license}"

case "$tag" in
  v|*[!A-Za-z0-9._+-]*) echo "invalid release tag: $tag" >&2; exit 2 ;;
  v*) ;;
  *) echo "invalid release tag: $tag" >&2; exit 2 ;;
esac
case "$host" in
  aarch64-apple-darwin|x86_64-unknown-linux-gnu) ;;
  *) echo "unsupported distribution host: $host" >&2; exit 2 ;;
esac
case "$commit" in
  *[!0-9a-f]*) echo "invalid release commit" >&2; exit 2 ;;
esac
[ "${#commit}" -eq 40 ] || { echo "invalid release commit" >&2; exit 2; }

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-package.XXXXXX")
trap 'rm -rf "$work"' EXIT
name="mimoid-$tag-$host"
bundle="$work/$name"
mkdir -p "$bundle/bin" "$bundle/licenses" "$out"

for file in emetc emet-parse mimoid; do
  install -m 755 "$emet_bin/$file" "$bundle/bin/$file"
done
install -m 644 "$emet_bin/mimoid.wasm" "$bundle/bin/mimoid.wasm"
for file in mimoid-hs mimoid-scala3 mimoid-ocaml mimoid-fsharp mimoid-koka mimoid-idris2; do
  install -m 755 "$languages_bin/$file" "$bundle/bin/$file"
done
cp "$repo_root/LICENSE" "$bundle/LICENSE"
cp "$libpeghs/LICENSE" "$bundle/licenses/libpeghs.LICENSE"
cp -R "$libpeghs/licenses/." "$bundle/licenses/"
cp "$PEG_RUNTIME_LICENSE" "$bundle/licenses/peg-runtime.LICENSE"
printf '%s\n' "$commit" > "$bundle/BUILD-COMMIT"
{
  printf '# Running the mimoid compilers\n\nDistribution host: `%s`.\n\n' "$host"
  if [ "$host" = x86_64-unknown-linux-gnu ]; then
    printf '%s\n' 'Use Linux x86-64 with the GNU C library and its standard runtime libraries, GMP (`libgmp10`), and libffi (`libffi8`). This package is built on Ubuntu 24.04.'
  else
    printf '%s\n' 'Use macOS 15 or later on Apple silicon with system libiconv and libffi.'
  fi
  printf '\n%s\n' 'The compilers are in `bin/`. Keep `emetc`, `emet-parse`, `mimoid`, and `mimoid.wasm` together. Use Node.js 24 or later with `emetc --wasm-compiler`. Native builds using host effects may require a system C compiler and linker.'
  printf '\n%s\n' 'The six non-Emet compilers statically link libpeghs v0.1.0-rc10. The Emet parser uses peg-runtime 0.1.0.0 from the same peg-hs release. See `licenses/` for their license notices and those supplied for the bundled GHC libraries.'
} > "$bundle/RUN-REQUIREMENTS.md"

archive="$name.tar.gz"
COPYFILE_DISABLE=1 tar -C "$work" -czf "$out/$archive" "$name"
(cd "$out"; shasum -a 256 "$archive" > "$archive.sha256")
