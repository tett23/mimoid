#!/bin/sh
# Makes Control.DeepSeq and Control.DeepSeq.Internal of the Haskell base library from
# deepseq 1.5.0.0 and scripts/deepseq.patch (ADR 0211).
#
# usage: scripts/import-deepseq.sh [--check | --update-patch] [DEEPSEQ_TARBALL]
#
#   (none)          write the two files
#   --check         compare the two files with what the patch gives, without writing them
#   --update-patch  write scripts/deepseq.patch from the two files
#
# Without DEEPSEQ_TARBALL, the archive is downloaded from Hackage.
set -eu

version=1.5.0.0
sha256=a0f19a8e48b28d1c9fa151825e6864bafb01ddd03786aeef29c7be69a9fb868b
url=https://hackage.haskell.org/package/deepseq-$version/deepseq-$version.tar.gz

mode=write
case "${1:-}" in
  --check) mode=check; shift ;;
  --update-patch) mode=update; shift ;;
  -*) sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2 ;;
esac

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
lib=$root/languages/haskell/lib
patch=$root/scripts/deepseq.patch
files='Control/DeepSeq.hs Control/DeepSeq/Internal.hs'

work=$(mktemp -d "${TMPDIR:-/tmp}/import-deepseq.XXXXXX")
trap 'rm -rf "$work"' EXIT

if [ "$#" -gt 0 ]; then
  cp "$1" "$work/deepseq.tar.gz"
else
  curl -sSfL -o "$work/deepseq.tar.gz" "$url"
fi
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$work/deepseq.tar.gz" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$work/deepseq.tar.gz" | cut -d' ' -f1)
fi
if [ "$actual" != "$sha256" ]; then
  echo "error: the archive has SHA-256 $actual, not $sha256" >&2
  exit 1
fi
tar -xzf "$work/deepseq.tar.gz" -C "$work"

# Both modules start as the one module of the package.
mkdir -p "$work/a/Control/DeepSeq"
for f in $files; do
  cp "$work/deepseq-$version/Control/DeepSeq.hs" "$work/a/$f"
done

if [ "$mode" = update ]; then
  mkdir -p "$work/b/Control/DeepSeq"
  for f in $files; do
    cp "$lib/$f" "$work/b/$f"
  done
  : >"$work/new.patch"
  for f in $files; do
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
    diff -u "$work/a/$f" "$lib/$f" || status=1
  else
    mkdir -p "$(dirname -- "$lib/$f")"
    cp "$work/a/$f" "$lib/$f"
  fi
done
exit "$status"
