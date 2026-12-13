const {readFileSync} = require("node:fs");
const {performance} = require("node:perf_hooks");
const {exports: {choose}} = new WebAssembly.Instance(
  new WebAssembly.Module(readFileSync(process.argv[2]))
);
function sample(count) {
  let sum = 0;
  for (let i = 0; i < count; i++) {
    sum += Number(choose(i & 1 ? 1n : 0n));
  }
  if (sum !== count * 8.5) throw new Error("unexpected sum " + sum);
  return sum;
}
if (choose(0n) !== 7n || choose(5n) !== 14n) throw new Error("unexpected result");
sample(1000000);
const runs = 5000000;
const start = performance.now();
const sum = sample(runs);
const ns = (performance.now() - start) * 1e6 / runs;
console.log(`WASM choose result=${sum} ns=${ns.toFixed(3)}`);
