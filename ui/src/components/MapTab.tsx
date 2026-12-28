import { useApp, useBrief } from '../app-context';
import { DetailPanel } from './DetailPanel';
import { EgoMap } from './EgoMap';
import { NavTree } from './NavTree';
import { Icon, Queued, Suggested } from './bits';

function Bar() {
  const { w, e, s, act, go } = useApp(), last = s.back.at(-1), start = w.startPath;
  return (
    <div className="bar" id="bar">
      {last && <button className="btn sm" aria-label={`Back to ${e.name(last)}`} onClick={() => { act((x) => { x.back.pop(); }); go(last, true); }}><Icon name="back" />Back</button>}
      <button className={`btn sm ${s.rev ? 'on' : ''}`} aria-pressed={s.rev} onClick={() => act((x) => { x.rev = !x.rev; })}><Icon name="swap" />Read backwards</button>
      <button className={`btn sm ${s.path ? 'on' : ''}`} aria-pressed={!!s.path} disabled={!start} title={start ? `${e.name(start[0])} -> ${e.name(start[1])}` : 'Two linked terms are needed first'} onClick={() => act((x) => { x.path = x.path ? null : start; x.preview = false; })}><Icon name="path" />Follow a path</button>
      <span className="sp" />
      {e.item(s.sel).sentence && <button className={`btn sm ${s.preview ? 'on' : ''}`} aria-pressed={s.preview} onClick={() => act((x) => { x.preview = !x.preview; x.path = null; x.page = 0; })}><Icon name="eye" />Preview a change</button>}
    </div>
  );
}

function PathRibbon() {
  const { e, s, act, path } = useApp(), [from, to] = s.path!, terms = e.things().filter((i) => i.type === 'term'), p = path.hops, nm = (id: string) => (e.item(id) ? e.name(id) : (path.names[id] ?? id));
  let line = path.waiting ? 'Looking for a path' : path.error ? path.error : from === to ? 'Pick two different terms' : 'No path joins these two terms yet', note = '';
  if (p?.length) {
    const seq = s.rev ? [...p].reverse().map((h) => [h.z, h.back, h.a]) : p.map((h) => [h.a, h.verb, h.z]), bad = p.find((h) => !h.filters);
    line = nm(seq[0][0]) + seq.map((x) => ` -> ${x[1]} -> ${nm(x[2])}`).join('');
    note = bad ? `Picking a ${nm(bad.z)} will not filter ${nm(bad.a)} figures. That step only describes how the two relate.` : `Every step can filter, so picking a ${nm(to)} narrows ${nm(from)} figures too.`;
  }
  const pick = (id: string, v: string, at: 0 | 1) => <select id={id} value={v} onChange={(ev) => act((x) => { x.path![at] = ev.target.value; })}>{terms.map((i) => <option key={i.id} value={i.id}>{e.full(i.id)}</option>)}</select>;
  return (
    <div id="rib" className="rib" aria-live="polite">
      <div className="hd"><div className="pick"><label htmlFor="pa">From</label>{pick('pa', from, 0)}<label htmlFor="pb">to</label>{pick('pb', to, 1)}</div><div className="acts"><button className="btn sm" onClick={() => act((x) => { x.path = null; })}>Close path</button></div></div>
      <h2 style={{ marginTop: 9 }} id="pathline">{line}</h2><p>{note}</p>
    </div>
  );
}

function Ribbon() {
  const { e, s, act, live, resetDraft, openTab, mapPlan } = useApp();
  const r = e.ripple(), plan = s.drafts[s.sel] && r && mapPlan?.result?.validation?.ok !== false ? mapPlan?.result : undefined;
  const ai = useBrief(plan ? { kind: 'ripple', plan_sha256: plan.plan_sha256, candidate_sha256: plan.candidate_sha256, audience: e.areasOf(r!.metrics) || e.item(s.sel).area } : null);
  if (s.path) return <PathRibbon />;
  if (!r) return <div id="rib" aria-live="polite" />;
  const draft = !!s.drafts[s.sel], b = e.brief(s.sel, r), waiting = live && draft && !mapPlan?.result && !mapPlan?.error, bad = mapPlan?.error ?? (mapPlan?.result?.validation?.ok === false ? 'This draft breaks a rule of the file, so it cannot be published yet.' : ''), risk = mapPlan?.result?.plan?.risk_score;
  return (
    <div id="rib" className="rib amb" aria-live="polite">
      <div className="hd">
        <h2 id="rip">{waiting ? 'Checking what will change' : `What will change: ${e.impactLine(r)}`}</h2>
        <div className="acts">
          {draft ? <><button className="btn sm" onClick={resetDraft}>Reset draft</button><button className="btn sm pri" onClick={() => openTab('publish')}>Review in Publish</button></> : <button className="btn sm" onClick={() => act((x) => { x.preview = false; })}>Close preview</button>}
        </div>
      </div>
      <p id="brief">{(b.suggested || ai.text) && <Suggested />}{bad ? `${bad} ` : ''}{ai.text ?? b.text}{draft && risk !== undefined ? ` Risk score ${risk} / 100.` : ''}{ai.queued && <>{' '}<Queued /></>}</p>
    </div>
  );
}

export function MapTab() {
  const { e, s } = useApp();
  if (!e.item(s.sel)) return <section className="view page" id="v-map-empty"><div className="card empty"><h2>No terms or metrics yet</h2><p className="muted">This workspace has nothing published. Connect a semantic model, then open this page again.</p></div></section>;
  return (
    <section className="view" id="v-map" aria-label="Map">
      <NavTree />
      <div className="mid"><Bar /><EgoMap /><Ribbon /></div>
      <DetailPanel key={s.sel} />
    </section>
  );
}
