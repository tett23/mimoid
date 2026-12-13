#!/bin/sh
# Install the fixed parser generator and its matching Haskell runtime sources.
set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: $0 PEG_HS_PLATFORM DESTINATION" >&2
  exit 2
fi
platform=$1
destination=$2
case "$platform" in
  aarch64-macos|x86_64-linux) ;;
  *) echo "unsupported peg-hs platform: $platform" >&2; exit 2 ;;
esac
tag=v0.1.0-rc10
cli="peg-hs-${tag#v}-$platform"
runtime=peg-runtime-0.1.0.0
mkdir -p "$destination"
cd "$destination"
gh release download "$tag" -R tett23/peg-hs -p "$cli.tar.gz" -p "$runtime.tar.gz" -p SHA256SUMS
for name in "$cli" "$runtime"; do
  archive="$name.tar.gz"
  expected=$(awk -v archive="$archive" '$2 == archive { print $1 }' SHA256SUMS)
  actual=$(shasum -a 256 "$archive" | awk '{ print $1 }')
  if [ "$actual" != "$expected" ]; then
    echo "SHA-256 mismatch: $archive" >&2
    exit 1
  fi
  tar -xzf "$archive"
done
