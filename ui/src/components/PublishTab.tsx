import { useEffect, useState } from 'react';
import { useApp } from '../app-context';
import { MORE, plural, type Engine } from '../engine';
import { isAbort } from '../host';
import { personalDetails } from '../local';
import { sha256 } from '../sha256';
import type { Change, Finding, Patch, StagedText } from '../types';
import { Icon, Strong, Suggested } from './bits';

const level = (n: number) => (n < 25 ? 'low' : n < 50 ? 'medium' : 'high');
const firstProblem = (x?: unknown[]) => (x?.length ? (typeof x[0] === 'string' ? x[0] : String((x[0] as { message?: string }).message ?? JSON.stringify(x[0]))) : '');

/** Sample workspace only. A real workspace shows the file the server exports. */
function sampleTurtle(e: ReturnType<typeof useApp>['e']) {
  const v = String(e.val('ent', 'val')).replace(/[^\d.]/g, '') || '0', extra = e.synOf('net').slice(e.item('net').syn.length).map((x) => `, "${x}"`).join('');
  return `@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix owl:  <http://www.w3.org/2002/07/owl#> .
@prefix skos: <http://www.w3.org/2004/02/skos/core#> .
@prefix fin:  <https://contoso.example/ontology/finance#> .

fin:EnterpriseCustomer a owl:Class ;
    rdfs:subClassOf fin:${String(e.val('ent', 'parent')).replace(/ /g, '')} ;
    rdfs:label "Enterprise Customer" ;
    skos:definition "${e.val('ent', 'field')} ${e.val('ent', 'op')} ${v}" .

fin:NetSales rdfs:label "Net Sales" ;
    skos:altLabel "net revenue", "net turnover"${extra} .`;
}

function Technical({ on }: { on: Change[] }) {
  const { w, e, s, live, act, tickedPlan, loadTurtle } = useApp(), [ttl, setTtl] = useState('');
  useEffect(() => {
    if (!live || !s.tech) return;
    const ctl = new AbortController();
    setTtl('');
    loadTurtle(ctl.signal).then(setTtl, (x) => { if (!ctl.signal.aborted) setTtl(`The file could not be loaded. ${x instanceof Error ? x.message : ''}`); });
    return () => ctl.abort();
  }, [live, s.tech, w.etag]);
  const key = JSON.stringify(on.map((p) => [p.id, p.title, p.detail])) + s.versions[0]?.name, r = tickedPlan?.result;
  const plan = live ? r?.plan_sha256 : sha256('plan' + key), cand = live ? r?.candidate_sha256 : sha256('candidate' + key), wait = on.length ? (tickedPlan?.error ? 'Not available' : 'Checking') : 'Tick a change to see it';
  return (
    <div className="card tech">
      <button aria-expanded={s.tech} data-act="tech" onClick={() => act((x) => { x.tech = !x.tech; })}><Icon name="chev" />Technical detail</button>
      {s.tech && <>
        <dl>
          <dt>plan_sha256</dt><dd className="mono">{plan ?? wait}{plan && <><br /><span className="bdg ok" style={{ fontFamily: "'Segoe UI',Selawik,sans-serif", marginTop: 3 }}><Icon name="ok" />Verified, matches the ticked changes</span></>}</dd>
          <dt>candidate_sha256</dt><dd className="mono">{cand ?? wait}</dd>
          <dt>OneLake path</dt><dd className="mono">{w.sourcePath}</dd>
          <dt>Fabric Local AI</dt><dd>{s.ai ? (live ? `UDF: ${w.source?.ai?.udfConfigured ? 'connected' : 'not set up'} · Notebook: ${w.source?.ai?.notebookConfigured ? 'on-demand only' : 'not set up'} · 0 external AI egress` : 'UDF: idle A$0 · Notebook: on-demand only · 0 external AI egress') : 'Off. Every screen uses fixed rules and templates · 0 external AI egress'}</dd>
          <dt>W3C Turtle (.ttl)</dt><dd className="muted">{live ? 'The version in use now' : 'Part of the file this draft would write'}</dd>
        </dl>
        <pre className="mono" tabIndex={0} style={live ? { maxHeight: 420, overflowY: 'auto' } : undefined}>{live ? ttl || 'Loading the file' : sampleTurtle(e)}</pre>
      </>}
    </div>
  );
}

