import { Worker } from 'node:worker_threads';
const w = new Worker(new URL('./run.mjs', import.meta.url), { argv: process.argv.slice(2), resourceLimits: { stackSizeMb: 1024 } });
w.on('error', (e) => { console.log('! worker', String(e)); });
