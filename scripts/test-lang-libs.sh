#!/bin/sh
# Test ADR 0087 idempotency and untracked stdlib guarantees (ADR 0087 I1, I3; ADR 0151 I4).
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname "$0")/.." && pwd)
fetch_script="$repo_root/scripts/fetch-lang-libs.sh"

# Extract pinned revisions directly from scripts/fetch-lang-libs.sh.
koka_rev=$(grep -E '^KOKA_REV=' "$fetch_script" | cut -d'"' -f2)
ocaml_rev=$(grep -E '^OCAML_REV=' "$fetch_script" | cut -d'"' -f2)
emet_rev=$(grep -E '^EMET_REV=' "$fetch_script" | cut -d'"' -f2)

# adr0087_i1_untracked_stdlib_files
tracked=$(git -C "$repo_root" ls-files \
  'languages/koka/lib' \
  'languages/ocaml/lib' \
  'languages/emet/lib' | grep -v '/NOTICE$' || true)
if [ -n "$tracked" ]; then
  printf 'FAIL adr0087_i1_untracked_stdlib_files: unexpected tracked files:\n%s\n' "$tracked" >&2
  exit 1
fi
printf 'PASS adr0087_i1_untracked_stdlib_files\n'

# adr0087_i3_fetch_lang_libs_is_idempotent (offline mocked git/ghq guard)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-test-lang-libs.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/repo/scripts" "$tmp/stub"
cp "$fetch_script" "$tmp/repo/scripts/fetch-lang-libs.sh"

# Stub git and ghq so any attempt to fetch from network or archive fails loudly.
cat > "$tmp/stub/git" <<'STUB'
#!/bin/sh
echo "ERROR: fetch-lang-libs.sh unexpectedly invoked git: $*" >&2
exit 99
STUB
cat > "$tmp/stub/ghq" <<'STUB'
#!/bin/sh
echo "ERROR: fetch-lang-libs.sh unexpectedly invoked ghq: $*" >&2
exit 99
STUB
chmod +x "$tmp/stub/git" "$tmp/stub/ghq"

# Pre-populate mock cached stdlibs and matching .fetched-rev stamps.
mkdir -p "$tmp/repo/languages/koka/lib/std"
: > "$tmp/repo/languages/koka/lib/std/core.kk"
: > "$tmp/repo/languages/koka/lib/LICENSE"
printf '%s\n' "$koka_rev" > "$tmp/repo/languages/koka/lib/.fetched-rev"

mkdir -p "$tmp/repo/languages/ocaml/lib/stdlib"
: > "$tmp/repo/languages/ocaml/lib/stdlib/stdlib.ml"
: > "$tmp/repo/languages/ocaml/lib/stdlib/sys.ml"
: > "$tmp/repo/languages/ocaml/lib/stdlib/sys.mli"
: > "$tmp/repo/languages/ocaml/lib/LICENSE"
printf '%s\n' "$ocaml_rev" > "$tmp/repo/languages/ocaml/lib/.fetched-rev"

mkdir -p "$tmp/repo/languages/emet/lib/stdlib"
: > "$tmp/repo/languages/emet/lib/Cargo.toml"
: > "$tmp/repo/languages/emet/lib/LICENSE"
printf '%s\n' "$emet_rev" > "$tmp/repo/languages/emet/lib/.fetched-rev"

for lang in koka ocaml emet; do
  out=$(PATH="$tmp/stub:$PATH" sh "$tmp/repo/scripts/fetch-lang-libs.sh" "$lang")
  case "$out" in
    *"already present"*) ;;
    *)
      printf 'FAIL adr0087_i3_fetch_lang_libs_is_idempotent (%s): unexpected output: %s\n' "$lang" "$out" >&2
      exit 1
      ;;
  esac
done

printf 'PASS adr0087_i3_fetch_lang_libs_is_idempotent\n'
