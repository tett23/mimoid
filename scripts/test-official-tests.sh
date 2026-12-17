#!/bin/sh
# Verify ADR 0097 I1-I3 invariants using temporary mock repositories and mock compilers.
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
fetch_cmd="$repo_root/scripts/fetch-lang-tests.sh"
run_cmd="$repo_root/scripts/run-official-tests.sh"

tmp=$(mktemp -d "${TMPDIR:-/tmp}/test-official-tests.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

# Create a mock upstream git repository with a small test tree
upstream="$tmp/upstream-haskell"
mkdir -p "$upstream/testsuite/tests/basic"
git -C "$upstream" init -q -b main
git -C "$upstream" config user.name "test"
git -C "$upstream" config user.email "test@example.com"
printf 'main = putStrLn "hello"\n' > "$upstream/testsuite/tests/basic/T001.hs"
printf 'main = putStrLn "world"\n' > "$upstream/testsuite/tests/basic/T002.hs"
git -C "$upstream" add testsuite/tests
git -C "$upstream" commit -q -m "initial tests"
rev=$(git -C "$upstream" rev-parse HEAD)

# Create a mock workspace with .gitignore and manifest
ws="$tmp/workspace"
mkdir -p "$ws/languages/haskell"
cp "$repo_root/.gitignore" "$ws/.gitignore"
git -C "$ws" init -q -b main
git -C "$ws" config user.name "test"
git -C "$ws" config user.email "test@example.com"
git -C "$ws" add .gitignore
git -C "$ws" commit -q -m "init workspace"

# Mock compiler binary: compiles a shell script that prints a line derived from input
mock_cc="$tmp/mock-mimoid-hs"
cat > "$mock_cc" <<'EOF'
#!/bin/sh
set -eu
src=""
out=""
emit="auto"
while [ "$#" -gt 0 ]; do
  case "$1" in
    -o) shift; out="$1" ;;
    --emit) shift; emit="$1" ;;
    -*) ;;
    *) src="$1" ;;
  esac
  shift
done
if [ "$emit" = "mcor" ]; then
  printf 'MCOR' > "$out"
  exit 0
fi
cat > "$out" <<'BIN'
#!/bin/sh
echo "hello"
BIN
chmod +x "$out"
EOF
chmod +x "$mock_cc"

adr0097_i1_fetch_idempotent_and_gitignored() {
  out1=$(MIMOID_REPO_ROOT="$ws" MIMOID_OFFICIAL_TESTS_REPO_HASKELL="$upstream" MIMOID_OFFICIAL_TESTS_REV_HASKELL="$rev" \
    sh "$fetch_cmd" haskell)
  case "$out1" in
    *"Fetched haskell official tests ($rev)"*) ;;
    *)
      printf 'FAIL adr0097_i1: unexpected first fetch output: %s\n' "$out1" >&2
      exit 1
      ;;
  esac

  out2=$(MIMOID_REPO_ROOT="$ws" MIMOID_OFFICIAL_TESTS_REPO_HASKELL="$upstream" MIMOID_OFFICIAL_TESTS_REV_HASKELL="$rev" \
    sh "$fetch_cmd" haskell)
  case "$out2" in
    *"already present"*) ;;
    *)
      printf 'FAIL adr0097_i1: expected idempotent skip on second run, got: %s\n' "$out2" >&2
      exit 1
      ;;
  esac

  tracked=$(git -C "$ws" ls-files languages/haskell/.official-tests)
  if [ -n "$tracked" ]; then
    printf 'FAIL adr0097_i1: fetched files should be gitignored, got tracked: %s\n' "$tracked" >&2
    exit 1
  fi
  ignored_status=$(git -C "$ws" status --short)
  if [ -n "$ignored_status" ]; then
    printf 'FAIL adr0097_i1: git status should be clean for ignored dir, got: %s\n' "$ignored_status" >&2
    exit 1
  fi
  printf 'PASS adr0097_i1_fetch_idempotent_and_gitignored\n'
}

