import { Fragment } from 'react';
import { useApp, useBrief } from '../app-context';
import { listOf, people, same, times } from '../engine';
import type { Cell, Compare, Status } from '../types';
import { Badge, Icon, Queued, Strong, Suggested } from './bits';

const MAX_SIDE = 8;
const HeadBadge = ({ s, id }: { s: Status | null; id: string }) => (s === null ? null : s === 'rev' ? <span className="bdg rev">Needs review</span> : <Badge id={id} />);

function CompareCard({ c }: { c: Compare }) {
  const { e, s, act, live, decide, checkPair } = useApp(), dup = c.kind === 'duplicate', f = s.fig, diffs = c.rows.filter((r) => !same(r[1], r[2])), ai = useBrief({ kind: 'conflict', left_id: c.left, right_id: c.right }), why = ai.text ?? (s.ai ? c.ai : undefined);
  const toggle = (k: string) => act((x) => { x.cite = x.cite === k ? null : k; });
  const cell = (t: Cell, side: string, i: number) => {
    let n = 0;
    return t.map((x, j) => {
      if (typeof x === 'string') return x;
      const k = `${side}${i}.${n++}`;
      return <button key={j} className={`ph ${side}`} data-v={k} aria-expanded={s.cite === k} onClick={() => toggle(k)}>{x.phrase}</button>;
    });
  };
  const [where, nth] = (s.cite ?? '').split('.'), other = e.openCompares().find((x) => x.kind === 'duplicate' && x.key !== c.key);
  const official = (side: 'left' | 'right') => <button key={side} className="btn pri" onClick={() => decide(c.key, side)}>{`Make ${side === 'left' ? c.a : c.b} official`}</button>;
  return (
    <div className="card cmp">
      <div className="h"><h2>{c.title}</h2><p className="muted">{c.sub}</p></div>
      <table>
        <colgroup><col className="k" /><col /><col /></colgroup>
        <thead><tr><th><span className="sr">Field</span></th><th>{c.a}<HeadBadge s={c.headBadges[0]} id={c.left} /></th><th>{c.b}<HeadBadge s={c.headBadges[1]} id={c.right} /></th></tr></thead>
        <tbody>
          {c.rows.map((r, i) => {
            const cites = where && +where.slice(1) === i ? c.cites[where]?.[+nth] : undefined;
            return (
              <Fragment key={r[0]}>
                <tr className={same(r[1], r[2]) ? '' : 'diff'}><th scope="row">{r[0]}</th><td>{cell(r[1], 'a', i)}</td><td>{cell(r[2], 'b', i)}</td></tr>
                {cites && <tr className="ct"><td /><td colSpan={2}>{cites.map((q, j) => <div className="cite" key={j}><q>{q.quote}</q><span className={`bdg ${q.tag === 'Needs review' ? 'rev' : 'plain'}`}>{q.tag}</span><span className="muted">{q.source}</span>{q.via && <span className="bdg blue">{q.via}</span>}</div>)}</td></tr>}
              </Fragment>
            );
          })}
          <tr><th scope="row">Status</th><td>{c.statusRow[0]}</td><td>{c.statusRow[1]}</td></tr>
        </tbody>
      </table>
      <div className="why" id="why">{why ? <><Suggested /><span>{why}</span></> : <span><Strong>{`${diffs.length} of ${c.rows.length} fields differ${diffs.length ? ':' : '.'}`}</Strong>{diffs.length ? ` ${listOf(diffs.map((d) => d[0]))}.` : ' The formulas differ inside the models.'}{ai.queued && <>{' '}<Queued /></>}</span>}</div>
      {dup && f === 'wait' && <div className="why"><span className="spin" /><span>Asking both models for the current figure</span></div>}
      {dup && f && f !== 'wait' && 'error' in f && <div className="why"><Icon name="rev" /><span>No live figures came back. {f.error}</span></div>}
      {dup && f && f !== 'wait' && 'left' in f && <>
        <div className="figs" id="figs"><div>Live figure</div><div><div className="big tnum">{f.left}</div><small>{f.leftSub}</small></div><div><div className="big tnum">{f.right}</div><small>{f.rightSub}</small></div></div>
        <div className="gov"><b>{f.lead}</b>{` ${f.note}`}<br /><span className="muted">{f.foot}</span></div>
      </>}
      <div className="foot">
        {dup ? <>
          <button className="btn" onClick={() => decide(c.key, 'same')}>Same thing</button><button className="btn" onClick={() => decide(c.key, 'rename')}>Keep both, rename one</button>{c.winners.map(official)}
          <button className="btn" onClick={() => decide(c.key, 'later')}>Not now</button><span className="sp" /><button className="btn" data-act="fig" disabled={f === 'wait'} onClick={checkPair}><Icon name="pulse" />{f && f !== 'wait' ? 'Check again' : 'Compare live figures'}</button>
        </> : <>
          <button className="btn pri" onClick={() => decide(c.key, 'confirm')}>{live ? 'Confirm this definition' : 'Confirm new definition'}</button><button className="btn" onClick={() => decide(c.key, 'keep')}>{live ? 'Leave it as it is' : 'Keep certified version'}</button><button className="btn" onClick={() => decide(c.key, 'later')}>Not now</button>
          {other && <><span className="sp" /><OpenButton c={other} label={`Back to ${other.short}`} /></>}
        </>}
      </div>
    </div>
  );
}

