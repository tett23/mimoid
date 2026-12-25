#!/bin/sh
# A value or pattern that also stands for "no lowering" in a frontend needs a reason (ADR 0307, A3):
# `default: ` and the reason in a comment on the same line or on the line before.
# A frontend is checked once it follows ADR 0307.
set -eu

HERE=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
ROOT=${1:-$HERE/../..}

STATUS=0
for f in languages/scala3/src/lower.rs languages/scala3/src/lower/exceptions.rs; do
  awk -v file="$f" '
    /(^|[^_[:alnum:]])(unit\(\)|int\((0|1)\)|bool_lit\(false\)|Pat::Wild([^_[:alnum:]]|$)|unwrap_or_else\(unit\))/ {
      if ($0 !~ /default: / && before !~ /default: /) {
        printf "%s:%d: no reason for the default value:%s\n", file, NR, $0
        bad = 1
      }
    }
    { before = $0 }
    END { exit bad }
  ' "$ROOT/$f" || STATUS=1
done
[ "$STATUS" -ne 0 ] || echo "check-frontend-defaults: OK"
exit "$STATUS"
