#!/bin/sh
# Makes System.FilePath, System.FilePath.Posix and System.FilePath.Windows of the Haskell base
# library from filepath 1.5.4.0 (ADR 0212).
#
# usage: scripts/import-filepath.sh [--check] [FILEPATH_TARBALL]
#
#   (none)   write the three files
#   --check  compare the three files with what the package gives, without writing them
#
# Without FILEPATH_TARBALL, the archive is downloaded from Hackage.
set -eu

version=1.5.4.0
sha256=54aa86c432f593273d7b9f607c5b5e0a1628c2674c6f4e3b5a54eb0c83db5caf
url=https://hackage.haskell.org/package/filepath-$version/filepath-$version.tar.gz

mode=write
case "${1:-}" in
  --check) mode=check; shift ;;
  -*) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2 ;;
esac

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
lib=$root/languages/haskell/lib

work=$(mktemp -d "${TMPDIR:-/tmp}/import-filepath.XXXXXX")
trap 'rm -rf "$work"' EXIT

if [ "$#" -gt 0 ]; then
  cp "$1" "$work/filepath.tar.gz"
else
  curl -sSfL -o "$work/filepath.tar.gz" "$url"
fi
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$work/filepath.tar.gz" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$work/filepath.tar.gz" | cut -d' ' -f1)
fi
if [ "$actual" != "$sha256" ]; then
  echo "error: the archive has SHA-256 $actual, not $sha256" >&2
  exit 1
fi
tar -xzf "$work/filepath.tar.gz" -C "$work"

# Prints the module that the preprocessor makes from the file $1 of the package. It leaves out
# the comments that take whole lines, the blank lines next to them, and getSearchPath, which
# needs System.Environment.
convert() {
  cat <<EOF
-- Made from $2 of filepath $version by
-- scripts/import-filepath.sh (ADR 0212). Do not edit.
--
-- Copyright   :  (c) Neil Mitchell 2005-2014
-- License     :  BSD3 (see NOTICE)
EOF
  cargo run --quiet --locked --manifest-path "$root/languages/haskell/Cargo.toml" \
    --example cpp_with_defines -- "$work/filepath-$version/$1" >"$work/preprocessed"
  awk '
    /^[ \t]*\{-/ && !/\{-#/ { block = 1 }
    block { if (/-\}/) block = 0; next }
    /^[ \t]*--+([^!#$%&*+.\/<=>?@\\^|~:-]|$)/ || /^[ \t]*-- *\|/ { next }
    /^\{-# LANGUAGE (CPP|Safe) #-\}/ { next }
    /^import System\.Environment/ || /^getSearchPath/ || /^    getSearchPath,$/ { next }
    { sub(/ getSearchPath,$/, ""); sub(/[ \t]+$/, "") }
    /^$/ { blank = 1; next }
    { if (blank) print ""; blank = 0; print }
  ' "$work/preprocessed"
}

mkdir -p "$work/new/System/FilePath"
convert System/FilePath.hs System/FilePath.hs >"$work/new/System/FilePath.hs"
convert System/FilePath/Posix.hs System/FilePath/Internal.hs >"$work/new/System/FilePath/Posix.hs"
convert System/FilePath/Windows.hs System/FilePath/Internal.hs >"$work/new/System/FilePath/Windows.hs"

status=0
for f in System/FilePath.hs System/FilePath/Posix.hs System/FilePath/Windows.hs; do
  if [ "$mode" = check ]; then
    diff -u "$work/new/$f" "$lib/$f" || status=1
  else
    mkdir -p "$(dirname -- "$lib/$f")"
    cp "$work/new/$f" "$lib/$f"
  fi
done
exit "$status"
