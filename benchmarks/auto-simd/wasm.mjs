// Compare Wasm builds of the auto-vectorized loops in one Node.js process.
//
// Usage: node --no-liftoff --no-wasm-tier-up wasm.mjs <base.wasm> <head.wasm> <scalar.wasm> <names>
//
// run.sh leaves the modules in <output directory>/{base,head}, and those for wasm32-wasip1 with
// "-wasip1" in their names. Needs Node.js 23.9 or later. judge.sh reads the table.
//
// Takes turns between the builds after every sample, so that a busy machine slows all of them alike,
// and prints a Markdown table of the least and the median time in ns per call. This is CPU time,
// or elapsed time where the kernel counts CPU time in steps too long for a sample. Writes each
// sample in ns to stderr. Fails when a vectorized loop returns another value than its scalar form.
// ROUNDS (default 60) is the number of samples of a build, SIZES the lengths, LOOPS the loops.
import { readFileSync } from "node:fs";

const [baseFile, headFile, scalarFile, namesFile] = process.argv.slice(2);
const files = { base: baseFile, head: headFile, scalar: scalarFile };
const builds = Object.keys(files);
const list = (value, or) => (value ?? or).split(/\s+/).filter(Boolean);
const sizes = list(process.env.SIZES, "1 2 3 5 7 16 23 24 32 64 1000 100000").map(Number);
const names = list(process.env.LOOPS, readFileSync(namesFile, "utf8"));
const rounds = Number(process.env.ROUNDS ?? 60);
const sampleNs = 1e6;

const load = (file) =>
  new WebAssembly.Instance(new WebAssembly.Module(readFileSync(file)), {}).exports;
const entry = (exports, name) => exports[name] ?? exports[`mimoid_${name}`];

const cpuNs = () => {
  const { user, system } = process.threadCpuUsage();
  return (user + system) * 1000;
};
const wallNs = () => Number(process.hrtime.bigint());
// Linux may count CPU time in timer ticks of 1 ms or more. A sample would then take 0 or 1 of them.
const stepNs = () => {
  const start = cpuNs();
  let now = start;
  while (now === start) now = cpuNs();
  return now - start;
};
const coarse = Math.min(...Array.from({ length: 10 }, stepNs)) > sampleNs / 20;
const now = coarse ? wallNs : cpuNs;
console.error("clock", coarse ? "elapsed" : "cpu");
const timed = (run, n, reps) => {
  const start = now();
  run(n, reps);
  return now() - start;
};
const median = (values) => values.toSorted((a, b) => a - b)[values.length >> 1];

let wrong = false;
console.log(
  "| loop | n | base | head | scalar | head / base | head / scalar | median head / base | median head / scalar | values |",
);
console.log("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |");
for (const size of sizes) {
  for (const name of names) {
    const n = BigInt(size);
    const samples = Object.fromEntries(builds.map((build) => [build, []]));
    const setups = Object.fromEntries(builds.map((build) => [build, []]));
    const values = {};
    const runs = {};
    const reps = {};
    for (const build of builds) {
      // A fresh instance keeps the memory of one loop from the next.
      runs[build] = entry(load(files[build]), name);
      values[build] = runs[build](n, 3n);
      let count = 1n;
      // With no repetition a call only fills its arrays.
      const least = (reps) =>
        Math.min(...Array.from({ length: 5 }, () => timed(runs[build], n, reps)));
      const setup = least(0n);
      // One slow sample must not end this early, or a sample would hardly hold any repetition.
      while (least(count) - setup < sampleNs) count *= 2n;
      reps[build] = count;
    }
    for (let round = 0; round < rounds; round++) {
      for (let turn = 0; turn < builds.length; turn++) {
        const build = builds[(round + turn) % builds.length];
        setups[build].push(timed(runs[build], n, 0n));
        samples[build].push(timed(runs[build], n, reps[build]));
      }
    }
    for (const build of builds) {
      console.error(name, size, build, reps[build], "setup", ...setups[build]);
      console.error(name, size, build, reps[build], "took", ...samples[build]);
    }
    let note = values.base === values.scalar ? "same" : "base is wrong";
    if (values.head !== values.scalar) {
      note = "HEAD IS WRONG";
      wrong = true;
    }
    const perCall = (pick) =>
      Object.fromEntries(
        builds.map((b) => [b, (pick(samples[b]) - pick(setups[b])) / Number(reps[b])]),
      );
    const least = perCall((all) => Math.min(...all));
    const middle = perCall(median);
    const cells = [
      ...builds.map((b) => least[b].toFixed(4)),
      (least.head / least.base).toFixed(3),
      (least.head / least.scalar).toFixed(3),
      (middle.head / middle.base).toFixed(3),
      (middle.head / middle.scalar).toFixed(3),
      note,
    ];
    console.log(`| ${name} | ${size} | ${cells.join(" | ")} |`);
  }
}
process.exitCode = wrong ? 1 : 0;