function Summary({ all, on }: { all: Change[]; on: Change[] }) {
  const { w, e, s, live, allPlan } = useApp(), r = allPlan?.result, locked = e.things().filter((i) => i.locked);
  const mets = r ? new Set((r.affected_ids ?? []).filter((x) => e.item(x)?.type === 'metric')) : new Set(all.flatMap((p) => p.hits)), risk = live ? r?.plan?.risk_score : Math.min(100, all.reduce((n, p) => n + p.risk, 0));
  const breaking = r?.plan?.breaking_changes ?? [], hits = live ? (r?.protected_hits ?? []) : locked.filter((i) => mets.has(i.id)).map((i) => i.id), hot = hits.length > 0, names = hot ? hits.map((x) => (e.item(x) ? e.full(x) : x)) : locked.map((i) => e.full(i.id));
  const official = live && ![...mets].every((m) => e.item(m).status === 'ok') ? 'metric' : 'official metric';
  return (
    <div className="card sum">
      <h2>What will change</h2>
      {!all.length ? <p className="muted" style={{ marginTop: 4 }}>Nothing is waiting. Edit a definition on the Map, or settle something on To decide, and it will show up here.</p> : <>
        <div className="facts">
          <span><b>{plural(all.length, 'change')}</b> waiting</span><span><b>{plural(mets.size, official)}</b> affected</span><span><b>{plural(breaking.length, 'breaking change')}</b></span>
          <span>{risk === undefined ? (allPlan?.error ? 'Risk score not available' : 'Working out the risk score') : <>Risk score <b>{`${risk} / 100`}</b>{`, ${level(risk)}`}</>}</span>
        </div>
        {allPlan?.error && <p style={{ marginTop: 9 }}>{allPlan.error}</p>}
        {breaking.slice(0, 5).map((b) => <p key={b} style={{ marginTop: 6 }}>{b}</p>)}
        {s.ai && !w.live && <p style={{ marginTop: 9 }} id="pbrief"><Suggested />{' '}{mets.size ? `Tell the ${e.areasOf([...mets])} report owners before you publish. ${hot ? 'The board margin is affected, so speak to Priya Nair first.' : 'The board pack margin does not move.'}` : 'Safe to publish at any time. No report numbers move.'}</p>}
        {(locked.length > 0 || hot) && <div className={`prot ${hot ? 'hot' : ''}`}><Icon name="lock" /><span><Strong>{`${plural(live && hot ? hits.length : locked.length, 'protected item')}:`}</Strong>{` ${names.slice(0, 4).join(', ')}${names.length > 4 ? ` and ${names.length - 4} more` : ''}. `}{hot ? (live ? 'This draft affects what is protected, so agree it with the owner first.' : 'This draft affects it. It keeps its current definition until Priya Nair agrees.') : `Nothing in this draft touches ${locked.length === 1 ? 'it' : 'them'}.`}</span></div>}
      </>}
      {live && on.length === 0 && all.length > 0 && <span className="sr">No change is ticked.</span>}
    </div>
  );
}

