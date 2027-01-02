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

# ADR 0484: the trees of a library are input of the build of its language only.
for lang in scala3 fsharp koka ocaml; do
  for tree in List std/core/list FSharpCore.types; do
    check_needs_build "ADR 0484: languages/$lang/trees/$tree.cst skips root rust build" "false" "languages/$lang/trees/$tree.cst
"
    check_needs_languages "ADR 0484: languages/$lang/trees/$tree.cst selects only $lang" "[\"$lang\"]" "languages/$lang/trees/$tree.cst
"
  done
done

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

# ADR 0479, ADR 0480, ADR 0481: CI build sharing, macOS right-sizing, and Rust cache
make_test_archive() {
  src_dir=$1
  out_file=$2
  if command -v zstd >/dev/null 2>&1; then
    tar -cf - -C "$src_dir" . | zstd -q -o "$out_file"
  else
    tar -czf "$out_file" -C "$src_dir" .
  fi
}

adr0479_i1_shard_runner_executes_without_cargo_rebuild() {
  work="$tmp/adr0479-i1"
  mkdir -p "$work/repo/languages/haskell/target/debug/deps" \
           "$work/repo/languages/.libpeghs/b4d5179/lib/shared" \
           "$work/stage/files/deps" \
           "$work/mockbin"
  head_sha=$(git -C "$repo_root" rev-parse HEAD)

  cat > "$work/mockbin/cargo" <<'EOF'
#!/bin/sh
echo "unexpected cargo invocation: $*" >&2
exit 99
EOF
  chmod +x "$work/mockbin/cargo"

  cat > "$work/stage/files/mimoid-hs" <<'EOF'
#!/bin/sh
echo "mimoid-hs ok"
EOF
  chmod +x "$work/stage/files/mimoid-hs"

  cat > "$work/stage/files/deps/fake_e2e-1234" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--list" ]; then
  echo "adr0048_i5_existing_haskell_e2e_unchanged: test"
  exit 0
fi
echo "test adr0048_i5_existing_haskell_e2e_unchanged ... ok"
EOF
  chmod +x "$work/stage/files/deps/fake_e2e-1234"

  cat > "$work/stage/files/deps/fake_unit-5678" <<'EOF'
#!/bin/sh
echo "unit test ok"
EOF
  chmod +x "$work/stage/files/deps/fake_unit-5678"

  printf '%s\n' "$head_sha" > "$work/stage/COMMIT_SHA"
  {
    printf 'bin\tmimoid-hs\tmimoid-hs\n'
    printf 'lib_test\tmimoid_hs\tdeps/fake_unit-5678\n'
    printf 'test\te2e\tdeps/fake_e2e-1234\n'
  } > "$work/stage/executables.tsv"
  make_test_archive "$work/stage" "$work/archive.tar.zst"

  MIMOID_REPO_ROOT="$work/repo" MIMOID_EXPECTED_SHA="$head_sha" \
    LIBPEGHS_DIR="$work/repo/languages/.libpeghs/b4d5179" \
    PATH="$work/mockbin:$PATH" \
    sh "$ci_dir/unpack-lang-tests.sh" haskell "$work/archive.tar.zst" --e2e-executables "$work/e2e-exes.tsv"

  [ -x "$work/repo/languages/haskell/target/debug/mimoid-hs" ] || {
    printf 'FAIL adr0479_i1: mimoid-hs not extracted\n' >&2
    exit 1
  }
  MIMOID_REPO_ROOT="$work/repo" LIBPEGHS_DIR="$work/repo/languages/.libpeghs/b4d5179" \
    PATH="$work/mockbin:$PATH" \
    sh "$ci_dir/run-lang-test-binaries.sh" haskell --unit --targets ""
  printf 'e2e::adr0048_i5_existing_haskell_e2e_unchanged\n' \
    | LIBPEGHS_DIR="$work/repo/languages/.libpeghs/b4d5179" PATH="$work/mockbin:$PATH" \
      bash "$repo_root/languages/haskell/e2e-run.sh" "$work/e2e-exes.tsv" >/dev/null
  printf 'PASS adr0479_i1_shard_runner_executes_without_cargo_rebuild\n'
}

