#!/bin/sh
set -eu

usage() {
    printf 'Usage: sh %s BEFORE_BINARY AFTER_BINARY NEW_OUTPUT_DIR [--quick]\n' "$0" >&2
    exit 2
}

case "$#" in
    3) compile_pairs=31; runtime_pairs=21; quick= ;;
    4)
        [ "$4" = --quick ] || usage
        compile_pairs=2
        runtime_pairs=2
        quick=--quick
        ;;
    *) usage ;;
esac

if [ "$(uname -s):$(uname -m)" != "Darwin:arm64" ]; then
    printf '%s\n' 'This benchmark requires an Apple Silicon Mac.' >&2
    exit 1
fi
for tool in cc node; do
    command -v "$tool" >/dev/null || {
        printf 'Required command not found: %s\n' "$tool" >&2
        exit 1
    }
done
absolute_file() {
    file_dir=$(CDPATH= cd -- "$(dirname "$1")" && pwd -P) || return 1
    printf '%s/%s\n' "$file_dir" "$(basename "$1")"
}
before=$(absolute_file "$1")
after=$(absolute_file "$2")
for binary in "$before" "$after"; do
    if [ ! -f "$binary" ] || [ ! -x "$binary" ]; then
        printf 'Expected an executable compiler: %s\n' "$binary" >&2
        exit 1
    fi
done

script_dir=$(CDPATH= cd -- "$(dirname "$0")" && pwd -P)
benchmarks=$(dirname "$script_dir")
mkdir -- "$3"
cd -- "$3"
out=$(pwd -P)
mkdir raw
cp "$script_dir/choose.json" "$benchmarks/workloads.json" "$benchmarks/cyclic_ones.json" .

node <<'JS'
const fs = require("node:fs");
const input = JSON.parse(fs.readFileSync("choose.json", "utf8"));
const decls = [];
for (let i = 0; i < 512; i++) {
  for (const decl of input.decls) {
    decls.push({...decl, name: "choose_" + i});
  }
}
fs.writeFileSync("choose512.json", JSON.stringify({decls}));
JS

compile() {
    case "$1" in
        before) binary=$before ;;
        after) binary=$after ;;
    esac
    case "$3" in
        wasm) target=wasm32-unknown-unknown; emit=auto ;;
        obj) target=aarch64-apple-darwin; emit=obj ;;
    esac
    "$binary" compile "$2.json" -o "$4" --target "$target" --emit "$emit" --profile-json
}

build_order() {
    if [ "$(($1 % 2))" -eq 1 ]; then
        printf '%s\n' 'before after'
    else
        printf '%s\n' 'after before'
    fi
}

for mode in before after; do
    for name in choose workloads cyclic_ones choose512; do
        for kind in wasm obj; do
            compile "$mode" "$name" "$kind" "raw/$mode.$name.$kind" 2>"raw/$mode.$name.$kind.profile"
        done
    done
    cc -O2 "$script_dir/choose.c" "raw/$mode.choose.obj" -o "raw/$mode.choose.native"
    cc -O2 "$benchmarks/driver.c" "raw/$mode.workloads.obj" -o "raw/$mode.workloads.native"
    cc -O2 -DCYCLIC_ONLY "$benchmarks/driver.c" "raw/$mode.cyclic_ones.obj" -o "raw/$mode.cyclic_ones.native"
done

for kind in wasm obj; do
    for name in choose workloads choose512; do
        for mode in before after; do
            compile "$mode" "$name" "$kind" raw/compile-output 2>"raw/compile.$name.$kind.warmup.$mode"
        done
        i=1
        while [ "$i" -le "$compile_pairs" ]; do
            for mode in $(build_order "$i"); do
                compile "$mode" "$name" "$kind" raw/compile-output 2>"raw/compile.$name.$kind.$i.$mode"
            done
            i=$((i + 1))
        done
    done
done

for name in choose workloads cyclic_ones; do
    i=0
    while [ "$i" -le "$runtime_pairs" ]; do
        for mode in $(build_order "$i"); do
            if [ "$name" = choose ]; then
                node "$script_dir/choose.js" "raw/$mode.$name.wasm" >"raw/run.$name.wasm.$i.$mode"
            else
                node "$benchmarks/driver.js" "raw/$mode.$name.wasm" ${quick:+"$quick"} >"raw/run.$name.wasm.$i.$mode"
            fi
            "raw/$mode.$name.native" ${quick:+"$quick"} >"raw/run.$name.obj.$i.$mode"
        done
        i=$((i + 1))
    done
done

node "$script_dir/summarize.js" raw "$compile_pairs" "$runtime_pairs" > summary.txt
if [ -z "$quick" ]; then
    node "$script_dir/choose-paired.js" raw > choose-paired.json
fi
printf 'Benchmark results: %s/summary.txt\n' "$out"