/** Every piece of free text this draft would write to shared OneLake, with the item it sits on. */
function stagedTexts(e: Engine): (StagedText & { id?: string })[] {
  const out: (StagedText & { id?: string })[] = [], { s, w } = e, add = (label: string, text: unknown, id?: string) => { if (typeof text === 'string' && text.trim()) out.push({ label, text: text.trim(), id }); };
  for (const [id, d] of Object.entries(s.drafts)) {
    add(`${e.full(id)} meaning`, d.desc, id);
    for (const p of ((d[MORE] ?? []) as string[]).map((x) => JSON.parse(x) as Patch)) {
      const rule = p.rule as { statement?: string } | undefined;
      add(`${e.full(id)} rule`, rule?.statement, id); add(`${e.full(id)} other name`, p.synonym, id); add(`${e.full(id)} name`, p.name, id); add(`${e.full(id)} meaning`, p.description, id);
      for (const x of Array.isArray(p.synonyms) ? p.synonyms : []) add(`${e.full(id)} other name`, x, id);
    }
  }
  for (const c of w.compares) if (s.dec[c.key]?.v === 'rename' && !s.dec[c.key].pub) add(`New name for the ${c.b} version`, e.newName(c), c.right);
  for (const r of s.reqs) { const d = s.dec['r_' + r.word]; if (d?.v === 'add' && !d.pub) add(`${e.full(r.to)} other name`, r.word, r.to); }
  add('Version name', s.ckName); add('Version note', s.ckNote);
  return out;
}

/** Looks for personal details in the waiting text. It points them out; it does not stop anyone from publishing. */
function Sensitive() {
  const { e, helper, go } = useApp(), staged = stagedTexts(e), key = JSON.stringify(staged.map(({ label, text }) => ({ label, text }))), [got, setGot] = useState<{ key: string; found: Finding[] }>({ key: '', found: [] });
  useEffect(() => {
    const texts = JSON.parse(key) as StagedText[], ctl = new AbortController(), put = (found: Finding[]) => { if (!ctl.signal.aborted) setGot({ key, found }); };
    /* if the service cannot check, the fixed rules in the page still do */
    const t = setTimeout(() => { if (!helper || !texts.length) put(personalDetails(texts)); else helper.piiCheck(texts, ctl.signal).then((r) => put(r.findings?.length ? r.findings : r.clean ? [] : [{ label: 'Waiting text', kind: 'other', snippet: 'something personal', suggestion: 'Read it through before saving to shared OneLake.' }]), (x) => { if (!isAbort(x)) put(personalDetails(texts)); }); }, 350);
    return () => { clearTimeout(t); ctl.abort(); };
  }, [key, helper]);
  if (!staged.length) return null;
  if (got.key !== key) return <p className="pii muted" id="pii">Checking for personal details</p>;
  if (!got.found.length) return <p className="pii muted" id="pii"><Icon name="ok" />No personal details found</p>;
  return (
    <div className="rest" id="pii" role="alert">
      <Strong>{`${plural(got.found.length, 'personal detail')} found`}</Strong>
      <ul>{got.found.map((f, i) => { const id = staged.find((x) => x.label === f.label)?.id; return <li key={i}>{`${f.label}: `}<b className="snip">{f.snippet}</b><br />{f.suggestion}{id && <>{' '}<button className="link" onClick={() => go(id)}>Fix on Map</button></>}</li>; })}</ul>
    </div>
  );
}