adr0479_i2_archive_rejects_commit_mismatch() {
  work="$tmp/adr0479-i2"
  mkdir -p "$work/repo/languages/haskell" "$work/repo/languages/.libpeghs/b4d5179/lib/shared" "$work/stage/files"
  printf 'deadbeef00000000000000000000000000000000\n' > "$work/stage/COMMIT_SHA"
  printf 'bin\tmimoid-hs\tmimoid-hs\n' > "$work/stage/executables.tsv"
  printf '#!/bin/sh\necho bad\n' > "$work/stage/files/mimoid-hs"
  chmod +x "$work/stage/files/mimoid-hs"
  make_test_archive "$work/stage" "$work/bad-sha.tar.zst"

  assert_fail "adr0479_i2_archive_rejects_commit_mismatch" \
    env MIMOID_REPO_ROOT="$work/repo" MIMOID_EXPECTED_SHA="cafebabe11111111111111111111111111111111" \
      LIBPEGHS_DIR="$work/repo/languages/.libpeghs/b4d5179" \
      sh "$ci_dir/unpack-lang-tests.sh" haskell "$work/bad-sha.tar.zst"
}

adr0479_i3_libpeghs_env_and_missing_shared_dir() {
  work="$tmp/adr0479-i3"
  mkdir -p "$work/present/lib/shared" "$work/missing/lib"
  assert_fail "adr0479_i3 (unset LIBPEGHS_DIR)" \
    env -u LIBPEGHS_DIR sh "$ci_dir/libpeghs-env.sh" --print
  assert_fail "adr0479_i3 (missing lib/shared)" \
    env LIBPEGHS_DIR="$work/missing" sh "$ci_dir/libpeghs-env.sh" --print
  env_out=$(LIBPEGHS_DIR="$work/present" sh "$ci_dir/libpeghs-env.sh" --print)
  case "$env_out" in
    *"LD_LIBRARY_PATH=$work/present/lib/shared"*"DYLD_FALLBACK_LIBRARY_PATH=$work/present/lib/shared"*) ;;
    *)
      printf 'FAIL adr0479_i3: unexpected env output: %s\n' "$env_out" >&2
      exit 1
      ;;
  esac
  printf 'PASS adr0479_i3_libpeghs_env_and_missing_shared_dir\n'
}

adr0479_i4_ci_workflow_retention_and_gate() {
  ruby -ryaml - "$repo_root/.github/workflows/ci.yml" <<'RB'
require 'yaml'
data = YAML.safe_load(File.read(ARGV[0]), aliases: true)
jobs = data['jobs'] || {}
build_lang = jobs['build-languages'] || abort('FAIL adr0479_i4: missing build-languages job')
upload = (build_lang['steps'] || []).find { |s| (s['uses'] || '').start_with?('actions/upload-artifact@') && (s.dig('with', 'name') || '').include?('lang-tests') }
abort 'FAIL adr0479_i4: missing lang-tests upload-artifact' unless upload
ret = upload.dig('with', 'retention-days')
abort "FAIL adr0479_i4: retention-days expected 1, got #{ret.inspect}" unless ret == 1
%w[build-languages languages haskell-e2e language-tests].each do |jname|
  j = jobs[jname] || abort("FAIL adr0479_i4: missing job #{jname}")
  co = (j['steps'] || []).find { |s| (s['uses'] || '').start_with?('actions/checkout@') }
  ref = co&.dig('with', 'ref')
  abort "FAIL adr0479_i4: #{jname} checkout ref expected \${{ github.sha }}, got #{ref.inspect}" unless ref == '${{ github.sha }}'
  if jname != 'build-languages'
    needs = Array(j['needs'])
    abort "FAIL adr0479_i4: #{jname} must need build-languages" unless needs.include?('build-languages')
    dl = (j['steps'] || []).find { |s| (s['uses'] || '').start_with?('actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333') }
    abort "FAIL adr0479_i4: #{jname} missing pinned download-artifact" unless dl
  end
end
gate = jobs['ci'] || abort('FAIL adr0479_i4: missing ci gate job')
abort 'FAIL adr0479_i4: ci gate needs missing build-languages' unless Array(gate['needs']).include?('build-languages')
gate_step = (gate['steps'] || []).find { |s| s.dig('env', 'GATE_NAMES') }
gate_names = gate_step&.dig('env', 'GATE_NAMES') || ''
abort "FAIL adr0479_i4: GATE_NAMES missing build-languages: #{gate_names}" unless gate_names.split.include?('build-languages')
puts 'PASS adr0479_i4_ci_workflow_retention_and_gate'
RB
}

