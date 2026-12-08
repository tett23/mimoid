#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
quick_flag=""
mode="full"
for arg in "$@"; do
  case "$arg" in
    --quick)
      quick_flag="--quick"
      mode="quick"
      ;;
    *)
      printf 'usage: %s [--quick]\n' "$0" >&2
      exit 2
      ;;
  esac
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
cargo build --manifest-path "$repo_root/Cargo.toml" --release --locked >/dev/null
mimoid_bin="$repo_root/target/release/mimoid"

workloads_json="$repo_root/benchmarks/workloads.json"
cyclic_json="$repo_root/benchmarks/cyclic_ones.json"
wasm_out="$work/workloads.wasm"
stats_log="$work/stats.log"

printf '=== mimoid benchmark harness (%s) ===\n' "$mode"
"$mimoid_bin" compile "$workloads_json" -o "$wasm_out" --target wasm32-unknown-unknown --stats 2>"$stats_log"
wasm_bytes=$(wc -c < "$wasm_out" | tr -d ' ')
printf 'wasm32-unknown-unknown size=%s bytes\n' "$wasm_bytes"
cat "$stats_log"

if command -v node >/dev/null 2>&1; then
  node "$repo_root/benchmarks/driver.js" "$wasm_out" ${quick_flag:+$quick_flag}
else
  printf 'WASM   skipped (node not found)\n'
fi

os=$(uname -s)
arch=$(uname -m)
host_target=""
case "$os:$arch" in
  Darwin:arm64 | Darwin:aarch64) host_target="aarch64-apple-darwin" ;;
  Linux:aarch64 | Linux:arm64) host_target="aarch64-unknown-linux-gnu" ;;
  Linux:x86_64) host_target="x86_64-unknown-linux-gnu" ;;
esac

if [ -n "$host_target" ] && command -v cc >/dev/null 2>&1; then
  obj_out="$work/workloads.o"
  native_bin="$work/bench_native"
  "$mimoid_bin" compile "$workloads_json" -o "$obj_out" --target "$host_target" --emit obj
  obj_bytes=$(wc -c < "$obj_out" | tr -d ' ')
  printf '%s obj size=%s bytes\n' "$host_target" "$obj_bytes"
  cc -O2 "$repo_root/benchmarks/driver.c" "$obj_out" -o "$native_bin"
  "$native_bin" ${quick_flag:+$quick_flag}
else
  printf 'NATIVE skipped (unsupported host %s/%s or missing cc)\n' "$os" "$arch"
fi

if "$mimoid_bin" compile "$cyclic_json" -o "$work/cyclic.wasm" --target wasm32-unknown-unknown --stats 2>"$work/cyclic.stats"; then
  cyclic_wasm_bytes=$(wc -c < "$work/cyclic.wasm" | tr -d ' ')
  printf 'cyclic_ones: COMPILED (wasm=%s bytes)\n' "$cyclic_wasm_bytes"
  cat "$work/cyclic.stats"
  if command -v node >/dev/null 2>&1; then
    node "$repo_root/benchmarks/driver.js" "$work/cyclic.wasm" ${quick_flag:+$quick_flag}
  fi
  if [ -n "$host_target" ] && command -v cc >/dev/null 2>&1; then
    cyclic_obj="$work/cyclic.o"
    cyclic_bin="$work/bench_cyclic"
    "$mimoid_bin" compile "$cyclic_json" -o "$cyclic_obj" --target "$host_target" --emit obj
    cyclic_obj_bytes=$(wc -c < "$cyclic_obj" | tr -d ' ')
    printf 'cyclic_ones %s obj size=%s bytes\n' "$host_target" "$cyclic_obj_bytes"
    cc -O2 -DCYCLIC_ONLY "$repo_root/benchmarks/driver.c" "$cyclic_obj" -o "$cyclic_bin"
    "$cyclic_bin" ${quick_flag:+$quick_flag}
  fi
else
  err_line=$(head -n 1 "$work/cyclic.stats" || true)
  printf 'cyclic_ones: EXPECTED_ERROR (%s)\n' "$err_line"
fi
