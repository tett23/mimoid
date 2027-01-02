#!/bin/sh
# Verify ADR 0133 I1-I4 invariants for popular-libs manifests, sampling, .gitignore, and CI workflows.
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
fetch_cmd="$repo_root/scripts/fetch-popular-libs.sh"
run_cmd="$repo_root/scripts/run-popular-libs.sh"

tmp=$(mktemp -d "${TMPDIR:-/tmp}/test-popular-libs.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

# I1: Each of the 6 languages has 21 lines (header + 20 unique repos)
for lang in haskell scala3 ocaml fsharp koka idris2; do
  manifest="$repo_root/languages/$lang/popular-libs.tsv"
  if [ ! -f "$manifest" ]; then
    printf 'FAIL adr0133_i1: missing manifest %s\n' "$manifest" >&2
    exit 1
  fi
  lines=$(wc -l < "$manifest" | tr -d ' ')
  if [ "$lines" -ne 21 ]; then
    printf 'FAIL adr0133_i1: expected 21 lines in %s, got %s\n' "$manifest" "$lines" >&2
    exit 1
  fi
  unique=$(awk -F '\t' 'NR > 1 && $1 != "" { print $1 }' "$manifest" | LC_ALL=C sort -u | wc -l | tr -d ' ')
  if [ "$unique" -ne 20 ]; then
    printf 'FAIL adr0133_i1: expected 20 unique repos in %s, got %s\n' "$manifest" "$unique" >&2
    exit 1
  fi
done
printf 'PASS adr0133_i1_manifests_20_unique_per_lang\n'

# I2: Default sample=10 unique, --mode full / --all = 20 unique, seeded reproducibility
fetch_sample=$(sh "$fetch_cmd" --dry-run haskell)
fetch_sample_count=$(printf '%s\n' "$fetch_sample" | wc -l | tr -d ' ')
fetch_sample_uniq=$(printf '%s\n' "$fetch_sample" | awk -F '\t' '{ print $2 }' | LC_ALL=C sort -u | wc -l | tr -d ' ')
if [ "$fetch_sample_count" -ne 10 ] || [ "$fetch_sample_uniq" -ne 10 ]; then
  printf 'FAIL adr0133_i2: fetch default sample expected 10 unique, got count=%s uniq=%s\n' "$fetch_sample_count" "$fetch_sample_uniq" >&2
  exit 1
fi

fetch_full=$(sh "$fetch_cmd" --dry-run --mode full haskell)
fetch_full_count=$(printf '%s\n' "$fetch_full" | wc -l | tr -d ' ')
if [ "$fetch_full_count" -ne 20 ]; then
  printf 'FAIL adr0133_i2: fetch --mode full expected 20, got %s\n' "$fetch_full_count" >&2
  exit 1
fi

fetch_all=$(sh "$fetch_cmd" --dry-run --all haskell)
fetch_all_count=$(printf '%s\n' "$fetch_all" | wc -l | tr -d ' ')
if [ "$fetch_all_count" -ne 20 ]; then
  printf 'FAIL adr0133_i2: fetch --all expected 20, got %s\n' "$fetch_all_count" >&2
  exit 1
fi

run_sample=$(sh "$run_cmd" --dry-run --lang haskell)
run_sample_count=$(printf '%s\n' "$run_sample" | wc -l | tr -d ' ')
run_sample_uniq=$(printf '%s\n' "$run_sample" | awk -F '\t' '{ print $2 }' | LC_ALL=C sort -u | wc -l | tr -d ' ')
if [ "$run_sample_count" -ne 10 ] || [ "$run_sample_uniq" -ne 10 ]; then
  printf 'FAIL adr0133_i2: run default sample expected 10 unique, got count=%s uniq=%s\n' "$run_sample_count" "$run_sample_uniq" >&2
  exit 1
fi

run_full=$(sh "$run_cmd" --dry-run --mode full --lang haskell)
run_full_count=$(printf '%s\n' "$run_full" | wc -l | tr -d ' ')
if [ "$run_full_count" -ne 20 ]; then
  printf 'FAIL adr0133_i2: run --mode full expected 20, got %s\n' "$run_full_count" >&2
  exit 1
fi

seed_f1=$(sh "$fetch_cmd" --dry-run --seed 42 haskell)
seed_f2=$(sh "$fetch_cmd" --dry-run --seed 42 haskell)
seed_r1=$(sh "$run_cmd" --dry-run --seed 42 --lang haskell)
seed_other=$(sh "$run_cmd" --dry-run --seed 99 --lang haskell)
if [ "$seed_f1" != "$seed_f2" ] || [ "$seed_f1" != "$seed_r1" ]; then
  printf 'FAIL adr0133_i2: seeded selection not reproducible across fetch and run\n' >&2
  exit 1
fi
if [ "$seed_r1" = "$seed_other" ]; then
  printf 'FAIL adr0133_i2: different seeds produced identical selection\n' >&2
  exit 1
fi
printf 'PASS adr0133_i2_sampling_and_seed_reproducibility\n'

# I2 end-to-end: mock repo + mock compiler in temp workspace
ws="$tmp/workspace"
mkdir -p "$ws/languages/haskell" "$tmp/git/org/lib"
git -C "$tmp/git/org/lib" init -q -b main
git -C "$tmp/git/org/lib" config user.name "test"
git -C "$tmp/git/org/lib" config user.email "test@example.com"
mkdir -p "$tmp/git/org/lib/src" "$tmp/git/org/lib/tests"
printf 'module Main where\nmain = putStrLn "ok"\n' > "$tmp/git/org/lib/src/Main.hs"
printf 'module Test where\ntest = True\n' > "$tmp/git/org/lib/tests/Spec.hs"
git -C "$tmp/git/org/lib" add .
git -C "$tmp/git/org/lib" commit -q -m "init"
mock_rev=$(git -C "$tmp/git/org/lib" rev-parse HEAD)
git clone --bare -q "$tmp/git/org/lib" "$tmp/git/org/lib.git"

cat > "$ws/languages/haskell/popular-libs.tsv" <<EOF
repo	commit	stars	pushed_at	files	lines
org/lib	$mock_rev	100	2026-01-01T00:00:00Z	1	2
EOF

mock_cc="$tmp/mock-mimoid-hs"
cat > "$mock_cc" <<'EOF'
#!/bin/sh
set -eu
out=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -o) shift; out="$1" ;;
  esac
  shift
