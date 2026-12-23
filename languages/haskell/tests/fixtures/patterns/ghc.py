"""Writes the expected results of `<name>.txt` to `<name>.out` with GHC 9.10.3:
python3 ghc.py lazy infix

`@@name` starts a program. In the results `== name` starts its output, `!! name` the output of a
program that ends with an exception, and `CE name` marks a program that GHC rejects."""

import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
GHC = os.path.expanduser("~/.ghcup/bin/ghc-9.10.3")


def run(program):
    name, source = program
    pragmas = "".join(re.findall(r"(?m)^\{-#.*#-\}\n", source))
    body = re.sub(r"(?m)^\{-#.*#-\}\n", "", source)
    with tempfile.TemporaryDirectory() as d:
        with open(d + "/Main.hs", "w") as f:
            f.write(f"{pragmas}module Main where\n{body}")
        built = subprocess.run(
            [GHC, "-v0", "-package-env", "-", "-outputdir", d, "-o", d + "/main", d + "/Main.hs"],
            capture_output=True,
        )
        if built.returncode:
            return f"CE {name}\n"
        ran = subprocess.run([d + "/main"], capture_output=True, text=True)
        return f"{'!!' if ran.returncode else '=='} {name}\n{ran.stdout}"


for file in sys.argv[1:]:
    with open(f"{HERE}/{file}.txt") as f:
        programs = [p.split("\n", 1) for p in f.read().split("@@")[1:]]
    with ThreadPoolExecutor(4) as pool, open(f"{HERE}/{file}.out", "w") as f:
        f.writelines(pool.map(run, programs))
