#!/usr/bin/env python3
"""Compare the time of OCaml programs built by two compilers (ADR 0286 A3).

usage: bench-ocaml-compare.py <before mimoid-ocaml> <after mimoid-ocaml> [runs]

Writes a Markdown table with the median user CPU time of the programs in
`bench-ocaml-compare/`. The two sides run in turns. The time is not judged; a
wrong output of the second compiler is an error.
"""

import os
import pathlib
import statistics
import subprocess
import sys
import tempfile

# The program, what it does, and the output of `ocamlopt` 5.5.2.
PROGRAMS = [
    ("constant", "compare an integer with a constant, 300 million times", "37500000"),
    ("polymorphic", "`=` of integers in a polymorphic function, 100 million times", "12500000"),
    ("insert", "insert into a sorted list, 8,000 times", "897012"),
    ("mem", "`List.mem` in 1,000 elements, 20,000 times", "6666"),
    ("lists", "`=` of two lists of 1,000 elements, 20,000 times", "20000"),
    ("sort", "`List.sort compare` of a million integers", "196801"),
    ("matrix", "multiply matrices of 300 by 300, twice", "-18951"),
    ("sieve", "the sieve of Eratosthenes to 5 million", "348513"),
]
TIMEOUT = 120


def run(program):
    """The user CPU time and the output of `program`; no output when it failed."""
    with tempfile.TemporaryFile() as out:
        child = subprocess.Popen([program], stdout=out, stderr=subprocess.DEVNULL)
        try:
            child.wait(TIMEOUT)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
        out.seek(0)
        text = out.read().decode() if child.returncode == 0 else None
    return text


def timed(program):
    before = os.times().children_user
    text = run(program)
    return os.times().children_user - before, text


def cell(times, text, expected):
    if text is None:
        return "failed"
    low, high = min(times), max(times)
    note = "" if text == expected else " (wrong output)"
    return f"{statistics.median(times):.2f} ({low:.2f}-{high:.2f}){note}"


def main():
    if len(sys.argv) not in (3, 4):
        sys.exit(__doc__)
    compilers = sys.argv[1:3]
    runs = int(sys.argv[3]) if len(sys.argv) == 4 else 7
    sources = pathlib.Path(__file__).with_suffix("")
    wrong = False
    print("| Program | Before (s) | After (s) | Ratio | Size before | Size after |")
    print("| --- | ---: | ---: | ---: | ---: | ---: |")
    with tempfile.TemporaryDirectory() as work:
        for name, what, expected in PROGRAMS:
            builds = [f"{work}/{name}{side}" for side in range(2)]
            for compiler, build in zip(compilers, builds):
                subprocess.run([compiler, sources / f"{name}.ml", "-o", build], check=True)
            times = [[], []]
            texts = [None, None]
            for _ in range(runs):
                for side, build in enumerate(builds):
                    time, texts[side] = timed(build)
                    times[side].append(time)
            cells = [cell(t, text, expected) for t, text in zip(times, texts)]
            ratio = "-"
            if texts == [expected, expected]:
                medians = [statistics.median(t) for t in times]
                ratio = f"{medians[1] / medians[0]:.2f}" if medians[0] > 0 else "-"
            sizes = [f"{os.path.getsize(build):,}" for build in builds]
            print(f"| {what} | {' | '.join(cells)} | {ratio} | {' | '.join(sizes)} |", flush=True)
            wrong |= texts[1] != expected
    if wrong:
        sys.exit("bench-ocaml-compare: the second compiler gave a wrong output")


main()
