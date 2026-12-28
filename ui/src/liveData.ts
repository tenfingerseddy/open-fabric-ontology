import { listOf, MORE, when } from './engine';
import type { Cell, Choice, Cite, Compare, Drafted, Edge, Item, OntMetric, OntRule, Ontology, Patch, Rule, ServedState, Slot, Snapshot, State, Status, Value, Version, World } from './types';

/* Turns any published ontology into the shape the three tabs draw. Every list may be missing or empty. */

const STATUS: Record<ServedState, Status> = { auto: 'auto', certified: 'ok', conflicted: 'rev' };
const STATE_NAMES: Record<string, string> = { certified: 'Certified', conflicted: 'Needs review', auto: 'Not certified yet' };
const RULE_WHEN: Record<string, string> = { must: 'Always', guidance: 'Usually', info: 'Good to know' };
const ADDING: Record<string, string> = {
  additive: 'Can be added up across any group', semi_additive_time: 'Do not add up over time', non_additive: 'Never add up. Work it out again from the totals',
};
/** "Annual revenue is at least A$250,000.", or the same after "Enterprise Customer where ". */
const THRESHOLD = /^(?:.+? where )?(.+?) (?:is )?(at least|more than|greater than|over|at most|less than|under) (.*\d.*?)\.?$/i;
const OP: Record<string, string> = { 'greater than': 'more than', over: 'more than', under: 'less than' };
const opOf = (t: string) => OP[t.toLowerCase()] ?? t.toLowerCase();
const PHRASES: Record<string, string> = {
  relates_to: 'relates to', related_to: 'relates to', bound_in: 'comes from', bound_to: 'comes from', extends: 'is a type of', specialized_by: 'has a type', linked_from: 'links back to', contained_in: 'is part of',
};
/** places -> places, placed_by -> is placed by */
export const verb = (p?: string | null, fallback = 'relates to') => {
  const raw = (p ?? '').trim();
  if (!raw) return fallback;
  if (PHRASES[raw]) return PHRASES[raw];
  const t = raw.replace(/^inverse_/, 'other side of ').replace(/_/g, ' ');
  return /^\w+ed by$/.test(t) ? `is ${t}` : t;
};
const INVERSE: Record<string, string> = { places: 'placed_by', contains: 'contained_in', supplies: 'supplied_by', filters: 'filtered_by', belongs_to: 'contains', measures: 'measured_by', owns: 'owned_by' };

export const ruleFor = (o: Ontology | undefined, id: string): { rule: OntRule; field: string; op: string; val: string } | null => {
  for (const rule of o?.rules ?? []) {
    const m = rule.scope === 'concept' && rule.targets?.[0] === id && !rule.targets.some((t) => t !== id && o?.concepts?.some((c) => c.id === t)) && !rule.locked ? THRESHOLD.exec(rule.statement.trim()) : null;
    if (m) return { rule, field: m[1], op: opOf(m[2]), val: m[3] };
  }
  return null;
};
const bindingOf = (m: OntMetric) => m.bindings?.find((b) => b.role === 'canonical') ?? m.bindings?.[0];

