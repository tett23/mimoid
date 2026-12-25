#!/usr/bin/env python3
"""Make the modules of Data.Vector from one template (ADR 0206).

usage: scripts/gen-vector.py [--check]

Writes the modules of MODULES from languages/haskell/lib/Data/Vector/vector.hs.in. With --check,
writes nothing and fails if a module is not what the template gives.

The lines from `@if <kind>` to `@end` go only into the module of that kind. `@MODULE@` is the
name of the module.
"""

import pathlib
import sys

LIB = pathlib.Path(__file__).resolve().parent.parent / "languages/haskell/lib"
TEMPLATE = LIB / "Data/Vector/vector.hs.in"
MODULES = {"boxed": "Data.Vector"}


def generate(template, kind, module):
    lines = []
    keep = True
    for line in template.splitlines():
        if line.startswith("@if "):
            keep = line.removeprefix("@if ") == kind
        elif line == "@end":
            keep = True
        elif keep:
            lines.append(line.replace("@MODULE@", module))
    head = "-- Made by scripts/gen-vector.py from Data/Vector/vector.hs.in. Do not edit.\n"
    return head + "\n".join(lines) + "\n"


def main():
    check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not check:
        sys.exit(__doc__)
    template = TEMPLATE.read_text()
    for kind, module in MODULES.items():
        path = LIB / (module.replace(".", "/") + ".hs")
        text = generate(template, kind, module)
        if not check:
            path.write_text(text)
        elif not path.exists() or path.read_text() != text:
            sys.exit(f"{path} is out of date: run scripts/gen-vector.py")


if __name__ == "__main__":
    main()
