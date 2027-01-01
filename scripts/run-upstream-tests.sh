#!/bin/sh
# Build the ADR 0357 runner without changing the compiler workspace.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
build_dir=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-upstream.XXXXXXXX")
trap 'rm -rf "$build_dir"' EXIT
trap 'exit 1' HUP INT TERM
if [ "${1-}" = --self-test ]; then
    shift
    MIMOID_SOURCE_ROOT="$root" rustc --edition=2024 --test "$root/scripts/upstream/main.rs" -o "$build_dir/runner"
else
    MIMOID_SOURCE_ROOT="$root" rustc --edition=2024 "$root/scripts/upstream/main.rs" -o "$build_dir/runner"
fi
"$build_dir/runner" "$@"
