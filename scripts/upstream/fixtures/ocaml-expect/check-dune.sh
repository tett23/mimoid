#!/bin/sh
# Run the host reference on the checked-in fixture with the fixed PPX versions.
set -eu
fixture=$(CDPATH='' cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
while IFS="$(printf '\t')" read -r package version revision; do
    installed=$(ocamlfind query -format '%v' "$package")
    test "${installed#v}" = "${version#v}" || {
        printf '%s requires %s (%s), found %s\n' "$package" "$version" "$revision" "$installed" >&2
        exit 1
    }
done < "$fixture/ppx-pins.tsv"

mkdir "$work/project"
cp "$fixture/dune-project" "$fixture/dune" "$fixture/expect_fixture.ml" "$work/project/"
cd "$work/project"
dune describe pp expect_fixture.ml > ../expanded.ml
sed -n 's/.*~filename_rel_to_project_root:"expect_fixture.ml" ~line_number:\([0-9][0-9]*\).*/\1/p' \
    ../expanded.ml > generated-test-lines
awk '/^let%expect_test/ { print NR }' expect_fixture.ml > source-test-lines
cmp source-test-lines generated-test-lines

status=0
dune runtest > reference.log 2>&1 || status=$?
test "$status" = 1
awk '/^[-+][^-+]/{print}' reference.log > changed-lines
printf '%s\n' '-  [%expect {| expected |}]' '+  [%expect {| actual |}]' > expected-lines
cmp expected-lines changed-lines
printf '%s\n' 'host expansion retained all fixture test locations and reported the deliberate mismatch'
