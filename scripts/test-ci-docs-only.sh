#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
target="$repo_root/scripts/ci-docs-only.sh"

check_case() {
  name=$1
  expected=$2
  input=$3
  actual=$(printf '%s' "$input" | sh "$target") || {
    printf 'FAIL %s: script exited non-zero\n' "$name" >&2
    exit 1
  }
  if [ "$actual" != "$expected" ]; then
    printf 'FAIL %s: expected %s, got %s\n' "$name" "$expected" "$actual" >&2
    exit 1
  fi
  printf 'PASS %s\n' "$name"
}

check_case "ADR 0001 I3: empty input returns false" "false" ""
check_case "ADR 0001 I2: docs/research file only returns true" "true" "docs/research/llvm-optimizations-and-purity.md
"
check_case "ADR 0001 I2: docs/budgets.md only returns true" "true" "docs/budgets.md
"
check_case "ADR 0001 I2: new subdirectory under docs/ returns true" "true" "docs/custom/note.md
"
check_case "ADR 0001 I2: README.md and README.ja.md only returns true" "true" "README.md
README.ja.md
"
check_case "ADR 0001 I2: root LICENSE and CONTRIBUTING files return true" "true" "LICENSE
CONTRIBUTING.md
"
check_case "ADR 0001 I3: rename from docs/ to src/ returns false" "false" "docs/a.md
src/a.rs
"
check_case "ADR 0001 I3: workflow change returns false" "false" ".github/workflows/ci.yml
"
check_case "ADR 0001 I3: mixed docs and src returns false" "false" "docs/adr/0001-ci-docs-only-and-time-budget.md
src/lib.rs
"
