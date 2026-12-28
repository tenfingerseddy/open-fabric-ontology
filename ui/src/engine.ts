import { TEAM } from './demoData';
import type { Change, Compare, Hop, Impact, Item, Patch, PlanResult, Rule, Saved, Slot, State, Status, Value, World } from './types';

export const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;
export const people = (n: number) => (n === 1 ? '1 person' : `${n} people`);
export const times = (n: number) => (n === 1 ? 'once' : `${n} times`);
export const listOf = (a: string[]) => (a.length < 2 ? a.join('') : `${a.slice(0, -1).join(', ')} and ${a.at(-1)}`);
export const show = (v: Value, slot?: Slot) => {
  const one = (x: string) => slot?.labels?.[x] ?? x;
  return Array.isArray(v) ? (v.length ? v.map(one).join(', ') : 'nothing') : one(v) || 'nothing';
};
export const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
export const when = (iso?: string | Date) => {
  const d = iso ? new Date(iso) : new Date();
  if (Number.isNaN(+d)) return String(iso ?? '');
  return d.toLocaleString('en-AU', { day: 'numeric', month: 'short', year: 'numeric', hour: 'numeric', minute: '2-digit' }).replace(' at ', ', ');
};

/** Draft key for patches the sentence builder has no box for, each kept as the exact JSON to send. */
export const MORE = 'more';
const patchLine = (p: Patch) => {
  const rule = p.rule as { statement?: string } | undefined, names = p.synonyms as string[] | undefined;
  if (rule) return `Rule: ${String(rule.statement ?? '').replace(/\.$/, '')}`;
  if (p.op === 'add_synonym') return `Also called "${String(p.synonym)}"`;
  if (p.op === 'delete_rule') return 'One rule is removed';
  if (p.op === 'update_link') return 'A connection is reworded';
  return [p.name && `Name is now "${String(p.name)}"`, p.description && `Meaning is now "${String(p.description).replace(/\.$/, '')}"`, names && `Also called ${names.join(', ')}`].filter(Boolean).join('; ') || 'Other details change';
};

/** Read-only answers about one world plus one screen state. Rebuilt on each render. */
export class Engine {
  private repeated: Set<string>;

  constructor(readonly w: World, readonly s: State, private plan?: PlanResult | null) {
    const seen = new Set<string>();
    this.repeated = new Set();
    for (const i of Object.values(w.items)) {
      if (!i.sentence) continue;
      const key = i.name.toLowerCase();
      if (seen.has(key)) this.repeated.add(key);
      seen.add(key);
    }
  }

  item = (id: string): Item => this.w.items[id];
  /** Terms and metrics, without models and areas. */
  things = () => Object.values(this.w.items).filter((i) => i.sentence);

  /* ---------- names and status ---------- */
  newName = (c: Compare) => (this.s.names[c.key] ?? c.newName).trim() || c.newName;
  name(id: string) {
    const c = this.w.compares.find((x) => x.right === id && x.kind === 'duplicate' && this.s.dec[x.key]?.v === 'rename');
    return c ? this.newName(c) : (this.item(id)?.name ?? id);
  }
  full(id: string) {
    const n = this.name(id), i = this.item(id);
    if (!i?.sentence || n !== i.name || !this.repeated.has(n.toLowerCase())) return n;
    const twins = this.things().filter((x) => x.name.toLowerCase() === n.toLowerCase());
    const model = this.w.modelName[i.models[0]];
    return `${n} (${twins.filter((x) => x.area === i.area).length > 1 && model ? model : i.area})`;
  }
  status(id: string): Status {
    for (const c of this.w.compares) {
      const v = this.s.dec[c.key]?.v;
      if (!v || v === 'later') continue;
      if (c.kind === 'drift') {
        if (c.left === id) return this.w.live && v === 'keep' ? 'auto' : 'ok';
        continue;
      }
      const loser = v === 'right' ? c.left : c.right;
      if (id === loser) return v === 'rename' ? 'ok' : 'old';
      if (id === c.left || id === c.right) return 'ok';
    }
    return this.item(id).status;
  }
  /** Text for the "use the other version" badge. */
  officialArea(id: string) {
    const c = this.w.compares.find((x) => x.kind === 'duplicate' && (x.left === id || x.right === id) && this.s.dec[x.key]);
    return c ? (c.left === id ? c.b : c.a) : '';
  }
  kind = (id: string) => ({ term: 'Business term', metric: 'Official metric', model: 'Semantic model', area: 'Business area' })[this.item(id).type];
  synOf = (id: string) => [
    ...this.item(id).syn,
    ...(this.w.live ? [] : TEAM.filter((t) => t.syn?.[0] === id && this.s.teamDone.includes(t.id)).map((t) => t.syn![1])),
    ...this.extras(id).filter((p) => p.op === 'add_synonym').map((p) => String(p.synonym)),
    ...this.s.reqs.filter((r) => r.to === id && this.s.dec['r_' + r.word]?.v === 'add').map((r) => r.word),
  ];
  rulesOf(id: string): Rule[] {
    const t = this.item(id);
    const inherited = [t.parent, ...(t.ruleParents ?? [])].filter((p): p is string => !!p && !!this.item(p));
    const drafted = this.extras(id).flatMap((p) => (p.op === 'upsert_rule' ? [{ when: 'Always', text: String((p.rule as { statement: string }).statement), draft: !(this.s.pub[id]?.[MORE] ?? []).includes(JSON.stringify(p)) }] : []));
    return [...t.rules, ...drafted, ...inherited.flatMap((p) => this.item(p).rules.filter((r) => r.when !== 'Good to know').map((r) => ({ ...r, from: p })))];
  }