adr0480_i1_i2_macos_job_budget_and_boundary() {
  ruby -ryaml - "$repo_root/.github/workflows/ci.yml" "$repo_root/.github/workflows/nightly.yml" <<'RB'
require 'yaml'
ci_text = File.read(ARGV[0])
abort 'FAIL adr0480_i1_i2: reversed comment still present in ci.yml' if ci_text.include?('Ubuntu runners are slower here')
ci = YAML.safe_load(ci_text, aliases: true)
jobs = ci['jobs'] || {}
lt_os = Array(jobs.dig('language-tests', 'strategy', 'matrix', 'os'))
abort "FAIL adr0480_i1_i2: language-tests os must be [ubuntu-latest], got #{lt_os.inspect}" unless lt_os == ['ubuntu-latest']
%w[rust rc-balance small-first-arena languages build-languages].each do |j|
  os_list = Array(jobs.dig(j, 'strategy', 'matrix', 'os'))
  abort "FAIL adr0480_i1_i2: #{j} must include macos-15" unless os_list.include?('macos-15')
end
hs_matrix = jobs.dig('haskell-e2e', 'strategy', 'matrix') || {}
hs_os = Array(hs_matrix['os'])
hs_shards = Array(hs_matrix['shard'])
hs_include = Array(hs_matrix['include'])
hs_exclude = Array(hs_matrix['exclude'])
# Compute effective macos-15 shard count for haskell-e2e.
macos_shards = if hs_os.include?('macos-15')
  excluded = hs_exclude.select { |e| e['os'] == 'macos-15' }.map { |e| e['shard'] }
  hs_shards - excluded
else
  []
end
macos_shards += hs_include.select { |e| e['os'] == 'macos-15' }.map { |e| e['shard'] }
macos_shards.uniq!
abort "FAIL adr0480_i1_i2: macos-15 haskell-e2e shards must be 1..2, got #{macos_shards.inspect}" if macos_shards.empty? || macos_shards.length > 2
ubuntu_shards = if hs_os.include?('ubuntu-latest')
  excluded = hs_exclude.select { |e| e['os'] == 'ubuntu-latest' }.map { |e| e['shard'] }
  hs_shards - excluded
else
  []
end
abort "FAIL adr0480_i1_i2: ubuntu-latest haskell-e2e must have 32 shards, got #{ubuntu_shards.length}" unless ubuntu_shards.length == 32

nightly = YAML.safe_load(File.read(ARGV[1]), aliases: true)
njobs = nightly['jobs'] || {}
has_lt_macos = njobs.values.any? { |j| j['runs-on'] == 'macos-15' && YAML.dump(j).include?('language-tests') || (j.dig('strategy', 'matrix', 'os') == 'macos-15') || (YAML.dump(j).include?('macos-15') && YAML.dump(j).include?('cargo +stable test')) }
has_hs_macos = njobs.any? { |k, j| k.include?('haskell') && YAML.dump(j).include?('macos-15') && YAML.dump(j).include?('e2e-shard.sh') }
abort 'FAIL adr0480_i1_i2: nightly.yml missing macos-15 language-tests coverage' unless has_lt_macos
abort 'FAIL adr0480_i1_i2: nightly.yml missing macos-15 haskell-e2e coverage' unless has_hs_macos
puts 'PASS adr0480_i1_i2_macos_job_budget_and_boundary'
RB
}

