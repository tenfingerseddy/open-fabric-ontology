import { useEffect, useRef, useState } from 'react';
import { useApp } from '../app-context';
import { plural } from '../engine';
import type { Tab } from '../types';
import { Badge, Icon } from './bits';

const TOOLS: [string, string][] = [
  ['discover', 'Finds models, metrics and terms'], ['peek', 'Checks real values and date ranges'], ['query', 'Gets live figures, as you'], ['explain', 'Shows what drove a change'],
  ['ontology_search', 'Searches terms, rules and other names'], ['ontology_resolve', 'Matches a word to its certified meaning'], ['ontology_lineage', 'Shows where a term comes from and what uses it'],
];

function Search() {
  const { e, s, go, ask, openTab } = useApp();
  const [q, setQ] = useState(''), [open, setOpen] = useState(false), [cur, setCur] = useState(0), box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const away = (ev: MouseEvent) => { if (!box.current?.contains(ev.target as Node)) setOpen(false); };
    const esc = (ev: KeyboardEvent) => ev.key === 'Escape' && setOpen(false);
    document.addEventListener('mousedown', away); document.addEventListener('keydown', esc);
    return () => { document.removeEventListener('mousedown', away); document.removeEventListener('keydown', esc); };
  }, []);
  useEffect(() => { setOpen(false); setQ(''); }, [s.tab]);
  const raw = q.trim(), k = raw.toLowerCase();
  const hits = !k || !open ? [] : e.things().map(({ id }) => {
    const n = e.name(id).toLowerCase(), alias = e.synOf(id).find((x) => x.toLowerCase().includes(k));
    return { id, alias, score: n === k ? 0 : n.startsWith(k) ? 1 : alias?.toLowerCase() === k ? 1.5 : n.includes(k) ? 2 : alias ? 3 : 9 };
  }).filter((x) => x.score < 9).sort((a, b) => a.score - b.score || Number(e.status(b.id) === 'ok') - Number(e.status(a.id) === 'ok')).slice(0, 6);
  const at = Math.min(cur, Math.max(0, hits.length - 1)), pick = (id: string) => { setOpen(false); setQ(''); go(id); };
  return (
    <div className="search" role="search" ref={box}>
      <Icon name="find" />
      <input id="q" type="text" placeholder="Search terms and metrics..." aria-label="Search terms and metrics" autoComplete="off" spellCheck={false} value={q} onFocus={() => setOpen(true)}
        onChange={(ev) => { setQ(ev.target.value); setCur(0); setOpen(true); }}
        onKeyDown={(ev) => {
          if (ev.key === 'Escape') { setOpen(false); setQ(''); }
          if (ev.key === 'ArrowDown' || ev.key === 'ArrowUp') { ev.preventDefault(); setCur(Math.max(0, Math.min(hits.length - 1, at + (ev.key === 'ArrowDown' ? 1 : -1)))); }
          if (ev.key === 'Enter' && hits[at]) pick(hits[at].id);
        }} />
      <div className="drop" id="drop" hidden={!open || !k}>
        {hits.map((h, j) => (
          <button key={h.id} className={`hit ${j === at ? 'cur' : ''}`} onClick={() => pick(h.id)}>
            <span className="r1"><span>{e.full(h.id)}</span><span className="muted" style={{ fontWeight: 400 }}>{e.item(h.id).area}</span><Badge id={h.id} /></span>
            <span className="r2" style={{ display: 'block' }}>{`${h.score === 3 || h.score === 1.5 ? `Also called "${h.alias}". ` : ''}${e.item(h.id).short}`}</span>
          </button>
        ))}
        {!hits.length && (
          <div className="nomatch">
            <h2>{`No match yet for '${raw}'`}</h2>
            {s.reqs.some((r) => r.word === k && r.mine) ? (
              <><p className="muted">You asked for this. It is on To decide, waiting for a data owner.</p><button className="btn" onClick={() => { setOpen(false); setQ(''); openTab('decide'); }}>Open To decide</button></>
            ) : (
              <><p className="muted">Ask, and a data owner can link it to the right term. We keep the word, not your name.</p><button className="btn pri" onClick={() => ask(k)}>Ask for this</button></>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

function Assistants() {
  const { w, toast } = useApp(), [open, setOpen] = useState(false), pop = useRef<HTMLDivElement>(null), btn = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const away = (ev: MouseEvent) => { const t = ev.target as Node; if (!pop.current?.contains(t) && !btn.current?.contains(t)) setOpen(false); };
    const esc = (ev: KeyboardEvent) => ev.key === 'Escape' && setOpen(false);
    document.addEventListener('mousedown', away); document.addEventListener('keydown', esc);
    return () => { document.removeEventListener('mousedown', away); document.removeEventListener('keydown', esc); };
  }, []);
  const copy = async (k: string) => {
    try { await navigator.clipboard.writeText(w.setup[k]); toast(`Copied the ${k} setup line.`); } catch { toast('Copy is blocked here. Select the line and copy it.'); }
  };
  return (
    <>
      <button ref={btn} className="mcp" id="mcpb" aria-expanded={open} onClick={() => setOpen(!open)}>MCP Connected</button>
      <div className="pop" id="pop" ref={pop} hidden={!open}>
        <h2>Use these definitions in your own assistant</h2>
        <p className="muted">7 tools, all read-only. Nothing here can change or publish a definition.</p>
        <dl>{TOOLS.map(([a, b]) => [<dt key={a} className="mono" style={{ fontWeight: 600 }}>{a}</dt>, <dd key={a + '.'}>{b}</dd>])}</dl>
        {Object.entries(w.setup).map(([k, v]) => <div className="cfg" key={k}><b style={{ fontWeight: 600 }}>{k}</b><code>{v}</code><button className="btn sm" onClick={() => copy(k)}>Copy</button></div>)}
      </div>
    </>
  );
}

export function TopBar() {
  const { w, s, e, openTab, toggleAi } = useApp(), models = Object.keys(w.modelName).length;
  const tabs: [Tab, string][] = [['map', 'Map'], ['decide', `To decide (${e.openCount()})`], ['publish', `Publish (${e.pending().length})`]];
  return (
    <header className="top">
      <div className="brand">
        <svg width="26" height="26" viewBox="0 0 26 26" aria-hidden="true"><rect x="1" y="9" width="9" height="8" rx="2" fill="#117865" /><rect x="16" y="2" width="9" height="8" rx="2" fill="#0F6CBD" /><rect x="16" y="16" width="9" height="8" rx="2" fill="#D88C00" /><path d="M10 13h3M13 6v14M13 6h3M13 20h3" stroke="#605E5C" strokeWidth="1.5" fill="none" /></svg>
        <div><h1>Open Fabric Ontology</h1><p>{`${w.title} · ${plural(models, 'Semantic Model')}`}</p></div>
      </div>
      <Search />
      <nav className="tabs" role="tablist" id="tabs">{tabs.map(([k, l]) => <button key={k} role="tab" aria-selected={s.tab === k} onClick={() => openTab(k)}>{l}</button>)}</nav>
      <div className="right">
        <button className="sw" id="ai" role="switch" aria-checked={s.ai} onClick={toggleAi}>Fabric Local AI:<i /><b>{s.ai ? 'On' : 'Off'}</b></button>
        <Assistants />
      </div>
    </header>
  );
}
