#!/usr/bin/env python3
"""Compares the prototype of ADR 0252 with its base on whole programs.

usage: bench.py [options] BASE HEAD OUT

  BASE, HEAD  directories with the release compilers (mimoid, mimoid-hs, mimoid-koka,
              mimoid-ocaml, mimoid-scala3)
  OUT         directory for the programs; the results go to OUT/results.json and OUT/report.md
  --wasm      measure Wasm in node instead of native executables
  --rounds N  timed runs of each program and variant, by turns (default 11)
  --only RE   programs whose name matches
  --variants  comma-separated subset of the variants, for example base,all
  --report    print the report of the results in OUT only

Variants: `base` is BASE and `again` the same executable a second time, which shows the noise.
The others are HEAD, named after the rules that are on (crates/mimoid-ir/src/mssa/ownership.rs):
`off` has none and `all` has `ABCDE`. Wasm has no rule `E`.
"""
import argparse
import json
import os
import platform
import re
import resource
import shutil
import statistics
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
MAC = platform.system() == "Darwin"
OFF = {"off": "ABCDE", "A": "BCDE", "B": "ACDE", "C": "ABDE", "D": "ABCE", "DE": "ABC", "ABC": "DE", "ABCD": "E", "all": ""}
VARIANTS = ["base", "again", *OFF]
COMPILERS = {".hs": "mimoid-hs", ".kk": "mimoid-koka", ".ml": "mimoid-ocaml", ".scala": "mimoid-scala3"}
GIB = 1 << 30
METRICS = {"instr": "instructions", "cpu": "CPU time", "rss": "largest memory", "text": "code size"}
KERNELS = {"workloads": [], "cyclic_ones": ["-DCYCLIC_ONLY"]}


def programs(wasm):
    """Name to sources. A `.json` source is one of the kernels with a driver in C."""
    found = {}
    for folder in (f"{HERE}/programs", f"{ROOT}/benchmarks/koka-rc"):
        for file in sorted(os.listdir(folder)):
            stem, ext = os.path.splitext(file)
            if ext in COMPILERS:
                found[f"{ext[1:]}/{stem}"] = [f"{folder}/{file}"]
    peg = [f"{HERE}/peg/{f}" for f in sorted(os.listdir(f"{HERE}/peg")) if f != "Main.hs"]
    found["hs/peg-hs"] = [f"{HERE}/peg/Main.hs", *peg]
    if not wasm:
        for name in KERNELS:
            found[f"kernel/{name}"] = [f"{ROOT}/benchmarks/{name}.json"]
    return found


def bounded(command):
    return ["taskpolicy", "-m", "4096", *command] if MAC else command


def limit():
    if not MAC:
        resource.setrlimit(resource.RLIMIT_AS, (16 * GIB, 16 * GIB))


def text_size(path, wasm):
    if wasm:
        return os.path.getsize(path)
    if MAC:
        out = subprocess.run(["size", "-m", path], capture_output=True, text=True).stdout
        return int(re.search(r"Section __text: (\d+)", out)[1])
    out = subprocess.run(["size", "-A", path], capture_output=True, text=True).stdout
    return int(re.search(r"^\.text\s+(\d+)", out, re.M)[1])


def build(args, name, sources, variant):
    """Compiles one variant. Returns the path and the size of the code, or the message."""
    path = f"{args.out}/{name.replace('/', '-')}.{variant}" + (".wasm" if args.wasm else "")
    if variant == "again":
        shutil.copy(path.replace(".again", ".base"), path)
        return path, text_size(path, args.wasm)
    tools = args.base if variant == "base" else args.head
    env = dict(os.environ, MIMOID_0252_OFF=OFF.get(variant, ""))
    if name.startswith("kernel/"):
        obj = path + ".o"
        target = {"Darwin": "aarch64-apple-darwin"}.get(
            platform.system(), f"{platform.machine()}-unknown-linux-gnu")
        steps = [[f"{tools}/mimoid", "compile", *sources, "-o", obj, "--target", target, "--emit", "obj"],
                 ["cc", "-O2", *KERNELS[name[7:]], f"{ROOT}/benchmarks/driver.c", obj, "-o", path]]
    else:
        compiler = COMPILERS[os.path.splitext(sources[0])[1]]
        target = ["--target", "wasm32-unknown-unknown"] if args.wasm else []
        steps = [[f"{tools}/{compiler}", *sources, "-o", path, *target, "--emit", "exe"]]
    for step in steps:
        done = subprocess.run(step, capture_output=True, text=True, env=env)
        if done.returncode:
            return None, (done.stderr + done.stdout).strip()[-300:]
    return path, text_size(path, args.wasm)