  /* ---------- draft values ---------- */
  slots = (id: string) => (this.item(id).sentence ?? []).filter((p): p is Slot => typeof p === 'object');
  slot = (id: string, key: string) => this.slots(id).find((s) => s.key === key)!;
  base = (id: string, key: string): Value => this.s.pub[id]?.[key] ?? this.slot(id, key)?.value ?? [];
  val = (id: string, key: string): Value => this.s.drafts[id]?.[key] ?? this.base(id, key);
  extras = (id: string): Patch[] => (this.val(id, MORE) as string[]).map((x) => JSON.parse(x) as Patch);
  draftLines = (id: string) =>
    Object.entries(this.s.drafts[id] ?? {}).flatMap(([k, v]) => k === MORE ? (v as string[]).filter((x) => !this.base(id, MORE).includes(x)).map((x) => patchLine(JSON.parse(x) as Patch)) : k === 'desc' ? `Meaning is now "${String(v).trim().replace(/\.$/, '')}"` : `${this.slot(id, k).label}: ${show(this.base(id, k), this.slot(id, k))} -> ${show(v, this.slot(id, k))}`);
  isSoft = (id: string) => {
    const d = this.s.drafts[id];
    return !!d && Object.keys(d).every((k) => (k === MORE ? this.extras(id).every((p) => p.op === 'add_synonym') : this.slot(id, k).soft));
  };

  /** Writes a number the way this item already writes it, for example A$250,000. */
  numberLike(id: string, key: string, n: number) {
    const m = /^(\D*)[\d,.]+(\D*)$/.exec(String(this.base(id, key))), [pre, post] = this.w.live ? [m?.[1] ?? '', m?.[2] ?? ''] : [this.val(id, 'field') === 'Annual revenue' ? 'A$' : '', ''];
    return pre + n.toLocaleString('en-AU') + post;
  }

  /* ---------- Ripple ---------- */
  impact(id: string, soft = false): Impact {
    const hit = new Set([id]);
    if (!soft)
      for (let grew = true; grew; ) {
        grew = false;
        for (const [x, ds] of Object.entries(this.w.deps)) if (!hit.has(x) && ds.some((d) => hit.has(d))) { hit.add(x); grew = true; }
      }
    const metrics = soft ? [] : [...hit].filter((x) => this.item(x)?.type === 'metric');
    const models = [...new Set(metrics.flatMap((x) => this.item(x).models))];
    if (!soft) models.forEach((m) => hit.add('m_' + m));
    return { hit, metrics, models, locked: metrics.filter((x) => this.item(x).locked) };
  }
  /** The reviewed plan from the server, drawn on the same map. */
  fromPlan(id: string, p: PlanResult): Impact {
    const ids = (p.affected_ids ?? []).filter((x) => this.item(x)), models = p.affected_models ?? [];
    return {
      hit: new Set([id, ...ids, ...models.map((m) => 'm_' + m)]), metrics: ids.filter((x) => this.item(x).type === 'metric'), models,
      locked: p.protected_hits ?? [], summary: p.plain_summary,
    };
  }
  ripple(): Impact | null {
    const { sel, path, drafts, preview } = this.s;
    if (path || !(drafts[sel] || preview)) return null;
    return drafts[sel] && this.plan ? this.fromPlan(sel, this.plan) : this.impact(sel, this.isSoft(sel));
  }
  impactLine(r: Impact) {
    if (r.summary) return r.summary;
    if (!r.metrics.length) return this.w.live ? 'No metrics are affected.' : 'No official figures move.';
    const official = this.w.live && !r.metrics.every((m) => this.item(m).status === 'ok') ? 'metric' : 'official metric';
    return `Affects ${plural(r.metrics.length, official)} in ${plural(r.models.length, 'model')}.${r.locked.length ? ` ${r.locked.length} ${r.locked.length === 1 ? 'is' : 'are'} protected.` : ''}`;
  }
  areasOf = (ids: string[]) => listOf([...new Set(ids.map((x) => this.item(x)?.area).filter(Boolean))]);
  brief(id: string, r: Impact): { suggested: boolean; text: string } {
    const d = this.s.drafts[id] ?? {};
    if (this.w.live || !this.s.ai) {
      const ch = this.draftLines(id), names = r.metrics.slice(0, 6).map((x) => this.full(x));
      if (r.metrics.length > 6) names.push(`${r.metrics.length - 6} more`);
      const none = this.w.live ? 'No metric definitions depend on this.' : 'Affected: ownership record only.';
      return { suggested: false, text: `${ch.length ? `Changed: ${ch.join('; ')}. ` : ''}${names.length ? `Affected: ${listOf(names)}.` : none}` };
    }
    if (!r.metrics.length)
      return { suggested: true, text: `Only the owner changes, so every report keeps its current numbers. Questions about ${this.name(id)} go to the new owner once this is published.` };
    const areas = this.areasOf(r.metrics);
    let lead = `Reports that show ${listOf(r.metrics.slice(0, 2).map((x) => this.full(x)))} will move when this goes live.`;
    if (id === 'ent' && d.val && !d.field) {
      const n = (x: Value) => +String(x).replace(/[^\d.]/g, '');
      lead = `${n(d.val) > n(this.base('ent', 'val')) ? 'Fewer' : 'More'} customers will count as Enterprise, so sales and margin split by customer size will shift in ${areas}.`;
    }
    return { suggested: true, text: `${lead} Tell the ${areas} report owners first${r.locked.length ? ', and ask Priya Nair to agree the protected board margin' : ''}.` };
  }

