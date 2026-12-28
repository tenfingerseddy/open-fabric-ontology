/* npm test: every check at every screen size, a few at a time. Build first. */
import { spawn } from 'node:child_process';
import { availableParallelism } from 'node:os';
import { fileURLToPath } from 'node:url';
const at = (f) => fileURLToPath(new URL(f, import.meta.url));
const jobs = [];
for (const size of ['1200x720', '1280x800', '1440x900']) for (const part of [['flow'], ['map', '1'], ['map', '2']]) jobs.push([at('sample.mjs'), size, ...part]);
for (const size of ['1200x720', '1280x800', '1440x900']) jobs.push([at('live.mjs'), 'ai', size], [at('tree.mjs'), size]);
jobs.push([at('live.mjs'), 'small'], [at('live.mjs'), 'big'], [at('static.mjs')]);
const next = () => { const j = jobs.shift(); return j && new Promise((r) => spawn(process.execPath, j, { stdio: 'inherit' }).on('close', (c) => { if (c) process.exitCode = 1; r(next()); })); };
await Promise.all(Array.from({ length: Math.max(2, Math.min(6, availableParallelism() - 2)) }, next));