def comparable(name, output):
    """The drivers of the kernels print times and counters of the allocator."""
    return re.findall(r"(\S+)\s+result=(\S+)", output) if name.startswith("kernel/") else output


def run_native(name, path):
    command = [path] + (["--quick"] if name.startswith("kernel/") else [])
    if MAC:
        command = ["/usr/bin/time", "-l", *bounded(command)]
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    start = time.perf_counter()
    # A pipe, and not the peak of all children, gives the memory of this one.
    child = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, preexec_fn=limit)
    out, err = child.stdout.read(), child.stderr.read()
    _, status, usage = os.wait4(child.pid, 0)
    child.returncode = os.waitstatus_to_exitcode(status)
    wall = time.perf_counter() - start
    child.stdout.close()
    child.stderr.close()
    got = {"wall": wall * 1e3, "rss": usage.ru_maxrss * 1024, "status": child.returncode,
           "cpu": (usage.ru_utime + usage.ru_stime) * 1e3, "out": out.decode(errors="replace")}
    if MAC:
        after = resource.getrusage(resource.RUSAGE_CHILDREN)
        text = err.decode(errors="replace")
        got["cpu"] = (after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime) * 1e3
        got["rss"] = int(re.search(r"(\d+)\s+maximum resident", text)[1])
        got["instr"] = int(re.search(r"(\d+)\s+instructions retired", text)[1])
    return got


def run_wasm(path):
    done = subprocess.run(["node", f"{HERE}/run.mjs", path], capture_output=True, text=True)
    if done.returncode:
        return {"status": done.returncode, "out": done.stderr[-200:]}
    memory, ms, result, out = json.loads(done.stdout)
    status = 1 if result.startswith("trap") else 0
    return {"cpu": ms, "rss": memory * 1e6, "status": status, "out": out or result}


def count(name, path):
    """Instructions that valgrind counts, where the machine has no counters."""
    command = ["valgrind", "--tool=cachegrind", "--cache-sim=no", "--cachegrind-out-file=/dev/null", path]
    done = subprocess.run(command + (["--quick"] if name.startswith("kernel/") else []),
                          capture_output=True, text=True)
    found = re.search(r"I\s+refs:\s+([\d,]+)", done.stderr)
    return int(found[1].replace(",", "")) if found and done.returncode == 0 else None


def measure(args):
    table = {n: s for n, s in programs(args.wasm).items() if re.search(args.only, n)}
    results, built = {}, {}
    for name, sources in table.items():
        row = results[name] = {}
        for variant in args.variants:
            path, size = build(args, name, sources, variant)
            row[variant] = {"text": size} if path else {"error": size}
            if path:
                built[name, variant] = path
        print("built", name, {v: r["error"] for v, r in row.items() if "error" in r}, flush=True)
    for name in table:
        want = None
        ready = [v for v in args.variants if (name, v) in built]
        runs = {v: [] for v in ready}
        for turn in range(args.rounds):
            # Each round starts with another variant.
            for variant in ready[turn % len(ready):] + ready[:turn % len(ready)] if ready else []:
                if "error" in results[name][variant]:
                    continue
                path = built[name, variant]
                got = run_wasm(path) if args.wasm else run_native(name, path)
                out = comparable(name, got.pop("out"))
                if got.pop("status"):
                    results[name][variant] = {"error": str(out)[-200:] or "failed"}
                    continue
                if want is None:
                    want = out
                if out != want:
                    results[name][variant] = {"error": f"prints {str(out)[-80:]}"}
                    continue
                runs[variant].append(got)
        for variant, all_runs in runs.items():
            cell = results[name][variant]
            if "error" in cell or not all_runs:
                continue
            for metric in all_runs[0]:
                values = sorted(r[metric] for r in all_runs)
                cell[metric] = values[0] if metric == "instr" else statistics.median(values)
                if metric in ("cpu", "wall"):
                    cell[metric + "_range"] = [values[0], values[-1]]
        print("timed", name, flush=True)
    if not args.wasm and not MAC and shutil.which("valgrind"):
        jobs = [(n, v) for n, v in built if v != "again" and "error" not in results[n][v]]
        with ThreadPoolExecutor(os.cpu_count()) as pool:
            for (name, variant), n in zip(jobs, pool.map(lambda j: count(j[0], built[j]), jobs)):
                if n:
                    results[name][variant]["instr"] = n
    for path in built.values():
        os.remove(path)
    return results


