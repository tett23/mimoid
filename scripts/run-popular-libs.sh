#!/bin/sh
# Run mimoid-<lang> against popular libraries from languages/<lang>/popular-libs.tsv (ADR 0133).
set -eu

usage() {
  cat <<'EOF'
Usage: run-popular-libs.sh --lang <lang> [--mode <sample|full>] [--all] [--seed <SEED>] [--shard <I>/<N>] [--timeout <sec>] [--summary <path>] [--dry-run] [--strict] [--help]
Compile popular library source files with mimoid-<lang> --emit mcor and summarize counts.
  --lang <lang>         Target language (haskell, scala3, ocaml, fsharp, koka, idris2)
  --mode <sample|full>  Selection mode (default: sample, 10 random repos; full: all 20)
  --all                 Alias for --mode full
  --seed <SEED>         Deterministic sampling seed (or set MIMOID_LIB_SEED)
  --timeout <sec>       Per-file timeout in seconds (default: 10)
  --shard <I>/<N>       Compile only every N-th file, from the I-th (I is 0 to N-1; default: 0/1)
  --max-seconds <sec>   Optional total wall-time budget in seconds (0 = unlimited)
  --summary <path>      Write summary counts to file
  --dry-run             Print selected repos without compiling
  --strict              Exit non-zero if any file fails
  --help, -h            Show this help
EOF
}

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
default_repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)
repo_root=${MIMOID_REPO_ROOT:-$default_repo_root}

# shellcheck source=scripts/popular-libs-common.sh
. "$script_dir/popular-libs-common.sh"

lang=""
mode="sample"
seed=${MIMOID_LIB_SEED:-}
timeout_sec=10
max_seconds=0
shard=0/1
summary_file=""
dry_run=0
strict=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --help|-h)
      usage
      exit 0
      ;;
    --lang)
      shift
      lang=${1-}
      ;;
    --mode)
      shift
      mode=${1-}
      ;;
    --all)
      mode="full"
      ;;
    --seed)
      shift
      seed=${1-}
      ;;
    --timeout)
      shift
      timeout_sec=${1-}
      ;;
    --shard)
      shift
      shard=${1-}
      ;;
    --max-seconds)
      shift
      max_seconds=${1-}
      ;;
    --summary)
      shift
      summary_file=${1-}
      ;;
    --dry-run)
      dry_run=1
      ;;
    --strict)
      strict=1
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

validate_popular_lang "$lang" || exit 2

case "$mode" in
  sample|full) ;;
  *)
    echo "error: --mode must be sample or full" >&2
    exit 2
    ;;
esac

case "$timeout_sec" in
  ''|*[!0-9]*)
    echo "error: --timeout must be a positive integer" >&2
    exit 2
    ;;
esac

case "$max_seconds" in
  ''|*[!0-9]*)
    echo "error: --max-seconds must be a non-negative integer" >&2
    exit 2
    ;;
esac

shard_index=${shard%%/*}
shard_count=${shard#*/}
case "$shard_index:$shard_count" in
  *[!0-9:]*|:*|*:|*:0)
    echo "error: --shard must be <I>/<N>" >&2
    exit 2
    ;;
esac
if [ "$shard_index" -ge "$shard_count" ]; then
  echo "error: --shard: $shard_index is not below $shard_count" >&2
  exit 2
fi

manifest="$repo_root/languages/$lang/popular-libs.tsv"
selected=$(select_popular_libs "$manifest" "$lang" "$mode" "$seed")
tab=$(printf '\t')

if [ "$dry_run" -eq 1 ]; then
  printf '%s\n' "$selected" | while IFS="$tab" read -r repo commit; do
    [ -z "$repo" ] && continue
    printf '%s\t%s\t%s\n' "$lang" "$repo" "$commit"
  done
  exit 0
fi

bin_name=$lang
[ "$lang" != "haskell" ] || bin_name=hs
if [ -n "${MIMOID_COMPILER_BIN:-}" ]; then
  compiler_bin="$MIMOID_COMPILER_BIN"
else
  target_base=${CARGO_TARGET_DIR:-"$repo_root/languages/$lang/target"}
  if [ -x "$target_base/release/mimoid-$bin_name" ]; then
    compiler_bin="$target_base/release/mimoid-$bin_name"
  elif [ -x "$target_base/debug/mimoid-$bin_name" ]; then
    compiler_bin="$target_base/debug/mimoid-$bin_name"
  else
    compiler_bin="$target_base/release/mimoid-$bin_name"
  fi
