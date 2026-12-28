import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { AppContext, type AppApi, type PathState, type PlanState } from './app-context';
import { DecideTab } from './components/DecideTab';
import { MapTab } from './components/MapTab';
import { PublishTab } from './components/PublishTab';
import { TopBar } from './components/TopBar';
import { Icon } from './components/bits';
import { DEMO_PAIR, demoWorld } from './demoData';
import { Engine, MORE, plural, samplePublish, sampleRestore, same, setValue, startState, when } from './engine';
import { createHost, HostError, isAbort, type HostAdapter } from './host';
import { draftedFrom, liveWorld, patchesFor, verb } from './liveData';
import { readWording } from './local';
import type { ApiFigure, Drafted, Hop, Patch, State, Value, World } from './types';

const NEWER = 'Someone published a newer version';
const said = (x: unknown) => (x instanceof Error ? x.message : 'Something went wrong.');
const figure = (f: ApiFigure) => f.formatted || (f.value === null || f.value === undefined ? 'Blank' : f.value.toLocaleString('en-AU'));

/** One edit in the sentence builder. In the sample, a new basis for the Enterprise rule brings its own usual threshold. */
function editValue(x: State, w: World, id: string, key: string, v: Value) {
  const at = new Engine(w, x);
  setValue(x, at, id, key, v);
  if (!w.live && id === 'ent' && key === 'field') setValue(x, at, id, 'val', { 'Annual revenue': at.base('ent', 'field') === 'Annual revenue' ? String(at.base('ent', 'val')) : 'A$100,000', 'Number of orders': '50', Employees: '250' }[String(v)]!);
}
/** Puts drafted edits into the same draft a person would make by hand, then says what came of it. */
function applyDrafted(x: State, w: World, id: string, d: Drafted) {
  const ids = Object.keys(d.items), before = JSON.stringify(x.drafts), show = !ids.length || ids.includes(id) ? id : ids[0];
  for (const k of ids) {
    const { set, more } = d.items[k];
    for (const [key, v] of Object.entries(set)) editValue(x, w, k, key, key === 'val' && /^\d+(\.\d+)?$/.test(String(v)) ? new Engine(w, x).numberLike(k, key, +String(v)) : v);
    if (!more.length) continue;
    const ruleId = (p: Patch) => (p.rule as { id?: string } | undefined)?.id, fresh = new Set(more.map(ruleId).filter(Boolean)), e = new Engine(w, x);
    setValue(x, e, k, MORE, [...new Set([...e.extras(k).filter((p) => !fresh.has(ruleId(p))), ...more].map((p) => JSON.stringify(p)))]);
  }
  if (show !== id) { x.back.push(id); x.sel = show; x.page = 0; }
  const changed = JSON.stringify(x.drafts) !== before;
  if (changed) { x.path = null; x.preview = false; }
  x.said = { id: show, state: changed ? 'drafted' : 'none', text: changed ? 'Drafted from your wording' : ids.length ? 'The definition already says that.' : 'Nothing here could be drafted. Name a field, a threshold or a rule.', unmatched: d.unmatched };
}

/* "Not now" hides an item for 7 days on this device. */
const LATER = 'open-fabric-ontology.later';
const readLater = (): Record<string, number> => {
  try { const all = JSON.parse(localStorage.getItem(LATER) ?? '{}') as Record<string, number>; return Object.fromEntries(Object.entries(all).filter(([, t]) => t > Date.now())); } catch { return {}; }
};
const saveLater = (edit: (x: Record<string, number>) => void) => { try { const x = readLater(); edit(x); localStorage.setItem(LATER, JSON.stringify(x)); } catch { /* private window: it lasts until the page closes */ } };
const hideLater = (s: State, w: World) => {
  const known = new Set([...w.compares.map((c) => c.key), ...s.reqs.map((r) => 'r_' + r.word)]);
  for (const k of Object.keys(readLater())) if (known.has(`${k}`.slice(w.title.length + 1)) && k.startsWith(`${w.title}|`)) s.dec[k.slice(w.title.length + 1)] ??= { v: 'later' };
};

