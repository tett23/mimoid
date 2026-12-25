#!/usr/bin/env python3
"""Write adr0314-orders.ml: every call of three functions with labels (ADR 0314 A2).

    python3 adr0314-orders.py > adr0314-orders.ml
    ocamlopt -w -6 adr0314-orders.ml -o orders && ./orders > adr0314-orders.out

The value of an argument is its place in the call, so that the result shows which parameter took
it. The optional arguments are written with `~x:` and with `?x:` in turn.
"""

from itertools import combinations, permutations

FUNCTIONS = [
    ("f0", ["a", ".", "b", "c"]),
    ("f1", ["a", "?x", "b", ".", "c"]),
    ("f2", ["?x", "a", "b", "?y", ".", "c"]),
]

for name, params in FUNCTIONS:
    names = [p.strip("?") if p != "." else "z" for p in params]
    written = " ".join(
        "z" if p == "." else f"?({p[1:]} = 8)" if p[0] == "?" else f"~{p}" for p in params
    )
    digits = " ^ ".join(f"string_of_int {n}" for n in names)
    print(f"let {name} {written} = {digits}")
    optional = [p for p in params if p[0] == "?"]
    needed = [p for p in params if p[0] != "?"]
    calls = [f"{name} 1 2 3 4"]
    for count in range(len(optional) + 1):
        for given in combinations(optional, count):
            for turn, order in enumerate(permutations(needed + list(given))):
                args = []
                for at, p in enumerate(order, 1):
                    if p == ".":
                        args.append(str(at))
                    elif p[0] != "?":
                        args.append(f"~{p}:{at}")
                    elif turn % 2 == 0:
                        args.append(f"~{p[1:]}:{at}")
                    else:
                        args.append(f"?{p[1:]}:(Some {at})")
                calls.append(f"{name} " + " ".join(args))
    for at in range(0, len(calls), 8):
        print("let () = print_endline (String.concat \" \" [")
        print("".join(f"  {c};\n" for c in calls[at : at + 8]) + "])")
