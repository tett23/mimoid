#!/bin/sh
# Write changed file paths, one per line, without rename detection or C-quoting
# (ADR 0005, tett23/golem ADR 0021 / 0070).
#
#   changed-paths.sh EVENT [BASE HEAD]
#
# pull_request: git diff BASE...HEAD (from merge-base)
# push:         git diff BASE..HEAD (exit 3 when BASE is empty or all zeros)
set -eu

[ $# -ge 1 ] || {
  echo "usage: changed-paths.sh EVENT [BASE HEAD]" >&2
  exit 2
}

EVENT=$1
BASE=${2-}
HEAD=${3-}

case "$EVENT" in
  pull_request) RANGE="$BASE...$HEAD" ;;
  push)
    case "$BASE" in
      *[!0]*) RANGE="$BASE..$HEAD" ;;
      *) exit 3 ;;
    esac
    ;;
  *) exit 3 ;;
esac

[ -n "$BASE" ] && [ -n "$HEAD" ] || exit 3
git -c core.quotePath=false diff --no-renames --name-only "$RANGE"