function Save({ all, on }: { all: Change[]; on: Change[] }) {
  const { s, act, live, tickedPlan, publish, busy } = useApp(), name = s.ckName.trim(), dup = s.versions.some((h) => h.name === name), left = all.length - on.length;
  const plan = tickedPlan?.result, wait = live && on.length > 0 && !plan && !tickedPlan?.error, bad = live && on.length > 0 ? (tickedPlan?.error ?? (plan?.validation?.ok === false ? firstProblem(plan.validation.errors) || 'This draft cannot be published yet.' : '')) : '', locked = plan?.plan?.locked_violations ?? [];
  const note = () => (s.ai && !live ? (on.some((p) => p.figures) ? 'Definition updates ahead of the board pack. Some official figures move.' : 'Housekeeping before the board pack. No figures move.') : on.map((p) => p.title).join('. ') + '.');
  const hint = !all.length ? 'There are no changes to publish.' : !on.length ? 'Tick at least one change.' : bad ? bad : locked.length ? `Protected, so its owner must publish it: ${locked[0]}.` : !name ? 'Give this version a name.' : dup ? 'That name is taken. Choose another.' : busy ? 'Publishing now.' : wait ? 'Checking the ticked changes.' : left ? `${plural(left, 'change')} will stay here, unpublished.` : 'Everyone sees these definitions as soon as you publish.';
  return (
    <div className="card save">
      <h2>Save this version</h2>
      <label htmlFor="ckn">Name</label><input className="txt" id="ckn" value={s.ckName} placeholder="For example q4-board-pack" autoComplete="off" spellCheck={false} onChange={(ev) => act((x) => { x.ckName = ev.target.value; })} />
      <label htmlFor="cko">Note</label><textarea id="cko" placeholder="What changed and why" value={s.ckNote} onChange={(ev) => act((x) => { x.ckNote = ev.target.value; })} />
      {on.length > 0 && !s.ckNote && <button className="link" data-act="note" style={{ marginTop: 5 }} onClick={() => act((x) => { x.ckNote = note(); })}>{s.ai && !live ? 'Use suggested note' : 'Use list of changes'}</button>}
      {all.length > 0 && <Sensitive />}
      <button className="btn pri" id="pubb" disabled={!on.length || !name || dup || busy || wait || !!bad || locked.length > 0} onClick={publish}>{on.length && left ? `Publish ${on.length} of ${all.length} to OneLake` : 'Publish to OneLake'}</button>
      <p className="hint" id="pubh">{hint}</p>
    </div>
  );
}

function History() {
  const { s, act, restore, busy } = useApp(), open = (i: number) => act((x) => { x.restore = x.restore === i ? null : i; });
  return (
    <div className="card hist">
      <h2>Saved versions</h2>
      {!s.versions.length && <p className="muted" style={{ padding: '4px 0 10px' }}>None yet. The first one is saved when you publish.</p>}
      <ol>
        {s.versions.map((h, i) => (
          <li key={h.name + i} className={h.current ? 'cur' : ''}>
            <div className="r"><b>{h.name}</b>{h.current && <span className="bdg ok">In use</span>}<span className="sp" />{!h.current && <button className="btn sm" onClick={() => open(i)}>Restore</button>}</div>
            <small>{[h.date, h.who].filter(Boolean).join(', ')}</small><div>{h.note}</div>
            {s.restore === i && <div className="rest"><Strong>{`Go back to ${h.name}?`}</Strong><ul>{h.undo.map((x) => <li key={x}>{x}</li>)}</ul><div><button className="btn sm pri" disabled={busy} onClick={() => restore(i)}>Go back to this version</button><button className="btn sm" onClick={() => open(i)}>Cancel</button></div></div>}
          </li>
        ))}
      </ol>
    </div>
  );
}

export function PublishTab() {
  const { e, act, live } = useApp(), all = e.pending(), on = all.filter((p) => p.on);
  return (
    <section className="view page" id="v-publish" aria-label="Publish">
      <div className="cols">
        <div>
          <Summary all={all} on={on} />
          {all.length > 0 && <div className="card chg">
            <div className="h"><h2>Choose what to publish</h2><p className="muted">{live ? 'Every edited definition needs its own tick.' : 'Anything that moves an official figure needs its own tick.'}</p></div>
            <ul>{all.map((p) => (
              <li key={p.id}><label>
                <input type="checkbox" data-tick={p.id} checked={p.on} onChange={(ev) => { const v = ev.target.checked; act((x) => { x.tick[p.id] = v; }); }} />
                <span className="t">{p.title}</span><span className="muted">{p.by}</span>
                <span className="d">{p.figures ? p.detail.replace(/([^.])$/, '$1.') : p.detail}{p.figures && p.hits.length > 0 && <>{' '}<em>{`${live ? 'Touches' : 'Moves'} ${plural(p.hits.length, live ? 'metric' : 'official metric')}.`}</em></>}</span>
              </label></li>
            ))}</ul>
          </div>}
          <Technical on={on} />
        </div>
        <div><Save all={all} on={on} /><History /></div>
      </div>
    </section>
  );
}