  /* ---------- what is waiting ---------- */
  pending(): Change[] {
    const out: Omit<Change, 'on'>[] = [], { s, w } = this;
    for (const t of TEAM) if (s.team.includes(t.id)) out.push({ ...t, figures: t.hits.length > 0 });
    for (const id of Object.keys(s.drafts)) {
      const soft = this.isSoft(id), r = this.impact(id, soft);
      out.push({
        id: 'd_' + id, title: `${this.full(id)}: ${!soft ? 'definition edited' : s.drafts[id][MORE] ? 'details added' : 'owner changes'}`, detail: this.draftLines(id).join('. '), by: 'You',
        risk: 4 + 4 * r.metrics.length + 6 * r.locked.length, figures: r.metrics.length > 0, hits: r.metrics,
      });
    }
    for (const c of w.compares) {
      const d = s.dec[c.key], x = d && !d.pub ? c.choices[d.v] : undefined;
      if (!x) continue;
      out.push({ id: 'c_' + c.key, title: x.title, detail: d.v === 'rename' ? `${this.item(c.right).name} (${c.b}) -> ${this.name(c.right)}` : x.detail, by: 'You', risk: x.risk, figures: true, hits: x.hits });
    }
    for (const r of s.reqs) {
      const d = s.dec['r_' + r.word];
      if (d?.v === 'add' && !d.pub) out.push({ id: 's_' + r.word, title: `Add "${r.word}" as another name for ${this.full(r.to)}`, detail: `${w.live ? `Asked for ${times(r.count)}` : `${people(r.count)} asked for it`}. No figures move.`, by: 'You', risk: 1, figures: false, hits: [] });
    }
    /* on a real workspace every edited definition waits for its own tick; only new search words start ticked */
    return out.map((p) => ({ ...p, on: s.tick[p.id] ?? (w.live ? p.id.startsWith('s_') : !p.figures) }));
  }
  openCompares = () => this.w.compares.filter((c) => !this.s.dec[c.key]);
  openRequests = () => this.s.reqs.filter((r) => !this.s.dec['r_' + r.word]);
  openCount = () => this.openCompares().length + this.openRequests().length;