def ratios(results, metric, variant):
    found = {}
    for name, row in results.items():
        base, head = row.get("base", {}).get(metric), row.get(variant, {}).get(metric)
        if base and head:
            found[name] = head / base
    return found


def report(results):
    lines = [f"### {platform.system()} {platform.machine()}", ""]
    variants = [v for v in VARIANTS if v != "base" and any(v in row for row in results.values())]
    lines += ["Ratio to the base over all programs: smallest / median / largest (slower than 1.02).", "",
              "| variant | " + " | ".join(METRICS.values()) + " |", "| --- |" + " --- |" * len(METRICS)]
    for variant in variants:
        cells = []
        for metric in METRICS:
            r = sorted(ratios(results, metric, variant).values())
            cells.append(f"{r[0]:.3f} / {statistics.median(r):.3f} / {r[-1]:.3f} ({sum(x > 1.02 for x in r)} of {len(r)})"
                         if r else "-")
        lines.append(f"| {variant} | " + " | ".join(cells) + " |")
    for metric, title in METRICS.items():
        by = {v: ratios(results, metric, v) for v in variants}
        if not any(by.values()):
            continue
        unit = {"instr": (1e6, "M"), "cpu": (1, "ms"), "rss": (1e6, "MB"), "text": (1e3, "kB")}[metric]
        lines += ["", f"#### {title}", "", f"| program | base ({unit[1]}) | " + " | ".join(variants) + " |",
                  "| --- | --- |" + " --- |" * len(variants)]
        for name, row in results.items():
            base = row.get("base", {})
            if metric not in base:
                continue
            spread = ""
            if metric == "cpu":
                low, high = base["cpu_range"]
                spread = f" ({low:.1f}-{high:.1f})"
            cells = [f"{by[v][name]:.3f}" if name in by[v] else "-" for v in variants]
            lines.append(f"| {name} | {base[metric] / unit[0]:.1f}{spread} | " + " | ".join(cells) + " |")
    failed = [f"- {n} {v}: {c['error']!r}" for n, row in results.items() for v, c in row.items() if "error" in c]
    lines += ["", "Failures:", "", *(failed or ["none"])]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("base", type=os.path.abspath)
    parser.add_argument("head", type=os.path.abspath)
    parser.add_argument("out", type=os.path.abspath)
    parser.add_argument("--wasm", action="store_true")
    parser.add_argument("--report", action="store_true")
    parser.add_argument("--rounds", type=int, default=11)
    parser.add_argument("--only", default="")
    parser.add_argument("--variants", default=",".join(VARIANTS), type=lambda s: s.split(","))
    args = parser.parse_args()
    if args.wasm:
        args.variants = [v for v in args.variants if v not in ("DE", "ABCD")]
    os.makedirs(args.out, exist_ok=True)
    path = f"{args.out}/results.json"
    if not args.report:
        results = measure(args)
        with open(path, "w", encoding="utf-8") as file:
            json.dump(results, file, indent=1)
    with open(path, encoding="utf-8") as file:
        results = json.load(file)
    text = report(results)
    with open(f"{args.out}/report.md", "w", encoding="utf-8") as file:
        file.write(text)
    print(text)
    return 1 if any("error" in c for row in results.values() for c in row.values()) else 0


if __name__ == "__main__":
    sys.exit(main())
