#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
ci_dir="$repo_root/scripts/ci"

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

check_needs_build() {
  name=$1
  expected=$2
  input=$3
  actual=$(printf '%s' "$input" | sh "$ci_dir/needs-build.sh") || {
    printf 'FAIL %s: needs-build.sh exited non-zero\n' "$name" >&2
    exit 1
  }
  assert_eq "$name" "$expected" "$actual"
}

# I2 / I3: needs-build.sh
check_needs_build "ADR 0005 I3: empty input returns true" "true" ""
check_needs_build "ADR 0005 I2: docs/adr file only returns false" "false" "docs/adr/0005-golem-style-docs-ci-skip.md
"
check_needs_build "ADR 0005 I2: non-ASCII docs path returns false" "false" "docs/仕様案.md
"
check_needs_build "ADR 0005 I2: docs path with space returns false" "false" "docs/a b.md
"
check_needs_build "ADR 0005 I2: root CHANGELOG.md returns false" "false" "CHANGELOG.md
"
check_needs_build "ADR 0005 I2: root README and LICENSE return false" "false" "README.md
README.ja.md
CONTRIBUTING
LICENSE.txt
"
check_needs_build "ADR 0005 I3: file named docs returns true" "true" "docs
"
check_needs_build "ADR 0005 I3: docsx sibling dir returns true" "true" "docsx/a.md
"
check_needs_build "ADR 0005 I3: workflow change returns true" "true" ".github/workflows/ci.yml
"
check_needs_build "ADR 0005 I3: src change returns true" "true" "src/lib.rs
"
check_needs_build "ADR 0005 I3: mixed docs and src returns true" "true" "docs/a.md
src/a.rs
"
check_needs_build "ADR 0151: formal file only returns build=false" "false" "formal/MultithreadedSafety.lean
"
check_needs_build "ADR 0151: lean-toolchain only returns build=false" "false" "lean-toolchain
"
actual_formal=$(printf 'formal/MultithreadedSafety.lean\n' | sh "$ci_dir/needs-build.sh" --formal)
assert_eq "ADR 0151: --formal true on formal/ change" "true" "$actual_formal"
actual_formal_tc=$(printf 'lean-toolchain\n' | sh "$ci_dir/needs-build.sh" --formal)
assert_eq "ADR 0151: --formal true on lean-toolchain change" "true" "$actual_formal_tc"
actual_formal_no=$(printf 'docs/roadmap.md\n' | sh "$ci_dir/needs-build.sh" --formal)
assert_eq "ADR 0151: --formal false on docs change" "false" "$actual_formal_no"
for path in crates/mimoid-proof/src/lib.rs formal/mcore/Mimoid/Eval.lean crates/mimoid-ir/src/frontend_ir.rs \
  crates/mimoid-ir/src/expr.rs crates/mimoid-ir/src/mcore/ir.rs languages/common/src/cli.rs \
  languages/common/tests/adr0471_lean.rs languages/common/tests/lean/adr0471_tla.rs \
  languages/haskell/tests/lean/adr0471_lean.rs languages/haskell/tests/lean/adr0471_tla.rs \
  languages/koka/tests/lean/adr0471_lean.rs \
  scripts/ci/check-mcore-proofs.sh; do
  actual_formal_0471=$(printf '%s\n' "$path" | sh "$ci_dir/needs-build.sh" --formal)
  assert_eq "ADR 0471: --formal true on $path" "true" "$actual_formal_0471"
done
for path in crates/mimoid-ir/src/mcore/inline.rs crates/mimoid-native/src/lib.rs languages/haskell/src/lib.rs; do
  actual_formal_0471=$(printf '%s\n' "$path" | sh "$ci_dir/needs-build.sh" --formal)
  assert_eq "ADR 0471: --formal false on $path" "false" "$actual_formal_0471"