adr0480_i3_e2e_shard_partition_completeness() {
  work="$tmp/adr0480-i3"
  mkdir -p "$work"
  : > "$work/selected"
  i=0
  while [ "$i" -lt 32 ]; do
    sh "$shard_script" "$i" 32 < "$tmp/e2e-all" > "$work/s-$i"
    [ -s "$work/s-$i" ] || { printf 'FAIL adr0480_i3: ubuntu shard %s empty\n' "$i" >&2; exit 1; }
    cat "$work/s-$i" >> "$work/selected"
    i=$((i + 1))
  done
  assert_eq "adr0480_i3: 32 ubuntu shards union matches all tests" \
    "$(cat "$tmp/e2e-all")" "$(LC_ALL=C sort "$work/selected")"
  sh "$shard_script" darwin < "$tmp/e2e-all" > "$work/darwin-all"
  [ -s "$work/darwin-all" ] || { printf 'FAIL adr0480_i3: darwin subset is empty\n' >&2; exit 1; }
  for expected_target in adr0184:: adr0194:: adr0214_clock:: adr0216:: e2e::; do
    grep -q "^$expected_target" "$work/darwin-all" || {
      printf 'FAIL adr0480_i3: darwin subset missing %s\n' "$expected_target" >&2
      exit 1
    }
  done
  : > "$work/darwin-selected"
  for s in 0 1; do
    sh "$shard_script" "$s" 2 < "$work/darwin-all" > "$work/d-$s"
    [ -s "$work/d-$s" ] || { printf 'FAIL adr0480_i3: darwin shard %s empty\n' "$s" >&2; exit 1; }
    cat "$work/d-$s" >> "$work/darwin-selected"
  done
  assert_eq "adr0480_i3: 2 darwin shards union matches darwin subset" \
    "$(LC_ALL=C sort "$work/darwin-all")" "$(LC_ALL=C sort "$work/darwin-selected")"
  assert_fail "adr0480_i3: invalid shard -1" sh "$shard_script" -1 2 < "$work/darwin-all"
  assert_fail "adr0480_i3: invalid shard >= count" sh "$shard_script" 2 2 < "$work/darwin-all"
  assert_fail "adr0480_i3: empty input fails" sh -c 'printf "" | sh "$1" 0 2' _ "$shard_script"
  printf 'PASS adr0480_i3_e2e_shard_partition_completeness\n'
}

adr0480_i4_official_smoke_skips_redundant_cargo_build() {
  work="$tmp/adr0480-i4"
  mkdir -p "$work/repo/scripts" \
           "$work/repo/languages/haskell/target/debug" \
           "$work/repo/languages/koka/target/debug" \
           "$work/mockbin"
  cat > "$work/mockbin/cargo" <<'EOF'
#!/bin/sh
printf 'cargo %s\n' "$*" >> "$MOCK_LOG"
exit 0
EOF
  chmod +x "$work/mockbin/cargo"
  cat > "$work/repo/scripts/run-official-tests.sh" <<'EOF'
#!/bin/sh
printf 'official %s\n' "$*" >> "$MOCK_LOG"
exit 0
EOF
  chmod +x "$work/repo/scripts/run-official-tests.sh"
  printf '#!/bin/sh\nexit 0\n' > "$work/repo/languages/haskell/target/debug/mimoid-hs"
  chmod +x "$work/repo/languages/haskell/target/debug/mimoid-hs"

  : > "$work/log-present"
  MOCK_LOG="$work/log-present" MIMOID_REPO_ROOT="$work/repo" PATH="$work/mockbin:$PATH" \
    sh "$ci_dir/run-official-smoke.sh" haskell
  if grep -q '^cargo ' "$work/log-present"; then
    printf 'FAIL adr0480_i4: cargo build should not run when mimoid-hs exists\n' >&2
    exit 1
  fi
  grep -q '^official .*--lang haskell' "$work/log-present" || {
    printf 'FAIL adr0480_i4: run-official-tests.sh not invoked for haskell\n' >&2
    exit 1
  }

  : > "$work/log-missing"
  MOCK_LOG="$work/log-missing" MIMOID_REPO_ROOT="$work/repo" PATH="$work/mockbin:$PATH" \
    sh "$ci_dir/run-official-smoke.sh" koka
  grep -q '^cargo +stable build .*--bin mimoid-koka' "$work/log-missing" || {
    printf 'FAIL adr0480_i4: cargo build --bin mimoid-koka should run when missing\n' >&2
    exit 1
  }
  grep -q '^official .*--lang koka' "$work/log-missing" || {
    printf 'FAIL adr0480_i4: run-official-tests.sh not invoked for koka\n' >&2
    exit 1
  }
  printf 'PASS adr0480_i4_official_smoke_skips_redundant_cargo_build\n'
}

