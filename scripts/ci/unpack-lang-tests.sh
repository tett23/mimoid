#!/bin/sh
# Verify COMMIT_SHA and libpeghs, then unpack compiled language test artifacts (ADR 0479).
# usage: unpack-lang-tests.sh <lang> <archive-path> [--e2e-executables <path>]
set -eu

if [ "$#" -lt 2 ]; then
  echo "usage: unpack-lang-tests.sh <lang> <archive-path> [--e2e-executables <path>]" >&2
  exit 2
fi

lang=$1
archive=$2
shift 2

e2e_executables=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --e2e-executables)
      shift
      e2e_executables=${1:-}
      [ -n "$e2e_executables" ] || { echo "error: --e2e-executables requires a path" >&2; exit 2; }
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      exit 2
      ;;
  esac
  shift
done

if [ ! -f "$archive" ]; then
  echo "error: archive not found: $archive" >&2
  exit 1
fi

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=${MIMOID_REPO_ROOT:-$(CDPATH='' cd -- "$script_dir/../.." && pwd)}

dest_debug="$repo_root/languages/$lang/target/debug"
mkdir -p "$dest_debug"
tmp=$(mktemp -d "$dest_debug/.unpack-lang-tests.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

magic=$(od -An -tx1 -N4 "$archive" | tr -d ' \n')
if [ "$magic" = "28b52ffd" ]; then
  command -v zstd >/dev/null 2>&1 || {
    echo "error: zstd is required to extract $archive" >&2
    exit 1
  }
  zstd -dc "$archive" | tar -xf - -C "$tmp"
else
  tar -xzf "$archive" -C "$tmp"
fi

if [ ! -f "$tmp/COMMIT_SHA" ]; then
  echo "error: COMMIT_SHA missing in archive $archive" >&2
  exit 1
fi

expected_sha=$(tr -d ' \r\n' < "$tmp/COMMIT_SHA")
actual_sha=${MIMOID_EXPECTED_SHA:-$(git -C "$repo_root" rev-parse HEAD)}
if [ -z "$expected_sha" ] || [ "$expected_sha" != "$actual_sha" ]; then
  echo "error: COMMIT_SHA mismatch: archive=$expected_sha expected=$actual_sha" >&2
  exit 1
fi

if [ "$lang" != "emet" ] || [ "${LIBPEGHS_REQUIRE_SHARED:-0}" = "1" ]; then
  . "$script_dir/libpeghs-env.sh"
fi

if [ ! -s "$tmp/executables.tsv" ] || [ ! -d "$tmp/files" ]; then
  echo "error: invalid archive contents in $archive" >&2
  exit 1
fi

# Move extracted files inside the same filesystem to avoid duplicating GBs of binaries.
if [ -d "$tmp/files/deps" ]; then
  mkdir -p "$dest_debug/deps"
  for item in "$tmp/files/deps"/*; do
    [ -e "$item" ] || continue
    mv -f "$item" "$dest_debug/deps/"
  done
  rmdir "$tmp/files/deps"
fi
for item in "$tmp/files"/*; do
  [ -e "$item" ] || continue
  mv -f "$item" "$dest_debug/"
done
mv -f "$tmp/executables.tsv" "$dest_debug/executables.tsv"

while IFS='	' read -r kind name rel; do
  [ -n "$rel" ] || continue
  exe="$dest_debug/$rel"
  if [ ! -f "$exe" ]; then
    echo "error: missing unpacked executable: $exe" >&2
    exit 1
  fi
  [ -x "$exe" ] || chmod +x "$exe"
done < "$dest_debug/executables.tsv"

if [ -n "$e2e_executables" ]; then
  mkdir -p "$(dirname "$e2e_executables")"
  : > "$e2e_executables"
  while IFS='	' read -r kind name rel; do
    [ "$kind" = "test" ] || continue
    case "$name" in
      e2e|adr012[4-9]*|adr013*|adr014*|adr015*|adr016*|adr017*|adr018*|adr019*|adr02*|adr03*)
        printf '%s\t%s/%s\n' "$name" "$dest_debug" "$rel" >> "$e2e_executables"
        ;;
    esac
  done < "$dest_debug/executables.tsv"
fi
