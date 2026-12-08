#!/bin/sh
# ADR 0001 / ADR 0005 compatibility wrapper around scripts/ci/needs-build.sh:
# outputs "true" when changes are documentation-only, "false" otherwise.
set -eu

repo_root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
needs_build=$(sh "$repo_root/scripts/ci/needs-build.sh")
if [ "$needs_build" = "false" ]; then
  printf 'true\n'
else
  printf 'false\n'
fi