adr0481_i1_ci_workflow_pins_actions_cache_v6() {
  ci_yml="$repo_root/.github/workflows/ci.yml"
  if grep -q 'actions/cache@v4' "$ci_yml"; then
    printf 'FAIL adr0481_i1: actions/cache@v4 still present in ci.yml\n' >&2
    exit 1
  fi
  bad=$(grep -E 'uses:[[:space:]]*actions/cache(/restore|/save)?@' "$ci_yml" | grep -v '55cc8345863c7cc4c66a329aec7e433d2d1c52a9' || true)
  if [ -n "$bad" ]; then
    printf 'FAIL adr0481_i1: unpinned actions/cache in ci.yml:\n%s\n' "$bad" >&2
    exit 1
  fi
  printf 'PASS adr0481_i1_ci_workflow_pins_actions_cache_v6\n'
}

adr0481_i2_i3_rust_cache_workspaces_and_save_if() {
  ruby -ryaml - "$repo_root/.github/workflows/ci.yml" <<'RB'
require 'yaml'
data = YAML.safe_load(File.read(ARGV[0]), aliases: true)
jobs = data['jobs'] || {}
expected = {
  'rust' => '.',
  'targets' => '.',
  'rc-balance' => '.',
  'small-first-arena' => '.',
  'build-languages' => 'languages/${{ matrix.lang }}'
}
expected.each do |jname, ws|
  j = jobs[jname] || abort("FAIL adr0481_i2_i3: missing job #{jname}")
  steps = j['steps'] || []
  rc = steps.find { |s| (s['uses'] || '').start_with?('Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0') }
  abort "FAIL adr0481_i2_i3: #{jname} missing pinned Swatinem/rust-cache" unless rc
  w = rc['with'] || {}
  abort "FAIL adr0481_i2_i3: #{jname} workspaces=#{w['workspaces'].inspect}" unless w['workspaces'] == ws
  abort "FAIL adr0481_i2_i3: #{jname} cache-workspace-crates=#{w['cache-workspace-crates'].inspect}" unless w['cache-workspace-crates'].to_s == 'true'
  abort "FAIL adr0481_i2_i3: #{jname} cache-targets=#{w['cache-targets'].inspect}" unless w['cache-targets'].to_s == 'true'
  abort "FAIL adr0481_i2_i3: #{jname} prefix-key=#{w['prefix-key'].inspect}" unless w['prefix-key'] == 'v1-rust'
  abort "FAIL adr0481_i2_i3: #{jname} save-if=#{w['save-if'].inspect}" unless w['save-if'] == "${{ github.ref == 'refs/heads/main' }}"
end
puts 'PASS adr0481_i2_i3_rust_cache_workspaces_and_save_if'
RB
}

