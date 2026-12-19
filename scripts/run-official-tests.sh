#!/bin/sh
# Run pinned official tests against mimoid-<lang> using languages/<lang>/official-tests.tsv (ADR 0097).
set -eu

usage() {
  cat <<'EOF'
Usage: run-official-tests.sh [--help] --mode <smoke|full> --lang <lang> [--timeout <sec>]
Run pinned official tests against mimoid-<lang> using languages/<lang>/official-tests.tsv.
EOF
}

mode=""
lang=""
timeout_sec=10
summary_file=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --help|-h)
      usage
      exit 0
      ;;
    --mode)
      shift
      mode=${1-}
      ;;
    --lang)
      shift
      lang=${1-}
      ;;
    --timeout)
      shift
      timeout_sec=${1-}
      ;;
    --summary)
      shift
      summary_file=${1-}
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

case "$mode" in
  smoke|full) ;;
  *)
    echo "error: --mode must be smoke or full" >&2
    exit 2
    ;;
esac

case "$lang" in
  haskell|scala3|ocaml|fsharp|koka|idris2) ;;
  *)
    echo "error: --lang must be one of haskell scala3 ocaml fsharp koka idris2" >&2
    exit 2
    ;;
esac

case "$timeout_sec" in
  ''|*[!0-9]*)
    echo "error: --timeout must be a positive integer" >&2
    exit 2
    ;;
esac

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
default_repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)
repo_root=${MIMOID_REPO_ROOT:-$default_repo_root}

tests_dir="$repo_root/languages/$lang/.official-tests"
manifest="$repo_root/languages/$lang/official-tests.tsv"

if [ ! -d "$tests_dir" ]; then
  echo "error: official tests directory not found: $tests_dir" >&2
  exit 1
fi
if [ ! -f "$manifest" ]; then
  echo "error: manifest not found: $manifest" >&2
  exit 1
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

work=$(mktemp -d "${TMPDIR:-/tmp}/run-official-tests.XXXXXX")
trap 'rm -rf "$work"' EXIT

list_test_files() {
  (
    cd "$tests_dir"
    case "$lang" in
      haskell) find . -type f -name '*.hs' ;;
      scala3)  find . -type f -name '*.scala' ;;
      ocaml)   find . -type f -name '*.ml' ;;
      fsharp)  find . -type f \( -name '*.fs' -o -name '*.fsx' \) ;;
      koka)    find . -type f -name '*.kk' ;;
      idris2)  find . -type f -name '*.idr' ;;
    esac
  ) | sed 's|^\./||' | LC_ALL=C sort
}

list_test_files > "$work/fs_paths"
awk -F '\t' 'NR > 1 && NF >= 1 && $1 != "" { print $1 }' "$manifest" | LC_ALL=C sort -u > "$work/tsv_paths"

# I2: verify 1-to-1 correspondence (no unclassified test files on disk)
if [ "$(uname -s)" = "Darwin" ]; then
  # Case-insensitive APFS folds sibling dirs differing only by case (e.g. fsharp Fsc/ and fsc/).
  awk '{ print tolower($0) }' "$work/fs_paths" | LC_ALL=C sort -u > "$work/fs_paths_cmp"
  awk '{ print tolower($0) }' "$work/tsv_paths" | LC_ALL=C sort -u > "$work/tsv_paths_cmp"
  comm -23 "$work/fs_paths_cmp" "$work/tsv_paths_cmp" > "$work/unclassified"
else
  comm -23 "$work/fs_paths" "$work/tsv_paths" > "$work/unclassified"
fi
unclassified=$(wc -l < "$work/unclassified" | tr -d ' ')
if [ "$unclassified" -gt 0 ]; then
  echo "error: found $unclassified unclassified official test(s) in $tests_dir:" >&2
  head -n 20 "$work/unclassified" | sed 's/^/  /' >&2
fi

run_with_timeout() {
  if command -v timeout >/dev/null 2>&1; then
    timeout "$timeout_sec" "$@"
    return $?
  fi
  "$@" &
  pid=$!
  (
    sleep "$timeout_sec"
    kill -TERM "$pid" 2>/dev/null || true
    sleep 1
    kill -KILL "$pid" 2>/dev/null || true
  ) >/dev/null 2>&1 &
  watcher=$!
  set +e
  wait "$pid"
  rc=$?
  set -e
  kill -TERM "$watcher" 2>/dev/null || true
  wait "$watcher" 2>/dev/null || true
  return "$rc"
}

