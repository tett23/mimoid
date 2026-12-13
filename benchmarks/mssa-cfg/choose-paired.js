const {readFileSync} = require("node:fs");
const {performance} = require("node:perf_hooks");
const {join} = require("node:path");
function load(mode) {
  const file = join(process.argv[2] || join(__dirname, "raw"), mode + ".choose.wasm");
  return new WebAssembly.Instance(new WebAssembly.Module(readFileSync(file))).exports.choose;
}
const funcs = {before: load("before"), after: load("after")};
function measure(func, calls) {
  let sum = 0;
  const start = performance.now();
  for (let i = 0; i < calls; i++) {
    sum += Number(func(i & 1 ? 1n : 0n));
  }
  const ns = (performance.now() - start) * 1e6 / calls;
  if (sum !== calls * 8.5) throw new Error("unexpected choose results");
  return ns;
}
for (const func of Object.values(funcs)) measure(func, 2000000);
const samples = [];
for (let i = 0; i < 41; i++) {
  const pair = {};
  const order = i % 2 ? ["after", "before"] : ["before", "after"];
  for (const mode of order) pair[mode] = measure(funcs[mode], 200000);
  samples.push(pair);
}
function stats(values) {
  const sorted = values.toSorted((a,b) => a-b);
  return [10,20,30].map(i => sorted[i].toFixed(3));
}
console.log(JSON.stringify({
  before: stats(samples.map(x => x.before)),
  after: stats(samples.map(x => x.after)),
  difference: stats(samples.map(x => x.after - x.before)),
  samples,
}, null, 2));
