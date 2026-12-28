/* Runs the app against a small stand-in for the real service, under a strict content policy. */
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { CHROME, DIST, chromium, tally } from './lib.mjs';
const part = process.argv[2] ?? 'small', size = process.argv[3] ?? '1280x800', [width, height] = size.split('x').map(Number), { ok, done } = tally(`live ${part}${process.argv[3] ? ` ${size}` : ''}`), SHOTS = process.env.QA_SHOTS;

const models = (n) => Array.from({ length: n }, (_, i) => ({ modelId: `model-${i}`, workspaceId: 'ws', workspaceName: 'Live Workspace', name: `Model ${i} Reporting`, domain: 'Live Workspace', status: 'promoted', refreshGen: '2026-12-28T00:00:00Z', schemaHash: 'x' }));
const metric = (id, name, model, more = {}) => ({ id, name, synonyms: [], safety: { additivity: 'additive', blockedOps: [], detectedBy: 'dax_ast' }, bindings: [{ modelId: `model-${model}`, table: 'Sales', measure: name, role: 'canonical', daxHash: `${id}` }], state: 'auto', provenance: {}, ...more });
const base = (ontology, more = {}) => ({ etag: 'e1', version: 'v1', source: 'onelake', sourcePath: 'onelake://Live/Corp.Lakehouse/Files/ontology/v1', workspace: 'Live Workspace', ontology, conflicts: [], missingWords: [], checkpoints: [], ai: { mode: 'fabric_local', udfConfigured: false, notebookConfigured: false }, mcp: { httpEndpoint: 'http://127.0.0.1:8787/mcp', tools: [] }, ...more });
const SMALL = () => base({
  namespaces: [{ id: 'ns.fin', name: 'Finance', ownerTeam: 'Finance Team' }, { id: 'ns.sales', name: 'Sales' }], models: models(2),
  concepts: [
    { id: 'c.cust', name: 'Customer', namespace: 'ns.sales', description: 'Someone who buys.', synonyms: ['client'], bindings: [{ modelId: 'model-0', table: 'Sales' }], state: 'certified' },
    { id: 'c.ent', name: 'Enterprise Customer', namespace: 'ns.fin', extends: 'c.cust', description: 'A large customer.', synonyms: [], bindings: [], state: 'certified' },
    { id: 'c.prod', name: 'Product', namespace: 'ns.sales', synonyms: [], bindings: [{ modelId: 'model-1', table: 'Product' }], state: 'auto' },
  ],
  metrics: [metric('m.ns1', 'Net Sales', 0, { ownerTeam: 'Finance', state: 'certified', unit: 'AUD', description: 'After discounts.' }), metric('m.ns2', 'Net Sales', 1, { ownerTeam: 'Sales', unit: 'AUD' }), metric('m.gm', 'Gross Margin', 0, { locked: true, state: 'certified' }), metric('m.drift', 'Orders', 0, { state: 'conflicted' })],
  links: [{ id: 'l1', conceptId: 'c.cust', fromConceptId: 'c.cust', toConceptId: 'c.prod', predicate: 'placed_by', inversePredicate: 'places', joinSafety: 'safe_treatas' }],
  rules: [{ id: 'r.ent', name: 'Enterprise threshold', statement: 'Annual revenue is at least A$250,000.', namespace: 'ns.fin', scope: 'concept', targets: ['c.ent'], severity: 'must', state: 'certified' }],
}, {
  conflicts: [{ id: 'conflict.net_sales', kind: 'duplicate_metric', title: 'Two teams', leftId: 'm.ns1', rightId: 'm.ns2', summary: '' }, { id: 'conflict.orders', kind: 'formula_drift', title: 'Orders', leftId: 'm.drift', rightId: 'm.drift', summary: '' }],
  missingWords: [{ term: 'takings', count: 7, suggestedTargetId: 'm.ns1', suggestedTargetName: 'Net Sales', suggestedTargetKind: 'metric' }],
  checkpoints: [{ name: 'q4-close', version: 'v1', createdAt: '2026-12-22T07:40:00Z', creator: 'A Steward', description: 'Signed off.' }, { name: 'older', version: 'v0', createdAt: '2026-11-22T07:40:00Z' }],
});
const BIG = () => base({ models: models(7), concepts: [], links: [], metrics: Array.from({ length: 206 }, (_, i) => metric(`m.${i}`, i % 9 ? `Metric number ${i}` : `A_very_long_measure_name_without_any_spaces_${i}`, i % 7)) });

