#!/bin/sh
set -eu

if [ "$#" -ne 3 ]; then
  echo "usage: $0 TAG COMMIT ARCHIVE_DIRECTORY" >&2
  exit 2
fi
tag=$1
commit=$2
directory=$3
: "${GH_REPO:?set GH_REPO to the release repository (owner/name)}"
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)

sh "$script_dir/stage-compiler-release.sh" "$tag" "$commit" "$directory"
tag_commit=$(gh api "repos/$GH_REPO/commits/$tag" --jq .sha)
if [ "$tag_commit" != "$commit" ]; then
  echo "$tag no longer points to the verified build commit" >&2
  exit 1
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/mimoid-release.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$work/existing" "$work/verified"
gh api --paginate --slurp "repos/$GH_REPO/releases?per_page=100" > "$work/releases.json"
existing=$(jq -c --arg tag "$tag" 'first(.[][] | select(.tag_name == $tag)) // null' "$work/releases.json")

case "$tag" in
  *-*) prerelease=true ;;
  *) prerelease=false ;;
esac
if [ "$existing" = null ]; then
  notes=$(cat <<NOTES
## Added

- Emet, Haskell, Scala 3, OCaml, F#, Koka, and Idris 2 compiler bundles for macOS ARM64 and Linux x86-64.
- Windows x86-64 bundle (\`mimoid.exe\` and \`mimoid.wasm\`; the remaining frontends await upstream \`peg-hs\` / \`libpeghs\` Windows support).
- SHA-256 checksums for all three host bundles.

[ADR 0036](https://github.com/$GH_REPO/blob/$commit/docs/adr/0036-seven-language-compiler-release-assets.md), [ADR 0122](https://github.com/$GH_REPO/blob/$commit/docs/adr/0122-windows-target-ci-release-and-nightly.md), [ADR 0151](https://github.com/$GH_REPO/blob/$commit/docs/adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)
NOTES
)
  set -- "$tag" --verify-tag --draft --title "$tag" --notes "$notes"
  if [ "$prerelease" = true ]; then
    set -- "$@" --prerelease
  fi
  gh release create "$@"
  existing='{"draft":true,"assets":[]}'
fi

assets() {
  printf '%s\n' \
    "mimoid-$tag-aarch64-apple-darwin.tar.gz" \
    "mimoid-$tag-x86_64-unknown-linux-gnu.tar.gz" \
    "mimoid-$tag-x86_64-pc-windows-msvc.zip" \
    SHA256SUMS
}

draft=$(printf '%s\n' "$existing" | jq -r .draft)
for asset in $(assets); do
  if printf '%s\n' "$existing" | jq -e --arg asset "$asset" '.assets | any(.name == $asset)' >/dev/null; then
    gh release download "$tag" --pattern "$asset" --dir "$work/existing"
    if ! cmp -s "$directory/$asset" "$work/existing/$asset"; then
      echo "existing release asset differs: $asset" >&2
      exit 1
    fi
  elif [ "$draft" != true ]; then
    echo "published release is missing expected asset: $asset" >&2
    exit 1
  fi
done
if [ "$draft" != true ]; then
  echo "All existing published release assets match."
  exit 0
fi

for asset in $(assets); do
  if [ ! -f "$work/existing/$asset" ]; then
    gh release upload "$tag" "$directory/$asset"
  fi
done
for asset in $(assets); do
  gh release download "$tag" --pattern "$asset" --dir "$work/verified"
  if ! cmp -s "$directory/$asset" "$work/verified/$asset"; then
    echo "uploaded release asset differs: $asset" >&2
    exit 1
  fi
done
echo "Draft release $tag contains all three verified host bundles and SHA256SUMS."
