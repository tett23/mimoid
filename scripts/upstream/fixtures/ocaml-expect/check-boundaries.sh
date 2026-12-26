#!/bin/sh
# Check the independent selection, the native capture operations and raw source rejection.
set -eu
fixture=$(CDPATH='' cd "$(dirname "$0")" && pwd)
if [ "$#" -ne 1 ]; then
    printf 'usage: %s MIMOID_OCAML\n' "$0" >&2
    exit 2
fi
compiler=$1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM

sh "$fixture/selection.sh" > "$work/selection.tsv"
awk '
    /^[[:space:]]*let%expect_test/ { test_line = NR; print "test", "expect_fixture.ml:" NR ":1" }
    /^[[:space:]]*\[%expect / { print "expect", "expect_fixture.ml:" test_line ":1", NR ":3" }
' OFS="$(printf '\t')" "$fixture/expect_fixture.ml" > "$work/from-source.tsv"
cut -f 1-3 "$work/selection.tsv" | cmp - "$work/from-source.tsv"

"${CC:-cc}" -Wall -Wextra -Werror -std=c11 "$fixture/capture.c" -o "$work/capture"
case $(uname -s)/$(uname -m) in
    Darwin/arm64) target=aarch64-apple-darwin ;;
    Linux/aarch64) target=aarch64-unknown-linux-gnu ;;
    Linux/x86_64) target=x86_64-unknown-linux-gnu ;;
    *) printf '%s\n' 'Unsupported native test target.' >&2; exit 2 ;;
esac
printf '%s\n' 'let () = print_string "out"' > "$work/stdout.ml"
printf '%s\n' 'let () = prerr_string "err"' > "$work/stderr.ml"
for stream in stdout stderr; do
    "$compiler" "$work/$stream.ml" --emit exe --target "$target" -o "$work/$stream"
done
"$work/capture" "$work/stdout" "$work/stderr"

status=0
"$compiler" "$fixture/expect_fixture.ml" --emit mcor -o "$work/raw.mcor" \
    > "$work/raw.stdout" 2> "$work/raw.stderr" || status=$?
test "$status" = 1
test ! -e "$work/raw.mcor"
grep -q 'unsupported extension' "$work/raw.stderr"
printf '%s\n' 'independent source selection, POSIX capture boundaries and raw PPX rejection passed'
