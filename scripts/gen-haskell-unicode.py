#!/usr/bin/env python3
"""Writes the Unicode tables of the Haskell base library (ADR 0197, section 6).

    scripts/gen-haskell-unicode.py DIRECTORY

DIRECTORY holds `UnicodeData.txt` and `DerivedCoreProperties.txt` of Unicode 15.1.0, the version
of GHC 9.10.3, from https://www.unicode.org/Public/15.1.0/ucd/. The script checks their SHA-256
and writes `languages/haskell/lib/GHC/Unicode/Tables.hs`. The result is committed: no build
downloads anything.
"""

import hashlib
import struct
import sys
from pathlib import Path

SHA256 = {
    "UnicodeData.txt": "2fc713e6a31a87c4850a37fe2caffa4218180fadb5de86b43a143ddb4581fb86",
    "DerivedCoreProperties.txt": "f55d0db69123431a7317868725b1fcbf1eab6b265d756d1bd7f0f6d9f9ee108b",
}
OUTPUT = Path(__file__).resolve().parent.parent / "languages/haskell/lib/GHC/Unicode/Tables.hs"
CHARS = 0x110000
BLOCK = 32
# In the order of the constructors of GeneralCategory.
CATEGORIES = "Lu Ll Lt Lm Lo Mn Mc Me Nd Nl No Pc Pd Ps Pe Pi Pf Po Sm Sc Sk So Zs Zl Zp Cc Cf Cs Co Cn"
CATEGORY = {name: i for i, name in enumerate(CATEGORIES.split())}


def read(directory, name):
    data = (directory / name).read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if digest != SHA256[name]:
        sys.exit(f"error: {name}: the SHA-256 is {digest}, not {SHA256[name]}")
    return data.decode("utf-8").splitlines()


def records_of_characters(directory):
    """(category, flags, upper, lower, title) of each character. The last three are differences."""
    records = [(CATEGORY["Cn"], 0, 0, 0, 0)] * CHARS
    first = None
    for line in read(directory, "UnicodeData.txt"):
        fields = line.split(";")
        code, name, category = int(fields[0], 16), fields[1], CATEGORY[fields[2]]
        upper, lower, title = (int(f, 16) - code if f else 0 for f in fields[12:15])
        if not fields[14]:
            title = upper
        start = first if name.endswith(", Last>") else code
        first = code if name.endswith(", First>") else None
        for c in range(start, code + 1):
            records[c] = (category, 0, upper, lower, title)
    for line in read(directory, "DerivedCoreProperties.txt"):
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


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    characters = records_of_characters(Path(sys.argv[1]))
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


if __name__ == "__main__":
    main()
