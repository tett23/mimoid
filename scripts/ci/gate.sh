#!/bin/sh
# Final CI gate evaluating toJSON(needs) for required jobs (ADR 0005 I5).
set -eu

NAMES=${GATE_NAMES:-"changes rust"}
if [ "${1-}" = "--names" ]; then
  printf '%s\n' $NAMES
  exit 0
fi

command -v jq >/dev/null 2>&1 || {
  echo "gate.sh needs jq" >&2
  exit 1
}

JSON=$(cat)
printf '%s\n' "$JSON" | jq -e 'type == "object"' >/dev/null 2>&1 || {
  echo "gate: needs context is not a JSON object" >&2
  exit 1
}

BAD=
for n in $NAMES; do
  r=$(printf '%s\n' "$JSON" | jq -r --arg n "$n" '.[$n].result // "missing"')
  case "$r" in
    success | skipped) ;;
    *)
      echo "gate: $n: $r" >&2
      BAD=1
      ;;
  esac
done

[ -z "$BAD" ]
