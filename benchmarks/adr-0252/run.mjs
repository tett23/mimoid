// Runs the entry of a Wasm executable of mimoid once. Prints a JSON array: megabytes of linear
// memory, milliseconds, the result or the message of the trap, and the output of the program.
import fs from 'node:fs';
let memory;
let out = '';
const text = (x) => {
  const p = Number(x & 0xffffffffn);
  const n = new DataView(memory.buffer).getUint32(p + 8, true);
  return Buffer.from(new Uint8Array(memory.buffer, p + 16, n)).toString();
};
const known = {
  rt_putstr: (s) => { out += text(s); return 0n; },
  rt_hput_bytes: (_fd, b, n) => {
    const p = Number(b & 0xffffffffn);
    out += Buffer.from(new Uint8Array(memory.buffer, p + 16, Number(n))).toString();
    return 0n;
  },
};
const host = new Proxy(known, { get: (t, k) => t[k] ?? (() => { throw new Error(`host ${String(k)}`); }) });
const imports = new Proxy({}, { get: () => host });
const module = await WebAssembly.compile(fs.readFileSync(process.argv[2]));
const { exports } = await WebAssembly.instantiate(module, imports);
memory = exports.memory;
const entry = exports.mimoid_entry ?? exports._start ?? exports.main;
const start = process.hrtime.bigint();
let result;
try { result = String(entry()); } catch (e) { result = `trap: ${e.message.slice(0, 80)}`; }
const ms = Number(process.hrtime.bigint() - start) / 1e6;
console.log(JSON.stringify([memory.buffer.byteLength / 1e6, ms, result, out]));