fi

if [ ! -x "$compiler_bin" ]; then
  echo "error: compiler binary not executable: $compiler_bin" >&2
  exit 1
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/run-popular-libs.XXXXXX")
trap 'rm -rf "$work"' EXIT

list_lib_sources() {
  _lls_dir="$1"
  _lls_repo="$2"
  (
    cd "$_lls_dir"
    case "$lang" in
      haskell) find . -type f -name '*.hs' ;;
      scala3)  find . -type f -name '*.scala' ;;
      ocaml)   find . -type f -name '*.ml' ;;
      fsharp)  find . -type f -name '*.fs' ;;
      koka)
        if [ "$_lls_repo" = "koka-lang/koka" ] && [ -d "lib/std" ]; then
          find lib/std -type f -name '*.kk'
        else
          find . -type f -name '*.kk'
        fi
        ;;
      idris2)  find . -type f -name '*.idr' ;;
    esac
  ) | sed 's|^\./||' | awk -v lang="$lang" '
    {
      n = split($0, parts, "/")
      skip = 0
      for (i = 1; i < n; i++) {
        p = parts[i]
        lp = tolower(p)
        if (lp == ".git" || lp == "test" || lp == "tests" || lp == "spec" || lp == "specs" ||
            lp == "bench" || lp == "benchmark" || lp == "benchmarks" ||
            lp == "example" || lp == "examples" || lp == "sample" || lp == "samples" ||
            lp == "doc" || lp ~ /^doc[s]$/ || lp == "demo" || lp == "demos") {
          skip = 1; break
        }
        if (lp ~ /-tests?$/ || lp ~ /\.tests?$/) {
          skip = 1; break
        }
        if (lang == "scala3") {
          if (lp ~ /^scala-2/ || lp == "project" || lp ~ /^sbt-plugin/ || lp == "js" || lp == "native") {
            skip = 1; break
          }
        }
        if (lang == "koka" && i >= 2 && parts[i-1] == "lib" && p == "v1") {
          skip = 1; break
        }
      }
      if (!skip) print $0
    }
  ' | LC_ALL=C sort
}

start_ts=$(date +%s)
repos_count=0
seen=0
total=0
ok=0
fail=0
truncated=0

printf '%s\n' "$selected" > "$work/selected"
while IFS="$tab" read -r repo commit; do
  [ -z "$repo" ] && continue
  if [ "$max_seconds" -gt 0 ] && [ $(( $(date +%s) - start_ts )) -ge "$max_seconds" ]; then
    truncated=1
    break
  fi
  repos_count=$((repos_count + 1))
  dir_name=$(printf '%s' "$repo" | sed 's|/|__|g')
  lib_dir="$repo_root/languages/$lang/.popular-libs/$dir_name"
  if [ ! -d "$lib_dir" ]; then
    echo "error: popular library directory not found: $lib_dir (run fetch-popular-libs.sh first)" >&2
    exit 1
  fi

  list_lib_sources "$lib_dir" "$repo" > "$work/files"
  while IFS= read -r rel_path || [ -n "$rel_path" ]; do
    [ -z "$rel_path" ] && continue
    if [ "$max_seconds" -gt 0 ] && [ $(( $(date +%s) - start_ts )) -ge "$max_seconds" ]; then
      truncated=1
      break
    fi
    seen=$((seen + 1))
    [ $(((seen - 1) % shard_count)) -eq "$shard_index" ] || continue
    total=$((total + 1))
    out_mcor="$work/out.mcor"
    rm -f "$out_mcor"
    if run_with_timeout "$timeout_sec" "$compiler_bin" "$lib_dir/$rel_path" --emit mcor -o "$out_mcor" >/dev/null 2>&1; then
      ok=$((ok + 1))
    else
      fail=$((fail + 1))
    fi
    rm -f "$out_mcor"
  done < "$work/files"
  [ "$truncated" -eq 0 ] || break
done < "$work/selected"

end_ts=$(date +%s)
elapsed_seconds=$((end_ts - start_ts))

summary=$(cat <<EOF
lang=$lang
mode=$mode
repos=$repos_count
total=$total
ok=$ok
fail=$fail
truncated=$truncated
elapsed_seconds=$elapsed_seconds
EOF
)

printf '%s\n' "$summary"
if [ -n "$summary_file" ]; then
  printf '%s\n' "$summary" > "$summary_file"
fi

if [ "$strict" -eq 1 ] && [ "$fail" -gt 0 ]; then
  exit 1
fi
exit 0