function OpenButton({ c, label, pri }: { c: Compare; label: string; pri?: boolean }) {
  const { act } = useApp();
  return <button className={`btn ${pri ? 'pri' : ''}`} onClick={() => act((x) => { x.cmp = c.key; x.cite = null; x.review = null; x.fig = null; })}>{label}</button>;
}

function DriftCard({ c, first }: { c: Compare; first: boolean }) {
  const { s, act, live, decide } = useApp(), d = c.drift!, ai = useBrief(s.review === c.key ? { kind: 'conflict', left_id: c.left, right_id: c.right } : null), why = ai.text ?? (s.ai ? d.ai : undefined), toggle = () => act((x) => { x.review = x.review === c.key ? null : c.key; });
  return (
    <div className="card" id={first ? 'drift' : undefined}>
      <span className="bdg rev">Definition needs review</span><h2>{live ? c.title : `${c.short} changed quietly`}</h2><p>{d.text}</p>
      {s.review === c.key ? <>
        {d.certified && d.now && <dl className="fdiff"><div><dt>{live ? c.a : 'Certified'}</dt><dd>{d.certified}</dd></div><div><dt>{live ? c.b : 'Now'}</dt><dd>{d.added ? <>{d.now}<mark>{d.added}</mark></> : <mark>{d.now}</mark>}</dd></div></dl>}
        {why ? <p style={{ marginTop: 9 }}><Suggested />{` ${why}`}</p> : <p className="muted" style={{ marginTop: 9 }}>{d.plain}{ai.queued && <>{' '}<Queued /></>}</p>}
        <div className="acts"><button className="btn pri" onClick={() => decide(c.key, 'confirm')}>{live ? 'Confirm this definition' : 'Confirm new definition'}</button><button className="btn" onClick={toggle}>Cancel</button></div>
      </> : <div className="acts"><button className="btn" onClick={toggle}>Review &amp; confirm</button><OpenButton c={c} label="Open in Compare" /></div>}
    </div>
  );
}

