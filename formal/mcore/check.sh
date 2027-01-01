#!/bin/sh
# Checks the meaning of mCore, its library, the examples, and the tests (ADR 0471):
# no forbidden words, Lean accepts every file, and con-leche accepts the main theorems, which use
# only the allowed axioms. Lean 4.36.0 comes from `lean-toolchain` when `lean` is the one of elan.
# usage: check.sh PROG [DIR]
#   PROG  the functions of `examples/Totals.hs`, which `mimoid-proof export` writes to `Prog.lean`
#         (scripts/ci/check-mcore-proofs.sh does this)
#   DIR   keeps the compiled files; without it they go to a temporary directory
set -eu
[ "$#" -gt 0 ] || { echo "usage: check.sh PROG [DIR]" >&2; exit 2; }
prog=$(CDPATH='' cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")
shift
if [ "$#" -gt 0 ]; then mkdir -p "$1"; set -- "$(CDPATH='' cd -- "$1" && pwd)"; fi
cd "$(dirname -- "$0")"

fail() { echo "check-mcore: $*" >&2; exit 1; }

if [ "$#" -gt 0 ]; then
  out=$1
else
  out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
fi
wanted=$(sed 's/.*:v//' lean-toolchain)
case $(lean --version) in
  *"version $wanted,"*) ;;
  *) fail "Lean $wanted is needed, and lean is: $(lean --version)" ;;
esac
# `lean` of elan depends on the directory, and leanexport looks for `lean` in PATH.
PATH=$(lean --print-prefix)/bin:$PATH
export PATH

python3 - <<'PY'
import pathlib, re, sys

forbidden = re.compile(
    r"\b(sorry|admit|sorryAx|axiom|unsafe|partial|implemented_by|extern|native_decide|ofReduceBool"
    r"|opaque|bv_decide|skipKernelTC|csimp)\b")
# The one replacement for running: `nthFn` has no compiled form, and the equality is proved.
allowed = {("Mimoid/Syntax.lean", "csimp")}
outside = re.compile(r'/-|--[^\n]*|"(?:\\.|[^"\\])*"', re.S)
inside = re.compile(r"/-|-/")

def code(text):
    """The text without comments and strings, with the same lines."""
    out, depth, at = [], 0, 0
    while m := (inside if depth else outside).search(text, at):
        if depth == 0:
            out.append(text[at:m.start()])
            out.append("\n" * m.group().count("\n"))
        else:
            out.append("\n" * text.count("\n", at, m.start()))
        depth += {"/-": 1, "-/": -1}.get(m.group(), 0)
        at = m.end()
    return "".join(out) + ("" if depth else text[at:])

errors = []
files = sorted(pathlib.Path(".").rglob("*.lean"))
for path in files:
    for number, line in enumerate(code(path.read_text(encoding="utf-8")).splitlines(), 1):
        for word in forbidden.findall(line):
            if (path.as_posix(), word) not in allowed:
                errors.append(f"{path}:{number}: forbidden word '{word}'")
for e in errors:
    print(f"check-mcore: {e}", file=sys.stderr)
if errors:
    sys.exit(1)
print(f"check-mcore: no forbidden word in {len(files)} files")
PY

LEAN_PATH=$out
export LEAN_PATH

