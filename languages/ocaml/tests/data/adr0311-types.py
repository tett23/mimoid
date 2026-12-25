#!/usr/bin/env python3
"""Write adr0311-types.ml: every pair of types with up to three constructors that share names.

usage: adr0311-types.py && ocamlopt -w -a adr0311-types.ml -o types && ./types > adr0311-types.out

The names of the constructors of a pair start with the number of the pair, so the pairs of one
program do not meet. The program leaves out the comparisons of two constructors whose order the
two types declare differently: mimoid stops there. It has no other exception.
"""

from itertools import permutations, product
from pathlib import Path

NAMES = "ABC"


def types():
    """Every type: constructors in the order declared, each with whether it has an argument."""
    for n in (1, 2, 3):
        for names in permutations(NAMES, n):
            for args in product((False, True), repeat=n):
                yield tuple(zip(names, args))


def renamed(first, second):
    """The pair with its names in the order they are met."""
    names = {}
    for name, _ in first + second:
        if name not in names:
            names[name] = NAMES[len(names)]
    return tuple(tuple((names[n], a) for n, a in t) for t in (first, second))


def pairs():
    seen = set()
    for pair in product(types(), repeat=2):
        pair = renamed(*pair)
        if pair not in seen:
            seen.add(pair)
            yield pair


def differs(pair, x, y):
    """Whether the two types declare `x` and `y`, which are of one kind, in other orders."""
    places = [(t.index(x), t.index(y)) for t in pair if x in t and y in t]
    orders = {a < b for a, b in places}
    return x != y and x[1] == y[1] and len(orders) == 2


def program():
    yield "let tell b = print_char (if b then 't' else 'f')"
    yield "let sign n = print_char (if n < 0 then '<' else if n > 0 then '>' else '=')"
    yield "let test (x, y) = tell (x = y); sign (compare x y)"
    yield "let go values show pairs = List.iter (fun v -> print_int (show v)) values; List.iter test pairs"
    for k, pair in enumerate(pairs()):
        # The test splits the program at the empty lines.
        yield ""
        uses = []
        for i, t in enumerate(pair):
            name = lambda c: f"{c[0]}{k}"
            value = lambda c, n: name(c) + (f" {n}" if c[1] else "")
            ctors = " | ".join(name(c) + (" of int" if c[1] else "") for c in t)
            arms = " | ".join(f"{value(c, 'n')} -> {'n + ' if c[1] else ''}{j}" for j, c in enumerate(t))
            values = "; ".join(value(c, 5) for c in t)
            tests = "; ".join(
                f"{value(x, 1)}, {value(y, 2)}"
                for x, y in product(t, repeat=2)
                if not differs(pair, x, y)
            )
            yield f"module M{k}_{i} = struct type t = {ctors} end"
            uses.append(f"let () = M{k}_{i}.(go [{values}] (function {arms}) [{tests}])")
        yield from uses
        yield "let () = print_newline ()"


Path(__file__).with_name("adr0311-types.ml").write_text("\n".join(program()) + "\n")
