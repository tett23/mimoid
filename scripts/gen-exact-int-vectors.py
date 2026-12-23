#!/usr/bin/env python3
"""Writes the reference values of exact-integer arithmetic (ADR 0185, A2).

    scripts/gen-exact-int-vectors.py > crates/mimoid-ir/tests/support/exact_int_vectors.txt

Each line of 48 characters is one case, in hexadecimal digits:

    kind(1) words(4) seed(8) neg(1)   the first operand
    kind(1) words(4) seed(8) neg(1)   the second operand
    shift(4)                          the count of the shifts
    hash(16)                          the hash of every result

`operand` makes the operands from the first fields, and `results` lists the operations. A case
whose second kind is `f` raises the first operand to the power in the `words` of the second.
The tests make the same operands and compare the hashes, so that the file stays small.
"""

import random
import sys

SEED = 185
MASK = (1 << 64) - 1
GAMMA = 0x9E3779B97F4A7C15
RANDOM, EDGES, ONES, POWER, POWER_PLUS_1, EXPONENT = 0, 1, 2, 3, 4, 15


def mix(z):
    """The output function of SplitMix64."""
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
    return z ^ (z >> 31)


def word(kind, n, seed, i):
    r = mix((seed + (i + 1) * GAMMA) & MASK)
    if kind == RANDOM:
        return r
    if kind == EDGES:
        return [0, 0, MASK, MASK, 1, 1 << 63, MASK - 1, r >> 3][r & 7]
    if kind == ONES:
        return MASK
    return int(i == n - 1 or (kind == POWER_PLUS_1 and i == 0))


def operand(kind, n, seed, neg):
    value = sum(word(kind, n, seed, i) << (64 * i) for i in range(n))
    return -value if neg else value


def fold(h, w):
    h = ((h ^ w) * 0xD6E8FEB86659FD93) & MASK
    return h ^ (h >> 32)


def fold_int(h, x):
    h = fold(h, int(x < 0))
    x = abs(x)
    while x:
        h = fold(h, x & MASK)
        x >>= 64
    return h


def fold_text(h, text):
    for byte in text.encode():
        h = fold(h, byte)
    return h


def quot_rem(x, y):
    """Rounds towards zero. The quotient by 0 is 0."""
    if y == 0:
        return 0, x
    q, r = divmod(abs(x), abs(y))
    return (-q if (x < 0) != (y < 0) else q), (-r if x < 0 else r)


def results(x, y, shift):
    q, r = quot_rem(x, y)
    yield from (x + y, x - y, x * y, q, r, -x)
    yield (x > y) - (x < y)
    yield from (x << shift, x >> shift, abs(x).bit_length())


def knuth_branches(x, y):
    """The rare branches that method D takes for `|x| / |y|`."""
    x, y = abs(x), abs(y)
    n = (y.bit_length() + 63) // 64
    if n < 2 or x < y:
        return set()
    s = -y.bit_length() % 64
    x, y = x << s, y << s
    top, second = y >> (64 * (n - 1)), (y >> (64 * (n - 2))) & MASK
    seen = set()
    for j in range((x.bit_length() + 63) // 64 - n, -1, -1):
        part = x >> (64 * j)
        head = part >> (64 * (n - 2))
        q = min((head >> 64) // top, MASK)
        rest = (head >> 64) - q * top
        lowered = 0
        while rest <= MASK and q * second > (rest << 64 | head & MASK):
            q, rest, lowered = q - 1, rest + top, lowered + 1
        exact = part // y
        seen |= {f"lowered {lowered}"} | ({"added back"} if q == exact + 1 else set())
        assert q - exact in (0, 1)
        x -= (exact * y) << (64 * j)
    return seen


def line(a, b, shift):
    x = operand(*a)
    if b[0] == EXPONENT:
        h = fold_int(0, x ** b[1])
    else:
        y = operand(*b)
        h = 0
        for value in results(x, y, shift):
            h = fold_int(h, value)
        h = fold_text(h, str(x))
    fields = "".join(f"{k:x}{n:04x}{s:08x}{int(neg):x}" for k, n, s, neg in (a, b))
    return f"{fields}{shift:04x}{h:016x}"


def main():
    rng = random.Random(SEED)
    cases = []

    def add(n, m, kinds=(RANDOM, EDGES)):
        def one(words):
            return (rng.choice(kinds), words, rng.getrandbits(32), rng.random() < 0.5)

        cases.append((one(n), one(m), rng.choice([0, 1, 63, 64, 65, rng.randrange(1 << 14)])))

    # Lengths around the changes of method, then every length up to 300 words.
    for n in (31, 32, 33, 63, 64, 65, 127, 128, 129):
        for m in (31, 32, 33, 63, 64, 65):
            add(n, m)
    for n in range(1, 301):
        add(n, n)
        add(n, rng.randrange(1, n + 1))
    for n, m in [(300, 1), (300, 2), (300, 33), (300, 65), (299, 150), (1, 300), (0, 5), (5, 0)]:
        for _ in range(8):
            add(n, m)
    for _ in range(900):
        add(rng.randrange(0, 5), rng.randrange(0, 4))
    for _ in range(300):
        add(rng.randrange(2, 24), rng.randrange(2, 12), (EDGES,))
    for n in (1, 2, 3, 32, 64, 65, 130):
        for m in (1, 2, 3, 32, 64, 65, 130):
            for kinds in ((ONES,), (POWER,), (POWER_PLUS_1,), (ONES, POWER, POWER_PLUS_1)):
                add(n, m, kinds)
    for n, m in [(1000, 1000), (1500, 700), (2048, 1024), (1025, 64), (900, 899)]:
        add(n, m)
    for exponent in range(0, 41):
        for n in (1, 2, 5):
            base = (rng.choice((RANDOM, EDGES)), n, rng.getrandbits(32), rng.random() < 0.5)
            cases.append((base, (EXPONENT, exponent, 0, False), 0))

    seen = set()
    for a, b, _ in cases:
        if b[0] != EXPONENT:
            seen |= knuth_branches(operand(*a), operand(*b))
    assert seen >= {"lowered 1", "lowered 2", "added back"}, seen
    assert len(cases) >= 2000, len(cases)
    if hasattr(sys, "set_int_max_str_digits"):
        sys.set_int_max_str_digits(0)
    for case in cases:
        print(line(*case))


if __name__ == "__main__":
    main()