done
# ADR 0475 I9, ADR 0476 I1. languages/haskell/tests/adr0475.rs tries every path.
for path in languages/common/src/threads.c languages/haskell/lib/GHC/Internal/Conc.hs \
  formal/HaskellThreads.tla languages/common/src/sleep.c formal/HaskellThreadsTrace.tla \
  scripts/ci/check-threads-model.sh .github/workflows/ci.yml; do
  actual_threads_0475=$(printf '%s\n' "$path" | sh "$ci_dir/needs-build.sh" --threads-model)
  assert_eq "ADR 0475: --threads-model on $path" "true" "$actual_threads_0475"
  actual_formal_0475=$(printf '%s\n' "$path" | sh "$ci_dir/needs-build.sh" --formal)
  assert_eq "ADR 0475: --formal true on $path" "true" "$actual_formal_0475"
done
for path in docs/roadmap.md crates/mimoid-native/src/lib.rs formal/MultithreadedSafety.lean; do
  actual_threads_0475=$(printf '%s\n' "$path" | sh "$ci_dir/needs-build.sh" --threads-model)
  assert_eq "ADR 0475: --threads-model false on $path" "false" "$actual_threads_0475"
done
assert_fail "ADR 0475: check-threads-model.sh refuses four threads" sh "$ci_dir/check-threads-model.sh" --threads 4
assert_fail "ADR 0475 I8: check-threads-model.sh without TLC fails" \
  env TLA2TOOLS_JAR=/nowhere/tla2tools.jar sh "$ci_dir/check-threads-model.sh"
# mimoid-proof embeds these files.
check_needs_build "ADR 0471: formal/mcore returns build=true" "true" "formal/mcore/Mimoid/Eval.lean
"
check_needs_build "ADR 0471: crates/mimoid-proof returns build=true" "true" "crates/mimoid-proof/src/lib.rs
"
actual_languages_0471=$(printf 'formal/mcore/Mimoid/Eval.lean\n' | sh "$ci_dir/needs-build.sh" --languages)
assert_eq "ADR 0471: --languages has common on formal/mcore" '["common"]' "$actual_languages_0471"

# I3 / I4: changed-paths.sh in temporary git repo with non-ASCII path and rename
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/gitrepo/docs" "$tmp/gitrepo/src"
git -C "$tmp/gitrepo" init -q -b main
git -C "$tmp/gitrepo" config user.name "test"
git -C "$tmp/gitrepo" config user.email "test@example.com"
printf 'a\n' > "$tmp/gitrepo/src/lib.rs"
git -C "$tmp/gitrepo" add src/lib.rs
git -C "$tmp/gitrepo" commit -q -m "init"
base_sha=$(git -C "$tmp/gitrepo" rev-parse HEAD)

printf 'doc\n' > "$tmp/gitrepo/docs/日本語.md"
git -C "$tmp/gitrepo" add "docs/日本語.md"
git -C "$tmp/gitrepo" commit -q -m "add non-ascii doc"
doc_sha=$(git -C "$tmp/gitrepo" rev-parse HEAD)

assert_fail "ADR 0005 I3: changed-paths missing args fails" sh "$ci_dir/changed-paths.sh"
set +e
sh "$ci_dir/changed-paths.sh" push 0000000000000000000000000000000000000000 "$doc_sha" >/dev/null 2>&1
rc_zero=$?
set -e
assert_eq "ADR 0005 I3: changed-paths zero base exits 3" "3" "$rc_zero"

changed_non_ascii=$(git -C "$tmp/gitrepo" -c core.quotePath=true status --short >/dev/null && cd "$tmp/gitrepo" && sh "$ci_dir/changed-paths.sh" push "$base_sha" "$doc_sha")
assert_eq "ADR 0005 I2: changed-paths disables quotePath" "docs/日本語.md" "$changed_non_ascii"
check_needs_build "ADR 0005 I2: changed-paths output on non-ASCII doc returns false" "false" "$changed_non_ascii
"

# I4: docs-refs.sh
sh "$ci_dir/docs-refs.sh" "$repo_root"
printf 'PASS ADR 0005 I4: docs-refs passes on repository\n'

