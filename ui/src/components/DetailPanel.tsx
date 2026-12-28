import { useState } from 'react';
import { useApp } from '../app-context';
import type { Slot } from '../types';
import { Badge, Icon, Strong, Suggested } from './bits';

/** A number inside the sentence. It only counts as a draft while it is a real number. */
function NumberSlot({ slot }: { slot: Slot }) {
  const { e, s, edit } = useApp(), saved = String(e.val(s.sel, slot.key)), [typing, setTyping] = useState<string | null>(null);
  const digits = (typing ?? saved).replace(/[^\d.]/g, ''), bad = !digits || Number.isNaN(+digits);
  return (
    <input className={`txt ${bad ? 'bad' : ''}`} data-slot={slot.key} aria-label={slot.label} aria-invalid={bad} inputMode="numeric" value={typing ?? saved}
      onChange={(ev) => {
        const t = ev.target.value, n = t.replace(/[^\d.]/g, '');
        setTyping(t);
        if (n && !Number.isNaN(+n)) edit(slot.key, e.numberLike(s.sel, slot.key, +n));
      }}
      onBlur={() => setTyping(null)} />
  );
}

function Sentence() {
  const { e, s, edit } = useApp(), t = e.item(s.sel), parts = t.sentence!, off = !!t.locked;
  return parts.map((p, i) => {
    if (typeof p === 'string') return <span key={i}>{`${/^[.,]/.test(p) ? '' : ' '}${p} `}</span>;
    const v = e.val(t.id, p.key), a = { 'data-slot': p.key, 'aria-label': p.label, disabled: off }, tight = typeof parts[i + 1] === 'string' && !/^[.,]/.test(parts[i + 1] as string) ? ' ' : '';
    if (p.options) return <span key={i}><select {...a} value={String(v)} onChange={(ev) => edit(p.key, ev.target.value)}>{p.options.map((o) => <option key={o} value={o}>{p.labels?.[o] ?? o}</option>)}</select>{tight}</span>;
    if (p.chips)
      return <span key={i}>{p.chips.map((c, j) => <span key={c}>{j ? ' ' : ''}<button className="chip" aria-pressed={v.includes(c)} disabled={off} onClick={() => edit(p.key, p.chips!.filter((x) => (x === c ? !v.includes(x) : v.includes(x))))}>{c}</button></span>)}{tight}</span>;
    if (p.input === 'number') return <NumberSlot key={i} slot={p} />;
    return <input key={i} className={`txt ${p.key === 'desc' ? 'wide' : ''}`} {...a} value={String(v)} placeholder={p.key === 'desc' ? 'Say it in one plain sentence' : ''} onChange={(ev) => edit(p.key, ev.target.value)} />;
  });
}

/** Say it, see it: one plain sentence becomes the same draft you could make by hand. Runs on Enter or the button only. */
function Describe() {
  const { s, describe } = useApp(), [text, setText] = useState(''), said = s.said?.id === s.sel ? s.said : null, wait = said?.state === 'wait';
  return (
    <form className="say" id="say" onSubmit={(ev) => { ev.preventDefault(); if (!wait) describe(text); }}>
      <input className="txt" aria-label="Describe a change" placeholder="Describe a change..." autoComplete="off" value={text} onChange={(ev) => setText(ev.target.value)} />
      <button className="btn sm" type="submit" disabled={wait || !text.trim()}>Draft</button>
      <div className="res" id="said" role="status">
        {said && (said.state !== 'drafted' || s.drafts[s.sel]) && <><span className={said.state}>{wait ? <span className="spin" /> : said.state === 'drafted' && <Icon name="ok" />}{said.text}</span>{said.unmatched.length > 0 && <span className="muted">{`Not used: ${said.unmatched.join('; ')}`}</span>}</>}
      </div>
    </form>
  );
}

