#!/bin/sh
set -eu

if [ "$#" -ne 3 ]; then
  echo "usage: $0 TAG COMMIT ARCHIVE_DIRECTORY" >&2
  exit 2
fi
tag=$1
commit=$2
directory=$3
case "$tag" in
  v|*[!A-Za-z0-9._+-]*) echo "invalid release tag: $tag" >&2; exit 2 ;;
  v*) ;;
  *) echo "invalid release tag: $tag" >&2; exit 2 ;;
esac
case "$commit" in
  *[!0-9a-f]*) echo "invalid release commit" >&2; exit 2 ;;
esac
[ "${#commit}" -eq 40 ] || { echo "invalid release commit" >&2; exit 2; }

cd "$directory"
sums_tmp=$(mktemp "./.mimoid-sha256.XXXXXX")
trap 'rm -f "$sums_tmp"' EXIT
for host in aarch64-apple-darwin x86_64-unknown-linux-gnu; do
  name="mimoid-$tag-$host"
  archive="$name.tar.gz"
  if [ ! -f "$archive" ] || [ ! -f "$archive.sha256" ]; then
    echo "missing archive or checksum: $archive" >&2
    exit 1
  fi
  reported=$(tar -xzOf "$archive" "$name/BUILD-COMMIT")
  if [ "$reported" != "$commit" ]; then
    echo "wrong build commit in $archive" >&2
    exit 1
  fi
  actual=$(shasum -a 256 "$archive")
  if [ "$(cat "$archive.sha256")" != "$actual" ]; then
    echo "checkpoint checksum mismatch: $archive" >&2
    exit 1
  fi
  printf '%s\n' "$actual" >> "$sums_tmp"
done
mv "$sums_tmp" SHA256SUMS