mkdir -p "$tmp/refrepo/src" "$tmp/refrepo/tests" "$tmp/refrepo/scripts/ci" "$tmp/refrepo/docs"
cp "$ci_dir/needs-build.sh" "$tmp/refrepo/scripts/ci/needs-build.sh"
cp "$ci_dir/docs-refs.sh" "$tmp/refrepo/scripts/ci/docs-refs.sh"
printf 'fn x() { let _ = include_str!("../docs/sample.md"); }\n' > "$tmp/refrepo/src/lib.rs"
assert_fail "ADR 0005 I4: docs-refs fails when docs/sample.md missing from BUILD_DOCS" \
  sh "$tmp/refrepo/scripts/ci/docs-refs.sh" "$tmp/refrepo"

printf 'fn x() { let p = "docs"; let _ = p; }\n' > "$tmp/refrepo/src/lib.rs"
assert_fail "ADR 0005 I4: docs-refs fails on bare \"docs\" without annotation" \
  sh "$tmp/refrepo/scripts/ci/docs-refs.sh" "$tmp/refrepo"

printf 'fn x() { let p = "docs"; let _ = p; } // docs-refs: docs/sample.md\n' > "$tmp/refrepo/src/lib.rs"
sed 's/^BUILD_DOCS=.*/BUILD_DOCS="docs\/sample.md"/' "$ci_dir/needs-build.sh" > "$tmp/refrepo/scripts/ci/needs-build.sh"
sh "$tmp/refrepo/scripts/ci/docs-refs.sh" "$tmp/refrepo"
printf 'PASS ADR 0005 I4: docs-refs passes when BUILD_DOCS lists docs/sample.md\n'

# I5: gate.sh
printf '{"changes":{"result":"success"},"rust":{"result":"skipped"}}\n' | sh "$ci_dir/gate.sh"
printf 'PASS ADR 0005 I5: gate passes when rust is skipped\n'

printf '{"changes":{"result":"success"},"rust":{"result":"success"}}\n' | sh "$ci_dir/gate.sh"
printf 'PASS ADR 0005 I5: gate passes when rust succeeds\n'

assert_fail "ADR 0005 I5: gate fails when rust fails" \
  sh -c 'printf "{\"changes\":{\"result\":\"success\"},\"rust\":{\"result\":\"failure\"}}\n" | sh "$1"' _ "$ci_dir/gate.sh"

assert_fail "ADR 0005 I5: gate fails when rust cancelled" \
  sh -c 'printf "{\"changes\":{\"result\":\"success\"},\"rust\":{\"result\":\"cancelled\"}}\n" | sh "$1"' _ "$ci_dir/gate.sh"

assert_fail "ADR 0005 I5: gate fails when rust missing" \
  sh -c 'printf "{\"changes\":{\"result\":\"success\"}}\n" | sh "$1"' _ "$ci_dir/gate.sh"

# ADR 0025: per-language independent CI filtering
check_needs_languages() {
  name=$1
  expected=$2
  input=$3
  actual=$(printf '%s' "$input" | sh "$ci_dir/needs-build.sh" --languages) || {
    printf 'FAIL %s: needs-build.sh --languages exited non-zero\n' "$name" >&2
    exit 1
  }
  assert_eq "$name" "$expected" "$actual"
}

