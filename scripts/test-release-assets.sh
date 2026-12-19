#!/bin/sh
set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
case "$#" in
  0) ;;
  2) exec sh "$script_dir/check-compiler-archive.sh" "$1" "$2" ;;
  *) echo "usage: $0 [ARCHIVE HOST]" >&2; exit 2 ;;
esac

work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-test-release.XXXXXX")
trap 'rm -rf "$work"' EXIT
release_dir="$work/releases"
mkdir "$release_dir"
commit=0123456789012345678901234567890123456789
tag=v0.0.0-test
pkg="mimoid-$tag"
for host in aarch64-apple-darwin x86_64-unknown-linux-gnu; do
  name="$pkg-$host"
  mkdir -p "$work/$name/bin"
  printf '%s\n' "$commit" > "$work/$name/BUILD-COMMIT"
  tar -C "$work" -czf "$release_dir/$name.tar.gz" "$name"
  (cd "$release_dir"; shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256")
done
win_name="$pkg-x86_64-pc-windows-msvc"
mkdir -p "$work/$win_name/bin"
printf '%s\n' "$commit" > "$work/$win_name/BUILD-COMMIT"
(cd "$work"; zip -qr "$release_dir/$win_name.zip" "$win_name")
(cd "$release_dir"; shasum -a 256 "$win_name.zip" > "$win_name.zip.sha256")

printf '%s\n' 'adr0151_i2_release_staging_includes_windows_zip: release requires macOS, Linux, and Windows archives'
sh "$script_dir/stage-compiler-release.sh" "$tag" "$commit" "$release_dir"
[ "$(wc -l < "$release_dir/SHA256SUMS" | tr -d ' ')" = 3 ]
(cd "$release_dir"; shasum -a 256 -c SHA256SUMS)

archive="$release_dir/$pkg-x86_64-unknown-linux-gnu.tar.gz"
if sh "$script_dir/stage-compiler-release.sh" "$tag" 1111111111111111111111111111111111111111 "$release_dir"; then
  echo "accepted archives from the wrong build commit" >&2
  exit 1
fi
mv "$archive" "$work/missing-archive"
if sh "$script_dir/stage-compiler-release.sh" "$tag" "$commit" "$release_dir"; then
  echo "accepted missing host archive" >&2
  exit 1
fi
mv "$work/missing-archive" "$archive"
cp "$archive.sha256" "$work/pristine-checksum"
printf '%064d  %s\n' 0 "$(basename "$archive")" > "$archive.sha256"
if sh "$script_dir/stage-compiler-release.sh" "$tag" "$commit" "$release_dir"; then
  echo "accepted archive with wrong checksum" >&2
  exit 1
fi

mv "$work/pristine-checksum" "$archive.sha256"

win_archive="$release_dir/$win_name.zip"
mv "$win_archive" "$work/missing-win-archive"
if sh "$script_dir/stage-compiler-release.sh" "$tag" "$commit" "$release_dir"; then
  echo "accepted missing Windows zip archive" >&2
  exit 1
fi
mv "$work/missing-win-archive" "$win_archive"
mv "$win_archive.sha256" "$work/missing-win-checksum"
if sh "$script_dir/stage-compiler-release.sh" "$tag" "$commit" "$release_dir"; then
  echo "accepted missing Windows zip checksum" >&2
  exit 1
fi
mv "$work/missing-win-checksum" "$win_archive.sha256"
cp "$win_archive.sha256" "$work/pristine-win-checksum"
printf '%064d  %s\n' 0 "$(basename "$win_archive")" > "$win_archive.sha256"
if sh "$script_dir/stage-compiler-release.sh" "$tag" "$commit" "$release_dir"; then
  echo "accepted Windows zip with wrong checksum" >&2
  exit 1
fi
mv "$work/pristine-win-checksum" "$win_archive.sha256"

# A local stand-in for GitHub keeps the test independent of a repository and token.
# A previously published release must be checked without uploading replacements.
sh "$script_dir/stage-compiler-release.sh" "$tag" "$commit" "$release_dir"
mkdir "$work/commands" "$work/remote"
cp "$release_dir/"*.tar.gz "$release_dir/"*.zip "$release_dir/SHA256SUMS" "$work/remote/"
export MOCK_REMOTE="$work/remote" MOCK_TAG="$tag" MOCK_COMMIT="$commit" MOCK_DRAFT="$work/draft"
export GH_REPO=mock/compiler
cat > "$work/commands/gh" <<'MOCK'
#!/bin/sh
set -eu
case "$1:$2" in
  api:repos/mock/compiler/commits/*)
    printf '%s\n' "$MOCK_COMMIT"
    ;;
  api:--paginate)
    [ "$MOCK_MODE" != missing ] || { echo '[[]]'; exit 0; }
    jq -n --arg tag "$MOCK_TAG" --argjson draft "$MOCK_MODE" \
      '[[{tag_name: $tag, draft: $draft, assets: [$ARGS.positional[] | {name: (. | split("/") | last)}]}]]' \
      --args "$MOCK_REMOTE/"*
    ;;
  release:create)
    [ "$3" = "$MOCK_TAG" ] && [ "$4" = --verify-tag ] && [ "$5" = --draft ]
    case " $* " in *" --prerelease "*) ;; *) exit 1 ;; esac
    : > "$MOCK_DRAFT"
    ;;
  release:upload)
    [ "$3" = "$MOCK_TAG" ] && [ -f "$MOCK_DRAFT" ]
    [ ! -e "$MOCK_REMOTE/$(basename "$4")" ]
    cp "$4" "$MOCK_REMOTE/"
    ;;
  release:download)
    [ "$3" = "$MOCK_TAG" ] && [ "$4" = --pattern ] && [ "$6" = --dir ]
    cp "$MOCK_REMOTE/$5" "$7/$5"
    ;;
  *)
    echo "unexpected GitHub mutation: $*" >&2
    exit 2
    ;;
esac
MOCK
chmod +x "$work/commands/gh"
MOCK_MODE=false PATH="$work/commands:$PATH" sh "$script_dir/attach-compiler-release.sh" "$tag" "$commit" "$release_dir"
printf 'mismatch\n' >> "$work/remote/$(basename "$archive")"
if MOCK_MODE=false PATH="$work/commands:$PATH" sh "$script_dir/attach-compiler-release.sh" "$tag" "$commit" "$release_dir"; then
  echo "accepted an incompatible published release asset" >&2
  exit 1
fi

export MOCK_REMOTE="$work/new-remote"
mkdir "$MOCK_REMOTE"
MOCK_MODE=missing PATH="$work/commands:$PATH" sh "$script_dir/attach-compiler-release.sh" "$tag" "$commit" "$release_dir"
[ -f "$MOCK_DRAFT" ]
(cd "$MOCK_REMOTE"; shasum -a 256 -c SHA256SUMS)
MOCK_MODE=true PATH="$work/commands:$PATH" sh "$script_dir/attach-compiler-release.sh" "$tag" "$commit" "$release_dir"
