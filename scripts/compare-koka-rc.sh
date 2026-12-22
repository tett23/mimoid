#!/bin/sh
# Compares the reference counting of two mimoid trees on Koka programs (root ADR 0174 A4).
#
# usage: scripts/compare-koka-rc.sh [--quick] BASE_TREE HEAD_TREE OUT_DIR [PROGRAM.kk...]
#
#   BASE_TREE, HEAD_TREE  checkouts of mimoid with languages/koka/lib fetched
#   OUT_DIR               directory for the compiled programs, kept for inspection
#   PROGRAM.kk            programs besides benchmarks/koka-rc/*.kk
#   --quick               apply the `// quick: <sed script>` line of each program
#
# Prints one Markdown row per program: the executed instructions, the median, minimum, and
# maximum run time of $RUNS runs, and the number of local constructors, Dup, and Drop in
# the final mSSA. Exits with 1 when a program fails, or prints something else with BASE_TREE
# or with optimisation. Instructions come from `time -l` on macOS and from valgrind on
# Linux; without valgrind they are left out.
set -eu

quick=false
if [ "${1:-}" = --quick ]; then
  quick=true
  shift
fi
if [ "$#" -lt 3 ]; then
  sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
fi
base=$(CDPATH='' cd -- "$1" && pwd)
head=$(CDPATH='' cd -- "$2" && pwd)
mkdir -p "$3"
out=$(CDPATH='' cd -- "$3" && pwd)
shift 3
runs=${RUNS:-5}
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)

# BASE_KOKA and HEAD_KOKA name compilers that are built already.
if [ -z "${BASE_KOKA:-}" ]; then
  cargo build --release --quiet --manifest-path "$base/languages/koka/Cargo.toml"
  BASE_KOKA=$base/languages/koka/target/release/mimoid-koka
fi
if [ -z "${HEAD_KOKA:-}" ]; then
  cargo build --release --quiet --manifest-path "$head/languages/koka/Cargo.toml"
  HEAD_KOKA=$head/languages/koka/target/release/mimoid-koka
fi

# Executed instructions of a program, in millions, or `-`.
instructions() {
  if [ "$(uname -s)" = Darwin ]; then
    /usr/bin/time -l "$1" 2>&1 >/dev/null |
      awk '/instructions retired/ { printf "%.1f", $1 / 1e6; n = 1 } END { if (!n) printf "-" }'
  elif command -v valgrind >/dev/null 2>&1; then
    valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$1" 2>&1 >/dev/null |
      awk '/I +refs:/ { gsub(",", "", $NF); printf "%.1f", $NF / 1e6; n = 1 } END { if (!n) printf "-" }'
  else
    printf '%s' -
  fi
}

# Median, minimum, and maximum of the wall-clock seconds.
seconds() {
  i=0
  while [ "$i" -lt "$runs" ]; do
    { /usr/bin/time -p "$1" >/dev/null; } 2>&1 | awk '$1 == "real" { print $2 }'
    i=$((i + 1))
  done | sort -n |
    awk '{ t[NR] = $1 } END { printf "%s (%s-%s)", t[int((NR + 1) / 2)], t[1], t[NR] }'
}

counts() {
  awk '/AllocCon .*is_local: true/ { l++ } /^ *Dup \{/ { u++ } /^ *Drop \{/ { d++ }
    END { printf "%d / %d / %d", l, u, d }' "$1"
}

echo '| program | instructions before (M) | after (M) | seconds before | after | local / Dup / Drop before | after |'
echo '| --- | ---: | ---: | --- | --- | --- | --- |'
failed=0
for src in "$script_dir"/../benchmarks/koka-rc/*.kk "$@"; do
  name=$(basename "$src" .kk)
  if "$quick"; then
    sed "$(sed -n 's|^// quick: ||p' "$src")" "$src" >"$out/$name.kk"
  else
    cp "$src" "$out/$name.kk"
  fi
  "$BASE_KOKA" "$out/$name.kk" -o "$out/$name.base" --dump-mssa 2>"$out/$name.base.mssa"
  "$HEAD_KOKA" "$out/$name.kk" -o "$out/$name.head" --dump-mssa 2>"$out/$name.head.mssa"
  "$HEAD_KOKA" "$out/$name.kk" -o "$out/$name.no-opt" --no-opt

  # The unoptimised output of HEAD_TREE is the reference.
  for side in no-opt head base; do
    if ! "$out/$name.$side" >"$out/$name.$side.txt"; then
      echo "$name: the program fails ($side)" >&2
      failed=1
    elif ! cmp -s "$out/$name.no-opt.txt" "$out/$name.$side.txt"; then
      echo "$name: the output differs ($side)" >&2
      failed=1
    fi
  done
  printf '| %s | %s | %s | %s | %s | %s | %s |\n' "$name" \
    "$(instructions "$out/$name.base")" "$(instructions "$out/$name.head")" \
    "$(seconds "$out/$name.base")" "$(seconds "$out/$name.head")" \
    "$(counts "$out/$name.base.mssa")" "$(counts "$out/$name.head.mssa")"
done
exit "$failed"