check_needs_languages "ADR 0025 I1: docs only yields empty languages" "[]" "docs/roadmap.md
"
check_needs_languages "ADR 0025 I1: language README yields empty languages" "[]" "languages/scala3/README.md
"
check_needs_build "ADR 0025 I1: language README skips root build" "false" "languages/scala3/README.md
"
check_needs_build "ADR 0025 I2: single language skips root rust build" "false" "languages/haskell/src/lower.rs
"
check_needs_languages "ADR 0025 I2: single language selects only haskell" '["haskell"]' "languages/haskell/src/lower.rs
"
check_needs_languages "ADR 0025 I2: two languages select both only" '["haskell","koka"]' "languages/koka/Cargo.toml
languages/haskell/src/lower.rs
"
check_needs_build "ADR 0025 I3: languages/common skips root rust build" "false" "languages/common/src/ir.rs
"
check_needs_languages "ADR 0025 I3: languages/common selects all language crates" '["common","haskell","scala3","ocaml","fsharp","koka","idris2","emet"]' "languages/common/src/ir.rs
"
check_needs_build "ADR 0025 I3: fetch-libpeghs skips root rust build" "false" "scripts/fetch-libpeghs.sh
"
check_needs_languages "ADR 0025 I3: fetch-libpeghs selects all language crates" '["common","haskell","scala3","ocaml","fsharp","koka","idris2","emet"]' "scripts/fetch-libpeghs.sh
"
check_needs_languages "ADR 0025 I4: empty input selects all language crates" '["common","haskell","scala3","ocaml","fsharp","koka","idris2","emet"]' ""
check_needs_languages "ADR 0025 I4: root src change yields empty languages" "[]" "src/lib.rs
"
check_needs_build "ADR 0025 I2, I4: mixed root src and single lang triggers root build" "true" "src/native/aarch64.rs
languages/idris2/src/lower.rs
"
check_needs_languages "ADR 0025 I2, I4: mixed root src and single lang selects only idris2" '["idris2"]' "src/native/aarch64.rs
languages/idris2/src/lower.rs
"

GATE_NAMES="changes rust languages" sh -c 'printf "{\"changes\":{\"result\":\"success\"},\"rust\":{\"result\":\"skipped\"},\"languages\":{\"result\":\"success\"}}\n" | sh "$1"' _ "$ci_dir/gate.sh"
printf 'PASS ADR 0025 I5: gate passes when rust skipped and languages succeeds\n'
assert_fail "ADR 0025 I5: gate fails when languages fails" \
  env GATE_NAMES="changes rust languages" sh -c 'printf "{\"changes\":{\"result\":\"success\"},\"rust\":{\"result\":\"skipped\"},\"languages\":{\"result\":\"failure\"}}\n" | sh "$1"' _ "$ci_dir/gate.sh"

# ADR 0026 I5: fuzz/ CI filtering
check_needs_build "ADR 0026 I5: fuzz/ only skips root rust build" "false" "fuzz/fuzz_targets/fuzz_mcore_binary.rs
"
check_needs_languages "ADR 0026 I5: fuzz/ only yields empty languages" "[]" "fuzz/fuzz_targets/fuzz_mcore_binary.rs
"
check_needs_build "ADR 0026 I5: mixed fuzz/ and src/json.rs triggers root build" "true" "fuzz/fuzz_targets/fuzz_json_and_emet_ast.rs
src/json.rs
"
check_needs_languages "ADR 0026 I5: mixed fuzz/ and src/json.rs yields empty languages" "[]" "fuzz/fuzz_targets/fuzz_json_and_emet_ast.rs
src/json.rs
"

# ADR 0097 I4: official-tests CI filtering
check_needs_build "ADR 0097 I4: official-tests.tsv skips root rust build" "false" "languages/ocaml/official-tests.tsv
"
check_needs_languages "ADR 0097 I4: official-tests.tsv selects only ocaml" '["ocaml"]' "languages/ocaml/official-tests.tsv
"
check_needs_build "ADR 0097 I4: fetch-lang-tests.sh skips root rust build" "false" "scripts/fetch-lang-tests.sh
"
check_needs_languages "ADR 0097 I4: fetch-lang-tests.sh selects all language crates" '["common","haskell","scala3","ocaml","fsharp","koka","idris2","emet"]' "scripts/fetch-lang-tests.sh
"
check_needs_build "ADR 0097 I4: run-official-tests.sh skips root rust build" "false" "scripts/run-official-tests.sh
"
check_needs_languages "ADR 0097 I4: run-official-tests.sh selects all language crates" '["common","haskell","scala3","ocaml","fsharp","koka","idris2","emet"]' "scripts/run-official-tests.sh
"
check_needs_languages "ADR 0097 I4: docs only yields empty languages" "[]" "docs/adr/0097-six-language-official-test-integration.md
"

