#!/usr/bin/env python3
"""Writes the tables of Unicode 16.0.0 for the case of Text (ADR 0198).

usage: gen-haskell-unicode.py DIRECTORY

DIRECTORY has UnicodeData.txt, SpecialCasing.txt and CaseFolding.txt of
https://www.unicode.org/Public/16.0.0/ucd/. The mappings that depend on the language or on the
characters nearby are left out, as in text 2.1.3.
"""

import sys
from pathlib import Path

OUT = Path(__file__).parent.parent / "languages/haskell/lib/Data/Text/Internal/CaseMapping.hs"
VERSION = "16.0.0"
# The digits of the numbers: the printable ASCII characters but for the quote and the backslash.
DIGITS = [c for c in map(chr, range(33, 127)) if c not in '"\\']
BASE = 90
BIAS = BASE**3 // 2


def fields(path):
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.split("#")[0].strip()
        if line:
            yield [f.strip() for f in line.split(";")]


def chars(text):
    return [int(c, 16) for c in text.split()]


def read(directory):
    lower, title, upper, fold = {}, {}, {}, {}
    for f in fields(directory / "UnicodeData.txt"):
        code = int(f[0], 16)
        for table, value in ((upper, f[12]), (lower, f[13]), (title, f[14] or f[12])):
            if value:
                table[code] = chars(value)
    for code, low, tit, up, *condition in fields(directory / "SpecialCasing.txt"):
        if condition[0]:
            continue
        for table, value in ((lower, low), (title, tit), (upper, up)):
            table[int(code, 16)] = chars(value)
    for code, status, value, *_ in fields(directory / "CaseFolding.txt"):
        if status in "CF":
            fold[int(code, 16)] = chars(value)
    tables = {"upper": upper, "lower": lower, "title": title, "fold": fold}
    return {n: {c: v for c, v in t.items() if v != [c]} for n, t in tables.items()}


def number(n, digits):
    out = ""
    for _ in range(digits):
        n, d = divmod(n, BASE)
        out = DIGITS[d] + out
    assert n == 0
    return out


def ranges(table):
    """(first, count, step, difference) of the characters that become one character."""
    out = []
    for code, value in sorted((c, v[0] - c) for c, v in table.items() if len(v) == 1):
        if out:
            first, count, step, difference = out[-1]
            last = first + (count - 1) * step
            gap = code - last
            if value == difference and gap in (1, 2) and (count == 1 or gap == step):
                out[-1] = (first, count + 1, gap, difference)
                continue
        out.append((code, 1, 1, value))
    # A range of every second character may have a character of another range between its own.
    return out


def literal(records):
    text = "".join(records)
    lines = [text[i : i + 84] for i in range(0, len(text), 84)]
    return '  "' + "\\\n  \\".join(lines) + '"'


def main():
    tables = read(Path(sys.argv[1]))
    out = [
        "{-# LANGUAGE OverloadedStrings #-}",
        f"-- Written by scripts/gen-haskell-unicode.py from Unicode {VERSION}. Do not edit.",
        "--",
        "-- A number has digits of base 90. A record of `upperRanges` is the first character (3",
        "-- digits), the number of characters (2), the distance between them (1), and what is added",
        "-- to each (3, and 364500 more). A record of `upperStrings` is a character and the",
        "-- characters that it becomes (3 digits each, 0 for none).",
        "module Data.Text.Internal.CaseMapping",
    ]
    names = [f"{n}{kind}" for n in tables for kind in ("Ranges", "Strings")]
    names.append("hasCase")
    out += [("  ( " if i == 0 else "  , ") + n for i, n in enumerate(names)] + ["  ) where", "", "import Data.Text.Internal (Text)"]
    for name, table in tables.items():
        rs = [
            number(first, 3) + number(count, 2) + number(step, 1) + number(difference + BIAS, 3)
            for first, count, step, difference in ranges(table)
        ]
        strings = [
            "".join(number(c, 3) for c in ([code] + value + [0, 0])[:4])
            for code, value in sorted(table.items())
            if len(value) > 1
        ]
        for kind, records in (("Ranges", rs), ("Strings", strings)):
            out += ["", f"{name}{kind} :: Text", f"{name}{kind} =", literal(records)]
    out += ["", "-- Whether a table can have the character. The gaps are of 1000 characters or more."]
    out += ["hasCase :: Int -> Bool", "hasCase n"]
    codes = sorted({c for t in tables.values() for c in t})
    first = codes[0]
    for code, following in zip(codes, codes[1:] + [None]):
        if following is None or following - code > 1000:
            out.append(f"  | n <= {code} = n >= {first}")
            first = following
    out.append("  | otherwise = False")
    OUT.write_text("\n".join(out) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
