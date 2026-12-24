// Runs a WebAssembly module compiled from Haskell (ADR 0237 A3): node run.mjs <module.wasm>
import fs from "node:fs";

let memory;
const text = (tagged) => {
  const at = Number(tagged & 0xffffffffn);
  const size = new DataView(memory.buffer).getUint32(at + 8, true);
  return new TextDecoder().decode(new Uint8Array(memory.buffer, at + 16, size));
};
const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));
const imports = {};
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
  imports[from] ??= {};
  imports[from][name] = (value) => {
    if (name === "rt_putstr") process.stdout.write(text(value));
    return 0n;
  };
}
const { exports } = new WebAssembly.Instance(module, imports);
memory = exports.memory;
exports.mimoid_entry();