/* A Contoso-like star: every measure sits in the display-only table Key Measures, and Sales is the only fact. */
const DIMS = ['Customer', 'Product', 'Store', 'Date', 'Currency', 'Promotion'];
const KEYS = ['Total Cost', 'Margin', 'Orders', 'Customers', 'Average Price', 'Sales Amount', 'Sales Quantity', 'Margin %', 'Returns', 'Discount'];
const inKeys = (m) => ({ ...m, bindings: m.bindings.map((b) => ({ ...b, table: 'Key Measures' })) });
const STAR = (ai) => base({
  models: models(2).map((m, i) => ({ ...m, name: ['Contoso Sales', 'Finance Plan'][i] })),
  concepts: [...DIMS, 'Sales'].map((n) => ({ id: `concept.${n.toLowerCase()}`, name: n, synonyms: [], bindings: [{ modelId: 'model-0', table: n }], state: 'auto' })),
  metrics: [...KEYS.map((n) => inKeys(metric(`metric.${n.toLowerCase().replace(/\W+/g, '_')}`, n, 0))), inKeys(metric('metric.budget', 'Budget', 1)), inKeys(metric('metric.sales_plan', 'Sales Amount', 1))],
  links: DIMS.map((n) => ({ id: `link.${n}`, conceptId: 'concept.sales', fromConceptId: 'concept.sales', toConceptId: `concept.${n.toLowerCase()}`, predicate: n === 'Customer' ? 'sold_to' : 'relates_to', joinSafety: 'safe_treatas' })),
}, { ai, conflicts: [{ id: 'conflict.sales', kind: 'duplicate_metric', title: 'Two teams', leftId: 'metric.sales_amount', rightId: 'metric.sales_plan' }] });
const AI_ON = { mode: 'fabric_local', udfConfigured: true, notebookConfigured: true, externalMcpTools: 7, capabilities: { semanticSearch: true, piiCheck: true, executiveBriefs: true, sayItSeeIt: true } };
let brief = {}, searchDelay = 0, suggest = {}, aiDown = false;

