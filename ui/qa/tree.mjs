/* The navigation tree on a workspace the size of a real one: 7 models, 20 entities, 206 metrics. Also the sample workspace. */
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { CHROME, DIST, F, chromium, tally } from './lib.mjs';
const size = process.argv[2] ?? '1280x800', [width, height] = size.split('x').map(Number), { ok, done } = tally(`tree ${size}`), SHOTS = process.env.QA_SHOTS;

/* name, business area, how many metrics. People Analytics has no area of its own, so it stands alone. */
const MODELS = [['Contoso Sales', 'Sales', 109], ['Store Performance', 'Sales', 24], ['Finance Reporting', 'Finance', 31], ['Budget and Forecast', 'Finance', 12], ['Supply Chain', 'Operations', 18], ['Service Desk', 'Operations', 0], ['People Analytics', '', 12]];
/* name, models that hold it (the first is its home), what it is a type of */
const ENTITIES = [['Customer', [0, 1, 2]], ['Enterprise Customer', [0], 'Customer'], ['Strategic Account', [0], 'Enterprise Customer'], ['Product', [0, 1, 4]], ['Date', [0, 1, 2, 3, 4, 5, 6]], ['Sales Order', [0]], ['Online Order', [0], 'Sales Order'], ['Promotion', [0]], ['Currency', [0, 2]],
  ['Store', [1, 0]], ['Store Visit', [1]], ['Invoice', [2]], ['Account', [2, 3]], ['Cost Centre', [2, 3, 6]], ['Budget Version', [3]], ['Supplier', [4]], ['Warehouse', [4]], ['Shipment', [4]], ['Employee', [6]], ['Contractor', [6], 'Employee']];
