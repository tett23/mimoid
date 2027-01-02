#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
compute_cmd="$repo_root/bin/ci-run-compute-seconds"
queue_cmd="$repo_root/bin/ci-macos-queue-seconds"
budgets_file="$repo_root/docs/budgets-ci-run.md"

assert_eq() {
  name=$1
  expected=$2
  actual=$3
  if [ "$actual" != "$expected" ]; then
    printf 'FAIL %s: expected %s, got %s\n' "$name" "$expected" "$actual" >&2
    exit 1
  fi
  printf 'PASS %s\n' "$name"
}

assert_fail() {
  name=$1
  shift
  if "$@" >/dev/null 2>&1; then
    printf 'FAIL %s: expected non-zero exit\n' "$name" >&2
    exit 1
  fi
  printf 'PASS %s\n' "$name"
}

# adr0482_i1_existing_budgets_and_scripts_unchanged
first_table_rows=$(awk '
  /^\| 名前 \| 指標と単位 \| 比較 \| 値 \| 計測のコマンド \| ADR \|$/ { in_table = 1; next }
  in_table && /^\|[ \t:|-]*$/ { next }
  in_table && /^\|/ { count++; print; next }
  in_table { exit }
  END { print "COUNT=" count }
' "$repo_root/docs/budgets.md")
assert_eq "adr0482_i1_existing_budgets_and_scripts_unchanged: docs/budgets.md first table row count" \
  "COUNT=2" "$(printf '%s\n' "$first_table_rows" | tail -n 1)"
sh "$repo_root/scripts/test-ci-budget.sh" >/dev/null
printf 'PASS adr0482_i1_existing_budgets_and_scripts_unchanged: test-ci-budget.sh passes\n'

tmp=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-test-ci-run-metrics.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

# Sample jobs JSON:
# - job 1 (ubuntu-latest): created 00:00:00Z, started 00:05:00Z (300s wait), completed 00:06:40Z (100s compute)
# - job 2 (macos-15):      created 00:00:00Z, started 00:00:10Z (10s wait),  completed 00:04:20Z (250s compute)
# - job 3 (macos-15):      created 00:00:00Z, started 00:02:00Z (120s wait), completed 00:02:00Z (0s compute)
# - job 4 (macos-15, skipped): created 00:00:00Z, started 00:10:00Z, completed 00:15:00Z -> ignored
cat > "$tmp/sample.json" <<'JSON'
{
  "jobs": [
    {
      "name": "changes",
      "labels": ["ubuntu-latest"],
      "conclusion": "success",
      "created_at": "2027-01-02T00:00:00Z",
      "started_at": "2027-01-02T00:05:00Z",
      "completed_at": "2027-01-02T00:06:40Z"
    },
    {
      "name": "rust (macos-15)",
      "labels": ["macos-15"],
      "conclusion": "success",
      "created_at": "2027-01-02T00:00:00Z",
      "started_at": "2027-01-02T00:00:10Z",
      "completed_at": "2027-01-02T00:04:20Z"
    },
    {
      "name": "empty-macos",
      "labels": ["self-hosted-or-extra", "macos-15"],
      "conclusion": "failure",
      "created_at": "2027-01-02T00:00:00.500Z",
      "started_at": "2027-01-02T00:02:00.500Z",
      "completed_at": "2027-01-02T00:02:00.500Z"
    },
    {
      "name": "skipped-macos",
      "labels": ["macos-15"],
      "conclusion": "skipped",
      "created_at": "2027-01-02T00:00:00Z",
      "started_at": "2027-01-02T00:10:00Z",
      "completed_at": "2027-01-02T00:15:00Z"
    }
  ]
}
JSON

cat > "$tmp/docs-only.json" <<'JSON'
{
  "jobs": [
    {
      "name": "changes",
      "labels": ["ubuntu-latest"],
      "conclusion": "success",
      "created_at": "2027-01-02T00:00:00Z",
      "started_at": "2027-01-02T00:00:05Z",
      "completed_at": "2027-01-02T00:00:25Z"
    },
    {
      "name": "rust (macos-15)",
      "labels": ["macos-15"],
      "conclusion": "skipped",
      "created_at": "2027-01-02T00:00:25Z",
      "started_at": null,
      "completed_at": null
    }
  ]
}
JSON

cat > "$tmp/empty-jobs.json" <<'JSON'
{"jobs": []}
JSON

cat > "$tmp/reversed-compute.json" <<'JSON'
{
  "jobs": [
    {
      "name": "bad",
      "labels": ["ubuntu-latest"],
      "conclusion": "success",
      "created_at": "2027-01-02T00:00:00Z",
      "started_at": "2027-01-02T00:05:00Z",
      "completed_at": "2027-01-02T00:04:00Z"
    }
  ]
}
JSON

cat > "$tmp/reversed-queue.json" <<'JSON'
{
  "jobs": [
    {
      "name": "bad-macos",
      "labels": ["macos-15"],
      "conclusion": "success",
      "created_at": "2027-01-02T00:05:00Z",
      "started_at": "2027-01-02T00:04:00Z",
      "completed_at": "2027-01-02T00:06:00Z"
    }
  ]
}
JSON

printf '{bad json\n' > "$tmp/malformed.json"

cat > "$tmp/bad-timestamp.json" <<'JSON'
{
  "jobs": [
    {
      "name": "bad-ts",
      "labels": ["macos-15"],
      "conclusion": "success",
      "created_at": "2027-01-02T00:00:00Z",
      "started_at": "not-a-timestamp",
      "completed_at": "2027-01-02T00:02:00Z"
    }
  ]
}
JSON

# adr0482_i2_compute_seconds_sums_non_skipped_and_rejects_bad_input
out_compute=$(MIMOID_CI_JOBS_JSON="$tmp/sample.json" sh "$compute_cmd")
assert_eq "adr0482_i2_compute_seconds_sums_non_skipped_and_rejects_bad_input: sample env sum" "350" "$out_compute"

out_compute_arg=$(MIMOID_CI_JOBS_JSON="$tmp/missing.json" sh "$compute_cmd" "$tmp/docs-only.json")
assert_eq "adr0482_i2_compute_seconds_sums_non_skipped_and_rejects_bad_input: arg overrides env" "20" "$out_compute_arg"

sh "$compute_cmd" --help >/dev/null
printf 'PASS adr0482_i2_compute_seconds_sums_non_skipped_and_rejects_bad_input: --help exits 0\n'

assert_fail "adr0482_i2: fails on completed_at < started_at" \
  env MIMOID_CI_JOBS_JSON="$tmp/reversed-compute.json" sh "$compute_cmd"
assert_fail "adr0482_i2: fails on empty jobs" \
  env MIMOID_CI_JOBS_JSON="$tmp/empty-jobs.json" sh "$compute_cmd"
assert_fail "adr0482_i2: fails on malformed JSON" \
  env MIMOID_CI_JOBS_JSON="$tmp/malformed.json" sh "$compute_cmd"
assert_fail "adr0482_i2: fails on missing file" \
  env MIMOID_CI_JOBS_JSON="$tmp/no-such-file.json" sh "$compute_cmd"
assert_fail "adr0482_i2: fails when input path unset" \
  env -u MIMOID_CI_JOBS_JSON sh "$compute_cmd"
assert_fail "adr0482_i2: fails on invalid timestamp" \
  env MIMOID_CI_JOBS_JSON="$tmp/bad-timestamp.json" sh "$compute_cmd"

# adr0482_i3_macos_queue_seconds_max_and_zero_when_absent
out_queue=$(MIMOID_CI_JOBS_JSON="$tmp/sample.json" sh "$queue_cmd")
assert_eq "adr0482_i3_macos_queue_seconds_max_and_zero_when_absent: macos-15 max wait" "120" "$out_queue"

out_queue_none=$(MIMOID_CI_JOBS_JSON="$tmp/docs-only.json" sh "$queue_cmd")
assert_eq "adr0482_i3_macos_queue_seconds_max_and_zero_when_absent: docs-only returns 0" "0" "$out_queue_none"

sh "$queue_cmd" --help >/dev/null
printf 'PASS adr0482_i3_macos_queue_seconds_max_and_zero_when_absent: --help exits 0\n'

assert_fail "adr0482_i3: fails on started_at < created_at" \
  env MIMOID_CI_JOBS_JSON="$tmp/reversed-queue.json" sh "$queue_cmd"
assert_fail "adr0482_i3: fails on malformed JSON" \
  env MIMOID_CI_JOBS_JSON="$tmp/malformed.json" sh "$queue_cmd"
assert_fail "adr0482_i3: fails on missing file" \
  env MIMOID_CI_JOBS_JSON="$tmp/no-such-file.json" sh "$queue_cmd"
assert_fail "adr0482_i3: fails on invalid timestamp" \
  env MIMOID_CI_JOBS_JSON="$tmp/bad-timestamp.json" sh "$queue_cmd"

# adr0482_i4_i5_budgets_ci_run_table_and_token_stripped_env
[ -f "$budgets_file" ] || {
  printf 'FAIL adr0482_i4_i5: missing %s\n' "$budgets_file" >&2
  exit 1
}

us=$(printf '\037')
rows=$(awk -v US="$us" '
  function trim(s) { gsub(/^[ \t]+|[ \t]+$/, "", s); return s }
  function cells(line, arr,   n, i) {
    gsub(/\\\|/, "\001", line)
    sub(/^[ \t]*\|/, "", line); sub(/\|[ \t]*$/, "", line)
    n = split(line, arr, "|")
    for (i = 1; i <= n; i++) {
      arr[i] = trim(arr[i]); gsub(/\001/, "|", arr[i])
      if (arr[i] ~ /^`.*`$/) arr[i] = substr(arr[i], 2, length(arr[i]) - 2)
    }
    return n
  }
  state == 0 {
    n = cells($0, h)
    if (n == 6 && h[1] == "名前" && h[2] == "指標と単位" && h[3] == "比較" && h[4] == "値" && h[5] == "計測のコマンド" && h[6] == "ADR") { state = 1; found = 1 }
    next
  }
  state == 1 { state = 2; if ($0 ~ /^[ \t]*\|[ \t:|-]*$/) next }
  state == 2 {
    if ($0 !~ /^[ \t]*\|/) { state = 3; next }
    n = cells($0, c)
    if (n != 6) { print "E" US NR US "cell count=" n; next }
    print "R" US c[1] US c[2] US c[3] US c[4] US c[5] US c[6]
  }
  END { if (!found) print "NOHEADER" }
' "$budgets_file")

[ "$rows" != "NOHEADER" ] || {
  printf 'FAIL adr0482_i4_i5: missing budget table header\n' >&2
  exit 1
}

row_count=0
results_file="$tmp/ci-run-budget-results"
printf 'budget-check-results 1%sdocs/budgets-ci-run.md%sdeadbeef\n' "$us" "$us" > "$results_file"

old_ifs=$IFS
nl='
'
IFS=$nl
for row in $rows; do
  IFS=$us
  set -- $row$us
  IFS=$nl
  [ "$1" = "R" ] || {
    printf 'FAIL adr0482_i4_i5: unexpected E row: %s\n' "$row" >&2
    exit 1
  }
  row_count=$((row_count + 1))
  val=$(cd "$repo_root" && env -u GH_TOKEN -u GITHUB_TOKEN -u GH_ENTERPRISE_TOKEN -u GITHUB_ENTERPRISE_TOKEN MIMOID_CI_JOBS_JSON="$tmp/sample.json" sh -c "$6")
  case $val in
    ''|*[!0-9]*)
      printf 'FAIL adr0482_i4_i5: non-numeric output for %s: %s\n' "$2" "$val" >&2
      exit 1 ;;
  esac
  printf 'R%s%s%s%s%s%s%s%s%s%s%s%s%s%s\n' "$us" "$2" "$us" "$3" "$us" "$4" "$us" "$5" "$us" "$6" "$us" "$7" "$us" "$val" >> "$results_file"
done
IFS=$old_ifs

assert_eq "adr0482_i4_i5_budgets_ci_run_table_and_token_stripped_env: row count" "2" "$row_count"
r1_val=$(awk -F "$us" 'NR == 2 { print $8 }' "$results_file")
r2_val=$(awk -F "$us" 'NR == 3 { print $8 }' "$results_file")
assert_eq "adr0482_i4_i5: row 1 compute value" "350" "$r1_val"
assert_eq "adr0482_i4_i5: row 2 macos-15 queue value" "120" "$r2_val"