# ADR 0112 I5: languages/emet CI filtering
check_needs_build "ADR 0112 I5: languages/emet code skips root rust build" "false" "languages/emet/src/lib.rs
"
check_needs_languages "ADR 0112 I5: languages/emet code selects only emet" '["emet"]' "languages/emet/src/lib.rs
"
check_needs_build "ADR 0112 I5: languages/emet docs skips root rust build" "false" "languages/emet/README.md
"
check_needs_languages "ADR 0112 I5: languages/emet docs returns empty languages" "[]" "languages/emet/README.md
"

# ADR 0133: popular-libs CI filtering
check_needs_build "ADR 0133: popular-libs.tsv skips root rust build" "false" "languages/haskell/popular-libs.tsv
"
check_needs_languages "ADR 0133: popular-libs.tsv selects only haskell" '["haskell"]' "languages/haskell/popular-libs.tsv
"
check_needs_build "ADR 0133: fetch-popular-libs.sh skips root rust build" "false" "scripts/fetch-popular-libs.sh
"
check_needs_languages "ADR 0133: fetch-popular-libs.sh selects all language crates" '["common","haskell","scala3","ocaml","fsharp","koka","idris2","emet"]' "scripts/fetch-popular-libs.sh
"
check_needs_build "ADR 0133: run-popular-libs.sh skips root rust build" "false" "scripts/run-popular-libs.sh
"
check_needs_languages "ADR 0133: run-popular-libs.sh selects all language crates" '["common","haskell","scala3","ocaml","fsharp","koka","idris2","emet"]' "scripts/run-popular-libs.sh
"
check_needs_build "ADR 0133: test-popular-libs.sh skips root rust build" "false" "scripts/test-popular-libs.sh
"
check_needs_languages "ADR 0133: test-popular-libs.sh selects all language crates" '["common","haskell","scala3","ocaml","fsharp","koka","idris2","emet"]' "scripts/test-popular-libs.sh
"