const HEAD = ['Net Sales', 'Gross Margin', 'Orders', 'Average Price', 'Returns', 'Units', 'Discount', 'Freight', 'Cost', 'Active Customers'], TAIL = ['', 'Year to Date', 'Last Year', 'Growth %', 'Rolling 12 Months', 'per Store', 'vs Budget', 'This Month', 'Last Month', 'Share of Total', 'Rank'];
const eid = (n) => `concept.${n.toLowerCase().replace(/ /g, '_')}`;
const metrics = MODELS.flatMap(([, , many], m) => Array.from({ length: many }, (_, i) => ({ id: `metric.${m}.${i}`, name: `${HEAD[(i + m) % 10]} ${TAIL[Math.floor(i / 10)]}`.trim(), synonyms: [], bindings: [{ modelId: `model-${m}`, table: 'Key Measures', measure: 'x', role: 'canonical' }], state: i % 10 === 2 ? 'certified' : i === 5 ? 'conflicted' : 'auto', locked: i === 2 })));
metrics.find((x) => x.id === 'metric.2.0').bindings.push({ modelId: 'model-3', table: 'Key Measures', measure: 'x' });
const snap = {
  etag: 'e1', version: 'v1', workspace: 'Live Workspace', conflicts: [], missingWords: [], checkpoints: [], ai: { mode: 'fabric_local' }, mcp: { tools: [] },
  ontology: {
    models: MODELS.map(([name, domain], i) => ({ modelId: `model-${i}`, name, domain, refreshGen: '2026-12-28T00:00:00Z' })), metrics,
    concepts: ENTITIES.map(([name, at, up], i) => ({ id: eid(name), name, synonyms: name === 'Customer' ? ['shopper'] : [], extends: up ? eid(up) : null, bindings: at.map((m) => ({ modelId: `model-${m}`, table: name })), state: i % 5 === 3 ? 'conflicted' : i % 2 ? 'auto' : 'certified' })),
    links: ['Customer', 'Product', 'Date', 'Store', 'Promotion'].map((n) => ({ id: `l.${n}`, conceptId: eid(n), fromConceptId: eid('Sales Order'), toConceptId: eid(n), predicate: 'relates_to', joinSafety: 'safe_treatas' })),
    rules: [{ id: 'r1', name: 'Tests', statement: 'Exclude test accounts.', scope: 'concept', targets: [eid('Customer')], severity: 'must' }],
  },
};
const server = createServer((req, res) => {
  const page = req.url.split('?')[0] === '/';
  res.writeHead(page || req.url === '/v1/app/snapshot' ? 200 : 404, { 'Content-Type': page ? 'text/html; charset=utf-8' : 'application/json', 'Content-Security-Policy': "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src data:" });
  res.end(page ? readFileSync(DIST, 'utf8') : req.url === '/v1/app/snapshot' ? JSON.stringify(snap) : '{}');
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const b = await chromium.launch({ executablePath: CHROME }), c = await b.newContext({ viewport: { width, height }, reducedMotion: 'reduce' }), p = await c.newPage(), errs = [];
p.setDefaultTimeout(6000); p.on('pageerror', (e) => errs.push(e.message)); p.on('console', (m) => m.type() === 'error' && !/status of 404/.test(m.text()) && errs.push(m.text()));
const shot = (n) => SHOTS && p.screenshot({ path: `${SHOTS}/tree-${n}-${size}.png` }), count = (s) => p.locator(s).count(), T = (s) => p.locator(s).first().innerText();
const area = (n) => `.ar:has(> h2 [data-v="a_${n}"])`, model = (i) => `.br:has(> h3 [data-v="m_model-${i}"])`, items = (s, type) => `${s} .it.${type}`, names = (s) => p.$$eval(s, (x) => x.map((y) => y.querySelector('.nm').firstChild.textContent));
const layout = async (name) => { const bad = await p.evaluate(() => {
  const out = [], d = document.documentElement, rail = document.querySelector('#rail'), R = rail.getBoundingClientRect(), tree = document.querySelector('.tree');
  if (d.scrollWidth > innerWidth || d.scrollHeight > innerHeight) out.push('page scrolls');
  for (const x of [rail, tree]) if (x.scrollWidth > x.clientWidth) out.push(`${x.className} scrolls sideways`);
  for (const x of rail.querySelectorAll('button,.tile,.n,.many,.dot,p,input')) { const r = x.getBoundingClientRect(); if (r.width && (r.right > R.right || r.left < R.left)) out.push(`outside ${x.textContent}`); }
  for (const x of rail.querySelectorAll('.nm')) if (x.getBoundingClientRect().width < 40) out.push(`squeezed ${x.textContent}`);
  for (const x of rail.querySelectorAll('.seg button')) if (x.scrollWidth > x.clientWidth) out.push(`clipped ${x.textContent}`);
  if (/[\u2013\u2014]/.test(rail.innerText)) out.push('long dash');
  return [...new Set(out)]; }); ok(!bad.length, `${name} layout`, bad); };
const inView = (sel) => p.evaluate((q) => { const t = document.querySelector('.tree').getBoundingClientRect(); return [...document.querySelectorAll(q)].some((x) => { const r = x.getBoundingClientRect(); return r.top >= t.top && r.bottom <= t.bottom; }); }, sel);

await p.goto(`http://127.0.0.1:${server.address().port}/`); await p.waitForSelector('#rail'); await p.waitForTimeout(150);
/* shape: shared on top, then area, model, entities and metrics */
ok(metrics.length === 206 && ENTITIES.length === 20, 'fixture size', metrics.length);
ok((await names('.ar > h2 .to')).join() === 'Sales,Finance,Operations,People Analytics', 'areas, and a lone model that is not nested in itself', await names('.ar > h2 .to'));
ok((await count('.br > h3 .tile.model')) === 6 && (await count('.ar.solo > h2 .tile.model')) === 1 && (await count('.ar > h2 .tile.area')) === 3, 'areas and models look different');
ok((await names(`${area('Sales')} > .br > h3 .to`)).join() === 'Contoso Sales,Store Performance', 'models sit in their area');
ok((await T(`${area('Sales')} > h2 .n`)) === '144', 'area count', await T(`${area('Sales')} > h2 .n`)); ok((await T(`${model(0)} > h3 .n`)) === '118', 'model count');
ok((await p.$$eval(`${model(0)} .gh`, (x) => x.map((y) => y.innerText.replace(/\s+/g, ' ')))).join() === 'Entities \u00b7 9,Metrics \u00b7 109', 'groups with counts');
const shared = await p.$$eval('.shd .it', (x) => x.map((y) => [y.querySelector('.nm').textContent, y.querySelector('.many').textContent].join(' ')));
ok(shared.length === 8 && shared.includes('Customer 3 models') && shared.includes('Date 7 models'), 'shared items on top with how many models', shared);
ok((await T(`${model(5)} .also`)) === 'Uses 1 shared item', 'a model that only uses shared items says so');
ok((await p.locator(`${model(0)} li.kid`).count()) === 3 && (await p.locator(`${model(0)} [data-v="${eid('Strategic Account')}"]`).evaluate((x) => parseInt(x.parentElement.style.paddingLeft))) === 28, 'subtypes sit under their entity');
/* one item, one look */
const look = (s) => p.locator(s).first().evaluate((x) => getComputedStyle(x).backgroundColor); ok(new Set([await look('.tile.term'), await look('.tile.metric'), await look('.tile.model'), await look('.many'), await look('.map .box.metric rect')]).size >= 4, 'each kind has its own colour');
ok((await count('.it .ok')) > 0 && (await count('.it .dot')) > 0, 'status cues'); await layout('start'); await shot('start');
/* long lists stay closed, then open a few at a time */
ok(!(await count(items(model(0), 'metric'))) && (await count(items('.solo', 'metric'))) === 12, 'long metric lists start closed, short ones open');
await p.click(`${model(0)} .grp.metric .gh`); ok((await count(items(model(0), 'metric'))) === 8, 'first few'); ok((await count(`${model(0)} .grp.metric .ok`)) === 8, 'certified ones first'); await layout('first few'); await shot('metrics');
ok((await T(`${model(0)} [data-act=all]`)) === 'Show all 109 metrics', 'says how many there are'); await p.click(`${model(0)} [data-act=all]`); ok((await count(items(model(0), 'metric'))) === 109, 'all of them'); await layout('all metrics');
await p.click(`${model(0)} [data-act=all]`); ok((await count(items(model(0), 'metric'))) === 8, 'fewer again');
/* open and close */
await p.click(`${area('Finance')} > h2 .tw`); ok(!(await count(`${area('Finance')} .br`)) && (await p.getAttribute(`${area('Finance')} > h2 .tw`, 'aria-expanded')) === 'false', 'an area closes'); await p.click(`${area('Finance')} > h2 .tw`); ok((await count(`${area('Finance')} .br`)) === 2, 'and opens');
/* areas and models open on the map */
await p.click('#rail [data-v="a_Finance"]'); ok((await T('#panel h2')) === 'Finance' && (await count('#rail [aria-current=true]')) === 1, 'area on the map'); await p.click('#rail [data-v="m_model-4"]'); ok((await T('#panel h2')) === 'Supply Chain', 'model on the map'); await layout('model selected');
/* picked elsewhere: its area, model and list open, and it scrolls into view */
await p.click(`${area('Sales')} > h2 .tw`); await p.fill('#q', 'Gross Margin Rank'); await p.waitForTimeout(60); await p.click('#drop .hit >> nth=0'); await p.waitForTimeout(100); const at = await p.locator('#rail .it[aria-current=true]').first().getAttribute('data-v');
ok(at.startsWith('metric.0.') && (await inView(`#rail [data-v="${at}"]`)), 'a hidden metric is revealed', at); ok((await count(items(model(0), 'metric'))) === 9, 'without opening all 109', await count(items(model(0), 'metric'))); await layout('revealed'); await shot('revealed');
/* filter */
await p.fill('#navq', 'margin'); ok((await names('.tree .it')).every((x) => x.includes('Margin')) && (await count('.tree .it')) === metrics.filter((x) => x.name.includes('Margin')).length + (await count('.shd .it')), 'filter shows every match, open', await count('.tree .it')); ok(await p.evaluate(() => document.querySelector('.tree').scrollTop === 0), 'results start at the top'); await layout('filter'); await shot('filter');
await p.fill('#navq', 'shopper'); ok((await names('.ar .it')).join() === 'Customer', 'finds other names'); await p.fill('#navq', 'operations'); ok((await names('.ar > h2 .to')).join() === 'Operations' && (await count(items('.ar', 'term'))) === 3, 'an area name shows what is in it');
await p.fill('#navq', 'zzz'); ok((await T('.also.none')).includes('Nothing here matches "zzz".'), 'no match'); await p.click('.also.none button'); ok((await p.inputValue('#navq')) === '' && (await count('.ar')) === 4, 'cleared');
await p.click('[data-kind=term]'); ok(!(await count('.tree .it.metric')) && (await count('.ar .it.term')) === 20, 'entities only', await count('.ar .it.term')); await layout('entities');
await p.click('[data-kind=metric]'); ok(!(await count('.tree .it.term')) && (await count(items(model(2), 'metric'))) === 8, 'metrics only, opened'); await layout('only metrics');
await p.click('[data-kind=shared]'); ok(!(await count('.ar')) && (await count('.shd .it')) === 8 && (await T('.shd small')) === 'Contoso Sales, Store Performance, Finance Reporting', 'shared only, naming the models', await T('.shd small')); ok(await p.$$eval('.shd small', (x) => x.every((y) => { const a = y.getBoundingClientRect(), z = y.closest('button').getBoundingClientRect(); return y.scrollHeight <= y.clientHeight + 1 && a.bottom <= z.bottom; })), 'model names are not cut off'); await layout('shared'); await shot('shared'); await p.click('[data-kind=all]');
/* what a person opened survives a trip to another tab */
await p.click(`${area('Finance')} > h2 .tw`); await p.click('#tabs button:has-text("Publish")'); await p.click('#tabs button:has-text("Map")'); ok(!(await count(`${area('Finance')} .br`)), 'stays closed after a visit to Publish');
/* preview: amber reaches closed parts of the tree */
await p.click(`#rail .ar [data-v="${eid('Sales Order')}"]`); await p.click(`${model(0)} .grp.metric .gh`); await p.click('#bar button:has-text("Preview")'); ok((await count(`${model(0)} .gh.amb`)) === 1 && (await count(`${model(0)} .it.amb`)) >= 1, 'amber on a closed list'); await layout('preview'); await shot('preview');

await p.goto(F); await p.waitForTimeout(200);
ok((await names('.ar > h2 .to')).join() === 'Finance,Sales,Operations' && (await names('.br > h3 .to')).join() === 'Finance Reporting,Sales Performance,Operations Supply', 'sample tree'); ok((await names('.shd .it')).join() === 'Customer,Enterprise Customer,Product', 'sample shared', await names('.shd .it')); await layout('sample'); await shot('sample');
ok(!errs.length, 'console and content policy', errs);
await b.close(); server.close(); done();
