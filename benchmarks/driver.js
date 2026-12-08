const fs = require("fs");
const path = require("path");
const { performance } = require("perf_hooks");

const args = process.argv.slice(2);
const isQuick = args.includes("--quick");
const wasmPath =
  args.find((a) => !a.startsWith("-")) ||
  path.join(__dirname, "workloads.wasm");

const bytes = fs.readFileSync(wasmPath);
if (!WebAssembly.validate(bytes)) {
  throw new Error("WebAssembly.validate failed");
}

function benchOne(name, fn, arg, expected, runs, mem) {
  const before = mem.buffer.byteLength;
  const res = fn(arg);
  if (res !== expected) {
    throw new Error(`MISMATCH ${name}: got ${res}, expected ${expected}`);
  }
  const afterFirst = mem.buffer.byteLength;
  const t0 = performance.now();
  let sink = 0n;
  for (let i = 0; i < runs; i++) {
    sink = fn(arg);
  }
  const dt = performance.now() - t0;
  const afterAll = mem.buffer.byteLength;
  void sink;
  console.log(
    `WASM   ${name.padEnd(14)} result=${res} ms=${(dt / runs).toFixed(4)} mem_first=${afterFirst - before} mem_all=${afterAll - before}`
  );
}

WebAssembly.instantiate(bytes).then(({ instance }) => {
  const e = instance.exports;
  const mem = e.memory;
  if (isQuick) {
    if (typeof e.run_sum_loop === "function") {
      benchOne("sum_loop", e.run_sum_loop, 10000n, 50005000n, 1, mem);
      benchOne("licm_loop", e.run_licm_loop, 10000n, 18350000n, 1, mem);
      benchOne("tree_fbip", e.run_tree_fbip, 2n, 16384n + 2n * 1024n, 1, mem);
      benchOne("non_tail", e.run_non_tail, 100n, 100n, 1, mem);
      benchOne("lazy_unused", e.run_lazy_unused, 1000n, 1001n, 1, mem);
      benchOne("list_fbip", e.run_list_fbip, 5n, 500500n + 5n * 1000n, 1, mem);
    }
    if (typeof e.run_cyclic_ones === "function") {
      benchOne("cyclic_ones", e.run_cyclic_ones, 100n, 100n, 1, mem);
    }
  } else {
    if (typeof e.run_sum_loop === "function") {
      benchOne("sum_loop", e.run_sum_loop, 5000000n, 12500002500000n, 5, mem);
      benchOne("licm_loop", e.run_licm_loop, 5000000n, 9175000000n, 5, mem);
      benchOne("tree_fbip", e.run_tree_fbip, 50n, 16384n + 50n * 1024n, 5, mem);
      benchOne("non_tail", e.run_non_tail, 50000n, 50000n, 5, mem);
      benchOne("lazy_unused", e.run_lazy_unused, 100000n, 100001n, 5, mem);
      benchOne("list_fbip", e.run_list_fbip, 200n, 500500n + 200n * 1000n, 5, mem);
    }
    if (typeof e.run_cyclic_ones === "function") {
      benchOne("cyclic_ones", e.run_cyclic_ones, 10000n, 10000n, 5, mem);
    }
  }
});
