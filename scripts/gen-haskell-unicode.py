#!/usr/bin/env python3
"""Writes the Unicode tables of the Haskell base library (ADR 0197, section 6, and ADR 0198).

    scripts/gen-haskell-unicode.py base DIRECTORY
    scripts/gen-haskell-unicode.py text DIRECTORY

`base` writes `languages/haskell/lib/GHC/Unicode/Tables.hs` from the `UnicodeData.txt` and
`DerivedCoreProperties.txt` of Unicode 15.1.0, the version of GHC 9.10.3, from
https://www.unicode.org/Public/15.1.0/ucd/. `text` writes
`languages/haskell/lib/Data/Text/Internal/CaseMapping.hs` from the `UnicodeData.txt`,
`SpecialCasing.txt` and `CaseFolding.txt` of Unicode 16.0.0, the version of text 2.1.3, from
https://www.unicode.org/Public/16.0.0/ucd/, without the mappings that depend on the language or
on the characters nearby. The script checks the SHA-256 of the files in DIRECTORY. The results
are committed: no build downloads anything.
"""

import hashlib
import struct
import sys
from pathlib import Path

SHA256 = {
    "base": {
        "UnicodeData.txt": "2fc713e6a31a87c4850a37fe2caffa4218180fadb5de86b43a143ddb4581fb86",
        "DerivedCoreProperties.txt": "f55d0db69123431a7317868725b1fcbf1eab6b265d756d1bd7f0f6d9f9ee108b",
    },
    "text": {
        "UnicodeData.txt": "ff58e5823bd095166564a006e47d111130813dcf8bf234ef79fa51a870edb48f",
        "SpecialCasing.txt": "8d5de354eef79f2395a54c9c7dcebbaf3d30fc962d0f85611ea97aa973a0c451",
        "CaseFolding.txt": "6f1f9c588eb4a5c718d9e8f93b782685e5c7fec872cf05e8e6878053599e09bb",
    },
}
LIBRARY = Path(__file__).resolve().parent.parent / "languages/haskell/lib"
OUTPUT = LIBRARY / "GHC/Unicode/Tables.hs"
CASE_OUTPUT = LIBRARY / "Data/Text/Internal/CaseMapping.hs"
CHARS = 0x110000
BLOCK = 32
# In the order of the constructors of GeneralCategory.
CATEGORIES = "Lu Ll Lt Lm Lo Mn Mc Me Nd Nl No Pc Pd Ps Pe Pi Pf Po Sm Sc Sk So Zs Zl Zp Cc Cf Cs Co Cn"
CATEGORY = {name: i for i, name in enumerate(CATEGORIES.split())}


def read(version, directory, name):
    data = (directory / name).read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if digest != SHA256[version][name]:
        sys.exit(f"error: {name}: the SHA-256 is {digest}, not {SHA256[version][name]}")
    return data.decode("utf-8").splitlines()


def records_of_characters(directory):
    """(category, flags, upper, lower, title) of each character. The last three are differences."""
    records = [(CATEGORY["Cn"], 0, 0, 0, 0)] * CHARS
    first = None
    for line in read("base", directory, "UnicodeData.txt"):
        fields = line.split(";")
        code, name, category = int(fields[0], 16), fields[1], CATEGORY[fields[2]]
        upper, lower, title = (int(f, 16) - code if f else 0 for f in fields[12:15])
        if not fields[14]:
            title = upper
        start = first if name.endswith(", Last>") else code
        first = code if name.endswith(", First>") else None
        for c in range(start, code + 1):
            records[c] = (category, 0, upper, lower, title)
    for line in read("base", directory, "DerivedCoreProperties.txt"):
        fields = [f.strip() for f in line.split("#")[0].split(";")]
        flag = {"Uppercase": 1, "Lowercase": 2}.get(fields[1]) if len(fields) > 1 else None
        if flag is None:
            continue
        start, _, end = fields[0].partition("..")
        for c in range(int(start, 16), int(end or start, 16) + 1):
            category, flags, *rest = records[c]
            records[c] = (category, flags | flag, *rest)
    return records


def blocks_of(values):
    """The numbers of the blocks of the values, and the different blocks."""
    numbers = {}
    order = [
        numbers.setdefault(tuple(values[i : i + BLOCK]), len(numbers))
        for i in range(0, len(values), BLOCK)
    ]
    return order, [v for block in numbers for v in block]


def literal(name, comment, data):
    lines, line = [], ""
    for byte in data:
        line += f"\\{byte}"
        if len(line) > 90:
            lines.append(line)
            line = ""
    lines.append(line)
    body = "\\\n  \\".join(lines)
    return f'-- {comment}\n{name} :: Addr#\n{name} =\n  "{body}"#\n'