# compile ROOT MODULE: a warning is a failure, so that nothing is left unproved.
# The result goes to LEAN_PATH, which is one directory.
compile() {
  file=$(echo "$2" | tr . /)
  mkdir -p "$LEAN_PATH/$(dirname "$file")"
  echo "check-mcore: $1/$file.lean"
  (cd "$1" && lean -R . -DwarningAsError=true -o "$LEAN_PATH/$file.olean" "$file.lean")
}
while read -r module; do compile . "$module"; done < modules.txt
mkdir -p "$out/prog"; cp "$prog" "$out/prog/Prog.lean"
compile "$out/prog" Prog
for module in TotalsSpec TotalsProof; do compile examples "$module"; done
for file in tests/*.lean; do compile tests "$(basename "$file" .lean)"; done

# The proof must not hold for a program that subtracts.
wrong=$out/wrong; mkdir -p "$wrong/lib"
number=$(sed -n 's/^def Main__solve : .* := \([0-9]*\)$/\1/p' "$out/prog/Prog.lean")
sed "/^def f$number /s/\.add /.sub /" "$out/prog/Prog.lean" > "$wrong/Prog.lean"
cmp -s "$out/prog/Prog.lean" "$wrong/Prog.lean" && fail "the wrong program is the right one"
ln -sfn "$out/Mimoid" "$wrong/lib/Mimoid"; ln -sf "$out/TotalsSpec.olean" "$wrong/lib/"
(cd "$wrong" && LEAN_PATH=$wrong/lib lean -R . -o lib/Prog.olean Prog.lean)
if LEAN_PATH=$wrong/lib lean examples/TotalsProof.lean > "$wrong/log" 2>&1; then
  fail "the proof of solve accepts a program that subtracts"
fi
grep -q "TotalsProof.lean:.*error" "$wrong/log" || fail "the wrong program failed in another way"
echo "check-mcore: the proof of solve rejects a program that subtracts"

# verify MODULES: checks the theorems $theorems of the modules with con-leche.
verify() {
  # shellcheck disable=SC2086
  leanexport $1 -- $theorems > "$LEAN_PATH/theorems.ndjson"
  # leanexport ends with 0 when a name is missing, so look for each name.
  # shellcheck disable=SC2086
  python3 - "$LEAN_PATH/theorems.ndjson" $theorems <<'PY'
import json, sys

names, theorems, axioms = {0: ""}, set(), set()
for line in open(sys.argv[1], encoding="utf-8"):
    row = json.loads(line)
    if "in" in row:
        part = row.get("str") or row.get("num")
        last = part["str"] if "str" in row else str(part["i"])
        names[row["in"]] = (names[part["pre"]] + "." + last).lstrip(".")
    elif "axiom" in row:
        axioms.add(names[row["axiom"]["name"]])
    elif "thm" in row:
        theorems.add(names[row["thm"]["name"]])
missing = set(sys.argv[2:]) - theorems
extra = axioms - {"propext", "Classical.choice", "Quot.sound"}
if missing or extra:
    sys.exit(f"check-mcore: missing theorems {sorted(missing)}, forbidden axioms {sorted(extra)}")
print(f"check-mcore: {len(sys.argv) - 2} theorems use the axioms {sorted(axioms)}")
PY
  con-leche "$LEAN_PATH/theorems.ndjson"
}

theorems="Mimoid.Eval.det Mimoid.Evals.det Mimoid.Calls.det Mimoid.Forces.det
  Mimoid.evalN_sound Mimoid.callN_sound Mimoid.forceN_sound
  Mimoid.Eval.not_unsupported Mimoid.Eval.not_unresolved Mimoid.Eval.not_meaningless
  Mimoid.Computes.partially Mimoid.IsMap.stops Mimoid.IsFoldr.stops
  TotalsProof.solve_ok TotalsProof.movedBy_ok TotalsProof.reuse_ok
  Folds.hsum_ok Folds.total_ok Folds.keep_ok Folds.sumUp_ok
  Library.abs_ok Library.twice_ok Library.half_ok Library.abs_partially
  $(sed -n 's/^theorem \(adr0471_[A-Za-z0-9_]*\).*/Ops.\1/p' tests/Ops.lean)"
verify "Mimoid.Run TotalsProof Folds Library Ops"

# The example from golem has a program of its own, so it gets a directory of its own.
LEAN_PATH=$out/golem; mkdir -p "$LEAN_PATH"; ln -sfn "$out/Mimoid" "$LEAN_PATH/Mimoid"
for module in Prog NestedKagiSpec NestedKagiProof; do compile examples/golem "$module"; done
theorems="NestedKagiProof.shortKagi_ok NestedKagiProof.onlyKagi_ok"
verify NestedKagiProof
