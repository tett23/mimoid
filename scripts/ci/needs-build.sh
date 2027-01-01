#!/bin/sh
# Classify changed paths on stdin:
#   default: print "true" if root Rust build/tests are needed, "false" otherwise
#   --languages: print JSON array of independent languages/ crates affected
#   --formal: print "true" if formal/ or lean-toolchain changed (ADR 0151), or what
#     scripts/ci/check-mcore-proofs.sh checks (ADR 0471), or --threads-model is not "false"
#   --threads-model: print how many threads scripts/ci/check-threads-model.sh replays (ADR 0475):
#     3 if the model or what it is a model of changed, 2 if another part of the check did, or "false"
#   --list: print BUILD_DOCS paths (ADR 0005, ADR 0025)
set -eu

BUILD_DOCS=""
if [ "${1-}" = "--list" ]; then
  if [ -n "$BUILD_DOCS" ]; then
    printf '%s\n' $BUILD_DOCS
  fi
  exit 0
fi

mode=root
if [ "${1-}" = "--languages" ]; then
  mode=languages
elif [ "${1-}" = "--formal" ]; then
  mode=formal
elif [ "${1-}" = "--threads-model" ]; then
  mode=threads-model
fi

is_build_input() {
  for bd in $BUILD_DOCS; do
    [ "$1" = "$bd" ] && return 0
  done
  return 1
}

files=0
need_root=false
need_formal=false
need_threads_model=false
need_common=false
need_haskell=false
need_scala3=false
need_ocaml=false
need_fsharp=false
need_koka=false
need_idris2=false
need_emet=false

mark_all_languages() {
  need_common=true
  need_haskell=true
  need_scala3=true
  need_ocaml=true
  need_fsharp=true
  need_koka=true
  need_idris2=true
  need_emet=true
}

while IFS= read -r path || [ -n "$path" ]; do
  [ -z "$path" ] && continue
  files=$((files + 1))

  if is_build_input "$path"; then
    need_root=true
    continue
  fi

  case "$path" in
    crates/mimoid-proof/?* | crates/mimoid-ir/src/frontend_ir.rs | crates/mimoid-ir/src/expr.rs | \
    crates/mimoid-ir/src/mcore/ir.rs | languages/common/src/cli.rs | languages/common/tests/adr0471_lean.rs | \
    languages/common/tests/support/?* | languages/*/tests/lean/?* | \
    scripts/ci/check-mcore-proofs.sh)
      need_formal=true
      ;;
  esac

  case "$path" in
    languages/common/src/threads.c | languages/haskell/lib/GHC/Internal/Conc.hs | \
    formal/HaskellThreads.tla | formal/HaskellThreads.cfg)
      need_formal=true
      need_threads_model=3
      ;;
    languages/common/src/sleep.c | languages/common/src/cli.rs | formal/HaskellThreads* | \
    languages/haskell/tests/adr0475/?* | languages/haskell/tests/adr0475.rs | \
    languages/haskell/tests/lean/adr0475_tla.rs | languages/haskell/tests/adr0216/?* | \
    scripts/ci/check-threads-model.sh | scripts/ci/needs-build.sh | \
    .github/workflows/ci.yml | .github/workflows/nightly.yml)
      need_formal=true
      [ "$need_threads_model" = 3 ] || need_threads_model=2
      ;;
  esac

  case "$path" in
    README | README.* | CONTRIBUTING | CONTRIBUTING.* | LICENSE | LICENSE.*) ;;
    docs/?*) ;;
    formal/mcore/?*)
      # crates/mimoid-proof embeds these files.
      need_formal=true
      need_root=true
      need_common=true
      ;;
    formal/?* | lean-toolchain)
      need_formal=true
      ;;
    fuzz/?*) ;;
    languages/*/README | languages/*/README.* | languages/*/docs/?* | languages/*/*.md) ;;
    languages/common/?*)
      mark_all_languages
      ;;
    languages/haskell/?*)
      need_haskell=true
      ;;
    languages/scala3/?*)
      need_scala3=true
      ;;
    languages/ocaml/?*)
      need_ocaml=true
      ;;
    languages/fsharp/?*)
      need_fsharp=true
      ;;
    languages/koka/?*)
      need_koka=true
      ;;
    languages/idris2/?*)
      need_idris2=true
      ;;
    languages/emet/?*)
      need_emet=true
      ;;
    scripts/fetch-libpeghs.sh | scripts/build-languages.sh | scripts/fetch-lang-tests.sh | scripts/run-official-tests.sh | \
    scripts/popular-libs-common.sh | scripts/fetch-popular-libs.sh | scripts/run-popular-libs.sh | scripts/test-popular-libs.sh)
      mark_all_languages
      ;;
    */*)
      need_root=true
      ;;
    *.md) ;;
    *)
      need_root=true
      ;;
  esac
done

if [ "$files" -eq 0 ]; then
  need_root=true
  mark_all_languages
fi

if [ "$mode" = "formal" ]; then
  printf '%s\n' "$need_formal"
  exit 0
fi

if [ "$mode" = "threads-model" ]; then
  printf '%s\n' "$need_threads_model"
  exit 0
fi

if [ "$mode" = "languages" ]; then
  out=""
  for lang in common haskell scala3 ocaml fsharp koka idris2 emet; do
    eval "flag=\$need_$lang"
    if [ "$flag" = "true" ]; then
      if [ -z "$out" ]; then
        out="\"$lang\""
      else
        out="$out,\"$lang\""
      fi
    fi
  done
  printf '[%s]\n' "$out"
  exit 0
fi

printf '%s\n' "$need_root"