# haskell-e2e shards: every test runs in exactly one shard, and slow tests are kept apart.
shard_script="$repo_root/languages/haskell/e2e-shard.sh"
{
  awk 'FNR == 1 { n = split(FILENAME, p, "/"); sub(/\.rs$/, "", p[n]) }
       /^[[:space:]]*#\[test\]/ { t = 1; next }
       t && /^[[:space:]]*(pub )?fn / { sub(/^.*fn /, ""); sub(/\(.*/, ""); print p[n] "::" $0; t = 0 }' \
    "$repo_root"/languages/haskell/tests/*.rs
} | LC_ALL=C sort > "$tmp/e2e-all"
[ -s "$tmp/e2e-all" ] || { printf 'FAIL haskell-e2e shards: no tests found\n' >&2; exit 1; }
for count in 18 22; do
  : > "$tmp/e2e-selected"
  i=0
  while [ "$i" -lt "$count" ]; do
    sh "$shard_script" "$i" "$count" < "$tmp/e2e-all" > "$tmp/e2e-$i"
    [ -s "$tmp/e2e-$i" ] || { printf 'FAIL haskell-e2e shards: shard %s of %s is empty\n' "$i" "$count" >&2; exit 1; }
    cat "$tmp/e2e-$i" >> "$tmp/e2e-selected"
    i=$((i + 1))
  done
  LC_ALL=C sort "$tmp/e2e-selected" > "$tmp/e2e-sorted"
  assert_eq "haskell-e2e shards: each test is in exactly one of $count shards" "$(cat "$tmp/e2e-all")" "$(cat "$tmp/e2e-sorted")"
done
slowest=$(printf 'e2e::a\nadr0197::adr0197_i10_trees_decode_to_what_the_grammar_reads\nadr0139::adr0139_i2_text_utf8_boundaries_and_operations\n' | sh "$shard_script" 0 2)
assert_eq "haskell-e2e shards: the slowest test does not share a shard with the next" "adr0197::adr0197_i10_trees_decode_to_what_the_grammar_reads" "$slowest"

# language-tests: every test file, a new one too, runs in exactly one of the jobs of its language.
for list in "$repo_root"/languages/*/test-seconds.txt; do
  lang=$(basename "$(dirname "$list")")
  mkdir -p "$tmp/languages/$lang/tests"
  cp "$list" "$tmp/languages/$lang/"
  for f in "$repo_root/languages/$lang"/tests/*.rs "$tmp/new_file.rs"; do
    : > "$tmp/languages/$lang/tests/$(basename "$f")"
  done
  : > "$tmp/language-selected"
  jobs=$(MIMOID_LANGUAGES_DIR="$tmp/languages" sh "$ci_dir/language-tests.sh" --matrix "[\"$lang\"]" \
    | grep -o '"job":[0-9]*' | cut -d: -f2)
  for job in languages $jobs; do
    MIMOID_LANGUAGES_DIR="$tmp/languages" sh "$ci_dir/language-tests.sh" "$lang" "$job" > "$tmp/language-job"
    [ -s "$tmp/language-job" ] || { printf 'FAIL language-tests: no test files for %s %s\n' "$lang" "$job" >&2; exit 1; }
    cat "$tmp/language-job" >> "$tmp/language-selected"
  done
  assert_eq "language-tests: each test file of $lang is in exactly one job" \
    "$(for f in "$tmp/languages/$lang"/tests/*.rs; do basename "$f" .rs; done | LC_ALL=C sort)" \
    "$(LC_ALL=C sort "$tmp/language-selected")"
  assert_eq "language-tests: test-seconds.txt of $lang names only test files" "" \
    "$(awk '$1 !~ /^@/ { print $1 }' "$list" | while read -r name; do
      [ -f "$repo_root/languages/$lang/tests/$name.rs" ] || printf '%s ' "$name"
    done)"
  assert_fail "language-tests: a job number of $lang above the last is an error" \
    sh "$ci_dir/language-tests.sh" "$lang" 99
done
assert_eq "language-tests: only the languages in the input have jobs" \
  '[{"lang":"koka","job":1},{"lang":"koka","job":2},{"lang":"koka","job":3},{"lang":"koka","job":4}]' \
  "$(sh "$ci_dir/language-tests.sh" --matrix '["common","haskell","koka","idris2"]')"
assert_eq "language-tests: no jobs without a split language" "[]" \
  "$(sh "$ci_dir/language-tests.sh" --matrix '["common","haskell","idris2","emet"]')"
assert_fail "language-tests: a language without test-seconds.txt is an error" \
  sh "$ci_dir/language-tests.sh" idris2 languages

# haskell-e2e lanes: every test runs once, and a failure or a crash in any lane fails the job.
mkdir -p "$tmp/e2e-exe"
cat > "$tmp/e2e-exe/fake" <<'EOF'
#!/usr/bin/env bash
shift
for t in "$@"; do
  printf 'test %s ... ' "$t"
  case " ${E2E_FAIL:-} " in *" $t "*) printf 'FAILED\n'; exit 101 ;; esac
  case " ${E2E_CRASH:-} " in *" $t "*) kill -ABRT $$ ;; esac
  printf 'ok\n'
done
EOF
chmod +x "$tmp/e2e-exe/fake"
for t in adr0124 adr0182 adr0182_lib adr0139 e2e; do
  printf '%s\t%s\n' "$t" "$tmp/e2e-exe/fake"
done > "$tmp/e2e-exe/list"
lane_tests='adr0182::adr0182_a
adr0182_lib::adr0182_b
adr0139::adr0139_a
adr0139::adr0139_b
e2e::a
e2e::b'
run_lanes() {
  printf '%s\n' "$lane_tests" | bash "$repo_root/languages/haskell/e2e-run.sh" "$tmp/e2e-exe/list" > "$tmp/e2e-out" 2>&1
}
code=0; run_lanes || code=$?
assert_eq "haskell-e2e lanes: exit 0 when all tests pass" 0 "$code"
assert_eq "haskell-e2e lanes: each test runs once" "a adr0139_a adr0139_b adr0182_a adr0182_b b" \
  "$(sed -n 's/^\[[a-z0-9]*\] test \(.*\) \.\.\. ok$/\1/p' "$tmp/e2e-out" | LC_ALL=C sort | tr '\n' ' ' | sed 's/ $//')"
assert_eq "haskell-e2e lanes: adr0182 runs alone" "adr0182_a adr0182_b" \
  "$(sed -n 's/^\[alone\] test \(.*\) \.\.\. ok$/\1/p' "$tmp/e2e-out" | tr '\n' ' ' | sed 's/ $//')"
for t in adr0182_a adr0139_a adr0139_b a b; do
  code=0; E2E_FAIL="$t" run_lanes || code=$?
  assert_eq "haskell-e2e lanes: exit 1 when $t fails" 1 "$code"
  assert_eq "haskell-e2e lanes: the log names the failed $t" 1 "$(grep -c "\] test $t \.\.\. FAILED" "$tmp/e2e-out")"
  code=0; E2E_CRASH="$t" run_lanes || code=$?
  assert_eq "haskell-e2e lanes: exit 1 when $t crashes" 1 "$code"
  assert_eq "haskell-e2e lanes: the log names the crashed $t" 1 "$(grep -c "\] test $t \.\.\. " "$tmp/e2e-out")"
done
lane_tests='adr0999::a'
code=0; run_lanes || code=$?
assert_eq "haskell-e2e lanes: exit 1 without an executable" 1 "$code"

# ADR 0307 A3: the frontends have no silent fallback, and the check finds one.
sh "$ci_dir/check-lowering-fallbacks.sh"
mkdir -p "$tmp/fallbacks/languages/idris2/src/lower"
: > "$tmp/fallbacks/languages/idris2/src/lower/blocks.rs"
: > "$tmp/fallbacks/languages/idris2/src/lower/classes.rs"
echo '            _ => Ok(Pat::Wild), // ADR 0307: a test' > "$tmp/fallbacks/languages/idris2/src/lower.rs"
sh "$ci_dir/check-lowering-fallbacks.sh" "$tmp/fallbacks"
echo '            _ => Ok(Pat::Wild),' > "$tmp/fallbacks/languages/idris2/src/lower.rs"
assert_fail "lowering fallbacks: an unmarked fallback" sh "$ci_dir/check-lowering-fallbacks.sh" "$tmp/fallbacks"

# ADR 0482: CI run compute and macOS queue metrics
sh "$repo_root/scripts/test-ci-run-metrics.sh"

# ADR 0478: cancel superseded main CI runs without cancelling nightly/release or reporting cancelled runs
workflow_concurrency_field() {
  wf_file=$1
  wf_field=$2
  awk -v key="$wf_field" '
    /^concurrency:[[:space:]]*$/ { in_block = 1; next }
    in_block && /^[^[:space:]]/ { in_block = 0 }
    in_block && $0 ~ "^[[:space:]]+" key ":[[:space:]]*" {
      sub("^[[:space:]]+" key ":[[:space:]]*", "")
      sub(/[[:space:]]+$/, "")
      print
      exit
    }
  ' "$wf_file"
}

adr0478_i1_i2_ci_concurrency_cancels_superseded_pr_and_main() {
  ci_yml="$repo_root/.github/workflows/ci.yml"
  actual_group=$(workflow_concurrency_field "$ci_yml" "group")
  actual_cancel=$(workflow_concurrency_field "$ci_yml" "cancel-in-progress")
  assert_eq "adr0478_i1_i2_ci_concurrency_cancels_superseded_pr_and_main (group)" \
    "\${{ github.event_name == 'pull_request' && format('ci-pr-{0}', github.event.pull_request.number) || format('ci-push-{0}', github.ref) }}" \
    "$actual_group"
  assert_eq "adr0478_i1_i2_ci_concurrency_cancels_superseded_pr_and_main (cancel-in-progress)" \
    "\${{ github.event_name == 'pull_request' || (github.event_name == 'push' && github.ref == 'refs/heads/main') }}" \
    "$actual_cancel"
}

adr0478_i3_nightly_and_release_keep_no_cancel() {
  nightly_yml="$repo_root/.github/workflows/nightly.yml"
  release_yml="$repo_root/.github/workflows/compiler-release.yml"
  docs_yml="$repo_root/.github/workflows/docs.yml"
  assert_eq "adr0478_i3_nightly_and_release_keep_no_cancel (nightly group)" \
    "nightly-\${{ github.ref }}" \
    "$(workflow_concurrency_field "$nightly_yml" "group")"
  assert_eq "adr0478_i3_nightly_and_release_keep_no_cancel (nightly cancel-in-progress)" \
    "false" \
    "$(workflow_concurrency_field "$nightly_yml" "cancel-in-progress")"
  assert_eq "adr0478_i3_nightly_and_release_keep_no_cancel (compiler-release group)" \
    "compiler-release-\${{ github.ref }}" \
    "$(workflow_concurrency_field "$release_yml" "group")"
  assert_eq "adr0478_i3_nightly_and_release_keep_no_cancel (compiler-release cancel-in-progress)" \
    "\${{ github.event_name == 'pull_request' }}" \
    "$(workflow_concurrency_field "$release_yml" "cancel-in-progress")"
  assert_eq "adr0478_i3_nightly_and_release_keep_no_cancel (docs group)" \
    "\${{ github.event_name == 'pull_request' && format('docs-pr-{0}', github.event.pull_request.number) || format('docs-run-{0}', github.run_id) }}" \
    "$(workflow_concurrency_field "$docs_yml" "group")"
  assert_eq "adr0478_i3_nightly_and_release_keep_no_cancel (docs cancel-in-progress)" \
    "\${{ github.event_name == 'pull_request' }}" \
    "$(workflow_concurrency_field "$docs_yml" "cancel-in-progress")"
}

adr0478_i4_a3_budget_report_skips_cancelled_runs() {
  budget_yml="$repo_root/.github/workflows/budget-report.yml"
  watches_ci=$(awk '
    /^  workflow_run:[[:space:]]*$/ { in_wr = 1; next }
    in_wr && /^  [^[:space:]]/ { in_wr = 0 }
    in_wr && /^[[:space:]]+-[[:space:]]+CI[[:space:]]*$/ { print "yes"; exit }
  ' "$budget_yml")
  assert_eq "adr0478_i4_a3_budget_report_skips_cancelled_runs (workflow_run CI)" "yes" "$watches_ci"
  has_cancel_guard=$(awk '
    /^  report:[[:space:]]*$/ { in_report = 1; next }
    in_report && /^  [^[:space:]]/ { in_report = 0 }
    in_report && /^[[:space:]]+if:/ { in_if = 1 }
    in_if && /^[[:space:]]+runs-on:/ { in_if = 0 }
    in_if && /github\.event\.workflow_run\.conclusion != '\''cancelled'\''/ { print "yes"; exit }
  ' "$budget_yml")
  assert_eq "adr0478_i4_a3_budget_report_skips_cancelled_runs (conclusion != cancelled)" "yes" "$has_cancel_guard"
}

adr0478_i1_i2_ci_concurrency_cancels_superseded_pr_and_main
adr0478_i3_nightly_and_release_keep_no_cancel
adr0478_i4_a3_budget_report_skips_cancelled_runs