function LiveBox() {
  const { w, e, s, live, checkFigure } = useApp(), t = e.item(s.sel), f = s.live[t.id], model = w.modelName[t.models[0]] ?? 'the model', draft = !!s.drafts[t.id];
  let body;
  if (f === 'wait') body = <div className="row"><span><span className="spin" /></span><small style={{ flex: 1 }}>{`Asking ${model} for the current figure`}</small></div>;
  else if (f && 'error' in f) body = <><div className="row"><small>No figure came back.</small><button className="btn sm" onClick={checkFigure}>Check again</button></div><small>{f.error}</small></>;
  else if (f) body = <><div className="row"><div><div className="big tnum">{f.big}</div></div><button className="btn sm" onClick={checkFigure}>Check again</button></div><small>{f.sub}</small><small>{`Checked ${f.at}${draft ? '. Uses the published definition, not your draft.' : ''}`}</small></>;
  else if (live && t.type !== 'metric') body = <div className="row"><small>0 live queries on open.<br />Open one of its metrics to check a live figure.</small></div>;
  else body = <div className="row"><small>0 live queries on open.<br />One runs when you click.</small><button className="btn sm" onClick={checkFigure}><Icon name="pulse" />Check live figure</button></div>;
  return <div className="live" id="live">{body}</div>;
}

export function DetailPanel() {
  const { w, e, s, go, resetDraft } = useApp(), id = s.sel, t = e.item(id);
  if (!t.sentence) {
    const items = e.connections(id), model = t.type === 'model';
    return (
      <aside className="panel" id="panel" aria-label="Details"><div className="scr">
        <h2>{t.name}</h2><div className="tags"><span className="bdg plain">{e.kind(id)}</span></div>
        <p style={{ marginTop: 12 }}>{model ? `A Power BI model that feeds ${items.length} business terms and metrics. ${t.desc}` : t.desc}</p>
        <h3>{model ? 'What it feeds' : 'What is in it'}</h3>
        <ul className="rules">{items.map((c) => <li key={c.id} style={{ gridTemplateColumns: 'minmax(0,1fr) auto' }}><button className="link" style={{ textAlign: 'left', overflowWrap: 'anywhere' }} onClick={() => go(c.id)}>{e.full(c.id)}</button><Badge id={c.id} /></li>)}</ul>
      </div></aside>
    );
  }
  const rules = e.rulesOf(id), syn = e.synOf(id), draft = !!s.drafts[id], moreOut = w.live || !s.teamDone.includes('b2') || id !== 'aov' ? '' : ', cancelled orders';
  return (
    <aside className="panel" id="panel" aria-label="Details">
      <div className="scr">
        <h2>{e.name(id)}</h2>
        <div className="tags"><Badge id={id} /><span className={`bdg ${t.type === 'metric' ? 'blue' : 'plain'}`}>{e.kind(id)}</span>{t.locked && <span className="bdg plain"><Icon name="lock" />Protected</span>}</div>
        <h3>{t.type === 'metric' ? 'Why this number?' : 'What this means'}</h3><p>{t.desc}</p>
        <p className="muted" style={{ marginTop: 3 }}>{t.who}</p>
        {s.ai && t.note && e.status(id) === 'rev' && <p style={{ marginTop: 8 }} className="ainote"><Suggested />{` ${t.note}`}</p>}
        <div className={`sent ${draft ? 'dirty' : ''}`} id="sent">
          <h3>{t.locked ? 'Definition' : 'Change the definition'}</h3><div className="line"><Strong>{e.name(id)}</Strong><Sentence /></div>
          {t.locked && <p className="muted" style={{ marginTop: 4 }}>{`Protected. Only ${t.keeper} can change it.`}</p>}
          {!t.locked && <Describe />}
          <div className="dft" id="dft" hidden={!draft}><span>Draft added to Publish</span><button className="btn sm" onClick={resetDraft}>Reset draft</button></div>
        </div>
        {rules.length > 0 && <><h3>Business rules</h3><ul className="rules">{rules.map((r, i) => <li key={i}><b>{r.when}</b><span>{r.text}{r.from && <><br /><span className="bdg plain">{`From ${e.name(r.from)}`}</span></>}{r.draft && <><br /><span className="bdg rev">Draft</span></>}</span></li>)}</ul></>}
        {t.io.length > 0 && <><h3>{t.ioTitle}</h3><dl className="io">{t.io.map(([k, v], i) => [<dt key={i}>{k}</dt>, <dd key={i + '.'} style={{ overflowWrap: 'anywhere' }}>{v + (k === 'Excludes' ? moreOut : '')}</dd>])}</dl></>}
        <h3>Also called</h3><p className="muted">{syn.join(', ') || 'No other names yet'}</p>
      </div>
      <LiveBox />
    </aside>
  );
}
