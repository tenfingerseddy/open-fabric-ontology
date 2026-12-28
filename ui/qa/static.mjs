/* Checks on the source and the built file: size, one file only, no outside links, no eval, plain copy. */
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';
import { DIST, tally } from './lib.mjs';
const { ok, done } = tally('static');
const root = fileURLToPath(new URL('..', import.meta.url)), dist = readFileSync(DIST, 'utf8'), gz = gzipSync(dist).length;
ok(gz <= 125 * 1024, 'size', gz);
ok(!/<script[^>]+src=|<link[^>]+href=|@import|url\(\s*["']?https?:/i.test(dist), 'one self-contained file');
ok(!/\beval\(|new Function\(|WebAssembly/.test(dist), 'no eval or wasm');
const src = readdirSync(root + 'src', { recursive: true }).filter((f) => /\.(tsx?|css)$/.test(f));
for (const [name, text] of [['dist', dist], ...src.map((f) => [f, readFileSync(`${root}src/${f}`, 'utf8')])]) {
  ok(!/[\u2013\u2014]/.test(text) && !/\\u201[34]/.test(text), `${name}: long dash`);
  ok(!/az[u]re|found[r]y/i.test(text), `${name}: outside AI vendor`);
}
console.log(`dist/index.html is ${(gz / 1024).toFixed(1)} KB gzipped`);
done();