adr0097_i2_unclassified_test_fails() {
  manifest="$ws/languages/haskell/official-tests.tsv"
  cat > "$manifest" <<'EOF'
path	status	tier	expect_mode	expect_value
testsuite/tests/basic/T001.hs	supported	smoke	stdout	hello
EOF
  # T002.hs is present on disk but missing from manifest
  set +e
  MIMOID_REPO_ROOT="$ws" MIMOID_COMPILER_BIN="$mock_cc" \
    sh "$run_cmd" --mode smoke --lang haskell >"$tmp/i2.out" 2>"$tmp/i2.err"
  rc=$?
  set -e
  if [ "$rc" -eq 0 ]; then
    printf 'FAIL adr0097_i2: expected non-zero exit when unclassified test exists\n' >&2
    exit 1
  fi
  if ! grep -q "unclassified=1" "$tmp/i2.out"; then
    printf 'FAIL adr0097_i2: expected unclassified=1 in summary, got:\n%s\n' "$(cat "$tmp/i2.out")" >&2
    exit 1
  fi
  printf 'PASS adr0097_i2_unclassified_test_fails\n'
}

adr0097_i3_supported_mismatch_fails_without_modifying_input() {
  manifest="$ws/languages/haskell/official-tests.tsv"
  t1="$ws/languages/haskell/.official-tests/testsuite/tests/basic/T001.hs"
  t2="$ws/languages/haskell/.official-tests/testsuite/tests/basic/T002.hs"
  before_t1=$(cksum "$t1")
  before_t2=$(cksum "$t2")

  # T002 expects "world" while mock compiler prints "hello" -> mismatch
  cat > "$manifest" <<'EOF'
path	status	tier	expect_mode	expect_value
testsuite/tests/basic/T001.hs	supported	smoke	stdout	hello
testsuite/tests/basic/T002.hs	supported	smoke	stdout	world
EOF
  set +e
  MIMOID_REPO_ROOT="$ws" MIMOID_COMPILER_BIN="$mock_cc" \
    sh "$run_cmd" --mode smoke --lang haskell >"$tmp/i3_fail.out" 2>"$tmp/i3_fail.err"
  rc=$?
  set -e
  if [ "$rc" -eq 0 ]; then
    printf 'FAIL adr0097_i3: expected non-zero exit on supported output mismatch\n' >&2
    exit 1
  fi
  if ! grep -q "supported_fail=1" "$tmp/i3_fail.out"; then
    printf 'FAIL adr0097_i3: expected supported_fail=1, got:\n%s\n' "$(cat "$tmp/i3_fail.out")" >&2
    exit 1
  fi
  after_t1=$(cksum "$t1")
  after_t2=$(cksum "$t2")
  if [ "$before_t1" != "$after_t1" ] || [ "$before_t2" != "$after_t2" ]; then
    printf 'FAIL adr0097_i3: input test files were modified\n' >&2
    exit 1
  fi

  # Now mark T002 as xfail and expect exit 0
  cat > "$manifest" <<'EOF'
path	status	tier	expect_mode	expect_value
testsuite/tests/basic/T001.hs	supported	smoke	stdout	hello
testsuite/tests/basic/T002.hs	xfail	smoke	stdout	world
EOF
  MIMOID_REPO_ROOT="$ws" MIMOID_COMPILER_BIN="$mock_cc" \
    sh "$run_cmd" --mode smoke --lang haskell >"$tmp/i3_pass.out" 2>"$tmp/i3_pass.err"
  if ! grep -q "supported_pass=1" "$tmp/i3_pass.out" || ! grep -q "xfail_expected=1" "$tmp/i3_pass.out"; then
    printf 'FAIL adr0097_i3: unexpected pass summary:\n%s\n' "$(cat "$tmp/i3_pass.out")" >&2
    exit 1
  fi
  printf 'PASS adr0097_i3_supported_mismatch_fails_without_modifying_input\n'
}

adr0097_i1_fetch_idempotent_and_gitignored
adr0097_i2_unclassified_test_fails
adr0097_i3_supported_mismatch_fails_without_modifying_input
