#!/bin/sh
# Makes the modules of binary 0.8.9.3 in the Haskell base library from the sources of the
# package and scripts/binary.patch (ADR 0207).
#
# usage: scripts/import-binary.sh [--check | --update-patch] [BINARY_TARBALL]
#
#   (none)          write the files
#   --check         compare the files with what the patch gives, without writing them
#   --update-patch  write scripts/binary.patch from the files
#
# Without BINARY_TARBALL, the archive is downloaded from Hackage. After a change, make the
# syntax trees again with `cargo run --example gen_base_trees` in languages/haskell.
set -eu

version=0.8.9.3
sha256=977bc800fb22c85b2c257ef48c9a7236581e859dc76c7e6b7743f6ad55647bef
url=https://hackage.haskell.org/package/binary-$version/binary-$version.tar.gz

mode=write
case "${1:-}" in
  --check) mode=check; shift ;;
  --update-patch) mode=update; shift ;;
  -*) sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2 ;;
esac

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
lib=$root/languages/haskell/lib
patch=$root/scripts/binary.patch
files="Data/Binary.hs Data/Binary/Builder.hs Data/Binary/Class.hs Data/Binary/FloatCast.hs
  Data/Binary/Generic.hs Data/Binary/Get.hs Data/Binary/Get/Internal.hs Data/Binary/Put.hs"

work=$(mktemp -d "${TMPDIR:-/tmp}/import-binary.XXXXXX")
trap 'rm -rf "$work"' EXIT

if [ "$#" -gt 0 ]; then
  cp "$1" "$work/binary.tar.gz"
else
  curl -sSfL -o "$work/binary.tar.gz" "$url"
fi
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$work/binary.tar.gz" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$work/binary.tar.gz" | cut -d' ' -f1)
fi
if [ "$actual" != "$sha256" ]; then
  echo "error: the archive has SHA-256 $actual, not $sha256" >&2
  exit 1
fi
tar -xzf "$work/binary.tar.gz" -C "$work"

# Prints the module that the preprocessor makes from the file $1 of the package, as a compiler
# other than GHC sees it. It leaves out the comments except the copyright, and the blank lines
# next to them.
convert() {
  source=$work/binary-$version/src/$1
  cat <<END
-- Made from src/$1 of binary $version by
-- scripts/import-binary.sh and scripts/binary.patch (ADR 0207). Do not edit.
--
END
  awk '/^-- Copyright/ { on = 1 } /^-- License/ && on { print "-- License     :  BSD3 (see NOTICE)"; exit } on' "$source"
  { echo '#undef __GLASGOW_HASKELL__'; cat "$source"; } >"$work/source.hs"
  cargo run --quiet --locked --manifest-path "$root/languages/haskell/Cargo.toml" \
    --example cpp_with_defines -- "$work/source.hs" >"$work/preprocessed"
  awk '
    /^[ \t]*\{-/ && !/\{-#/ { block = 1 }
    block { if (/-\}/) block = 0; next }
    /^[ \t]*--+([^!#$%&*+.\/<=>?@\\^|~:-]|$)/ || /^[ \t]*-- *\|/ { next }
    /^\{-# LANGUAGE CPP #-\}/ { next }
    { sub(/[ \t]+--( .*)?$/, ""); sub(/[ \t]+$/, "") }
    /^$/ { blank = 1; next }
    { if (blank) print ""; blank = 0; print }
  ' "$work/preprocessed"
}

for f in $files; do
  mkdir -p "$(dirname -- "$work/a/$f")"
  convert "$f" >"$work/a/$f"
done

if [ "$mode" = update ]; then
  mkdir "$work/b"
  : >"$work/new.patch"
  for f in $files; do
    mkdir -p "$(dirname -- "$work/b/$f")"
    cp "$lib/$f" "$work/b/$f"
    # diff exits with 1 when the files differ. The labels leave out the time stamps.
    (cd "$work" && diff -U1 --label "a/$f" --label "b/$f" "a/$f" "b/$f") >>"$work/new.patch" ||
      [ "$?" -eq 1 ]
  done
  cp "$work/new.patch" "$patch"
  exit 0
fi

(cd "$work/a" && patch -s -p1 <"$patch")
status=0
for f in $files; do
  if [ "$mode" = check ]; then
    diff -u "$lib/$f" "$work/a/$f" || status=1
  else
    mkdir -p "$(dirname -- "$lib/$f")"
    cp "$work/a/$f" "$lib/$f"
  fi
done
exit "$status"
