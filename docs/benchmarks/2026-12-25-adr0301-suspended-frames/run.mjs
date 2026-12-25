import fs from 'node:fs';
const mod = new WebAssembly.Module(fs.readFileSync(process.argv[2]));
const dec = new TextDecoder(); let mem;
const s = (p) => { p = Number(p & 0xffffffffn); if (!p) return ''; const d = new DataView(mem.buffer); return dec.decode(new Uint8Array(mem.buffer, p + 16, d.getUint32(p + 8, true))); };
const known = {
  rt_putstr(p) { fs.writeSync(1, s(p)); return 0n; },
  rt_hput_bytes(f, b, l) { f = Number(f); const p = Number(b & 0xffffffffn), n = Number(l); if (n > 0) fs.writeSync(f, new Uint8Array(mem.buffer, p + 16, n)); return 0n; },
};
const imports = {};
for (const i of WebAssembly.Module.imports(mod)) { (imports[i.module] ??= {})[i.name] = known[i.name] ?? (() => { throw new Error('import ' + i.name); }); }
const { exports: e } = new WebAssembly.Instance(mod, imports);
mem = e.memory;
const t = performance.now();
try { const r = e.mimoid_entry(); console.log('=', String(r)); } catch (x) { console.log('!', String(x), String(x.stack).split('\n').slice(1, 6).join('|')); }
const extra = e.__mimoid_suspended_frames ? ` frames ${e.__mimoid_suspended_frames()} bytes ${e.__mimoid_suspended_bytes()}` : '';
console.error(`${(performance.now() - t).toFixed(0)} ms heap ${e.__mimoid_heap_in_use?.()} mem ${mem.buffer.byteLength}${extra}`);