let snap, calls = [], publishCode = 200, planDelay = 0, plans = 0;
const send = (res, code, body, type = 'application/json') => { res.writeHead(code, { 'Content-Type': type, 'Content-Security-Policy': "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src data:" }); res.end(typeof body === 'string' ? body : JSON.stringify(body)); };
const server = createServer(async (req, res) => {
  let raw = ''; for await (const c of req) raw += c;
  const url = req.url.split('?')[0], body = raw ? JSON.parse(raw) : null;
  if (url === '/') return send(res, 200, readFileSync(DIST, 'utf8'), 'text/html; charset=utf-8');
  if (url === '/favicon.ico') return send(res, 204, '');
  calls.push([url, body]);
  if (url === '/v1/app/snapshot') return snap ? send(res, 200, snap) : send(res, 500, { error: 'internal', message: 'Storage is not reachable.' });
  if (url === '/v1/ontology/plan-draft') {
    await new Promise((r) => setTimeout(r, planDelay)); plans++;
    if (body.base_etag !== snap.etag) return send(res, 412, { error: 'conflict', message: 'Someone published a newer version', current_etag: snap.etag });
    const locked = body.patches.some((p) => p.id === 'm.gm');
    return send(res, 200, { ok: true, base_etag: snap.etag, candidate_sha256: `c${plans}`.padEnd(64, '0'), plan_sha256: `d${plans}`.padEnd(64, '0'), validation: { ok: true, errors: [], warnings: [] }, plan: { risk_score: 30, breaking_changes: [], locked_violations: locked ? ['x'] : [] }, affected_ids: ['m.ns1', 'm.gm', 'c.ent', 'rule.unknown'], affected_models: ['model-0'], protected_hits: ['m.gm'], plain_summary: 'Affects 2 official metrics in 1 model. 1 is protected.' });
  }
  if (url === '/v1/ontology/publish-draft') {
    if (publishCode !== 200) return send(res, publishCode, { error: 'conflict', message: publishCode === 412 ? 'Someone published a newer version' : 'nope' });
    snap = { ...snap, etag: 'e9', version: 'v9', missingWords: [], checkpoints: [{ name: body.checkpoint_name, version: 'v9', createdAt: '2026-12-28T00:00:00Z' }, ...snap.checkpoints] };
    return send(res, 200, { ok: true, etag: 'e9', version: 'v9' });
  }
  if (url === '/v1/app/restore') { snap = { ...snap, etag: 'e10', version: 'v0' }; return send(res, 200, { ok: true, restored_from: body.checkpoint_name, etag: 'e10' }); }
  const fig = (id, value) => ({ ok: true, metric_id: id, value, formatted: value.toLocaleString('en-US'), model_name: 'Model 0 Reporting', measure: 'Net Sales', checked_at: '2026-12-28T01:00:00Z' });
  if (url === '/v1/app/live-figure') { if (body.metric_id === 'm.drift') return send(res, 400, { error: 'bad_request', message: 'The model is paused.' }); await new Promise((r) => setTimeout(r, 400)); return send(res, 200, fig(body.metric_id, 14820000)); }
  if (url === '/v1/app/compare-live') return send(res, 200, { ok: true, left: fig('m.ns1', 100), right: fig('m.ns2', 130), note: 'Checked under your access.' });
  if (url === '/v1/app/missing-word') { snap.missingWords.push({ term: body.term, count: 1 }); return send(res, 200, { ok: true, term: body.term, count: 1, missingWords: snap.missingWords }); }
  if (url === '/v1/app/graph-path') return send(res, 200, body.to === 'c.ent' ? { found: false, hops: 0, nodes: [], edges: [] } : { found: true, hops: 1, nodes: [{ id: 'c.cust', name: 'Customer' }, { id: 'c.prod', name: 'Product' }], edges: [{ from: 'c.cust', to: 'c.prod', predicate: 'placed_by', inverse_predicate: 'places', can_filter_cross_model: true }] });
  if (url.startsWith('/v1/app/ai/') && aiDown) return send(res, 404, { error: 'not_found' });
  if (url === '/v1/app/ai/search') { await new Promise((r) => setTimeout(r, searchDelay)); return send(res, 200, { ok: true, source: 'fabric_udf', matches: [{ id: 'metric.sales_amount', kind: 'metric', name: 'Sales Amount', score: 0.89, reason: 'Related meaning' }, { id: 'metric.unknown', score: 0.5 }, { id: 'concept.sales', score: 0.4 }] }); }
  if (url === '/v1/app/ai/brief') return send(res, 200, { ok: true, source: 'template', suggested: false, audited: false, queued: false, text: 'BRIEF TEXT', plan_sha256: body.plan_sha256 ?? null, ...brief });
  if (url === '/v1/app/ai/suggest-draft') return send(res, suggest.code ?? 200, suggest.body);
  if (url === '/v1/app/ai/pii-check') { const findings = body.texts.flatMap((t) => (t.text.match(/\S+@\S+\w/g) ?? []).map((snippet) => ({ label: t.label, kind: 'email', snippet, suggestion: 'Remove personal email before saving to shared OneLake.' }))); return send(res, 200, { ok: true, source: 'fabric_udf', clean: !findings.length, findings }); }
  if (url === '/v1/app/export') return send(res, 200, '@prefix owl: <x> . # real file', 'text/turtle');
  send(res, 404, { error: 'not_found' });
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const URL0 = `http://127.0.0.1:${server.address().port}/`, b = await chromium.launch({ executablePath: CHROME });
const c = await b.newContext({ viewport: { width, height }, reducedMotion: 'reduce' }), p = await c.newPage(), errs = [];
p.setDefaultTimeout(6000);
p.on('pageerror', (e) => errs.push(e.message)); p.on('console', (m) => m.type() === 'error' && !/status of 4\d\d|status of 500/.test(m.text()) && errs.push(m.text()));
const T = (s) => p.locator(s).innerText(), tab = (n) => p.click(`#tabs button:has-text("${n}")`), seen = (u) => calls.filter((x) => x[0].endsWith(u)), wait = (ms) => p.waitForTimeout(ms), shot = (n) => SHOTS && p.screenshot({ path: `${SHOTS}/live-${n}${part === 'ai' ? `-${size}` : ''}.png` });
const open = async (next) => { snap = next; calls = []; await p.goto(URL0); await p.waitForSelector('#tabs, .start .btn'); await wait(150); };

if (part === 'small') {
  await open(SMALL());
  ok(calls.length === 1 && calls[0][0] === '/v1/app/snapshot', 'open makes exactly one call', calls.map((x) => x[0]));
  ok((await T('#tabs')).replace(/\s+/g, ' ') === 'Map To decide (3) Publish (0)', 'tabs', await T('#tabs')); await shot('map');
  ok((await T('#panel h2')) === 'Customer', 'starts on the best linked term'); ok(/is placed by/.test(await p.locator('#links').textContent()), 'plain verbs');
  /* threshold edit -> one debounced plan with the right patches */
  await p.click('#rail [data-v="c.ent"]'); await p.click('#sent [data-slot=val]'); await p.keyboard.press('End'); await p.keyboard.type('0'); await wait(600);
  ok(seen('plan-draft').length === 1, 'typing sends one plan', seen('plan-draft').length);
  const rule = seen('plan-draft')[0][1].patches[0]; ok(rule.op === 'upsert_rule' && rule.rule.statement === 'Annual revenue is at least A$2,500,000.' && !rule.rule.provenance && rule.rule.targets[0] === 'c.ent', 'rule patch', rule);
  ok((await T('#rip')) === 'What will change: Affects 2 official metrics in 1 model. 1 is protected.', 'server summary', await T('#rip')); ok((await p.locator('#boxes .amb.metric').count()) === 2, 'server ids turn amber'); ok((await T('#brief')).includes('30 / 100'), 'risk'); await shot('ripple');
  await p.selectOption('#sent [data-slot=parent]', 'c.prod'); await p.fill('#sent [data-slot=desc]', 'Big accounts.'); await wait(600);
  const up = seen('plan-draft').at(-1)[1].patches; ok(up[0].op === 'update_concept' && up[0].extends === 'c.prod' && up[0].description === 'Big accounts.' && !('state' in up[0]), 'concept patch sends only edits', up);
  /* the service words a threshold its own way, with a new id: it must move the rule that is there, not add a second one */
  await p.click('#dft button'); suggest = { body: { ok: true, source: 'deterministic', unmatched: [], patches: [{ op: 'update_concept', id: 'c.ent', name: null, namespace: null, extends: 'c.cust', description: null, synonyms: null, state: null, locked: null }, { op: 'upsert_rule', rule: { id: 'rule.enterprise_customer_annual_revenue', name: 'Enterprise Customer Annual revenue', statement: 'Enterprise Customer where Annual revenue is over A$300,000.', namespace: 'ns.fin', scope: 'concept', targets: ['c.ent', 'm.ns1'], severity: 'must', tags: ['threshold'], state: 'certified', locked: null } }] } };
  await p.fill('#say input', 'Enterprise Customer is a type of Customer where Annual revenue is over A$300,000.'); await p.click('#say button'); await wait(700); const one = seen('plan-draft').at(-1)[1].patches; ok(one.length === 1 && one[0].rule.id === 'r.ent' && one[0].rule.statement === 'Annual revenue is more than A$300,000.', 'one rule, moved', one); ok((await p.inputValue('#sent [data-slot=val]')) === 'A$300,000' && (await p.inputValue('#sent [data-slot=op]')) === 'more than', 'boxes follow');
  /* protected metric */
  await p.click('#rail [data-v="m.gm"]'); ok(await p.locator('#sent select').first().isDisabled(), 'protected is read only');
  /* live figure: on click only, dropped on navigation, errors shown */
  await p.click('#rail [data-v="m.ns1"]'); ok(!seen('live-figure').length, 'no figure before click'); await p.click('#live button'); await p.click('#rail [data-v="m.ns2"]'); await wait(600); await p.click('#rail [data-v="m.ns1"]'); ok((await T('#live')).includes('0 live queries on open'), 'left the page, figure dropped');
  await p.click('#live button'); await wait(650); ok((await T('#live')).includes('14,820,000'), 'figure', await T('#live')); await p.click('#rail [data-v="m.drift"]'); await p.click('#live button'); await wait(200); ok((await T('#live')).includes('The model is paused.'), 'figure error');
  /* path */
  await p.click('#bar button:has-text("Follow")'); await wait(200); ok((await T('#pathline')) === 'Customer -> is placed by -> Product', 'path', await T('#pathline')); await p.selectOption('#pb', 'c.ent'); await wait(200); ok((await T('#pathline')).startsWith('No path'), 'no path'); await p.click('#rib button:has-text("Close path")');
  /* AI is not set up: stays off, says so */
  ok((await p.getAttribute('#ai', 'aria-checked')) === 'false', 'AI off'); await p.click('#ai'); ok((await T('#aipop')).includes('Not set up yet.') && (await T('#aipop')).includes('--fabric-ai-udf') && (await T('#aipop')).includes('--fabric-ai-queue'), 'says how to set AI up'); await shot('ai-setup'); await p.keyboard.press('Escape'); ok(!(await p.locator('#aipop').count()) && (await p.getAttribute('#ai', 'aria-checked')) === 'false' && !seen('brief').length, 'closes, stays off, asks for no brief'); ok(!(await T('body')).includes('Suggested'), 'nothing labelled Suggested');
  /* decide */
  await tab('To decide'); await shot('decide'); await p.click('.ph >> nth=0'); ok(await p.locator('.cite').count() === 1, 'cite'); await p.click('[data-act=fig]'); await wait(200); ok((await T('.gov')).includes('Sales reads 30 higher.'), 'pair', await T('.gov'));
  await p.click('.foot button:has-text("Make Finance official")'); await p.click('.req button:has-text("Add synonym")'); await p.click('#drift button:has-text("Review"), .foot button:has-text("Confirm this")'); 
  await p.fill('#q', 'zzz'); await p.click('#drop button:has-text("Ask")'); await wait(200); ok(seen('missing-word')[0][1].term === 'zzz', 'missing word'); await p.keyboard.press('Escape');
  /* publish: receipt must match the ticks, 412 never overwrites */
  await tab('Publish'); await wait(700); const last = () => seen('plan-draft').at(-1)[1].patches; ok(last().every((x) => x.op === 'add_synonym' || x.op === 'update_concept' || x.op === 'upsert_rule'), 'only ticked changes in the receipt', last()); await shot('publish');
  ok(!(await p.locator('[data-tick="d_c.ent"]').isChecked()) && last().length === 1, 'edited definitions wait for a tick', last()); await p.locator('[data-tick="d_c.ent"]').check(); await p.locator('[data-tick^=c_]').first().check(); await p.fill('#ckn', 'q5'); await wait(700); const conflict = last().find((x) => x.op === 'resolve_conflict'); ok(conflict?.winner_id === 'm.ns1' && conflict.loser_id === 'm.ns2' && conflict.action === 'make_official', 'decision patch', conflict);
  await p.click('[data-act=tech]'); await wait(200); ok((await T('.tech')).includes(`d${plans}`), 'server receipt shown'); ok((await T('.tech pre')).includes('real file'), 'real turtle');
  publishCode = 412; await p.click('#pubb'); await wait(250); ok((await T('#newer')).includes('Someone published a newer version'), '412 banner'); ok(seen('publish-draft').length === 1, 'no silent retry'); await shot('newer');
  snap = { ...snap, etag: 'e2' }; await p.click('#newer button'); await wait(900); ok(!(await p.locator('#newer').count()) && !/Publish \(0\)/.test(await T('#tabs')), 'drafts survive the newer version', await T('#tabs')); ok(seen('plan-draft').at(-1)[1].base_etag === 'e2', 'checked again on the newer version');
  publishCode = 409; await p.fill('#ckn', 'q5'); const before = seen('plan-draft').length; await p.click('#pubb'); await wait(900); ok(seen('plan-draft').length > before, '409 checks again'); publishCode = 423; await p.click('#pubb'); await wait(250); ok((await T('#toast')).includes('protected'), '423 toast');
  publishCode = 200; await p.click('#pubb'); await wait(500); const sent = seen('publish-draft').at(-1)[1]; ok(sent.base_etag === 'e2' && sent.checkpoint_name === 'q5' && sent.plan_sha256 === `d${plans}`.padEnd(64, '0') && sent.force_locked === false, 'publish body', [sent, plans]); ok((await T('.hist li >> nth=0')).includes('In use'), 'new version in use');
  await p.click('.hist li:has-text("older") >> button:has-text("Restore")'); await p.click('button:has-text("Go back to this version")'); await wait(400); ok(seen('restore')[0][1].base_etag === 'e9' && (await T('.hist li.cur')).includes('older'), 'restore');
  /* a slow plan for an old draft must never be publishable */
  planDelay = 500; await tab('Map'); await p.click('#rail [data-v="c.prod"]'); await p.fill('#sent [data-slot=desc]', 'one'); await tab('Publish'); await p.fill('#ckn', 'late'); ok(await p.locator('#pubb').isDisabled(), 'waits for the receipt');
} else if (part === 'ai') {
  /* nothing may spill, overlap or scroll the page */
  const layout = async (name) => { await wait(120); const bad = await p.evaluate(() => {
    const out = [], d = document.documentElement, W = innerWidth, H = innerHeight, C = document.querySelector('#canvas')?.getBoundingClientRect(), L = document.querySelector('#legend')?.getBoundingClientRect();
    if (d.scrollWidth > W || d.scrollHeight > H) out.push('page scrolls');
    for (const el of document.querySelectorAll('button,select,input,.bdg,h1,h2,h3,.card,.rail,.panel .scr,.pop:not([hidden]),.drop:not([hidden]),.rest')) { const r = el.getBoundingClientRect(); if (r.width && (r.right > W + 0.5 || r.left < -0.5 || (el.matches('button,.bdg,.card,.panel .scr,.pop,.drop,.rest') && el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).display !== 'inline'))) out.push(`clipped ${el.tagName} ${el.textContent.slice(0, 30)}`); }
    const bx = C ? [...document.querySelectorAll('#boxes>g')].map((g) => [g, g.querySelector('rect').getBoundingClientRect()]) : [];
    for (const [g, r] of bx) { if (r.left < C.left || r.right > C.right || r.top < C.top || r.bottom > C.bottom || (L.width && r.bottom > L.top && r.left < L.right)) out.push(`outside ${g.textContent}`); for (const t of g.querySelectorAll('text')) if (t.getBoundingClientRect().right > r.right) out.push(`text ${t.textContent}`); for (const [o, q] of bx) if (o !== g && r.left < q.right && q.left < r.right && r.top < q.bottom && q.top < r.bottom) out.push(`overlap ${g.textContent}`); }
    if (/[\u2013\u2014]/.test(document.body.innerText)) out.push('long dash');
    return [...new Set(out)]; }); ok(!bad.length, `${name} layout`, bad); };
  const boxes = () => p.$$eval('#boxes>g', (g) => g.map((x) => x.getAttribute('aria-label')));
  /* Key Measures -> Sales */
  await open(STAR(AI_ON)); ok((await T('#panel h2')) === 'Sales', 'opens on the fact'); ok(calls.length === 1, 'still one call on open', calls.map((x) => x[0]));
  const b0 = await boxes(); ok(b0.some((x) => x.startsWith('Sales Amount')) && b0.some((x) => /^\+\d+ more/.test(x)) && b0.filter((x) => x.includes('Official metric')).length === 2 && b0.includes('Customer, Business term'), 'links, two measures and a pill', b0);
  ok(/is measured by/.test(await p.locator('#links').textContent()), 'measured by'); await layout('star'); await shot('star');
  for (let n = 0; n < 8 && /^\+/.test(await p.locator('#boxes .more').textContent()); n++) { await p.click('#boxes .more'); await layout(`star page ${n + 1}`); }
  ok(!(await boxes()).some((x) => x.startsWith('Budget')), 'a model without entities is left alone');
  await p.click('#rail [data-v="metric.margin"]'); ok((await boxes()).includes('Sales, Business term'), 'reads back from the measure', await boxes()); await p.click('#rail [data-v="concept.customer"]'); ok(!(await boxes()).some((x) => x.includes('Official metric')), 'dimensions get no loose measures');
  const two = STAR(AI_ON); two.ontology.links = []; await open(two); ok(!(await boxes()).some((x) => x.includes('Official metric')), 'no links, no guess', await boxes());
  /* Related meanings: after a pause, cancelled by the next key, never steals the highlight */
  await open(STAR(AI_ON)); searchDelay = 300; await p.click('#q'); await p.keyboard.type('takin', { delay: 40 }); ok(!seen('ai/search').length, 'waits for a pause'); await wait(330); ok(seen('ai/search').length === 1, 'one search', seen('ai/search')); await p.keyboard.type('gs'); await wait(150); ok(!(await p.locator('#related').count()), 'old answer dropped'); await wait(600);
  ok(seen('ai/search').at(-1)[1].query === 'takings' && seen('ai/search').at(-1)[1].limit === 6, 'query', seen('ai/search')); ok((await p.locator('#related .hit').count()) === 2 && /^Related meanings/.test(await T('#related')) && (await T('#drop')).includes("No match yet for 'takings'"), 'related below exact', await T('#drop'));
  ok(await p.evaluate(() => document.activeElement.id === 'q') && !(await p.locator('.hit.cur').count()), 'focus and highlight untouched'); await layout('related'); await shot('related');
  await p.keyboard.press('Enter'); ok((await T('#panel h2')) === 'Sales' && (await p.inputValue('#q')) === 'takings', 'Enter does not jump'); await p.keyboard.press('ArrowDown'); await p.keyboard.press('Enter'); ok((await T('#panel h2')) === 'Sales Amount', 'arrow then Enter opens it');
  let asked = seen('ai/search').length; await p.fill('#q', 'mar'); await wait(700); ok(seen('ai/search').length === asked + 1 && (await p.locator('.hit').first().getAttribute('class')).includes('cur'), 'exact match keeps the lead'); asked++; await p.fill('#q', 'sales'); await wait(700); ok(seen('ai/search').length === asked, 'enough exact matches, no search'); await p.keyboard.press('Escape');
  searchDelay = 0; await p.click('#ai'); await p.fill('#q', 'takings'); await wait(500); ok(seen('ai/search').length === asked && (await T('#related')).includes('Sales Amount'), 'switched off: answered in the page'); await p.keyboard.press('Escape'); await p.click('#ai');
  /* Describe a change: only on Enter or click, lands in the draft, then a reviewed plan */
  await p.click('#rail [data-v="concept.customer"]'); suggest = { body: { ok: true, source: 'deterministic', patches: [{ op: 'update_concept', id: 'concept.customer', state: 'certified', description: 'Someone who buys. Ask priya@contoso.com.' }, { op: 'upsert_rule', rule: { id: 'rule.test', name: 'Test accounts', statement: 'Exclude test accounts.', scope: 'concept', targets: ['concept.customer'], severity: 'must' } }], unmatched: ['make it blue'] } };
  await p.click('#say input'); await p.keyboard.type('Certify it. Exclude test accounts. Make it blue.'); await wait(500); ok(!seen('suggest-draft').length && !seen('plan-draft').length, 'typing asks nothing'); brief = { source: 'fabric_notebook', suggested: true, audited: true }; await p.keyboard.press('Enter'); await wait(700);
  const sd = seen('suggest-draft')[0][1]; ok(sd.base_etag === 'e1' && sd.target_id === 'concept.customer' && sd.prompt.startsWith('Certify it.'), 'request', sd);
  ok((await T('#said')).includes('Drafted from your wording') && (await T('#said')).includes('Not used: make it blue'), 'status', await T('#said')); ok((await p.inputValue('#sent [data-slot=state]')) === 'certified' && (await T('#panel .rules')).includes('Exclude test accounts.'), 'boxes and rule show the draft');
  const pd = seen('plan-draft').at(-1)[1].patches; ok(pd.length === 2 && pd[0].state === 'certified' && pd[1].rule.id === 'rule.test', 'exact patches reach the plan', pd); ok(!seen('publish-draft').length, 'never publishes');
  /* a brief is Suggested only when it was suggested and checked, for this plan */
  ok((await T('#brief')).startsWith('Suggested') && (await T('#brief')).includes('BRIEF TEXT'), 'checked brief', await T('#brief')); const br = seen('ai/brief')[0][1]; ok(br.kind === 'ripple' && br.plan_sha256.length === 64 && br.candidate_sha256.length === 64, 'brief request', br); await layout('ripple'); await shot('describe');
  for (const [name, answer, want] of [['queued', { queued: true }, 'Draft queued in Fabric Local AI; template shown now'], ['unchecked', { suggested: true, audited: false }, 'Changed:'], ['other plan', { suggested: true, audited: true, plan_sha256: 'f'.repeat(64) }, 'Changed:']]) { brief = answer; await p.fill('#sent [data-slot=desc]', `Someone who buys, ${name}. Ask priya@contoso.com.`); await wait(650); const t = await T('#brief'); ok(!t.includes('Suggested') && !t.includes('BRIEF TEXT') && t.includes(want) && t.includes('Changed:'), `${name} brief`, t); if (name === 'queued') { await layout('queued'); await shot('queued'); } }
  await p.click('#dft button'); ok(!(await p.locator('#rip').count()) && !(await T('#said')).trim() && !(await T('#panel')).includes('Exclude test accounts'), 'one click resets it all');
  suggest = { code: 412, body: { message: 'Someone published a newer version' } }; await p.fill('#say input', 'Certify it'); await p.click('#say button'); await wait(200); ok(await p.locator('#newer').count() === 1, 'newer version banner'); 
  await open(STAR(AI_ON)); aiDown = true; await p.click('#rail [data-v="concept.customer"]'); await p.fill('#say input', 'It is also called shopper. Mark it as certified.'); await p.click('#say button'); await wait(600); const old = seen('plan-draft').at(-1)?.[1].patches; ok(old?.some((x) => x.op === 'add_synonym' && x.synonym === 'shopper') && old.some((x) => x.state === 'certified'), 'older service: read in the page', old); aiDown = false;
  /* conflict card */
  brief = { suggested: true, audited: true, source: 'fabric_notebook' }; await tab('To decide'); await wait(200); const cb = seen('ai/brief').at(-1)[1]; ok(cb.kind === 'conflict' && cb.left_id === 'metric.sales_amount' && cb.right_id === 'metric.sales_plan', 'conflict request', cb); ok((await T('#why')).startsWith('Suggested') && (await T('#why')).includes('BRIEF TEXT'), 'conflict brief', await T('#why')); await layout('decide'); await shot('decide-suggested');
  await p.click('#ai'); ok(!(await T('#v-decide')).includes('Suggested') && (await T('#why')).includes('fields differ'), 'switched off: template'); await p.click('#ai');
  /* personal details */
  await tab('Publish'); await wait(600); ok((await T('#pii')).includes('No personal details found') && seen('pii-check').length === 1, 'clean', await T('#pii')); await layout('publish clean'); await shot('publish-clean');
  await p.fill('#cko', 'Ask priya@contoso.com for exceptions'); await wait(600); ok(/1 personal detail found[\s\S]*Version note[\s\S]*priya@contoso\.com[\s\S]*Remove/.test(await T('#pii')), 'note warned', await T('#pii')); await p.fill('#cko', '');
  await tab('Map'); await p.fill('#sent [data-slot=desc]', 'Someone who buys. Contact priya@contoso.com or 0412 345 678.'); await tab('Publish'); await wait(600); ok((await T('#pii')).includes('Customer meaning'), 'definition warned', await T('#pii')); await layout('publish warning'); await shot('publish-warning');
  aiDown = true; await p.fill('#ckn', 'q5'); await wait(600); ok(/2 personal details found[\s\S]*0412 345 678/.test(await T('#pii')), 'service down: checked in the page', await T('#pii')); aiDown = false; await p.click('#pii button'); ok((await T('#panel h2')) === 'Customer', 'fix goes to the item');
  /* nothing set up */
  await open(STAR({ mode: 'fabric_local', udfConfigured: false, notebookConfigured: false, capabilities: { semanticSearch: false, piiCheck: true, executiveBriefs: false, sayItSeeIt: true } })); await p.click('#ai'); await layout('ai setup'); await shot('ai-setup'); ok((await T('#aipop')).includes('--fabric-ai-udf'), 'how to set it up'); await p.keyboard.press('Escape');
  suggest = { body: { ok: true, source: 'deterministic', patches: [{ op: 'update_concept', id: 'concept.sales', state: 'certified' }], unmatched: [] } }; await p.fill('#say input', 'Certify it'); await p.click('#say button'); await wait(600); ok((await T('#said')).includes('Drafted') && !(await T('body')).includes('Suggested') && !seen('ai/brief').length, 'built-in helper works without AI');
} else {
  await open(BIG());
  ok((await T('.brand p')) === 'Live Workspace · 7 Semantic Models', 'title', await T('.brand p')); ok((await p.$$eval('#rail .gh .n', (x) => x.reduce((n, y) => n + parseInt(y.textContent.slice(2)), 0))) === 206, 'all metrics counted'); await shot('big');
  const spill = () => p.evaluate(() => { const C = document.querySelector('#canvas').getBoundingClientRect(), bx = [...document.querySelectorAll('#boxes>g')].map((g) => [g, g.querySelector('rect').getBoundingClientRect()]), out = []; for (const [g, r] of bx) { if (r.left < C.left || r.right > C.right || r.top < C.top || r.bottom > C.bottom) out.push('outside'); for (const t of g.querySelectorAll('text')) if (t.getBoundingClientRect().right > r.right) out.push('text ' + t.textContent); for (const [o, q] of bx) if (o !== g && r.left < q.right && q.left < r.right && r.top < q.bottom && q.top < r.bottom) out.push('overlap'); } return [...new Set(out)]; });
  ok(!(await spill()).length, 'metric map', await spill());
  await p.click('#boxes g.model'); await wait(100); ok(!(await spill()).length, 'model map', await spill()); let n = 0; while (n < 20 && /\+/.test(await p.locator('#boxes .more').textContent())) { await p.click('#boxes .more'); await wait(60); n++; const x = await spill(); ok(!x.length, `page ${n}`, x); } ok(n >= 2, 'pages through a long list', n); ok(await p.evaluate(() => { const r = document.querySelector('.panel .scr'); return r.scrollWidth <= r.clientWidth; }), 'long names stay in the panel'); await shot('model');
  await p.click('#boxes g.metric'); await p.click('#boxes g.area'); ok((await T('#panel h2')) === 'Model 0 Reporting' && !(await spill()).length, 'area map'); ok(await p.locator('#bar button:has-text("Follow")').isDisabled(), 'no terms, no path');
  await tab('To decide'); ok((await T('#v-decide')).includes('Nothing left to decide'), 'empty decide'); await shot('empty-decide'); await tab('Publish'); ok((await T('#v-publish')).includes('Nothing is waiting') && (await T('.hist')).includes('None yet'), 'empty publish');
  for (const [name, o] of [['no lists', {}], ['missing ontology', undefined]]) { await open(base(o, { conflicts: undefined, missingWords: undefined, checkpoints: undefined, ai: undefined, mcp: undefined })); ok((await T('body')).includes('No terms or metrics yet'), name); await tab('To decide'); await tab('Publish'); await tab('Map'); }
  await open(null); ok((await T('.start')).includes('Storage is not reachable.'), 'plain error page, no sample data passed off as real'); snap = BIG(); await p.click('.start button:has-text("Try again")'); await p.waitForSelector('#rail li'); ok(true, 'recovers');
}
ok(!errs.length, 'console and content policy', errs);
await b.close(); server.close(); done();
