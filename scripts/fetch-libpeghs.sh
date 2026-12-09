#!/bin/sh
# Fetch (or build from PEG_HS_SRC) and SHA-256 verify libpeghs v0.1.0-rc10 (ADR 0023).
set -eu

VERSION="0.1.0-rc10"
REPO="tett23/peg-hs"

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)
dest_dir=${LIBPEGHS_CACHE_DIR:-"$repo_root/languages/.libpeghs/$VERSION"}

if [ -f "$dest_dir/include/peghs.h" ] && [ -f "$dest_dir/lib/libpeghs.a" ]; then
  echo "libpeghs $VERSION already present at $dest_dir"
  exit 0
fi

# Optional source build from local peg-hs checkout.
if [ -n "${PEG_HS_SRC:-}" ]; then
  if [ ! -x "$PEG_HS_SRC/scripts/build-peghs.sh" ]; then
    echo "error: PEG_HS_SRC does not contain scripts/build-peghs.sh: $PEG_HS_SRC" >&2
    exit 1
  fi
  mkdir -p "$dest_dir"
  sh "$PEG_HS_SRC/scripts/build-peghs.sh" "$dest_dir"
  echo "Built libpeghs $VERSION from source into $dest_dir"
  exit 0
fi

# Reuse pre-populated $HOME/.local/share/libpeghs/$VERSION if valid.
user_cache="$HOME/.local/share/libpeghs/$VERSION"
if [ -f "$user_cache/include/peghs.h" ] && [ -f "$user_cache/lib/libpeghs.a" ]; then
  mkdir -p "$(dirname "$dest_dir")"
  rm -rf "$dest_dir"
  cp -R "$user_cache" "$dest_dir"
  echo "Copied libpeghs $VERSION from $user_cache into $dest_dir"
  exit 0
fi

os=$(uname -s)
arch=$(uname -m)
case "$os/$arch" in
  Darwin/arm64) asset="libpeghs-${VERSION}-aarch64-macos.tar.gz" ;;
  Linux/x86_64) asset="libpeghs-${VERSION}-x86_64-linux.tar.gz" ;;
  *)
    echo "error: unsupported platform '$os/$arch' for prebuilt libpeghs $VERSION; set PEG_HS_SRC to build from source" >&2
    exit 1
    ;;
esac

work=$(mktemp -d "${TMPDIR:-/tmp}/fetch-libpeghs.XXXXXX")
trap 'rm -rf "$work"' EXIT

base_url="https://github.com/$REPO/releases/download/v${VERSION}"
if command -v gh >/dev/null 2>&1; then
  gh release download "v${VERSION}" -R "$REPO" -p "$asset" -p "SHA256SUMS" -D "$work" --clobber
elif command -v curl >/dev/null 2>&1; then
  curl -fsSL "$base_url/$asset" -o "$work/$asset"
  curl -fsSL "$base_url/SHA256SUMS" -o "$work/SHA256SUMS"
else
  echo "error: need gh or curl to download libpeghs $VERSION" >&2
  exit 1
fi

expected=$(grep " $asset\$" "$work/SHA256SUMS" | awk '{print $1}')
if [ -z "$expected" ]; then
  echo "error: checksum for $asset not found in SHA256SUMS" >&2
  exit 1
fi
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$work/$asset" | awk '{print $1}')
elif command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$work/$asset" | awk '{print $1}')
else
  echo "error: need sha256sum or shasum to verify $asset" >&2
  exit 1
fi
if [ "$actual" != "$expected" ]; then
  echo "error: SHA-256 mismatch for $asset (expected $expected, got $actual)" >&2
  exit 1
fi

rm -rf "$dest_dir"
mkdir -p "$dest_dir"
tar -xzf "$work/$asset" -C "$dest_dir" --strip-components=1
echo "Installed verified libpeghs $VERSION to $dest_dir"