adr0481_i4_docs_only_still_skips_cached_jobs() {
  check_needs_build "adr0481_i4: docs/roadmap.md skips build" "false" "docs/roadmap.md
"
  check_needs_languages "adr0481_i4: docs/roadmap.md skips languages" "[]" "docs/roadmap.md
"
  printf 'PASS adr0481_i4_docs_only_still_skips_cached_jobs\n'
}

adr0488_i1_i2_languages_no_rust_cache_and_build_languages_lints() {
  ruby -ryaml - "$repo_root/.github/workflows/ci.yml" <<'RB'
require 'yaml'
data = YAML.safe_load(File.read(ARGV[0]), aliases: true)
jobs = data['jobs'] || {}

lang_job = jobs['languages'] || abort('FAIL adr0488_i1_i2: missing languages job')
lang_steps = lang_job['steps'] || []
if lang_steps.any? { |s| (s['uses'] || '').start_with?('Swatinem/rust-cache@') }
  abort 'FAIL adr0488_i1_i2: languages must not use Swatinem/rust-cache'
end
lang_runs = lang_steps.map { |s| s['run'].to_s }.join("\n")
if lang_runs.include?('cargo +stable fmt') || lang_runs.include?('cargo +stable clippy') || lang_runs.include?('wasm32-wasip1')
  abort 'FAIL adr0488_i1_i2: languages must not run fmt, clippy, or wasm32-wasip1 check'
end

build_job = jobs['build-languages'] || abort('FAIL adr0488_i1_i2: missing build-languages job')
build_steps = build_job['steps'] || []
lint_step = build_steps.find { |s| s['name'] == 'Check language formatting and Clippy' }
abort 'FAIL adr0488_i1_i2: build-languages missing Check language formatting and Clippy' unless lint_step
abort "FAIL adr0488_i1_i2: lint_step if=#{lint_step['if'].inspect}" unless lint_step['if'] == "matrix.os == 'ubuntu-latest'"
lint_run = lint_step['run'].to_s
abort 'FAIL adr0488_i1_i2: build-languages lint_step missing cargo +stable fmt' unless lint_run.include?('cargo +stable fmt')
abort 'FAIL adr0488_i1_i2: build-languages lint_step missing cargo +stable clippy' unless lint_run.include?('cargo +stable clippy')

wasm_step = build_steps.find { |s| s['name'] == 'Check the Haskell frontend for a 32-bit target' }
abort 'FAIL adr0488_i1_i2: build-languages missing 32-bit Haskell check' unless wasm_step
abort "FAIL adr0488_i1_i2: wasm_step if=#{wasm_step['if'].inspect}" unless wasm_step['if'] == "matrix.os == 'ubuntu-latest' && matrix.lang == 'haskell'"
abort 'FAIL adr0488_i1_i2: wasm_step missing wasm32-wasip1' unless wasm_step['run'].to_s.include?('wasm32-wasip1')

setup_rust = build_steps.find { |s| s['name'] == 'Set up Rust' }
abort 'FAIL adr0488_i1_i2: build-languages missing Set up Rust' unless setup_rust
abort 'FAIL adr0488_i1_i2: build-languages Set up Rust missing rustfmt,clippy for ubuntu-latest' unless setup_rust['run'].to_s.include?('--component rustfmt,clippy')

puts 'PASS adr0488_i1_i2_languages_no_rust_cache_and_build_languages_lints'
RB
}

adr0479_i1_shard_runner_executes_without_cargo_rebuild
adr0479_i2_archive_rejects_commit_mismatch
adr0479_i3_libpeghs_env_and_missing_shared_dir
adr0479_i4_ci_workflow_retention_and_gate
adr0480_i1_i2_macos_job_budget_and_boundary
adr0480_i3_e2e_shard_partition_completeness
adr0480_i4_official_smoke_skips_redundant_cargo_build
adr0481_i1_ci_workflow_pins_actions_cache_v6
adr0481_i2_i3_rust_cache_workspaces_and_save_if
adr0481_i4_docs_only_still_skips_cached_jobs
adr0488_i1_i2_languages_no_rust_cache_and_build_languages_lints
