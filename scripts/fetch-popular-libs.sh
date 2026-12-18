#!/bin/sh
# Fetch and cache pinned popular libraries from languages/<lang>/popular-libs.tsv (ADR 0133).
set -eu

usage() {
  cat <<'EOF'
Usage: fetch-popular-libs.sh [--mode <sample|full>] [--all] [--seed <SEED>] [--dry-run] [--help] [lang...]
Fetch pinned popular libraries into languages/<lang>/.popular-libs/<owner>__<name>/.
  --mode <sample|full>  Selection mode (default: sample, 10 random repos; full: all 20)
  --all                 Alias for --mode full
  --seed <SEED>         Deterministic sampling seed (or set MIMOID_LIB_SEED)
  --dry-run             Print selected repos without cloning
  --help, -h            Show this help
Targets: haskell scala3 ocaml fsharp koka idris2 (default: all)
EOF
}

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
default_repo_root=$(CDPATH='' cd -- "$script_dir/.." && pwd)
repo_root=${MIMOID_REPO_ROOT:-$default_repo_root}

# shellcheck source=scripts/popular-libs-common.sh
. "$script_dir/popular-libs-common.sh"

mode="sample"
seed=${MIMOID_LIB_SEED:-}
dry_run=0
langs=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --help|-h)
      usage
      exit 0
      ;;
    --mode)
      shift
      if [ "$#" -eq 0 ]; then
        echo "error: --mode requires an argument" >&2
        exit 2
      fi
      mode="$1"
      ;;
    --all)
      mode="full"
      ;;
    --seed)
      shift
      if [ "$#" -eq 0 ]; then
        echo "error: --seed requires an argument" >&2
        exit 2
      fi
      seed="$1"
      ;;
    --dry-run)
      dry_run=1
      ;;
    -*)
      echo "error: unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
    *)
      if [ -z "$langs" ]; then
        langs="$1"
      else
        langs="$langs $1"
      fi
      ;;
  esac
  shift
done

case "$mode" in
  sample|full) ;;
  *)
    echo "error: --mode must be sample or full" >&2
    exit 2
    ;;
esac

if [ -z "$langs" ]; then
  langs="$ALL_POPULAR_LANGS"
fi

for lang in $langs; do
  validate_popular_lang "$lang"
done

git_base=${MIMOID_GIT_BASE_URL:-https://github.com}
tab=$(printf '\t')

fetch_repo() {
  _fr_lang="$1"
  _fr_repo="$2"
  _fr_commit="$3"

  _fr_dir_name=$(printf '%s' "$_fr_repo" | sed 's|/|__|g')
  _fr_dest="$repo_root/languages/$_fr_lang/.popular-libs/$_fr_dir_name"
  _fr_stamp="$_fr_dest/.fetched-rev"

  if [ -f "$_fr_stamp" ] && [ "$(cat "$_fr_stamp")" = "$_fr_commit" ]; then
    echo "$_fr_lang $_fr_repo ($_fr_commit) already present at $_fr_dest"
    return 0
  fi

  rm -rf "$_fr_dest"
  mkdir -p "$_fr_dest"

  _fr_url="${git_base}/${_fr_repo}.git"
  git init -q "$_fr_dest"
  git -C "$_fr_dest" fetch --depth 1 "$_fr_url" "$_fr_commit"
  git -C "$_fr_dest" checkout -q FETCH_HEAD
  rm -rf "$_fr_dest/.git"
  printf '%s\n' "$_fr_commit" > "$_fr_stamp"

  echo "Fetched $_fr_lang $_fr_repo ($_fr_commit) into $_fr_dest"
}

for lang in $langs; do
  manifest="$repo_root/languages/$lang/popular-libs.tsv"
  selected=$(select_popular_libs "$manifest" "$lang" "$mode" "$seed")
  printf '%s\n' "$selected" | while IFS="$tab" read -r repo commit; do
    [ -z "$repo" ] && continue
    if [ "$dry_run" -eq 1 ]; then
      printf '%s\t%s\t%s\n' "$lang" "$repo" "$commit"
    else
      fetch_repo "$lang" "$repo" "$commit"
    fi
  done
done
