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

# The frontends embed the sources of their standard libraries, so the licenses of the sources
# go with them. mimoid-idris2 and the Emet tools embed no library.
bundle_library_text() {
  if [ ! -s "$1" ]; then
    echo "error: missing or empty '$1'; run scripts/fetch-lang-libs.sh before packaging" >&2
    exit 1
  fi
  install -m 644 "$1" "$bundle/licenses/$2"
}
for lang in ocaml koka fsharp scala3; do
  bundle_library_text "$repo_root/languages/$lang/lib/LICENSE" "$lang.LICENSE"
  bundle_library_text "$repo_root/languages/$lang/lib/NOTICE" "$lang.NOTICE"
done
# mimoid-ocaml embeds sources under the LGPL, one of them changed for mimoid, so the sources
# go with it (clause 4 of the license).
mkdir "$bundle/licenses/ocaml-stdlib"
ocaml_sources=$(sed -n 's|.*include_str!("../lib/stdlib/\(.*\.ml\)").*|\1|p' \
  "$repo_root/languages/ocaml/src/stdlib.rs")
[ -n "$ocaml_sources" ] || { echo "error: mimoid-ocaml embeds no library source" >&2; exit 1; }
for file in $ocaml_sources; do
  bundle_library_text "$repo_root/languages/ocaml/lib/stdlib/$file" "ocaml-stdlib/$file"
done
# ADR 0197 fixes this name. The file contains the license of the functions it names.
bundle_library_text "$repo_root/languages/haskell/lib/NOTICE" mimoid-hs-base.NOTICE

# Sources that are fetched, not committed, must be those of the fixed commit (ADR 0087).
for pin in OCAML_REV:ocaml KOKA_REV:koka; do
  lang=${pin#*:}
  rev=$(sed -n "s/^${pin%%:*}=\"\([0-9a-f]*\)\"$/\1/p" "$script_dir/fetch-lang-libs.sh")
  stamp="$repo_root/languages/$lang/lib/.fetched-rev"
  if [ -z "$rev" ] || [ ! -f "$stamp" ] || [ "$(cat "$stamp")" != "$rev" ]; then
    echo "error: the $lang library is not fetched at '$rev'; run scripts/fetch-lang-libs.sh $lang" >&2
    exit 1
  fi
done

printf '%s\n' "$commit" > "$bundle/BUILD-COMMIT"
{
  printf '# Running the mimoid compilers\n\nDistribution host: `%s`.\n\n' "$host"
  if [ "$host" = x86_64-unknown-linux-gnu ]; then
    printf '%s\n' 'Use Linux x86-64 with the GNU C library and its standard runtime libraries, GMP (`libgmp10`), and libffi (`libffi8`). This package is built on Ubuntu 24.04.'
  else
    printf '%s\n' 'Use macOS 15 or later on Apple silicon with system libiconv and libffi.'
  fi
  printf '\n%s\n' 'The compilers are in `bin/`. Keep `emetc`, `emet-parse`, `mimoid`, and `mimoid.wasm` together. Use Node.js 24 or later with `emetc --wasm-compiler`. Native builds using host effects may require a system C compiler and linker.'
  printf '\n%s\n' 'The six non-Emet compilers statically link libpeghs b4d5179. The Emet parser uses peg-runtime 0.1.0.0 from the fixed peg-hs release. See `licenses/` for their license notices and those supplied for the bundled GHC libraries, and for the licenses of the standard library sources that `mimoid-ocaml`, `mimoid-koka`, `mimoid-fsharp`, `mimoid-scala3`, and `mimoid-hs` embed. The OCaml sources that `mimoid-ocaml` embeds are in `licenses/ocaml-stdlib/`.'
} > "$bundle/RUN-REQUIREMENTS.md"

archive="$name.tar.gz"
COPYFILE_DISABLE=1 tar -C "$work" -czf "$out/$archive" "$name"
(cd "$out"; shasum -a 256 "$archive" > "$archive.sha256")
