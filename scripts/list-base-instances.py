#!/usr/bin/env python3
"""List the instances of GHC's base package (ADR 0214).

usage: scripts/list-base-instances.py [--ghc <ghc>] [--ghc-pkg <ghc-pkg>] [<list>]

Writes languages/haskell/tests/data/base-instances.tsv, or <list>. A line holds a class, an
instance head and what mimoid does with it, separated by tabs. The last field of a line that
is already in the list stays; it is empty on a new line, and the test
adr0214_i3_listed_instances_compile fails until someone fills it in.

The public modules of base are loaded in GHCi, which prints a name with its module when two
modules export different things under that name. `:info!` of a class only shows the instances
in the interfaces that GHC has read so far, so the types are asked first, and then the classes
until nothing is new.
"""

import argparse
import pathlib
import re
import subprocess
import sys

VERSION = "9.10.3"
ROOT = pathlib.Path(__file__).resolve().parent.parent
LIST = ROOT / "languages/haskell/tests/data/base-instances.tsv"
# Close to the event manager of the runtime, and not used by portable programs.
SKIPPED_MODULES = {"GHC.Conc.Signal", "GHC.Event", "GHC.Event.TimeOut", "GHC.Desugar"}
# The compiler makes these instances, and base has them for its own types only (ADR 0214).
SKIPPED_CLASSES = {
    "Generic", "Generic1", "Typeable", "Data", "Datatype", "Constructor", "Selector",
    "Coercible", "HasField", "IP", "KnownNat", "KnownSymbol", "KnownChar", "WithDict",
    "DataToTag",
}
MARK = "=====list-base-instances====="


def ghci(ghc, commands):
    """Runs GHCi commands and returns the output of each."""
    script = [
        ":set prompt \"\"",
        ":set prompt-cont \"\"",
        ":set -dppr-cols=100000 -fprint-explicit-foralls -XTypeOperators -XMagicHash",
    ]
    for c in commands:
        script += [c, f'Prelude.putStrLn "{MARK}"']
    run = subprocess.run(
        [ghc, "--interactive", "-ignore-dot-ghci", "-v0", "-package", "base"],
        input="\n".join(script) + "\n",
        capture_output=True,
        text=True,
        check=True,
    )
    parts = run.stdout.split(MARK + "\n")
    if len(parts) != len(commands) + 1:
        sys.exit(f"GHCi stopped early: {run.stderr[-2000:]}")
    return parts[:-1]


def public_modules(ghc_pkg):
    out = subprocess.run(
        [ghc_pkg, "field", "base", "exposed-modules", "--simple-output"],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    found = re.findall(r"(?:^|[\s,])([A-Z][\w.]*)(?=[\s,]|$)", out)
    return [m for m in dict.fromkeys(found) if m not in SKIPPED_MODULES]


def declared(browse, keywords):
    """The names that the output of `:browse` declares with one of the keywords."""
    names = []
    for line in browse.splitlines():
        m = re.match(rf"(?:{keywords})\s+(.*)", line)
        if not m:
            continue
        head = re.split(r"\s(?:where|=)(?:\s|$)|\s::\s", m.group(1) + " ")[0]
        head = head.rsplit("=>", 1)[-1].strip()
        infix = re.match(r"\(?\w+\s+([^\w\s(){]+)\s", head + " ")
        word = re.match(r"\(?([\w.'#]+|\([^\w\s]+\))", head)
        if infix and infix.group(1) not in ("::",):
            names.append(f"({infix.group(1)})")
        elif word:
            names.append(word.group(1))
    return names


def instances(info):
    """`context => head` of the instances that the output of `:info!` lists."""
    found = set()
    for m in re.finditer(r"^instance (.*?)\s+-- Defined in", info, re.M | re.S):
        head = re.sub(r"\s+", " ", m.group(1))
        head = re.sub(r"^(\[safe\]|\{-#.*?#-\}) ", "", head)
        head = re.sub(r"^forall [^.]*\. ", "", head)
        found.add(head)
    return found


def class_of(instance):
    head = instance.rsplit("=> ", 1)[-1] if "=> " in instance else instance
    return head.split(" ", 1)[0].rsplit(".", 1)[-1]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--ghc", default=f"ghc-{VERSION}")
    parser.add_argument("--ghc-pkg", default=f"ghc-pkg-{VERSION}")
    parser.add_argument("list", nargs="?", type=pathlib.Path, default=LIST)
    args = parser.parse_args()
    version = subprocess.run(
        [args.ghc, "--numeric-version"], capture_output=True, text=True, check=True
    ).stdout.strip()
    if version != VERSION:
        sys.exit(f"{args.ghc} is GHC {version}, not {VERSION}")

    modules = public_modules(args.ghc_pkg)
    load = ":module + " + " ".join(modules)
    browsed = ghci(args.ghc, [load] + [f":browse {m}" for m in modules])[1:]
    kinds = {"class": "class", "type": "data|newtype|type|type data"}
    names = {
        k: sorted({n for b in browsed for n in declared(b, words)}) for k, words in kinds.items()
    }
    # A name that two modules define differently needs the module.
    qualified = {
        k: sorted(
            {f"{m}.{n}" for m, b in zip(modules, browsed) for n in declared(b, words)
             if n[0].isalpha()}
        )
        for k, words in kinds.items()
    }
    ask = [f":info! {n}" for k in ("type", "class") for n in names[k] + qualified[k]]
    classes = [f":info! {n}" for n in names["class"] + qualified["class"]]
    rounds = 2
    previous = None
    while True:
        out = ghci(args.ghc, [load] + ask + classes * rounds)
        found = set().union(*map(instances, out))
        if previous == found:
            break
        previous = found
        rounds += 1

    public = {n.strip("()") for n in names["class"]} - SKIPPED_CLASSES
    rows = {(class_of(i), i) for i in found if class_of(i) in public}
    old = {}
    if args.list.exists():
        for line in args.list.read_text(encoding="utf-8").splitlines():
            if not line.startswith("#"):
                c, i, where = line.split("\t")
                old[c, i] = where
    header = "# Instances of base 4.20.2.0 (GHC 9.10.3), by scripts/list-base-instances.py (ADR 0214)\n"
    text = "".join(f"{c}\t{i}\t{old.get((c, i), '')}\n" for c, i in sorted(rows))
    args.list.write_text(header + text, encoding="utf-8")
    fresh = sum(r not in old for r in rows)
    print(f"{len(rows)} instances, {fresh} new, {len(set(old) - rows)} gone")


if __name__ == "__main__":
    main()