export function liveWorld(snap: Snapshot): World {
  const o = snap.ontology ?? {}, models = o.models ?? [], concepts = o.concepts ?? [], metrics = o.metrics ?? [], rules = o.rules ?? [];
  const spaces = new Map((o.namespaces ?? []).map((n) => [n.id, n])), modelName = Object.fromEntries(models.map((m) => [m.modelId, m.name]));
  const domains = new Set(models.map((m) => m.domain).filter(Boolean)), byModel = new Map(models.map((m) => [m.modelId, m]));

  /* Area: namespace first, then the owner team, then the model's own business area, then the model. */
  const modelArea = (id?: string | null) => {
    const m = id ? byModel.get(id) : undefined;
    return m ? (spaces.get(m.namespace ?? '')?.name ?? (domains.size > 1 && m.domain ? m.domain : m.name)) : undefined;
  };
  const items: Record<string, Item> = {}, areas: string[] = [];
  const addArea = (a: string) => { if (!areas.includes(a)) areas.push(a); return a; };
  const uniq = <T,>(a: T[]) => [...new Set(a)];

  const ownerSlot = (ns?: string | null): (string | Slot)[] =>
    spaces.size
      ? ['. Owned by', { key: 'owner', label: 'Owner', soft: true, value: ns ?? '', options: ns ? [...spaces.keys()] : ['', ...spaces.keys()], labels: { '': 'nobody yet', ...Object.fromEntries([...spaces].map(([k, v]) => [k, v.name])) } }]
      : [];
  const stateSlot = (s?: ServedState): Slot => ({ key: 'state', label: 'Status', value: s ?? 'auto', options: ['certified', 'conflicted', 'auto'], labels: STATE_NAMES });
  const rulesFor = (id: string, ns?: string | null, itemModels: string[] = []): Rule[] =>
    rules.filter((r) => r.targets?.includes(id) || r.scope === 'global' || (r.scope === 'namespace' && !!ns && (r.namespace === ns || r.targets?.includes(ns))) || (r.scope === 'model' && r.targets?.some((t) => itemModels.includes(t))))
      .map((r) => ({ when: RULE_WHEN[r.severity] ?? 'Usually', text: r.statement }));

  const ownRules = (id: string) => rules.filter((r) => r.targets?.includes(id)).length;

  const parentOf = new Map(concepts.map((c) => [c.id, c.extends ?? '']));
  const isUnder = (id: string, top: string) => {
    for (let p: string | undefined = id, n = 0; p && n < 50; p = parentOf.get(p), n++) if (p === top) return true;
    return false;
  };
  for (const c of concepts) {
    const ms = uniq((c.bindings ?? []).map((b) => b.modelId)), names = ms.map((m) => modelName[m]).filter(Boolean);
    const area = addArea(spaces.get(c.namespace ?? '')?.name ?? modelArea(ms[0]) ?? 'Shared terms'), team = spaces.get(c.namespace ?? '')?.ownerTeam;
    const hit = ruleFor(o, c.id);
    const parents = concepts.filter((x) => !isUnder(x.id, c.id));
    const sentence: (string | Slot)[] = [
      ...(parents.length ? ['is a type of', { key: 'parent', label: 'Type of', value: c.extends ?? '', options: ['', ...parents.map((x) => x.id)], labels: { '': 'nothing else', ...Object.fromEntries(parents.map((x) => [x.id, x.name])) } } as Slot] : []),
      ...(hit ? [parents.length ? 'where' : 'is anything where', { key: 'field', label: 'Rule is based on', value: hit.field, options: uniq([hit.field, ...metrics.map((m) => m.name)]).slice(0, 60) } as Slot, 'is',
        { key: 'op', label: 'Comparison', value: hit.op, options: ['at least', 'more than', 'at most', 'less than'] } as Slot, { key: 'val', label: 'Threshold', value: hit.val, input: /^\D*[\d,.]+\D*$/.test(hit.val) ? 'number' : 'text' } as Slot] : []),
      parents.length || hit ? '. It means' : 'means', { key: 'desc', label: 'Meaning', value: c.description ?? '', input: 'text' }, 'Status:', stateSlot(c.state), ...ownerSlot(c.namespace),
    ];
    items[c.id] = {
      id: c.id, name: c.name, type: 'term', area, status: STATUS[c.state ?? 'auto'], models: ms, desc: c.description || 'No meaning written yet. Add one below.', short: c.description || `From ${listOf(names) || 'this workspace'}.`,
      syn: c.synonyms ?? [], who: team && team !== area ? `${area}, looked after by ${team}` : area, keeper: team || area, parent: c.extends && parentOf.has(c.extends) ? c.extends : undefined, locked: !!c.locked,
      rules: rulesFor(c.id, c.namespace, ms), ownRules: ownRules(c.id), ioTitle: 'Where it lives', io: (c.bindings ?? []).map((b) => [modelName[b.modelId] ?? 'Model', `Table ${b.table}`] as [string, string]), sentence,
    };
  }
  for (const m of metrics) {
    const b = bindingOf(m), ms = uniq([b?.modelId, ...(m.bindings ?? []).map((x) => x.modelId)].filter((x): x is string => !!x));
    const area = addArea(spaces.get(m.namespace ?? '')?.name ?? (m.ownerTeam || undefined) ?? modelArea(m.ownerModelId ?? b?.modelId) ?? 'Metrics');
    const io: [string, string][] = [];
    if (m.unit) io.push(['Unit', m.unit]);
    if (b?.defaultDateAxis) io.push(['Date used', b.defaultDateAxis]);
    if (b?.formulaSummary) io.push(['Worked out', b.formulaSummary]);
    if (m.safety?.additivity) io.push(['Adding up', ADDING[m.safety.additivity] ?? m.safety.additivity]);
    if (b) io.push(['In the model', b.measure]);
    items[m.id] = {
      id: m.id, name: m.name, type: 'metric', area, status: STATUS[m.state ?? 'auto'], models: ms, desc: m.description || 'No meaning written yet. Add one below.', short: m.description || `From ${modelName[ms[0]] ?? 'this workspace'}.`,
      syn: m.synonyms ?? [], who: m.ownerTeam && m.ownerTeam !== area ? `${area}, looked after by ${m.ownerTeam}` : area, keeper: m.ownerTeam || area, locked: !!m.locked,
      rules: rulesFor(m.id, m.namespace, ms), ownRules: ownRules(m.id), ioTitle: 'How it is counted', io, sentence: ['means', { key: 'desc', label: 'Meaning', value: m.description ?? '', input: 'text' }, 'Status:', stateSlot(m.state), ...ownerSlot(m.namespace)],
    };
  }
  const place = (id: string, type: 'model' | 'area', name: string, area: string, desc: string): Item => ({ id, type, name, area, status: 'ok', models: [], desc, short: '', syn: [], who: '', keeper: area, rules: [], ioTitle: '', io: [] });
  for (const m of models) {
    const fresh = m.refreshGen && !Number.isNaN(Date.parse(m.refreshGen)) ? `Last refreshed ${when(m.refreshGen)}.` : '';
    items['m_' + m.modelId] = place('m_' + m.modelId, 'model', m.name, addArea(modelArea(m.modelId)!), fresh);
  }
  for (const a of areas) items['a_' + a] = place('a_' + a, 'area', a, a, `Terms and metrics that belong to ${a}.`);

  /* Connections: named links between terms, terms and metrics on the same table, and metrics that share a name. */
  const edges: Edge[] = [], deps: Record<string, Set<string>> = {};
  const need = (x: string, on: string) => (deps[x] ??= new Set()).add(on);
  for (const l of o.links ?? []) {
    const a = l.fromConceptId, z = l.toConceptId;
    if (!a || !z || a === z || !items[a] || !items[z]) continue;
    const p = l.predicate?.trim() || 'relates_to';
    edges.push({ a, z, verb: verb(p), back: verb(l.inversePredicate || INVERSE[p] || (p === 'relates_to' ? p : null), 'connects back to'), filters: l.joinSafety === 'safe_treatas' });
  }
  const metricsAt = new Map<string, string[]>();
  for (const m of metrics) for (const k of new Set((m.bindings ?? []).map((b) => `${b.modelId}|${b.table}`))) metricsAt.set(k, [...(metricsAt.get(k) ?? []), m.id]);
  for (const c of concepts) {
    for (const id of new Set((c.bindings ?? []).flatMap((b) => metricsAt.get(`${b.modelId}|${b.table}`) ?? []))) { edges.push({ a: c.id, z: id, verb: 'is measured by', back: 'measures', filters: true }); need(id, c.id); }
    if (c.extends && items[c.extends]) { edges.push({ a: c.extends, z: c.id, verb: 'has a type', back: 'is a type of', filters: true }); need(c.id, c.extends); }
  }
  /* Measures often sit in a display-only table such as Key Measures. Those belong to the busiest fact entity of the same model. */
  const tables = new Set(concepts.flatMap((c) => (c.bindings ?? []).map((b) => `${b.modelId}|${b.table}`))), linksOf = (id: string, out: boolean) => (o.links ?? []).filter((l) => items[l.fromConceptId ?? ''] && items[l.toConceptId ?? ''] && (l.fromConceptId === id || (!out && l.toConceptId === id))).length;
  const facts = new Map(models.map((m) => {
    const here = concepts.filter((c) => c.bindings?.some((b) => b.modelId === m.modelId)).map((c) => ({ c, out: linksOf(c.id, true), all: linksOf(c.id, false) })), top = here.sort((a, b) => b.out - a.out || b.all - a.all)[0];
    /* with several entities and no links there is no telling which one is the fact, so nothing is guessed */
    return [m.modelId, top && (top.all || here.length === 1) ? top.c : undefined];
  }));
  const loose = new Map<string, OntMetric[]>();
  for (const m of metrics) {
    if (!m.bindings?.length || m.bindings.some((b) => tables.has(`${b.modelId}|${b.table}`))) continue;
    const fact = items[m.id].models.map((x) => facts.get(x)).find(Boolean);
    if (fact) loose.set(fact.id, [...(loose.get(fact.id) ?? []), m]);
  }
  for (const [id, list] of loose) {
    const name = items[id].name.toLowerCase(), rank = (m: OntMetric) => (m.state === 'certified' ? 0 : 2) + (m.name.toLowerCase().startsWith(name) ? 0 : 1);
    for (const m of [...list].sort((a, b) => rank(a) - rank(b))) { edges.push({ a: id, z: m.id, verb: 'is measured by', back: 'measures', filters: true }); need(m.id, id); }
  }
  const named = new Map<string, string[]>();
  for (const m of metrics) named.set(m.name.toLowerCase(), [...(named.get(m.name.toLowerCase()) ?? []), m.id]);
  for (const ids of named.values()) for (const id of ids.slice(1)) edges.push({ a: ids[0], z: id, verb: 'same name as', back: 'same name as', filters: false });

  const linked = edges.find((e) => items[e.a].type === 'term' && items[e.z].type === 'term');
  const order = [...concepts.map((c) => c.id), ...metrics.map((m) => m.id), ...models.map((m) => 'm_' + m.modelId)];
  const degree = new Map<string, number>();
  for (const e of edges) for (const x of [e.a, e.z]) degree.set(x, (degree.get(x) ?? 0) + 1);
  const startAt = concepts.length ? concepts.reduce((best, c) => ((degree.get(c.id) ?? 0) > (degree.get(best) ?? 0) ? c.id : best), concepts[0].id) : (order[0] ?? '');

  const checkpoints = snap.checkpoints ?? [], current = checkpoints.findIndex((c) => c.version && c.version === snap.version);
  const versions: Version[] = checkpoints.map((c, i) => ({
    name: c.name, date: c.createdAt ? when(c.createdAt) : '', who: c.creator ?? '', note: c.description || 'No note added.', current: i === current,
    undo: [`Everyone goes back to the definitions saved in ${c.name}`, 'Newer versions stay in this list'],
  }));
  const end = snap.mcp?.httpEndpoint ?? '', ws = snap.workspace || 'My Workspace', arg = ws.replace(/["\\$`]/g, '');
  return {
    live: true, etag: snap.etag, title: ws, items, edges, deps: Object.fromEntries(Object.entries(deps).map(([k, v]) => [k, [...v]])), areas, versions, startAt, modelName,
    compares: (snap.conflicts ?? []).map((c) => compareOf(c.id, c.kind, c.leftId, c.rightId || c.leftId, c.title, o, items, modelName)).filter((c): c is Compare => !!c),
    requests: (snap.missingWords ?? []).map((m) => ({
      word: m.term, count: m.count, to: m.suggestedTargetId && items[m.suggestedTargetId]?.sentence ? m.suggestedTargetId : (order.find((i) => items[i].sentence) ?? ''), suggested: !!(m.suggestedTargetId && items[m.suggestedTargetId]?.sentence),
      plain: 'It is the closest match among your definitions.',
    })),
    startPath: linked ? [linked.a, linked.z] : null, aiReady: snap.ai?.mode !== 'off' && !!(snap.ai?.udfConfigured || snap.ai?.notebookConfigured), sourcePath: snap.sourcePath || 'Not saved to OneLake yet', tools: snap.mcp?.tools ?? [], source: snap,
    setup: {
      Claude: `claude mcp add open-fabric-ontology -- open-fabric-ontology --workspace "${arg}"`,
      ...(end ? { 'Copilot Studio': end } : {}),
      Cursor: JSON.stringify({ 'open-fabric-ontology': { command: 'open-fabric-ontology', args: ['--workspace', arg] } }),
    },
  };
}

/** Builds the side by side card from the two published definitions. */
function compareOf(key: string, kind: string, left: string, right: string, title: string | undefined, o: Ontology, items: Record<string, Item>, modelName: Record<string, string>): Compare | null {
  const L = o.metrics?.find((m) => m.id === left), R = o.metrics?.find((m) => m.id === right);
  if (!L || !R) return null;
  const drift = kind === 'formula_drift' || left === right, il = items[left], ir = items[right], bl = bindingOf(L);
  const br = drift ? (R.bindings?.find((b) => b !== bl) ?? bl) : bindingOf(R), mn = (id?: string) => (id ? (modelName[id] ?? 'Unknown model') : 'No model');
  const byArea = !drift && il.area !== ir.area, a = byArea ? il.area : mn(bl?.modelId), b0 = byArea ? ir.area : mn(br?.modelId), b = b0 === a ? `${b0} (second)` : b0;
  const raw: [string, string, string][] = [
    ['Meaning', L.description || 'Not written yet', R.description || 'Not written yet'], ['Unit', L.unit || 'Not set', R.unit || 'Not set'],
    ['Date used', bl?.defaultDateAxis || 'Not set', br?.defaultDateAxis || 'Not set'], ['Worked out', bl?.formulaSummary || 'In the model formula', br?.formulaSummary || 'In the model formula'],
    ['Adding up', ADDING[L.safety?.additivity ?? ''] ?? 'Not set', ADDING[R.safety?.additivity ?? ''] ?? 'Not set'], ['Source model', `${mn(bl?.modelId)}, ${bl?.measure ?? 'no measure'}`, `${mn(br?.modelId)}, ${br?.measure ?? 'no measure'}`],
  ];
  const cites: Record<string, Cite[][]> = {};
  const citesFor = (id: string): Cite[] => {
    const own = (o.rules ?? []).filter((r) => r.targets?.includes(id)).map((r) => ({ quote: r.statement, tag: RULE_WHEN[r.severity] ?? 'Usually', source: `${r.name}${r.provenance?.actor ? `, set by ${r.provenance.actor}` : ''}${r.provenance?.updatedAt ? `, ${when(r.provenance.updatedAt)}` : ''}` }));
    return own.length ? own : [{ quote: 'No signed-off rule covers this yet.', tag: 'Needs review', source: 'Add a rule, or pick a version below.' }];
  };
  const rows = raw.map(([k, x, y], i): [string, Cell, Cell] => {
    if (x === y || k === 'Source model') return [k, [x], [y]];
    cites['a' + i] = [citesFor(left)]; cites['b' + i] = [citesFor(right)];
    return [k, [{ phrase: x }], [{ phrase: y }]];
  });
  const hits = drift ? [left] : [left, right], name = L.name, choice = (t: string, detail: string, risk: number, done: string, h = hits): Choice => ({ title: t, detail, risk, hits: h, done });
  const word = (s?: ServedState) => (s === 'certified' ? 'Certified' : s === 'conflicted' ? 'Needs review' : 'Never certified');
  const winners: Compare['winners'] = drift ? [] : L.state === 'certified' && R.state !== 'certified' ? ['left'] : R.state === 'certified' && L.state !== 'certified' ? ['right'] : ['left', 'right'];
  const formulas = bl?.formulaSummary && br?.formulaSummary && bl.formulaSummary !== br.formulaSummary;
  return {
    key, kind: drift ? 'drift' : 'duplicate', short: name, a, b, left, right, winners, headBadges: drift ? [null, null] : [STATUS[L.state ?? 'auto'], STATUS[R.state ?? 'auto']],
    title: drift ? `${name} is not worked out the same way everywhere` : byArea ? `Two teams use the name ${name} for different things` : title || `Two metrics are called ${name}`,
    sub: drift ? 'Nobody has confirmed which formula is right yet.' : 'Same name, different formula. Pick what should happen next.', rows, cites, statusRow: [word(L.state), word(R.state)], newName: `${R.name} (${b})`,
    choices: drift
      ? {
          confirm: choice(`${name}: definition confirmed`, 'Certified as one metric for every model that holds it.', 10, `${name} is confirmed.`),
          keep: choice(`${name}: difference accepted`, 'The definition stays as it is and leaves your list.', 8, `${name} stays as it is.`),
        }
      : {
          same: choice(`${name} (${b}) becomes another name for ${name} (${a})`, 'One definition that covers both models.', 16, `${name} is now one metric.`),
          rename: choice(`Rename the ${b} version`, '', 6, `Both versions stay, and the ${b} one gets a new name.`, [right]),
          left: choice(`${name} (${a}) becomes the official ${name}`, `The ${b} version stays visible, but is no longer official.`, 12, `${a} is the official ${name}.`),
          right: choice(`${name} (${b}) becomes the official ${name}`, `The ${a} version stays visible, but is no longer official.`, 12, `${b} is the official ${name}.`),
        },
    drift: drift ? { text: bl === br ? `The definition in ${mn(bl?.modelId)} is flagged and needs a decision.` : `The formulas in ${mn(bl?.modelId)} and ${mn(br?.modelId)} are different.`, certified: formulas ? bl!.formulaSummary! : undefined, now: formulas ? br!.formulaSummary! : undefined, plain: 'Check the two versions with the model owner before you confirm.' } : undefined,
  };
}

/* ---------- draft -> patches the server accepts ---------- */
const text = (v: Value | undefined) => (typeof v === 'string' ? v.trim() : undefined);

export function patchesFor(w: World, s: State, changeIds: string[]): Patch[] {
  const out: Patch[] = [], o = w.source?.ontology;
  for (const cid of changeIds) {
    const id = cid.slice(2);
    if (cid.startsWith('d_')) {
      const d = s.drafts[id], item = w.items[id];
      if (!d || !item) continue;
      const op = item.type === 'metric' ? 'update_metric' : 'update_concept', extra = ((d[MORE] ?? []) as string[]).map((x) => JSON.parse(x) as Patch), mine = (x: Patch) => x.op === op && x.id === id;
      const p: Patch = Object.assign({ op, id }, ...extra.filter(mine));
      if (d.desc !== undefined) p.description = text(d.desc);
      if (d.state !== undefined) p.state = d.state;
      if (d.owner !== undefined) p.namespace = d.owner;
      if (d.parent !== undefined) p.extends = d.parent;
      if (Object.keys(p).length > 2) out.push(p);
      const hit = 'field' in d || 'op' in d || 'val' in d ? ruleFor(o, id) : null;
      if (hit) {
        const { provenance: _drop, ...rule } = hit.rule;
        out.push({ op: 'upsert_rule', rule: { ...rule, statement: `${text(d.field) ?? hit.field} is ${text(d.op) ?? hit.op} ${text(d.val) ?? hit.val}.` } });
      }
      out.push(...extra.filter((x) => !mine(x)));
    } else if (cid.startsWith('c_')) {
      const c = w.compares.find((x) => x.key === id), v = s.dec[id]?.v;
      if (!c || !v) continue;
      const action = { same: 'same_thing', rename: 'keep_both', left: 'make_official', right: 'make_official', confirm: 'same_thing', keep: 'dismiss' }[v];
      const [winner_id, loser_id] = v === 'right' ? [c.right, c.left] : [c.left, c.right];
      if (action) out.push({ op: 'resolve_conflict', action, winner_id, ...(winner_id !== loser_id ? { loser_id } : {}), ...(v === 'rename' ? { new_name: (s.names[c.key] ?? c.newName).trim() || c.newName } : {}) });
    } else if (cid.startsWith('s_')) {
      const r = s.reqs.find((x) => x.word === id);
      if (r && w.items[r.to]) out.push({ op: 'add_synonym', target_kind: w.items[r.to].type === 'metric' ? 'metric' : 'concept', target_id: r.to, synonym: r.word });
    }
  }
  return out;
}

const SLOT_OF: Record<string, string> = { description: 'desc', state: 'state', namespace: 'owner', extends: 'parent' };
/** The other way round: checked patches from the server -> boxes in the sentence builder. Whatever has no box is kept word for word. */
export function draftedFrom(w: World, patches: Patch[], sel: string, unmatched: string[] = []): Drafted {
  const out: Drafted = { items: {}, unmatched: [...unmatched] };
  for (const p of patches) {
    const rule = p.rule as OntRule | undefined, id = [p.id, p.target_id, ...(rule?.targets ?? [])].find((x): x is string => typeof x === 'string' && !!w.items[x]?.sentence) ?? sel, item = w.items[id];
    if (item.locked) { out.unmatched.push(`${item.name} is protected, so only ${item.keeper} can change it`); continue; }
    const at = (out.items[id] ??= { set: {}, more: [] }), slots = (item.sentence ?? []).filter((x): x is Slot => typeof x === 'object');
    const fits = (key: string, v: unknown): v is string => { const slot = slots.find((x) => x.key === key); return !!slot && typeof v === 'string' && (!slot.options || slot.options.includes(v)); };
    if (p.op === 'update_concept' || p.op === 'update_metric') {
      const rest: Patch = { op: p.op, id };
      for (const [k, v] of Object.entries(p)) {
        if (k === 'op' || k === 'id' || v === null || v === undefined) continue;
        if (SLOT_OF[k] && fits(SLOT_OF[k], v)) at.set[SLOT_OF[k]] = v; else rest[k] = v;
      }
      if (Object.keys(rest).length > 2) at.more.push(rest);
      continue;
    }
    /* a new threshold on the same field moves the rule that is already there, so two rules never disagree */
    const now = rule && ruleFor(w.source?.ontology, id), m = now ? THRESHOLD.exec(rule.statement.trim()) : null;
    if (now && m && (m[1].toLowerCase() === now.field.toLowerCase() || rule.id === now.rule.id) && fits('field', now.field)) Object.assign(at.set, { field: m[1].toLowerCase() === now.field.toLowerCase() || !fits('field', m[1]) ? now.field : m[1], op: opOf(m[2]), val: m[3] });
    else at.more.push(p);
  }
  return out;
}