  /* ---------- map connections ---------- */
  connections(id: string) {
    const t = this.item(id), all = this.things();
    if (t.type === 'model') return all.filter((i) => i.models.includes(id.slice(2))).map((i) => ({ id: i.id, verb: 'supplies', back: 'comes from', filters: true }));
    if (t.type === 'area') return all.filter((i) => i.area === t.area).map((i) => ({ id: i.id, verb: 'contains', back: 'is part of', filters: false }));
    const skip = new Set([id, t.parent, ...(t.from ?? [])]), out: { id: string; verb: string; back: string; filters: boolean }[] = [];
    for (const who of [id, t.parent])
      if (who)
        for (const { a, verb, back, z, filters } of this.w.edges) {
          if (a === who && !skip.has(z)) { skip.add(z); out.push({ id: z, verb, back, filters }); }
          else if (z === who && !skip.has(a)) { skip.add(a); out.push({ id: a, verb: back, back: verb, filters }); }
        }
    return out;
  }
  findPath(a: string, b: string): Hop[] | null {
    const from: Record<string, Hop | null> = { [a]: null }, queue = [a];
    while (queue.length) {
      const c = queue.shift()!;
      if (c === b) break;
      for (const e of this.w.edges) {
        if (this.item(e.a).type !== 'term' || this.item(e.z).type !== 'term') continue;
        if (e.a === c && !(e.z in from)) { from[e.z] = { ...e }; queue.push(e.z); }
        else if (e.z === c && !(e.a in from)) { from[e.a] = { a: c, z: e.a, verb: e.back, back: e.verb, filters: e.filters }; queue.push(e.a); }
      }
    }
    if (!(b in from)) return null;
    const out: Hop[] = [];
    for (let h = from[b]; h; h = from[h.a]) out.unshift(h);
    return out;
  }
}

/* ---------- state changes (each edits a fresh copy) ---------- */
export function setValue(s: State, e: Engine, id: string, key: string, v: Value) {
  const d = (s.drafts[id] ??= {});
  d[key] = v;
  if (same(v, e.base(id, key))) delete d[key];
  if (!Object.keys(d).length) delete s.drafts[id];
  delete s.tick['d_' + id];
}

export function startState(w: World, live = w.live): State {
  return {
    nav: { q: '', kind: 'all', open: {} }, tab: 'map', sel: w.startAt, back: [], page: 0, rev: false, path: null, preview: false, ai: w.aiReady, drafts: {}, pub: {}, tick: {},
    team: live ? [] : TEAM.map((t) => t.id), teamDone: [], dec: {}, undo: null, names: {}, live: {}, fig: null, cite: null, said: null, cmp: w.compares[0]?.key ?? '', review: null,
    reqs: structuredClone(w.requests), versions: structuredClone(w.versions), tech: false, restore: null, ckName: live ? '' : 'q4-board-pack', ckNote: '',
  };
}

/* ---------- sample workspace only: publish and go back without a server ---------- */
const decisions = (s: State, pub: boolean) => Object.fromEntries(Object.entries(s.dec).filter(([, d]) => !!d.pub === pub));

export function samplePublish(s: State, changes: Change[]) {
  const on = changes.filter((c) => c.on);
  for (const { id } of on) {
    const rest = id.slice(2);
    if (s.team.includes(id)) { s.team = s.team.filter((x) => x !== id); s.teamDone.push(id); }
    else if (id.startsWith('d_')) { s.pub[rest] = { ...s.pub[rest], ...s.drafts[rest] }; delete s.drafts[rest]; }
    else s.dec[id.startsWith('c_') ? rest : 'r_' + rest].pub = true;
    delete s.tick[id];
  }
  if (s.undo && s.dec[s.undo.key]?.pub) s.undo = null;
  const name = s.ckName.trim();
  for (const h of s.versions)
    if (h.current) {
      h.current = false;
      h.undo = [`${plural(on.length, 'change')} from ${name} will be undone`, ...(on.some((c) => /^[cs]_/.test(c.id)) ? ['Decisions published since then return to To decide'] : [])];
    }
  const saved: Saved = structuredClone({ pub: s.pub, dec: decisions(s, true), words: s.teamDone });
  s.versions.unshift({ name, date: when(), who: 'You', note: s.ckNote.trim() || 'No note added.', current: true, saved, undo: [] });
  s.ckName = ''; s.ckNote = ''; s.restore = null;
}

export function sampleRestore(s: State, w: World, i: number) {
  const h = s.versions[i], z = structuredClone(h.saved!);
  s.dec = { ...z.dec, ...decisions(s, false) };
  s.pub = z.pub; s.teamDone = z.words; s.undo = null;
  s.cmp = w.compares.find((c) => !s.dec[c.key])?.key ?? s.cmp;
  const e = new Engine(w, structuredClone(s));
  for (const [id, d] of Object.entries(s.drafts)) for (const [k, v] of Object.entries(d)) setValue(s, e, id, k, v);
  for (const x of s.versions) if (x.current) { x.current = false; x.undo = [`Everything returns to how it was in ${x.name}`]; }
  let name = `${h.name}-restored`;
  for (let c = 2; s.versions.some((x) => x.name === name); c++) name = `${h.name}-restored-${c}`;
  s.versions.unshift({ name, date: when(), who: 'You', note: `Went back to ${h.name}. Newer versions are still listed.`, current: true, saved: structuredClone(h.saved), undo: [] });
  s.restore = null;
  return h.name;
}