export function App() {
  const host = useMemo(createHost, []), [world, setWorld] = useState<World | null>(() => (host ? null : demoWorld())), [problem, setProblem] = useState(''), [tries, setTries] = useState(0);
  useEffect(() => {
    if (!host) { document.title = 'Open Fabric Ontology (sample data)'; return; }
    const ctl = new AbortController();
    setProblem('');
    host.snapshot(ctl.signal).then((x) => setWorld(liveWorld(x)), (x) => { if (!isAbort(x)) setProblem(said(x)); });
    return () => ctl.abort();
  }, [host, tries]);
  if (world) return <Workspace host={host} first={world} />;
  return (
    <div className="card start" role="status">
      {problem ? <><h2>We could not open your definitions</h2><p className="muted">{problem}</p><div className="acts"><button className="btn pri" onClick={() => setTries(tries + 1)}>Try again</button><button className="btn" onClick={() => { location.search = '?demo=1'; }}>Look around with sample data</button></div></>
        : <><h2>Opening your definitions</h2><p className="muted">This runs no live queries.</p></>}
    </div>
  );
}

function Workspace({ host, first }: { host: HostAdapter | null; first: World }) {
  const [w, setWorld] = useState(first), live = !!host;
  const [s, setState] = useState(() => { const x = startState(first); if (host) { hideLater(x, first); x.cmp = first.compares.find((c) => !x.dec[c.key])?.key ?? x.cmp; } return x; });
  const act = useCallback((edit: (x: State) => void) => setState((old) => { const x = structuredClone(old); edit(x); return x; }), []);
  const [note, setNote] = useState({ text: '', on: false }), [newer, setNewer] = useState(false), [busy, setBusy] = useState(false);
  const [mapPlan, setMapPlan] = useState<PlanState>(null), [allPlan, setAllPlan] = useState<PlanState>(null), [tickedPlan, setTickedPlan] = useState<PlanState>(null);
  const timer = useRef(0), figCall = useRef<AbortController>(null), sayCall = useRef<AbortController>(null), pairCall = useRef<AbortController>(null), latest = useRef(s);
  latest.current = s;

  const toast = (text: string) => { setNote({ text, on: true }); clearTimeout(timer.current); timer.current = window.setTimeout(() => setNote((n) => ({ ...n, on: false })), 3600); };
  const problem = (x: unknown) => { if (isAbort(x)) return; if (x instanceof HostError && x.status === 412) setNewer(true); else toast(said(x)); };

  /* ---------- reviewed plans: ask the server what a draft touches, once typing stops ---------- */
  const plain = useMemo(() => new Engine(w, s), [w, s]);
  const changes = live ? plain.pending() : [], json = (ids: string[]) => JSON.stringify([w.etag, patchesFor(w, s, ids)]);
  const mapKey = live && s.tab === 'map' && s.drafts[s.sel] ? json(['d_' + s.sel]) : '', allKey = live && s.tab === 'publish' && changes.length ? json(changes.map((c) => c.id)) : '';
  const ticked = changes.filter((c) => c.on).map((c) => c.id), tickedKey = live && s.tab === 'publish' && ticked.length ? json(ticked) : '';
  const ask = async (key: string, signal: AbortSignal): Promise<PlanState> => {
    const [etag, patches] = JSON.parse(key) as [string, Patch[]];
    try { return { key, result: await host!.planDraft(etag, patches, signal) }; } catch (x) {
      if (signal.aborted) return null;
      if (x instanceof HostError && x.status === 412) { setNewer(true); return { key, error: `${NEWER}. Load it to carry on.` }; }
      return { key, error: said(x) };
    }
  };
  useEffect(() => {
    if (!mapKey) { setMapPlan(null); return; }
    const ctl = new AbortController(), t = setTimeout(async () => { const p = await ask(mapKey, ctl.signal); if (p) setMapPlan(p); }, 350);
    return () => { clearTimeout(t); ctl.abort(); };
  }, [mapKey]);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    if (!allKey) { setAllPlan(null); setTickedPlan(null); return; }
    const ctl = new AbortController(), t = setTimeout(async () => {
      const all = await ask(allKey, ctl.signal);
      if (!all) return;
      setAllPlan(all);
      if (!tickedKey) return;
      const own = tickedKey === allKey ? all : await ask(tickedKey, ctl.signal);
      if (own) setTickedPlan(own);
    }, 350);
    return () => { clearTimeout(t); ctl.abort(); };
  }, [allKey, tickedKey, retry]);
  /* a plan only counts while it matches exactly what is on screen */
  const fresh = (p: PlanState, key: string) => (p && p.key === key ? p : null), planNow = fresh(mapPlan, mapKey);
  const e = useMemo(() => new Engine(w, s, planNow?.result), [w, s, planNow]);

  /* ---------- follow a path ---------- */
  const [served, setServed] = useState<PathState & { key: string }>({ key: '', hops: null, waiting: false, names: {} }), pathKey = s.path?.join('|') ?? '';
  useEffect(() => {
    if (!host || !s.path || s.path[0] === s.path[1]) return;
    const ctl = new AbortController(), [from, to] = s.path;
    host.graphPath(from, to, ctl.signal).then((p) => {
      const names = Object.fromEntries((p.nodes ?? []).map((n) => (typeof n === 'string' ? [n, n] : [n.id, n.name ?? n.id])));
      const hops = p.found ? (p.edges ?? []).map((x): Hop => ({ a: x.from, z: x.to, verb: verb(x.predicate), back: verb(x.inverse_predicate, 'connects back to'), filters: !!x.can_filter_cross_model })) : null;
      const known = (id: string) => (w.items[id] ? id : w.items['m_' + id] ? 'm_' + id : id);
      setServed({ key: pathKey, waiting: false, names, hops: hops?.map((h) => ({ ...h, a: known(h.a), z: known(h.z) })) ?? null });
    }, (x) => { if (!isAbort(x)) setServed({ key: pathKey, hops: null, waiting: false, names: {}, error: said(x) }); });
    return () => ctl.abort();
  }, [pathKey, w]);
  const path: PathState = !s.path ? { hops: null, waiting: false, names: {} } : !live ? { hops: e.findPath(...s.path), waiting: false, names: {} } : s.path[0] === s.path[1] ? { hops: null, waiting: false, names: {} } : served.key === pathKey ? served : { hops: null, waiting: true, names: {} };

  /* ---------- load again, keeping drafts that still make sense ---------- */
  const reload = async (done: string[] = []) => {
    const next = liveWorld(await host!.snapshot());
    setWorld(next); setNewer(false);
    act((x) => {
      for (const id of done) { const k = id.slice(2); if (id.startsWith('d_')) delete x.drafts[k]; else delete x.dec[id.startsWith('s_') ? 'r_' + k : k]; delete x.tick[id]; }
      x.reqs = structuredClone(next.requests).filter((r) => !done.includes('s_' + r.word)); x.versions = structuredClone(next.versions); x.live = {}; x.fig = null; x.cite = null; x.restore = null; x.undo = null; x.path = null; x.preview = false; x.said = null;
      const keys = new Set([...next.compares.map((c) => c.key), ...x.reqs.map((r) => 'r_' + r.word)]);
      for (const k of Object.keys(x.dec)) if (!keys.has(k)) delete x.dec[k];
      for (const [id, d] of Object.entries(x.drafts)) {
        const slots = next.items[id]?.sentence?.filter((p) => typeof p === 'object') ?? [];
        for (const [k, v] of Object.entries(d)) { if (k === MORE) continue; const slot = slots.find((q) => q.key === k); if (!slot || same(slot.value, v)) delete d[k]; }
        if (!Object.keys(d).length || next.items[id]?.locked) delete x.drafts[id];
      }
      hideLater(x, next);
      if (!next.items[x.sel]) x.sel = next.startAt;
      x.back = x.back.filter((id) => next.items[id]);
      x.cmp = next.compares.find((c) => !x.dec[c.key])?.key ?? '';
    });
  };
  const dropCalls = () => { figCall.current?.abort(); pairCall.current?.abort(); sayCall.current?.abort(); };
  useEffect(() => dropCalls, []);
  const calm = (x: State) => { for (const k of Object.keys(x.live)) if (x.live[k] === 'wait') delete x.live[k]; if (x.fig === 'wait') x.fig = null; if (x.said?.state === 'wait') x.said = null; };

  const helper = w.aiReady && !s.ai ? null : host;
  const api: AppApi = {
    w, s, e, live, helper, act, toast, path, mapPlan: planNow, allPlan: fresh(allPlan, allKey), tickedPlan: fresh(tickedPlan, tickedKey), busy,
    go(id, noBack) {
      dropCalls();
      act((x) => { calm(x); if (!noBack && id !== x.sel) x.back.push(x.sel); if (id !== x.sel) x.said = null; x.sel = id; x.page = 0; x.preview = false; x.path = null; x.tab = 'map'; });
    },
    openTab(tab) { dropCalls(); act((x) => { calm(x); x.tab = tab; }); },
    edit(key, v) {
      act((x) => {
        editValue(x, w, x.sel, key, v);
        x.path = null;
      });
    },
    resetDraft() { act((x) => { delete x.drafts[x.sel]; x.preview = false; x.said = null; }); toast('Draft cleared. Nothing was published.'); },
    describe(wording) {
      const id = s.sel, text = wording.trim();
      if (!text) return;
      sayCall.current?.abort();
      const ctl = (sayCall.current = new AbortController()), here = () => readWording(e, id, text), put = (d: Drafted) => { if (!ctl.signal.aborted) act((x) => applyDrafted(x, w, id, d)); };
      if (!helper) { put(here()); return; }
      act((x) => { x.said = { id, state: 'wait', text: 'Reading your wording', unmatched: [] }; });
      helper.suggestDraft(w.etag, text, id, ctl.signal).then((r) => put(draftedFrom(w, r.patches ?? [], id, r.unmatched)), (x) => {
        if (isAbort(x)) return;
        if (x instanceof HostError && x.status === 404) { put(here()); return; } /* an older service without this helper */
        act((y) => { y.said = x instanceof HostError && x.status === 412 ? null : { id, state: 'none', text: said(x), unmatched: [] }; });
        if (x instanceof HostError && x.status === 412) problem(x);
      });
    },
    decide(key, choice) {
      let text: string;
      if (key.startsWith('r_')) { const r = s.reqs.find((q) => 'r_' + q.word === key)!; text = choice === 'add' ? `"${r.word}" now finds ${e.full(r.to)}.` : 'Moved out of your list. It comes back in 7 days.'; }
      else text = choice === 'later' ? 'Moved out of your list. It comes back in 7 days.' : w.compares.find((c) => c.key === key)!.choices[choice].done;
      if (choice !== 'later') text += ' Added to Publish.';
      else if (live) saveLater((x) => { x[`${w.title}|${key}`] = Date.now() + 7 * 864e5; });
      pairCall.current?.abort();
      act((x) => { calm(x); x.dec[key] = { v: choice }; x.cite = null; x.review = null; x.undo = { key, text }; });
      document.querySelector('#v-decide')?.scrollTo(0, 0);
    },
    undo() {
      const key = s.undo!.key;
      if (live) saveLater((x) => { delete x[`${w.title}|${key}`]; });
      act((x) => { delete x.dec[key]; if (w.compares.some((c) => c.key === key)) { if (x.cmp !== key) x.fig = null; x.cmp = key; } x.undo = null; });
      toast('Undone. It is back on your list.');
    },
    toggleAi() {
      if (live && !w.aiReady) return; /* the top bar explains how to set it up */
      act((x) => { x.ai = !x.ai; });
    },
    ask(word) {
      const add = (count?: number) => act((x) => {
        let r = x.reqs.find((q) => q.word === word);
        if (r) r.count = count ?? r.count + 1; else x.reqs.push((r = { word, count: count ?? 1, to: live ? (e.things()[0]?.id ?? '') : 'net' }));
        const got = live ? found?.find((m) => m.term === word) : undefined;
        if (got?.suggestedTargetId && w.items[got.suggestedTargetId]?.sentence) Object.assign(r, { to: got.suggestedTargetId, suggested: true, plain: 'It is the closest match among your definitions.' });
        if (x.dec['r_' + word]?.v === 'later') delete x.dec['r_' + word];
        r.mine = true;
      });
      let found: Awaited<ReturnType<HostAdapter['missingWord']>>['missingWords'];
      const done = () => toast(`Asked for "${word}". It is on To decide.`);
      if (!host) { add(); done(); } else host.missingWord(word).then((r) => { found = r.missingWords; saveLater((x) => { delete x[`${w.title}|r_${word}`]; }); add(r.count); done(); }, problem);
    },
    checkFigure() {
      const id = s.sel, t = e.item(id);
      figCall.current?.abort();
      const ctl = (figCall.current = new AbortController()), put = (f: State['live'][string]) => { if (!ctl.signal.aborted) act((x) => { x.live[id] = f; }); };
      act((x) => { x.live[id] = 'wait'; });
      if (!host) { setTimeout(() => put({ big: t.sample![0], sub: `${t.sample![1]}. ${w.modelName[t.models[0]]}, only rows you can see.`, at: when() }), 700); return; }
      host.liveFigure(id, ctl.signal).then((f) => put({ big: figure(f), sub: `${f.measure ?? t.name} in ${f.model_name ?? 'the model'}, only rows you can see.`, at: when(f.checked_at) }), (x) => { if (!isAbort(x)) put({ error: said(x) }); });
    },
    checkPair() {
      const c = w.compares.find((x) => x.key === s.cmp)!;
      pairCall.current?.abort();
      const ctl = (pairCall.current = new AbortController()), put = (f: State['fig']) => { if (!ctl.signal.aborted) act((x) => { x.fig = f; }); };
      act((x) => { x.fig = 'wait'; });
      if (!host) { setTimeout(() => put({ ...DEMO_PAIR, foot: `Q4 2026 to date, all regions, only rows you can see. Checked ${when()}.` }), 800); return; }
      host.compareLive(c.left, c.right, ctl.signal).then(({ left, right, note: n }) => {
        const gap = typeof left.value === 'number' && typeof right.value === 'number' ? right.value - left.value : null, units = [c.left, c.right].map((id) => w.source?.ontology?.metrics?.find((m) => m.id === id)?.unit ?? '');
        const lead = gap === null ? 'One side has no figure to compare.' : units[0] !== units[1] ? 'The two sides use different units.' : gap === 0 ? 'Both read the same right now.' : `${gap > 0 ? c.b : c.a} reads ${Math.abs(gap).toLocaleString('en-AU', { maximumFractionDigits: 4 })} higher.`;
        put({ left: figure(left), leftSub: left.model_name ?? c.a, right: figure(right), rightSub: right.model_name ?? c.b, lead, note: n ?? '', foot: `Only rows you can see. Checked ${when(left.checked_at)}.` });
      }, (x) => { if (!isAbort(x)) put({ error: said(x) }); });
    },
    publish() {
      const all = e.pending(), on = all.filter((c) => c.on), name = s.ckName.trim(), left = all.length - on.length, tell = () => toast(`Published ${plural(on.length, 'change')} as ${name}.${left ? ` ${left} still waiting.` : ''}`);
      const top = () => document.querySelector('#v-publish')?.scrollTo(0, 0);
      if (!on.length) return;
      if (!host) { act((x) => samplePublish(x, all)); top(); tell(); return; }
      const plan = fresh(tickedPlan, tickedKey)?.result;
      if (!plan) return;
      setBusy(true);
      host.publishDraft({ base_etag: w.etag, candidate_sha256: plan.candidate_sha256, plan_sha256: plan.plan_sha256, checkpoint_name: name, checkpoint_note: s.ckNote.trim(), force_locked: false })
        .then(async () => { 
          act((x) => { x.ckName = ''; x.ckNote = ''; for (const c of on) x.tick[c.id] = false; });
          try { await reload(on.map((c) => c.id)); top(); tell(); } catch { toast(`Published as ${name}, but this page could not refresh. Reload it to see the new version.`); }
        })
        .catch((x) => {
          if (x instanceof HostError && x.status === 409) { setTickedPlan(null); setRetry((n) => n + 1); toast('This review was out of date, so it has been checked again. Look it over, then publish.'); }
          else if (x instanceof HostError && x.status === 423) toast('A protected item is in this draft. Its owner must publish it.');
          else problem(x);
        }).finally(() => setBusy(false));
    },
    restore(i) {
      const h = s.versions[i], tell = () => toast(`Now using ${h.name}. Your unpublished changes are still here.`);
      if (!host) { act((x) => { sampleRestore(x, w, i); }); tell(); return; }
      setBusy(true);
      host.restore(h.name, w.etag).then(() => reload().then(tell, () => toast(`Now using ${h.name}, but this page could not refresh. Reload it.`))).catch(problem).finally(() => setBusy(false));
    },
    loadTurtle: (signal) => host!.exportTurtle(signal),
  };

  return (
    <AppContext.Provider value={api}>
      <TopBar />
      {newer && <div className="msg warn" id="newer" role="alert" style={{ margin: 0, borderRadius: 0, flex: 'none' }}><Icon name="rev" /><span><b style={{ fontWeight: 600 }}>{NEWER}.</b> Nothing of yours was published or lost. Load it, check your changes, then publish.</span><button className="btn sm" onClick={() => reload().then(() => toast('You have the newest version. Your unpublished changes are still here.'), problem)}>Load newest version</button></div>}
      <main>{s.tab === 'map' ? <MapTab /> : s.tab === 'decide' ? <DecideTab /> : <PublishTab />}</main>
      <div className={`toast ${note.on ? 'on' : ''}`} id="toast" role="status" style={s.tab === 'map' ? undefined : { top: 'auto', bottom: 22 }}>{note.text}</div>
    </AppContext.Provider>
  );
}
