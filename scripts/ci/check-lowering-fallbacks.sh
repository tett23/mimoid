#!/bin/sh
# ADR 0307 A3: a lowering must not give `()`, `0` or a pattern that matches everything for a form
# that it does not read. A line that gives one of them on purpose ends in `// ADR 0307: <reason>`.
# The frontends join the list when they implement the ADR.
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
cd "${1:-$repo_root}"

value='((ir::)?unit\(\)|int\(0\)|Pat::Wild)'
found=$(
  grep -nE \
    -e "(scalar|Ok|Some|push|unwrap_or)\($value" \
    -e "(=>|\|\||\|[a-z_]+\|) *(mimoid_lang_common::)?$value" \
    -e "^ *(mimoid_lang_common::)?$value;?$" \
    -e 'unwrap_or_else\((ir::)?unit\)' \
    -e '=> (l|r|lhs|rhs),$' \
    languages/idris2/src/lower.rs languages/idris2/src/lower/blocks.rs \
    languages/idris2/src/lower/classes.rs /dev/null |
    grep -vE '// ADR 0307: .+$' || true
)
if [ -n "$found" ]; then
  printf '%s\n' "$found" >&2
  echo "error: a lowering falls back to a value; report an unsupported form, or end the line with \`// ADR 0307: <reason>\`" >&2
  exit 1
fi