def write_base(directory):
    characters = records_of_characters(directory)
    numbers = {}
    of_character = [numbers.setdefault(r, len(numbers)) for r in characters]
    block_numbers, blocks = blocks_of(of_character)
    group_numbers, groups = blocks_of(block_numbers)
    assert len(numbers) <= 256 and len(group_numbers) == CHARS // BLOCK // BLOCK
    assert max(group_numbers) < 256
    index = bytes(group_numbers) + struct.pack(f"<{len(groups)}H", *groups)
    records = b"".join(struct.pack("<BBxxiii", *r) for r in numbers)
    size = len(index) + len(blocks) + len(records)
    print(f"{len(numbers)} records, {len(blocks) // BLOCK} blocks, {len(groups) // BLOCK} groups, {size} bytes")
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text(f"""\
{{-# LANGUAGE MagicHash #-}}
-- The characters of Unicode 15.1.0 (ADR 0197).
-- Written by scripts/gen-haskell-unicode.py: do not edit.
module GHC.Unicode.Tables
  ( charRecord
  , recordCategory
  , recordUpper
  , recordLower
  , recordTitle
  , recordFlags
  ) where

import GHC.Exts

-- The number of the record of a character: 0 to {len(numbers) - 1}. The argument is 0 to 1114111.
charRecord :: Int -> Int
charRecord (I# c) =
  let !g = byteAt charIndex# (c `uncheckedIShiftRL#` 10#)
      !m = {len(group_numbers)}# +# ((g *# {BLOCK}# +# ((c `uncheckedIShiftRL#` 5#) `andInt#` 31#)) *# 2#)
      !b = byteAt charIndex# m +# (byteAt charIndex# (m +# 1#) *# 256#)
  in I# (byteAt charBlocks# (b *# {BLOCK}# +# (c `andInt#` 31#)))

-- The category in the order of GeneralCategory, the differences to the letter in another case,
-- and 1 for isUpperCase plus 2 for isLowerCase.
recordCategory, recordUpper, recordLower, recordTitle, recordFlags :: Int -> Int
recordCategory (I# r) = I# (byteAt charRecords# (r *# 16#))
recordFlags (I# r) = I# (byteAt charRecords# (r *# 16# +# 1#))
recordUpper (I# r) = I# (int32ToInt# (indexInt32OffAddr# charRecords# (r *# 4# +# 1#)))
recordLower (I# r) = I# (int32ToInt# (indexInt32OffAddr# charRecords# (r *# 4# +# 2#)))
recordTitle (I# r) = I# (int32ToInt# (indexInt32OffAddr# charRecords# (r *# 4# +# 3#)))

byteAt :: Addr# -> Int# -> Int#
byteAt a i = word2Int# (word8ToWord# (indexWord8OffAddr# a i))

andInt# :: Int# -> Int# -> Int#
andInt# a b = word2Int# (int2Word# a `and#` int2Word# b)

{literal("charIndex#", f"The number of the group for each 1024 characters, and the numbers of the blocks in {len(groups) // BLOCK} groups.", index)}
{literal("charBlocks#", f"The numbers of the records, in {len(blocks) // BLOCK} blocks of {BLOCK} characters.", blocks)}
{literal("charRecords#", "For each record: the category, the flags, 2 unused bytes, and 3 differences of 4 bytes.", records)}""")


# The digits of the numbers: the printable ASCII characters but for the quote and the backslash.
DIGITS = [c for c in map(chr, range(33, 127)) if c not in '"\\']
BASE = 90
BIAS = BASE**3 // 2


def fields(directory, name):
    for line in read("text", directory, name):
        line = line.split("#")[0].strip()
        if line:
            yield [f.strip() for f in line.split(";")]


def chars(text):
    return [int(c, 16) for c in text.split()]


def case_tables(directory):
    lower, title, upper, fold = {}, {}, {}, {}
    for f in fields(directory, "UnicodeData.txt"):
        code = int(f[0], 16)
        for table, value in ((upper, f[12]), (lower, f[13]), (title, f[14] or f[12])):
            if value:
                table[code] = chars(value)
    for code, low, tit, up, *condition in fields(directory, "SpecialCasing.txt"):
        if condition[0]:
            continue
        for table, value in ((lower, low), (title, tit), (upper, up)):
            table[int(code, 16)] = chars(value)
    for code, status, value, *_ in fields(directory, "CaseFolding.txt"):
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


def text_literal(records):
    text = "".join(records)
    lines = [text[i : i + 84] for i in range(0, len(text), 84)]
    return '  "' + "\\\n  \\".join(lines) + '"'


def write_text(directory):
    tables = case_tables(directory)
    out = [
        "{-# LANGUAGE OverloadedStrings #-}",
        "-- Written by scripts/gen-haskell-unicode.py from Unicode 16.0.0. Do not edit.",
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
            out += ["", f"{name}{kind} :: Text", f"{name}{kind} =", text_literal(records)]
    out += ["", "-- Whether a table can have the character. The gaps are of 1000 characters or more."]
    out += ["hasCase :: Int -> Bool", "hasCase n"]
    codes = sorted({c for t in tables.values() for c in t})
    first = codes[0]
    for code, following in zip(codes, codes[1:] + [None]):
        if following is None or following - code > 1000:
            out.append(f"  | n <= {code} = n >= {first}")
            first = following
    out.append("  | otherwise = False")
    CASE_OUTPUT.write_text("\n".join(out) + "\n", encoding="utf-8")


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in SHA256:
        sys.exit(__doc__)
    {"base": write_base, "text": write_text}[sys.argv[1]](Path(sys.argv[2]))


if __name__ == "__main__":
    main()
