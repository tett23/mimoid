#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
elapsed_cmd="$repo_root/bin/ci-elapsed-seconds"
check_cmd="$repo_root/bin/check-ci-budget"

assert_fail() {
  name=$1
  shift
  if "$@" >/dev/null 2>&1; then
    printf 'FAIL %s: expected non-zero exit\n' "$name" >&2
    exit 1
  fi
  printf 'PASS %s\n' "$name"
}

now=$(date +%s)

out=$(MIMOID_CI_STARTED_AT=$((now - 10)) sh "$elapsed_cmd")
case $out in
  ''|*[!0-9]*)
    printf 'FAIL ADR 0001 A2: ci-elapsed-seconds non-numeric output: %s\n' "$out" >&2
    exit 1 ;;
esac
if [ "$out" -lt 10 ] || [ "$out" -gt 15 ]; then
  printf 'FAIL ADR 0001 A2: ci-elapsed-seconds out of range: %s\n' "$out" >&2
  exit 1
fi
printf 'PASS ADR 0001 A2: ci-elapsed-seconds returns non-negative elapsed seconds\n'

out_prev=$(MIMOID_CI_STARTED_AT=$((now - 5)) MIMOID_CI_PREVIOUS_SECONDS=20 sh "$elapsed_cmd")
if [ "$out_prev" -lt 25 ] || [ "$out_prev" -gt 30 ]; then
  printf 'FAIL ADR 0001 A2: ci-elapsed-seconds did not add previous seconds: %s\n' "$out_prev" >&2
  exit 1
fi
printf 'PASS ADR 0001 A2: ci-elapsed-seconds adds previous seconds\n'

assert_fail "ADR 0001 A2: ci-elapsed-seconds fails when MIMOID_CI_STARTED_AT is missing" \
  env -u MIMOID_CI_STARTED_AT sh "$elapsed_cmd"

assert_fail "ADR 0001 A2: ci-elapsed-seconds fails when clock moves backwards" \
  env MIMOID_CI_STARTED_AT=$((now + 60)) sh "$elapsed_cmd"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/repo/.dotfiles/bin" "$tmp/repo/bin" "$tmp/repo/docs" "$tmp/runner"
cp "$check_cmd" "$tmp/repo/bin/check-ci-budget"
: > "$tmp/repo/docs/budgets.md"

run_budget_mock() {
  name=$1
  expect_code=$2
  mock_body=$3

  cat > "$tmp/repo/.dotfiles/bin/budget-check" <<EOF
#!/bin/sh
set -eu
out=\$2
$mock_body
EOF
  chmod +x "$tmp/repo/.dotfiles/bin/budget-check"
  : > "$tmp/gh_out"

  set +e
  (
    cd "$tmp/repo"
    RUNNER_TEMP="$tmp/runner" GITHUB_OUTPUT="$tmp/gh_out" sh bin/check-ci-budget
  ) >/dev/null 2>&1
  rc=$?
  set -e

  if [ "$rc" -ne "$expect_code" ]; then
    printf 'FAIL %s: expected exit %s, got %s\n' "$name" "$expect_code" "$rc" >&2
    exit 1
  fi
  printf 'PASS %s\n' "$name"
}

us=$(printf '\037')

run_budget_mock "ADR 0001 A2: check-ci-budget passes at exactly 300 seconds" 0 "
printf 'budget-check-results 1${us}docs/budgets.md${us}abc\n' > \"\$out\"
printf 'R${us}GitHub Actions CI${us}s${us}<=${us}300${us}bin/ci-elapsed-seconds${us}ADR 0001 A2${us}300\n' >> \"\$out\"
"

recorded=$(cat "$tmp/gh_out")
if [ "$recorded" != "elapsed_seconds=300" ]; then
  printf 'FAIL ADR 0001 A2: expected elapsed_seconds=300, got %s\n' "$recorded" >&2
  exit 1
fi

run_budget_mock "ADR 0001 A2: check-ci-budget fails at 301 seconds" 1 "
printf 'budget-check-results 1${us}docs/budgets.md${us}abc\n' > \"\$out\"
printf 'R${us}GitHub Actions CI${us}s${us}<=${us}300${us}bin/ci-elapsed-seconds${us}ADR 0001 A2${us}301\n' >> \"\$out\"
"

run_budget_mock "ADR 0001 A2: check-ci-budget fails when measurement row is missing" 1 "
printf 'budget-check-results 1${us}docs/budgets.md${us}abc\n' > \"\$out\"
"
