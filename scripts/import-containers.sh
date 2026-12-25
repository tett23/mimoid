#!/bin/sh
# Makes the modules of containers 0.7 in the Haskell base library from the sources of the
# package and scripts/containers.patch (ADR 0199).
#
# usage: scripts/import-containers.sh [--check | --update-patch] [CONTAINERS_TARBALL]
#
#   (none)          write the files
#   --check         compare the files with what the patch gives, without writing them
#   --update-patch  write scripts/containers.patch from the files
#
# Without CONTAINERS_TARBALL, the archive is downloaded from Hackage. After a change, make the
# syntax trees again with `cargo run --example gen_base_trees` in languages/haskell.
set -eu

version=0.7
sha256=cf6902d4d27158f0b8643673a230a75c98169d388295f9b641686c83ce15e324
url=https://hackage.haskell.org/package/containers-$version/containers-$version.tar.gz

mode=write
case "${1:-}" in
  --check) mode=check; shift ;;
  --update-patch) mode=update; shift ;;
  -*) sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2 ;;
esac

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
lib=$root/languages/haskell/lib
patch=$root/scripts/containers.patch
files="Data/Containers/ListUtils.hs Data/Graph.hs Data/IntMap.hs Data/IntMap/Internal.hs
  Data/IntMap/Lazy.hs Data/IntMap/Merge/Lazy.hs Data/IntMap/Merge/Strict.hs Data/IntMap/Strict.hs
  Data/IntMap/Strict/Internal.hs Data/IntSet.hs Data/IntSet/Internal.hs Data/Map.hs
  Data/Map/Internal.hs Data/Map/Lazy.hs Data/Map/Merge/Lazy.hs Data/Map/Merge/Strict.hs
  Data/Map/Strict.hs Data/Map/Strict/Internal.hs Data/Sequence.hs Data/Sequence/Internal.hs
  Data/Sequence/Internal/Sorting.hs Data/Set.hs Data/Set/Internal.hs Data/Tree.hs
  Data/Map/Internal/Debug.hs Utils/Containers/Internal/BitQueue.hs
  Utils/Containers/Internal/BitUtil.hs Utils/Containers/Internal/Coercions.hs
  Utils/Containers/Internal/Prelude.hs Utils/Containers/Internal/PtrEquality.hs
  Utils/Containers/Internal/State.hs Utils/Containers/Internal/StrictMaybe.hs
  Utils/Containers/Internal/StrictPair.hs"

work=$(mktemp -d "${TMPDIR:-/tmp}/import-containers.XXXXXX")
trap 'rm -rf "$work"' EXIT

if [ "$#" -gt 0 ]; then
  cp "$1" "$work/containers.tar.gz"
else
  curl -sSfL -o "$work/containers.tar.gz" "$url"
fi
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$work/containers.tar.gz" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$work/containers.tar.gz" | cut -d' ' -f1)
fi
if [ "$actual" != "$sha256" ]; then
  echo "error: the archive has SHA-256 $actual, not $sha256" >&2
  exit 1
fi
tar -xzf "$work/containers.tar.gz" -C "$work"

# Prints the module that the preprocessor makes from the file $1 of the package, as a compiler
# other than GHC sees it. It leaves out the comments except the copyright, and the blank lines
# next to them.
convert() {
  source=$work/containers-$version/src/$1
  cat <<END
-- Made from $1 of containers $version by
-- scripts/import-containers.sh and scripts/containers.patch (ADR 0199). Do not edit.
--
END
  awk '/^-- Copyright/ { on = 1 } /^-- License/ { print "-- License     :  BSD-style (see NOTICE)"; exit } on' "$source"
  {
    echo '#undef __GLASGOW_HASKELL__'
    echo '#define DEFINE_PATTERN_SYNONYMS 1'
    grep -v '^#include\|^#define USE_MAGIC_PROXY' "$source"
  } >"$work/source.hs"
  cargo run --quiet --locked --manifest-path "$root/languages/haskell/Cargo.toml" \
    --example cpp_with_defines -- "$work/source.hs" >"$work/preprocessed"
  awk '
    depth || (/^[ \t]*\{-/ && !/\{-#/) {
      gsub(/\{-#|#-\}/, "")
      depth += gsub(/\{-/, "") - gsub(/-\}/, "")
      next
    }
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
