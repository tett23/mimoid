// Runs a wasm32-unknown-unknown module of a Koka program: node run.mjs <module>
import fs from 'node:fs';
let memory = null;
const golem_host = {
  rt_putstr(s) {
    const p = Number(s & 0xffffffffn);
    const len = new DataView(memory.buffer).getUint32(p + 8, true);
    process.stdout.write(new Uint8Array(memory.buffer, p + 16, len).slice());
    return 0n;
  },
};
const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));
for (const { name } of WebAssembly.Module.imports(module)) golem_host[name] ??= () => 0n;
const instance = new WebAssembly.Instance(module, { golem_host });
memory = instance.exports.memory;
const start = process.cpuUsage().user;
instance.exports.mimoid_entry();
console.log(`user_ms ${((process.cpuUsage().user - start) / 1000).toFixed(1)} memory ${memory.buffer.byteLength}`);
