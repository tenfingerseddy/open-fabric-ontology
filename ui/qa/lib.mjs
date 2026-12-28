import { existsSync, readdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
export { chromium } from 'playwright-core';

export const DIST = fileURLToPath(new URL('../bundle/index.html', import.meta.url));
export const F = `${pathToFileURL(DIST).href}?demo=1`;
/** CHROME_PATH, or the newest headless browser Playwright already downloaded. */
export const CHROME = process.env.CHROME_PATH ?? (() => {
  const root = join(homedir(), '.cache/ms-playwright');
  const found = (existsSync(root) ? readdirSync(root) : []).filter((d) => d.startsWith('chromium_headless_shell-')).sort().map((d) => join(root, d, 'chrome-headless-shell-linux64/chrome-headless-shell')).filter(existsSync);
  return found.at(-1);
})();
export function tally(name) {
  let pass = 0, fail = 0;
  return {
    ok(good, what, detail = '') { if (good) pass++; else { fail++; console.log('FAIL', what, JSON.stringify(detail)); } },
    done() { console.log(`${name}: ${pass} passed, ${fail} failed`); if (fail) process.exitCode = 1; },
  };
}
