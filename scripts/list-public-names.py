#!/usr/bin/env python3
"""List the public names of GHC's modules that mimoid also has (ADR 0197).

usage: scripts/list-public-names.py [--ghc <ghc>] [<list>]

Writes languages/haskell/tests/fixtures/adr0197/public_names.txt, or <list>. A line holds a
module and its exports, separated by spaces. They come from the interface files of the packages
that come with GHC. The modules that GHC does not have are left out, and so are those of
GHC.Internal, which programs do not import.
"""

import argparse
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
LIST = ROOT / "languages/haskell/tests/fixtures/adr0197/public_names.txt"


def output(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def exports(ghc, interface):
    text = output(ghc, "--show-iface", str(interface))
    section = re.split(r"\n(?! )", text.split("\nexports:", 1)[1], maxsplit=1)[0]
    names = set()
    for word in re.sub(r"[{}]", " ", section).split():
        # `T|{...}` is a type that is not exported itself, and `[]` is the type of lists.
        if word == "[]":
            names.add("List")
        if word == "[]" or re.search(r"[\w']\|$", word):
            continue
        names.add(re.match(r"(?:[A-Z][\w']*\.)*?([A-Za-z_][\w'#]*|[^\w\s].*)$", word)[1])
    return names


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--ghc", default="ghc-9.10.3")
    parser.add_argument("list", nargs="?", type=pathlib.Path, default=LIST)
    args = parser.parse_args()

    source = (ROOT / "languages/haskell/src/program.rs").read_text()
    library = source[source.index("BASE_LIBRARY") :]
    library = library[: library.index("\n];")]
    packages = pathlib.Path(output(args.ghc, "--print-libdir").strip()).parent / "lib"
    interfaces = {}
    for path in sorted(packages.glob("*-ghc-*/*/**/*.hi")):
        module = ".".join(path.relative_to(packages).with_suffix("").parts[2:])
        interfaces.setdefault(module, path)

    lines = []
    for module in re.findall(r'"([A-Z][\w.]*)",\s*include_str', library):
        if module in interfaces and not module.startswith("GHC.Internal."):
            names = sorted(exports(args.ghc, interfaces[module]))
            lines.append(" ".join([module, *names]) + "\n")
    args.list.write_text("".join(lines))


if __name__ == "__main__":
    main()
