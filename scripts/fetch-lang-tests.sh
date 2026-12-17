#!/bin/sh
# Fetch and cache pinned upstream official test suites without committing them (ADR 0097).
set -eu

HASKELL_REPO="ghc/ghc"
HASKELL_REV="9c726e1797e566a70ee889a72b36c94324b3709e"

SCALA3_REPO="scala/scala3"
SCALA3_REV="7cb8343631e0671d486bd770c4fdd8ae34a290c2"

OCAML_REPO="ocaml/ocaml"
OCAML_REV="fa9d1970bd42b27a9ea42f36fc6582e9ff631d79"

FSHARP_REPO="dotnet/fsharp"
FSHARP_REV="775aac53dbbfbb6f3a3bc7281696d4bf83e4617b"

KOKA_REPO="koka-lang/koka"
KOKA_REV="a73c1c107e6371bcc7afa1167e0c50a75bc1df40"

IDRIS2_REPO="idris-lang/Idris2"
IDRIS2_REV="cecc1d5d9dfda1c976385da7a61c38da631f7b18"

usage() {
  cat <<'EOF'
Usage: fetch-lang-tests.sh [--help] [lang...]
Fetch pinned upstream official test suites into languages/<lang>/.official-tests/.
Targets: haskell scala3 ocaml fsharp koka idris2 (default: all)
EOF
}

if [ "${1-}" = "--help" ] || [ "${1-}" = "-h" ]; then
  usage
  exit 0
fi

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
default_repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)
repo_root=${MIMOID_REPO_ROOT:-$default_repo_root}

checkout_tree_from_git() {
  _ctg_git_dir="$1"
  _ctg_rev="$2"
  _ctg_dest="$3"
  shift 3

  _ctg_idx=$(mktemp "${TMPDIR:-/tmp}/fetch-lang-idx.XXXXXX")
  rm -f "$_ctg_idx"
  GIT_INDEX_FILE="$_ctg_idx" git --git-dir="$_ctg_git_dir" --work-tree="$_ctg_dest" checkout "$_ctg_rev" -- "$@"
  rm -f "$_ctg_idx"
}

fetch_commit_tree() {
  _fct_repo="$1"
  _fct_rev="$2"
  _fct_dest="$3"
  shift 3

  if [ -d "$_fct_repo/.git" ] || git -C "$_fct_repo" rev-parse --git-dir >/dev/null 2>&1; then
    _fct_git_dir=$(cd "$_fct_repo" && git rev-parse --git-dir)
    case "$_fct_git_dir" in
      /*) ;;
      *) _fct_git_dir="$_fct_repo/$_fct_git_dir" ;;
    esac
    checkout_tree_from_git "$_fct_git_dir" "$_fct_rev" "$_fct_dest" "$@"
    return 0
  fi

  _fct_ghq_repo=""
  if command -v ghq >/dev/null 2>&1; then
    _fct_ghq_repo=$(ghq list --full-path "github.com/$_fct_repo" 2>/dev/null | head -n 1 || true)
  fi

  if [ -n "$_fct_ghq_repo" ] && git -C "$_fct_ghq_repo" cat-file -e "${_fct_rev}^{commit}" 2>/dev/null; then
    _fct_git_dir=$(cd "$_fct_ghq_repo" && git rev-parse --git-dir)
    case "$_fct_git_dir" in
      /*) ;;
      *) _fct_git_dir="$_fct_ghq_repo/$_fct_git_dir" ;;
    esac
    checkout_tree_from_git "$_fct_git_dir" "$_fct_rev" "$_fct_dest" "$@"
    return 0
  fi

  _fct_tmp_git="$_fct_dest/.git-fetch"
  git init -q "$_fct_tmp_git"
  git -C "$_fct_tmp_git" fetch --depth 1 "https://github.com/$_fct_repo.git" "$_fct_rev"
  checkout_tree_from_git "$_fct_tmp_git/.git" FETCH_HEAD "$_fct_dest" "$@"
  rm -rf "$_fct_tmp_git"
}

fetch_lang() {
  _fl_lang="$1"
  _fl_repo="$2"
  _fl_rev="$3"
  _fl_check_dir="$4"
  shift 4

  _fl_dest="$repo_root/languages/$_fl_lang/.official-tests"
  _fl_stamp="$_fl_dest/.fetched-rev"
  if [ -f "$_fl_stamp" ] && [ "$(cat "$_fl_stamp")" = "$_fl_rev" ] && [ -d "$_fl_dest/$_fl_check_dir" ]; then
    echo "$_fl_lang official tests $_fl_rev already present at $_fl_dest"
    return 0
  fi

  rm -rf "$_fl_dest"
  mkdir -p "$_fl_dest"

  fetch_commit_tree "$_fl_repo" "$_fl_rev" "$_fl_dest" "$@"
  printf '%s\n' "$_fl_rev" > "$_fl_stamp"

  echo "Fetched $_fl_lang official tests ($_fl_rev) into $_fl_dest"
}

targets="haskell scala3 ocaml fsharp koka idris2"
if [ "$#" -gt 0 ]; then
  targets="$*"
fi

for target in $targets; do
  case "$target" in
    haskell)
      r=${MIMOID_OFFICIAL_TESTS_REPO_HASKELL:-$HASKELL_REPO}
      v=${MIMOID_OFFICIAL_TESTS_REV_HASKELL:-$HASKELL_REV}
      fetch_lang haskell "$r" "$v" "testsuite/tests" "testsuite/tests"
      ;;
    scala3)
      r=${MIMOID_OFFICIAL_TESTS_REPO_SCALA3:-$SCALA3_REPO}
      v=${MIMOID_OFFICIAL_TESTS_REV_SCALA3:-$SCALA3_REV}
      fetch_lang scala3 "$r" "$v" "tests/run" "tests/run" "tests/pos"
      ;;
    ocaml)
      r=${MIMOID_OFFICIAL_TESTS_REPO_OCAML:-$OCAML_REPO}
      v=${MIMOID_OFFICIAL_TESTS_REV_OCAML:-$OCAML_REV}
      fetch_lang ocaml "$r" "$v" "testsuite/tests" "testsuite/tests"
      ;;
    fsharp)
      r=${MIMOID_OFFICIAL_TESTS_REPO_FSHARP:-$FSHARP_REPO}
      v=${MIMOID_OFFICIAL_TESTS_REV_FSHARP:-$FSHARP_REV}
      fetch_lang fsharp "$r" "$v" "tests/FSharp.Compiler.ComponentTests" "tests/FSharp.Compiler.ComponentTests"
      ;;
    koka)
      r=${MIMOID_OFFICIAL_TESTS_REPO_KOKA:-$KOKA_REPO}
      v=${MIMOID_OFFICIAL_TESTS_REV_KOKA:-$KOKA_REV}
      fetch_lang koka "$r" "$v" "test" "test"
      ;;
    idris2)
      r=${MIMOID_OFFICIAL_TESTS_REPO_IDRIS2:-$IDRIS2_REPO}
      v=${MIMOID_OFFICIAL_TESTS_REV_IDRIS2:-$IDRIS2_REV}
      fetch_lang idris2 "$r" "$v" "tests" "tests"
      ;;
    *)
      echo "error: unknown language target '$target'" >&2
      exit 1
      ;;
  esac
done
