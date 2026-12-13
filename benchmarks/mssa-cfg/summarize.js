const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const raw = process.argv[2] || path.join(__dirname, "raw");
const compilePairs = Number(process.argv[3] || 31);
const runtimePairs = Number(process.argv[4] || 21);
const modes = ["before", "after"];
function read(name) {
  return fs.readFileSync(path.join(raw, name), "utf8").trim();
}
function profile(name) {
  return JSON.parse(read(name));
}
function pct(before, after) {
  return (100 * (after / before - 1)).toFixed(1) + "%";
}
function quantile(xs, q) {
  const sorted = xs.slice().sort((a,b) => a - b);
  const i = q * (sorted.length - 1);
  const left = Math.floor(i);
  return sorted[left] + (sorted[Math.ceil(i)] - sorted[left]) * (i - left);
}
function summary(xs, digits) {
  return [0.5, 0.25, 0.75].map(q => quantile(xs,q).toFixed(digits));
}
function columns(pairs, digits) {
  const [before, after] = pairs;
  assert.equal(before.length, after.length);
  const deltas = after.map((value, i) => value - before[i]);
  const [b, a, d] = pairs.concat([deltas]).map(values => summary(values, digits));
  const view = ([m,l,h]) => m + " [" + l + ", " + h + "]";
  return [view(b), view(a), view(d), Number(b[0]) ? pct(Number(b[0]), Number(a[0])) : "–"].join(" | ");
}
console.log("IR AND SIZE");
for (const name of ["choose", "workloads", "cyclic_ones", "choose512"]) {
  for (const kind of ["wasm", "obj"]) {
    const summaries = modes.map(mode => {
      const p = profile(mode + "." + name + "." + kind + ".profile");
      const {ssa_blocks,ssa_insts,ssa_terms} = p.ir;
      const {total_bytes, wasm_code_body_bytes, native} = p.artifact;
      return [ssa_blocks, ssa_insts, ssa_terms, ssa_insts + ssa_terms, total_bytes,
        native ? native.text_bytes : wasm_code_body_bytes, native?.aarch64_metrics?.branch_insns];
    });
    console.log(name, kind, ...summaries.map(values => values.join("/")));
  }
}
console.log("COMPILATION μs");
for (const name of ["choose", "workloads", "choose512"]) {
  for (const kind of ["wasm","obj"]) {
    const samples = modes.map(mode => Array.from({length:compilePairs}, (_,i) =>
      profile("compile." + name + "." + kind + "." + (i + 1) + "." + mode).timings_us));
    for (const metric of ["total_us","backend_codegen_us"]) {
      console.log("|",name, "|", kind,"|", metric, "|", columns(samples.map(xs => xs.map(x => x[metric])), 1), "|");
    }
  }
}
console.log("RUNTIME");
for (const name of ["choose","workloads","cyclic_ones"]) {
  for (const kind of ["wasm","obj"]) {
    const samples = modes.map(mode => Array.from({length:runtimePairs}, (_,i) =>
      Object.fromEntries(read("run."+name+"."+kind+"."+(i+1)+"."+mode).split("\n").map(line => {
        const [,task,result,unit,time]=line.match(/^(?:WASM|NATIVE)\s+(\S+)\s+result=(\d+) (ns|ms)=([\d.]+)/);
        return [task, {result,unit,time:Number(time)}];
      }))));
    for (const task of Object.keys(samples[0][0])) {
      const sample = samples[0][0][task];
      for (const mode of samples)
        for (const run of mode)
          assert.equal(run[task].result,sample.result);
      console.log("|",task,"|",kind,"|",sample.unit,"|",columns(samples.map(xs => xs.map(x => x[task].time)), sample.unit === "ns" ? 3 : 4),"|");
    }
  }
}