function MissingWords() {
  const { w, e, s, act, decide } = useApp();
  return e.openRequests().slice(0, MAX_SIDE).map((r) => (
    <div className="card req" key={r.word}>
      <span className="bdg blue">Missing word</span><h2>{w.live ? `"${r.word}" was asked for ${times(r.count)}` : `${people(r.count)} searched "${r.word}" this week`}</h2>
      {r.suggested ? <><p>{`Add as another name for ${e.full(r.to)}?`}</p>{s.ai && r.ai ? <p style={{ marginTop: 6 }}><Suggested />{` ${r.ai}`}</p> : <p className="muted" style={{ marginTop: 6 }}>{r.plain}</p>}</>
        : <label>Add as another name for<br /><select style={{ width: '100%', marginTop: 5 }} value={r.to} onChange={(ev) => act((x) => { x.reqs.find((q) => q.word === r.word)!.to = ev.target.value; })}>{e.things().map((i) => <option key={i.id} value={i.id}>{e.full(i.id)}</option>)}</select></label>}
      <div className="acts"><button className="btn pri" disabled={!r.to} onClick={() => decide('r_' + r.word, 'add')}>Add synonym</button><button className="btn" onClick={() => decide('r_' + r.word, 'later')}>Not now</button></div>
    </div>
  ));
}

export function DecideTab() {
  const { w, e, s, act, undo, openTab } = useApp(), cur = w.compares.find((c) => c.key === s.cmp), open = e.openCompares(), waiting = e.pending().length;
  const next = open.find((c) => c.kind === 'drift') ?? open[0], words = e.openRequests();
  let main;
  if (cur && !s.dec[cur.key]) main = <CompareCard c={cur} />;
  else if (!e.openCount())
    main = <div className="card empty"><h2>Nothing left to decide</h2><p className="muted">{waiting ? 'Your decisions are waiting in Publish. Nothing is live until you publish it.' : 'No name clashes, changed formulas or missing words right now.'}</p><button className="btn pri" onClick={() => openTab(waiting ? 'publish' : 'map')}>{waiting ? 'Go to Publish' : 'Go to Map'}</button></div>;
  else main = <div className="card empty"><h2>{cur ? `${cur.short} is off your list` : 'No name clashes'}</h2><p className="muted">{`${e.openCount()} still to decide.`}</p>{next && <OpenButton c={next} pri label={`Open ${next.short} in Compare`} />}</div>;
  const renaming = w.compares.filter((c) => s.dec[c.key]?.v === 'rename' && !s.dec[c.key].pub);
  const rest = open.filter((c) => c.key !== s.cmp), drifts = rest.filter((c) => c.kind === 'drift').slice(0, MAX_SIDE), dups = w.live ? rest.filter((c) => c.kind === 'duplicate').slice(0, MAX_SIDE) : [];
  const hidden = rest.length + words.length - drifts.length - dups.length - Math.min(words.length, MAX_SIDE) - (w.live ? 0 : rest.filter((c) => c.kind === 'duplicate').length), side = drifts.length + dups.length + words.length > 0;
  return (
    <section className="view page" id="v-decide" aria-label="To decide">
      {s.undo && <div className="msg" id="undo"><Icon name="ok" /><span>{s.undo.text}</span><button className="btn sm" onClick={undo}>Undo</button></div>}
      <div className="cols" style={side ? undefined : { gridTemplateColumns: 'minmax(0,1fr)' }}>
        <div>
          {renaming.map((c) => (
            <div className="card done" style={{ marginBottom: 14 }} key={c.key}><h2>{`New name for the ${c.b} version`}</h2><p className="muted" style={{ marginBottom: 8 }}>Change it here if you prefer another. The map and search use it straight away.</p>
              <input className="txt" id="rename" aria-label={`New name for the ${c.b} version`} style={{ width: 320, maxWidth: '100%' }} value={s.names[c.key] ?? c.newName} onChange={(ev) => act((x) => { x.names[c.key] = ev.target.value; })} /></div>
          ))}
          {main}
        </div>
        {side && <div className="side">
          {drifts.map((c, i) => <DriftCard key={c.key} c={c} first={i === 0} />)}
          {dups.map((c) => <div className="card" key={c.key}><span className="bdg rev">Same name, two meanings</span><h2>{c.short}</h2><p>{c.a} and {c.b} each have their own version.</p><div className="acts"><OpenButton c={c} label="Open in Compare" /></div></div>)}
          <MissingWords />
          {hidden > 0 && <p className="muted">{hidden} more will show here as you work through these.</p>}
        </div>}
      </div>
    </section>
  );
}
