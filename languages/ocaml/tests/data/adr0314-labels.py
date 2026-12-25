#!/usr/bin/env python3
"""Write the labels of the functions of the Labels modules, as `ocamlc -i` shows them
(ADR 0314 A3).

    python3 adr0314-labels.py ocamlc > adr0314-labels.txt

One line for each value: its name, then `~a`, `?a` or `.` for each parameter.
"""

import re
import subprocess
import sys
import tempfile
from pathlib import Path

MODULES = {
    "ArrayLabels": "ArrayLabels",
    "BytesLabels": "BytesLabels",
    "ListLabels": "ListLabels",
    "StringLabels": "StringLabels",
    "MoreLabels.Hashtbl": "MoreLabels.Hashtbl",
    "MoreLabels.Map": "MoreLabels.Map",
    "MoreLabels.Set": "MoreLabels.Set",
}
RESULTS = {
    "MoreLabels.Hashtbl.Make": "MoreLabels.Hashtbl.Make(K)",
    "MoreLabels.Hashtbl.MakeSeeded": "MoreLabels.Hashtbl.MakeSeeded(K)",
    "MoreLabels.Map.Make": "MoreLabels.Map.Make(K)",
    "MoreLabels.Set.Make": "MoreLabels.Set.Make(K)",
}
KEY = """module K = struct
  type t = int
  let equal (a : int) b = a = b
  let hash (a : int) = a
  let seeded_hash (_ : int) (a : int) = a
  let compare (a : int) b = compare a b
end
"""


def labels(ty):
    """The parameters of the type `ty`, split at its outer arrows."""
    parts, depth, start = [], 0, 0
    for at, ch in enumerate(ty):
        depth += (ch in "([") - (ch in ")]")
        if depth == 0 and ty.startswith("->", at):
            parts.append(ty[start:at].strip())
            start = at + 2
    marks = [re.match(r"(\??)([a-z_][\w']*):", p) for p in parts]
    return [(m[1] or "~") + m[2] if m else "." for m in marks]


def signature(source):
    with tempfile.TemporaryDirectory() as work:
        file = Path(work, "a.ml")
        file.write_text(source)
        run = [sys.argv[1], "-i", str(file)]
        return subprocess.run(run, check=True, capture_output=True, text=True).stdout


def values(text, indent):
    """The values that are `indent` deep in the signature `text`."""
    item = re.compile(rf"^ {{{indent}}}(?:val|external) (.*?) ?:\s+(.*?)(?=^ {{0,{indent}}}\S|\Z)", re.M | re.S)
    return [(name, re.split(r" = \"", ty)[0]) for name, ty in item.findall(text)]


for name, module in MODULES.items():
    for value, ty in values(signature(f"include {module}\n"), 0):
        print(" ".join([f"{name}.{value}", *labels(ty)]))
for name, module in RESULTS.items():
    text = signature(KEY + f"module R = {module}\n")
    for value, ty in values(text[text.index("module R") :], 4):
        print(" ".join([f"{name}.{value}", *labels(ty)]))
