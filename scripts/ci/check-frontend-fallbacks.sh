#!/bin/sh
# Find the places of a language frontend that lower to `()`, `0` or a wildcard pattern (ADR 0307 A3).
# A form without a lowering must be an error. A line where the value is right ends with
# `// checked: <why>`.
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
# The frontends that follow ADR 0307. Add the others when they do.
files=${*:-"$repo_root/languages/koka/src/lower.rs $repo_root/languages/ocaml/src/lower.rs $repo_root/languages/ocaml/src/lower/*.rs"}

status=0
for file in $files; do
  # The `Pat::Wild =>` arms read a pattern, they do not make one.
  found=$(grep -nE '\bunit\(\)|unwrap_or_else\(unit\)|\bint\(0\)|Pat::Wild\b' "$file" |
    grep -vE '// checked: .|Pat::Wild =>|^[0-9]+:[[:space:]]*//' || true)
  if [ -n "$found" ]; then
    printf '%s\n' "$found" | sed "s|^|$file:|; s|\$| (needs an error, or a \`// checked:\` reason)|" >&2
    status=1
  fi
done
exit "$status"