done
printf 'MCOR' > "$out"
EOF
chmod +x "$mock_cc"

MIMOID_REPO_ROOT="$ws" MIMOID_GIT_BASE_URL="file://$tmp/git" sh "$fetch_cmd" --mode full haskell >/dev/null
MIMOID_REPO_ROOT="$ws" MIMOID_COMPILER_BIN="$mock_cc" \
  sh "$run_cmd" --lang haskell --mode full --summary "$tmp/summary.txt" >"$tmp/run.out"

if ! grep -q '^repos=1$' "$tmp/summary.txt" || ! grep -q '^total=1$' "$tmp/summary.txt" || ! grep -q '^ok=1$' "$tmp/summary.txt" || ! grep -q '^fail=0$' "$tmp/summary.txt"; then
  printf 'FAIL adr0133_i2_e2e: unexpected summary:\n%s\n' "$(cat "$tmp/summary.txt")" >&2
  exit 1
fi
printf 'PASS adr0133_i2_mock_fetch_and_run\n'

# --shard: each file is compiled in exactly one of the shards
mkdir "$tmp/many"
git -C "$tmp/many" init -q
for n in 1 2 3 4 5; do printf 'module M%s where\n' "$n" > "$tmp/many/M$n.hs"; done
rm -rf "$ws/languages/haskell/.popular-libs/org__lib"
cp -R "$tmp/many" "$ws/languages/haskell/.popular-libs/org__lib"
cat > "$tmp/list-mimoid-hs" <<EOF
#!/bin/sh
basename "\$1" >> "$tmp/compiled"
EOF
chmod +x "$tmp/list-mimoid-hs"
for i in 0 1 2; do
  MIMOID_REPO_ROOT="$ws" MIMOID_COMPILER_BIN="$tmp/list-mimoid-hs" \
    sh "$run_cmd" --lang haskell --mode full --shard "$i/3" --summary "$tmp/shard-$i" >/dev/null
done
if [ "$(LC_ALL=C sort "$tmp/compiled" | tr '\n' ' ')" != "M1.hs M2.hs M3.hs M4.hs M5.hs " ]; then
  printf 'FAIL shard: compiled:\n%s\n' "$(cat "$tmp/compiled")" >&2
  exit 1
fi
if [ "$(cat "$tmp"/shard-? | grep '^total=' | tr '\n' ' ')" != "total=2 total=2 total=1 " ]; then
  printf 'FAIL shard: unexpected totals\n' >&2
  exit 1
fi
for bad in 3/3 1 x/3 1/0; do
  if sh "$run_cmd" --lang haskell --dry-run --shard "$bad" >/dev/null 2>&1; then
    printf 'FAIL shard: accepted %s\n' "$bad" >&2
    exit 1
  fi
done
printf 'PASS run_popular_libs_shards\n'

# I3: ci.yml uses --mode sample, nightly.yml uses --mode full
if ! grep -q 'fetch-popular-libs.sh --mode sample' "$repo_root/.github/workflows/ci.yml" || \
   ! grep -q 'run-popular-libs.sh --lang .*--mode sample' "$repo_root/.github/workflows/ci.yml"; then
  printf 'FAIL adr0133_i3: ci.yml must use --mode sample for popular-libs\n' >&2
  exit 1
fi
if grep -q 'popular-libs.*--mode full' "$repo_root/.github/workflows/ci.yml"; then
  printf 'FAIL adr0133_i3: ci.yml must not use --mode full for popular-libs\n' >&2
  exit 1
fi
if ! grep -q 'fetch-popular-libs.sh --mode full' "$repo_root/.github/workflows/nightly.yml" || \
   ! grep -q 'run-popular-libs.sh --lang .*--mode full' "$repo_root/.github/workflows/nightly.yml"; then
  printf 'FAIL adr0133_i3: nightly.yml must use --mode full for popular-libs\n' >&2
  exit 1
fi
printf 'PASS adr0133_i3_workflows_sample_vs_full\n'

# I4: .gitignore ignores languages/*/.popular-libs
if ! git -C "$repo_root" check-ignore -q languages/haskell/.popular-libs/x; then
  printf 'FAIL adr0133_i4: languages/haskell/.popular-libs/x is not gitignored\n' >&2
  exit 1
fi
if ! git -C "$repo_root" check-ignore -q languages/haskell/.popular-libs; then
  printf 'FAIL adr0133_i4: languages/haskell/.popular-libs is not gitignored\n' >&2
  exit 1
fi
printf 'PASS adr0133_i4_gitignored\n'
