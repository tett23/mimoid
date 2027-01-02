#!/bin/sh
# Build a language crate's test executables and compiler binary once and pack them (ADR 0479).
# usage: pack-lang-tests.sh <lang> <out-archive>
set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: pack-lang-tests.sh <lang> <out-archive>" >&2
  exit 2
fi

lang=$1
out_archive=$2
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=${MIMOID_REPO_ROOT:-$(CDPATH='' cd -- "$script_dir/../.." && pwd)}
manifest="$repo_root/languages/$lang/Cargo.toml"

if [ ! -f "$manifest" ]; then
  echo "error: missing manifest: $manifest" >&2
  exit 1
fi

command -v jq >/dev/null 2>&1 || {
  echo "error: jq is required" >&2
  exit 1
}

if [ "$lang" != "emet" ]; then
  LIBPEGHS_DIR=${LIBPEGHS_DIR:-"$repo_root/languages/.libpeghs/b4d5179"}
  export LIBPEGHS_DIR
  . "$script_dir/libpeghs-env.sh"
fi

CARGO_INCREMENTAL=0
CARGO_PROFILE_TEST_DEBUG=0
CARGO_PROFILE_DEV_DEBUG=0
export CARGO_INCREMENTAL CARGO_PROFILE_TEST_DEBUG CARGO_PROFILE_DEV_DEBUG

commit_sha=${MIMOID_COMMIT_SHA:-$(git -C "$repo_root" rev-parse HEAD)}

tmp=$(mktemp -d "${TMPDIR:-/tmp}/pack-lang-tests.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

cargo +stable test --manifest-path "$manifest" --all-targets --no-run \
  --message-format=json-render-diagnostics > "$tmp/msgs.jsonl"
cargo +stable build --manifest-path "$manifest" --bins \
  --message-format=json-render-diagnostics >> "$tmp/msgs.jsonl"

mkdir -p "$tmp/stage/files"
printf '%s\n' "$commit_sha" > "$tmp/stage/COMMIT_SHA"

jq -r '
  select(.reason == "compiler-artifact" and .executable != null)
  | .executable as $exe
  | select($exe | contains("/target/debug/"))
  | ($exe | sub("^.*/target/debug/"; "")) as $rel
  | if (.target.kind | index("test")) then
      ["test", .target.name, $rel]
    elif (.profile.test == true and (.target.kind | index("lib"))) then
      ["lib_test", .target.name, $rel]
    elif (.profile.test == true and (.target.kind | index("bin"))) then
      ["bin_test", .target.name, $rel]
    elif (.profile.test == false and (.target.kind | index("bin"))) then
      ["bin", .target.name, $rel]
    else empty end
  | @tsv
' "$tmp/msgs.jsonl" | LC_ALL=C sort -u > "$tmp/stage/executables.tsv"

if [ ! -s "$tmp/stage/executables.tsv" ]; then
  echo "error: no executables produced for languages/$lang" >&2
  exit 1
fi

target_debug="$repo_root/languages/$lang/target/debug"
cut -f3 "$tmp/stage/executables.tsv" | LC_ALL=C sort -u | while IFS= read -r rel; do
  [ -n "$rel" ] || continue
  src="$target_debug/$rel"
  if [ ! -x "$src" ]; then
    echo "error: missing executable: $src" >&2
    exit 1
  fi
  dst="$tmp/stage/files/$rel"
  mkdir -p "$(dirname "$dst")"
  ln "$src" "$dst" 2>/dev/null || cp -p "$src" "$dst"
done

mkdir -p "$(dirname "$out_archive")"
if command -v zstd >/dev/null 2>&1; then
  # The test executables share most of their code, which only a long window finds. 27 is the
  # longest window that `zstd -d` reads without an option.
  tar -cf - -C "$tmp/stage" . | zstd -q -T0 -1 --long=27 -o "$out_archive"
else
  tar -czf "$out_archive" -C "$tmp/stage" .
fi
