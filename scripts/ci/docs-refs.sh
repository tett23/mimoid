#!/bin/sh
# Verify that every docs/ file referenced by Rust sources, tests, Cargo.toml,
# or scripts is listed in scripts/ci/needs-build.sh --list (ADR 0005 I4).
set -eu

HERE=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
ROOT=${1:-$HERE/../..}
LIST=$(sh "$HERE/needs-build.sh" --list)

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

{
  [ ! -d "$ROOT/src" ] || find "$ROOT/src" -type f -name '*.rs'
  [ ! -d "$ROOT/tests" ] || find "$ROOT/tests" -type f -name '*.rs'
  [ ! -f "$ROOT/Cargo.toml" ] || printf '%s\n' "$ROOT/Cargo.toml"
  [ ! -d "$ROOT/scripts" ] || find "$ROOT/scripts" -type f -name '*.sh'
} | LC_ALL=C sort | while IFS= read -r f; do
  case "$f" in
    */scripts/ci/test.sh | */scripts/ci/docs-refs.sh | */scripts/ci/needs-build.sh | */scripts/ci/check-adr-tests.sh) continue ;;
    */scripts/ci-docs-only.sh | */scripts/test-ci-docs-only.sh | */scripts/test-ci-budget.sh | */scripts/test-ci-run-metrics.sh | */scripts/test-adr0151.sh) continue ;;
    */tests/zero_skipped_tests_budget_adr0113.rs) continue ;;
  esac
  printf '%s\n' "$f"
done >"$WORK/files"

STATUS=0

: >"$WORK/built"
while IFS= read -r f; do
  grep -nF '"docs"' "$f" 2>/dev/null | grep -vF 'docs-refs: docs/' | cut -d: -f1 | sed "s|^|${f#"$ROOT"/}:|" >>"$WORK/built" || true
done <"$WORK/files"
if [ -s "$WORK/built" ]; then
  echo 'docs-refs: lines building a path from "docs" must include docs-refs: docs/<path> comment (ADR 0005 I4):' >&2
  sed 's/^/  /' "$WORK/built" >&2
  STATUS=1
fi

: >"$WORK/refs"
while IFS= read -r f; do
  grep -hoE 'docs/[A-Za-z0-9_./-]*\.(md|toml|txt|json)' "$f" 2>/dev/null >>"$WORK/refs" || true
done <"$WORK/files"

: >"$WORK/missing"
LC_ALL=C sort -u "$WORK/refs" | while IFS= read -r ref; do
  [ -z "$ref" ] && continue
  case "$ref" in
    */adr/* | docs/adr/*) continue ;;
  esac
  printf '%s\n' "$LIST" | grep -qxF "$ref" || printf '%s\n' "$ref"
done >"$WORK/missing"

if [ -s "$WORK/missing" ]; then
  echo "docs-refs: referenced docs/ files must be listed in BUILD_DOCS inside scripts/ci/needs-build.sh (ADR 0005 I4):" >&2
  sed 's/^/  /' "$WORK/missing" >&2
  STATUS=1
fi

exit "$STATUS"