escape_output() {
  awk '
    BEGIN { ORS = "" }
    {
      gsub(/\\/, "\\\\")
      gsub(/\t/, "\\t")
      if (NR > 1) printf "\\n"
      printf "%s", $0
    }
  ' "$1"
}

start_ts=$(date +%s)

# Pre-filter manifest in a single awk pass to avoid per-row subprocess overhead
awk -F '\t' -v mode="$mode" -v run_out="$work/run_rows" -v cnt_out="$work/counts" '
  NR == 1 || NF < 5 || $1 == "" { next }
  {
    if (mode == "smoke" && $3 != "smoke") next
    tot++
    if ($2 ~ /^unsupported:/ || $4 == "skip") {
      uns++
      next
    }
    print $0 > run_out
  }
  END {
    printf "%d %d\n", tot + 0, uns + 0 > cnt_out
  }
' "$manifest"

read -r total unsupported < "$work/counts"
supported_pass=0
supported_fail=0
xfail_expected=0
xfail_unexpected_pass=0

tab=$(printf '\t')
idx=0
if [ -f "$work/run_rows" ]; then
  while IFS="$tab" read -r rel_path status tier expect_mode expect_value; do
    [ -z "$rel_path" ] && continue
    idx=$((idx + 1))
    src_file="$tests_dir/$rel_path"

    if [ ! -f "$src_file" ]; then
      echo "FAIL $rel_path: missing test file" >&2
      if [ "$status" = "supported" ]; then
        supported_fail=$((supported_fail + 1))
      else
        xfail_expected=$((xfail_expected + 1))
      fi
      continue
    fi

    if [ ! -x "$compiler_bin" ]; then
      echo "error: compiler binary not executable: $compiler_bin" >&2
      exit 1
    fi

    out_bin="$work/test_out_${idx}"
    out_txt="$work/test_stdout_${idx}"
    err_txt="$work/test_stderr_${idx}"
    rm -f "$out_bin" "$out_txt" "$err_txt"

    passed=0
    if [ "$expect_mode" = "compile_only" ]; then
      if run_with_timeout "$compiler_bin" "$src_file" --emit mcor -o "$out_bin" >"$out_txt" 2>"$err_txt"; then
        passed=1
      fi
    else
      if run_with_timeout "$compiler_bin" "$src_file" -o "$out_bin" >"$out_txt" 2>"$err_txt"; then
        if [ -x "$out_bin" ]; then
          if run_with_timeout "$out_bin" >"$out_txt" 2>"$err_txt"; then
            if [ "$expect_mode" = "exit_zero" ]; then
              passed=1
            elif [ "$expect_mode" = "stdout" ]; then
              actual_escaped=$(escape_output "$out_txt")
              if [ "$actual_escaped" = "$expect_value" ]; then
                passed=1
              fi
            fi
          fi
        fi
      fi
    fi
    rm -f "$out_bin" "$out_txt" "$err_txt"

    if [ "$status" = "supported" ]; then
      if [ "$passed" -eq 1 ]; then
        supported_pass=$((supported_pass + 1))
      else
        supported_fail=$((supported_fail + 1))
        echo "FAIL $rel_path (expected supported, got failure)" >&2
      fi
    elif [ "$status" = "xfail" ]; then
      if [ "$passed" -eq 1 ]; then
        xfail_unexpected_pass=$((xfail_unexpected_pass + 1))
      else
        xfail_expected=$((xfail_expected + 1))
      fi
    fi
  done < "$work/run_rows"
fi

end_ts=$(date +%s)
elapsed_seconds=$((end_ts - start_ts))

summary=$(cat <<EOF
lang=$lang
mode=$mode
total=$total
supported_pass=$supported_pass
supported_fail=$supported_fail
xfail_expected=$xfail_expected
xfail_unexpected_pass=$xfail_unexpected_pass
unsupported=$unsupported
unclassified=$unclassified
elapsed_seconds=$elapsed_seconds
EOF
)

printf '%s\n' "$summary"
if [ -n "$summary_file" ]; then
  printf '%s\n' "$summary" > "$summary_file"
fi

if [ "$unclassified" -gt 0 ] || [ "$supported_fail" -gt 0 ]; then
  exit 1
fi
exit 0
