#!/usr/bin/env python3
"""Make the modules of Data.Vector from two templates (ADR 0206).

usage: scripts/gen-vector.py [--check]

Writes the modules of MODULES from the templates in languages/haskell/lib/Data/Vector. With
--check, writes nothing and fails if a module is not what its template gives.

The lines from `@if <kind>...` to `@end` go only into the modules of those kinds. `@MODULE@` is
the name of the module, and `@STORAGE@` that of the module with the types of the vectors. The
signatures of the unboxed modules also get `Unbox` for the type of each element.
"""

import pathlib
import re
import sys

LIB = pathlib.Path(__file__).resolve().parent.parent / "languages/haskell/lib"
TEMPLATES = {"vector.hs.in": "", "mutable.hs.in": ".Mutable"}
MODULES = {
    "boxed": ("Data.Vector", "Data.Vector.Internal.Boxed"),
    "strict": ("Data.Vector.Strict", "Data.Vector.Internal.Strict"),
    "unboxed": ("Data.Vector.Unboxed", "Data.Vector.Internal.Unboxed"),
}
# The type of the elements: a variable or something in parentheses.
ELEMENT = re.compile(r"(?:\bVector|\bMVector (?:s|RealWorld|\(PrimState m\))) (\w+|\([^()]*\))")
SIGNATURE = re.compile(r"(instance|.*? ::) (?:(\([^()]*\)|[A-Z]\w* \w+) => )?(.*)")


def add_unbox(line):
    """Adds the constraints to a signature or the head of an instance."""
    if " :: " not in line and not line.startswith("instance ") or line.startswith((" ", "type ")):
        return line
    head, context, rest = SIGNATURE.fullmatch(line).groups()
    parts = [v for e in ELEMENT.findall(rest) for v in re.findall(r"\b[a-z]\b", e)]
    constraints = [f"Unbox {v}" for v in dict.fromkeys(parts)]
    constraints += [c for c in (context or "").strip("()").split(", ") if c]
    if not constraints:
        return line
    joined = ", ".join(constraints)
    if len(constraints) > 1:
        joined = f"({joined})"
    return f"{head} {joined} => {rest}"


def generate(template, kind, module, storage):
    lines = []
    keep = True
    for line in (LIB / "Data/Vector" / template).read_text().splitlines():
        if line.startswith("@if "):
            keep = kind in line.split()
        elif line == "@end":
            keep = True
        elif keep:
            line = line.replace("@MODULE@", module).replace("@STORAGE@", storage)
            lines.append(add_unbox(line) if kind == "unboxed" else line)
    head = f"-- Made by scripts/gen-vector.py from Data/Vector/{template}. Do not edit.\n"
    return head + "\n".join(lines) + "\n"


def main():
    check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not check:
        sys.exit(__doc__)
    for template, suffix in TEMPLATES.items():
        for kind, (module, storage) in MODULES.items():
            path = LIB / ((module + suffix).replace(".", "/") + ".hs")
            text = generate(template, kind, module + suffix, storage)
            if not check:
                path.parent.mkdir(exist_ok=True)
                path.write_text(text)
            elif not path.exists() or path.read_text() != text:
                sys.exit(f"{path} is out of date: run scripts/gen-vector.py")


if __name__ == "__main__":
    main()
