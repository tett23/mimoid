#!/bin/sh
# Build and cache libpeghs pinned to tett23/peg-hs b4d5179 (ADR 0023, ADR 0086, ADR 0094, ADR 0123, ADR 0141, ADR 0154, ADR 0254).
set -eu

PEG_HS_REV="b4d51798e4fbe344ccf54e8e5231fa6a3d793d49"
VERSION="b4d5179"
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
  if [ -z "${PEG_HS_ALLOW_UNPINNED:-}" ] && git -C "$PEG_HS_SRC" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    actual_rev=$(git -C "$PEG_HS_SRC" rev-parse HEAD)
    if [ "$actual_rev" != "$PEG_HS_REV" ]; then
      echo "error: PEG_HS_SRC HEAD ($actual_rev) does not match pinned $PEG_HS_REV" >&2
      exit 1
    fi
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

work=$(mktemp -d "${TMPDIR:-/tmp}/fetch-libpeghs.XXXXXX")
trap 'rm -rf "$work"' EXIT

src_dir="$work/src"
mkdir -p "$src_dir"

ghq_repo=""
if command -v ghq >/dev/null 2>&1; then
  ghq_repo=$(ghq list --full-path "github.com/$REPO" 2>/dev/null | head -n 1 || true)
fi

if [ -n "$ghq_repo" ] && git -C "$ghq_repo" cat-file -e "${PEG_HS_REV}^{commit}" 2>/dev/null; then
  git -C "$ghq_repo" archive "$PEG_HS_REV" | tar -x -C "$src_dir"
else
  git init -q "$src_dir"
  git -C "$src_dir" fetch --depth 1 "https://github.com/$REPO.git" "$PEG_HS_REV"
  git -C "$src_dir" checkout -q FETCH_HEAD
fi

mkdir -p "$dest_dir"
sh "$src_dir/scripts/build-peghs.sh" "$dest_dir"
echo "Built libpeghs $VERSION ($PEG_HS_REV) from source into $dest_dir"
