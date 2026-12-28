import { useEffect, useLayoutEffect, useMemo, useRef, type ReactNode } from 'react';
import { useApp } from '../app-context';
import { listOf, plural } from '../engine';
import type { Item, NavKind, State, Status, World } from '../types';
import { Icon } from './bits';

/* Business area -> semantic model -> entities and metrics. Every item has one home; items in 2 or more models are also listed on top. */
const LONG = 12, FIRST = 8;
const KINDS: [NavKind, string][] = [['all', 'All'], ['term', 'Entities'], ['metric', 'Metrics'], ['shared', 'Shared']];
const STATUS: Record<Status, string> = { ok: 'Certified', rev: 'Needs review', old: 'Needs review', auto: 'Not certified yet' };
const RANK: Record<Status, number> = { ok: 0, rev: 1, old: 1, auto: 2 };

/** `also`: shared items this model uses that are listed under another model. */
interface Branch { key: string; model?: Item; items: Item[]; also: number }
/** `solo`: the area is just one model with the same name, so it is drawn as that model. */
interface Area { key: string; name: string; solo: boolean; branches: Branch[] }

const sameName = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();
const isShared = (i: Item) => i.models.length > 1;

function buildTree(w: World): { areas: Area[]; shared: Item[] } {
  const all = Object.values(w.items), things = all.filter((i) => i.sentence), modelOf = (id: string): Item | undefined => w.items['m_' + id];
  if (w.live) { /* the few that someone has looked at come first, then A to Z */
    const metrics = things.filter((i) => i.type === 'metric').sort((a, b) => RANK[a.status] - RANK[b.status] || a.name.localeCompare(b.name, 'en', { numeric: true }));
    things.splice(0, things.length, ...things.filter((i) => i.type !== 'metric'), ...metrics);
  }
  /* a subtype lives next to the entity it is a type of, as long as both belong to the same area */
  const home = (i: Item) => {
    let top = i;
    for (let n = 0, up = i; n < 50 && up.parent && w.items[up.parent]?.area === i.area; n++) top = up = w.items[up.parent];
    const known = top.models.filter(modelOf);
    return known.find((m) => modelOf(m)!.area === i.area) ?? known[0] ?? '';
  };
  const homes = new Map(things.map((i) => [i.id, home(i)])), used = new Set(homes.values()), told = new Set<string>();
  const areas = w.areas.flatMap((name): Area[] => {
    const mine = things.filter((i) => i.area === name), own = all.filter((i) => i.type === 'model' && i.area === name).map((i) => i.id.slice(2));
    const ids = [...new Set([...mine.map((i) => homes.get(i.id)!).filter((m) => !m), ...own.filter((m) => !used.has(m) || mine.some((i) => homes.get(i.id) === m)), ...mine.map((i) => homes.get(i.id)!)])];
    if (!ids.length) return [];
    const branches = ids.map((m): Branch => {
      const also = m && !told.has(m) ? things.filter((i) => isShared(i) && i.models.includes(m) && homes.get(i.id) !== m).length : 0;
      told.add(m);
      return { key: `${name}|${m}`, model: modelOf(m), items: mine.filter((i) => homes.get(i.id) === m), also };
    });
    return [{ key: name, name, solo: branches.length === 1 && !!branches[0].model && sameName(branches[0].model.name, name), branches }];
  });
  return { areas, shared: things.filter(isShared) };
}

/** Subtypes straight after the entity they are a type of, each with how deep it sits. */
function nested(items: Item[]): [Item, number][] {
  const here = new Set(items.map((i) => i.id)), out = new Map<string, [Item, number]>();
  const add = (i: Item, depth: number) => { if (out.has(i.id)) return; out.set(i.id, [i, depth]); for (const k of items) if (k.parent === i.id) add(k, depth + 1); };
  for (const i of items) if (!i.parent || !here.has(i.parent)) add(i, 0);
  for (const i of items) add(i, 0);
  return [...out.values()];
}

export function NavTree() {
  const { w, e, s, act, go } = useApp(), { q, kind, open } = s.nav, r = e.ripple(), tree = useMemo(() => buildTree(w), [w]);
  const box = useRef<HTMLDivElement>(null), find = q.trim().toLowerCase(), change = (edit: (x: State['nav']) => void) => act((x) => edit(x.nav));

  /* ---------- filter ---------- */
  const ofKind = (i: Item) => (kind === 'shared' ? isShared(i) : kind === 'all' || i.type === kind), hits = (i: Item) => !find || [e.name(i.id), ...i.syn].some((t) => t.toLowerCase().includes(find));
  const areas = (kind === 'shared' ? [] : tree.areas).flatMap((a) => {
    const kinds = a.branches.map((b) => ({ ...b, items: b.items.filter(ofKind) })), found = kinds.map((b) => ({ ...b, items: b.items.filter(hits) }));
    /* a matching area or model name shows all of it, unless something inside matches too */
    const whole = find && a.name.toLowerCase().includes(find) && !found.some((b) => b.items.length);
    const branches = kinds.flatMap((b, n) => (whole || (find && !found[n].items.length && b.model?.name.toLowerCase().includes(find)) ? [b] : found[n].items.length || (!find && kind === 'all') ? [found[n]] : []));
    return branches.length ? [{ ...a, branches }] : [];
  });
  const shared = tree.shared.filter((i) => ofKind(i) && hits(i));

  /* ---------- open and closed: while filtering, everything found is open ---------- */
  const at = (key: string) => (find ? '?' : '') + key, isOpen = (key: string, usual = true) => open[at(key)] ?? (!!find || usual), toggle = (key: string, now: boolean) => change((n) => { n.open[at(key)] = !now; });
  const setFind = (text: string) => change((n) => { n.q = text; for (const k of Object.keys(n.open)) if (k[0] === '?') delete n.open[k]; });
  useEffect(() => { box.current?.scrollTo(0, 0); }, [find, kind]);

  /* ---------- whatever is selected anywhere in the app opens here and scrolls into view ---------- */
  const seek = useRef(false);
  useLayoutEffect(() => {
    seek.current = true;
    const item = e.item(s.sel), keys: string[] = [];
    for (const a of tree.areas) {
      const b = a.branches.find((x) => x.items.some((i) => i.id === s.sel) || (item.type === 'model' && x.model?.id === s.sel));
      if (b) keys.push('a:' + a.key, 'b:' + b.key, ...(item.sentence ? [`g:${b.key}|${item.type}`] : []));
      else if ('a_' + a.name === s.sel) keys.push('a:' + a.key);
      if (keys.length) break;
    }
    if (keys.some((k) => !open[k])) change((n) => { for (const k of keys) n.open[k] = true; });
  }, [s.sel, tree]);
  useEffect(() => {
    const el = box.current, rows = el && seek.current ? [...el.querySelectorAll('[aria-current=true]')] : [];
    if (!el || !rows.length) return;
    seek.current = false;
    const view = el.getBoundingClientRect(), spots = rows.map((x) => x.getBoundingClientRect());
    if (!spots.some((x) => x.top >= view.top && x.bottom <= view.bottom)) el.scrollTop += spots.at(-1)!.top - view.top - view.height / 3;
  }, [s.sel, s.nav]);

  /* ---------- rows ---------- */
  const amb = (ids: (string | undefined)[]) => (r && ids.some((id) => id && id !== s.sel && r.hit.has(id)) ? ' amb' : ''), idsOf = (b: Branch) => [b.model?.id, ...b.items.map((i) => i.id)];
  const row = (i: Item, depth = 0, top = false): ReactNode => {
    const st = e.status(i.id), name = e.name(i.id), models = i.models.map((m) => w.modelName[m]).filter(Boolean);
    const facts = [name, STATUS[st], models.length ? `In ${listOf(models)}` : '', i.ownRules ? plural(i.ownRules, 'rule') : '', i.locked ? 'Protected' : ''].filter(Boolean).join('. ');
    return (
      <li key={i.id} className={depth ? 'kid' : ''} style={depth ? { paddingLeft: Math.min(depth, 4) * 14 } : undefined}>
        <button className={`it ${i.type}${amb([i.id])}`} data-act="go" data-v={i.id} aria-current={s.sel === i.id} title={facts} onClick={() => go(i.id)}>
          <span className={`tile ${i.type}`}><Icon name={i.type} label={i.type === 'term' ? 'Entity' : 'Metric'} /></span>
          {top && kind === 'shared' ? <span className="two"><span className="nm">{name}</span><small>{models.join(', ')}</small></span> : <span className="nm">{name}</span>}
          {isShared(i) && (top ? <span className="many">{plural(i.models.length, 'model')}</span> : <span className="many tiny"><Icon name="shared" label={`Shared by ${plural(i.models.length, 'model')}`} />{i.models.length}</span>)}
          {i.locked && <Icon name="lock" cls="lk" label="Protected" />}
          {!top && !!i.ownRules && <span className="rl"><Icon name="rules" label={plural(i.ownRules, 'rule')} />{i.ownRules}</span>}
          <span className="st">{st === 'ok' ? <Icon name="ok" cls="ok" label={STATUS[st]} /> : st !== 'auto' && <i className="dot" role="img" aria-label={STATUS[st]} />}</span>
        </button>
      </li>
    );
  };
  /** Long lists show the first few, plus the selected one, until someone asks for all. */
  const list = (key: string, rows: [Item, number][], word: string, top = false) => {
    const full = !!find || rows.length <= LONG, all = !full && !!open['all:' + key], cut = full || all ? rows : rows.filter(([i], n) => n < FIRST || i.id === s.sel), rest = rows.filter((x) => !cut.includes(x));
    return (
      <>
        <ul>{cut.map(([i, d]) => row(i, d, top))}</ul>
        {!full && <button className={`link all${amb(rest.map(([i]) => i.id))}`} data-act="all" onClick={() => change((n) => { n.open['all:' + key] = !all; })}>{all ? 'Show fewer' : `Show all ${rows.length} ${word}`}</button>}
      </>
    );
  };
  const group = (b: Branch, type: 'term' | 'metric') => {
    const items = b.items.filter((i) => i.type === type), key = `g:${b.key}|${type}`, word = type === 'term' ? 'Entities' : 'Metrics', now = isOpen(key, type === 'term' || items.length <= LONG || kind === 'metric');
    if (!items.length) return null;
    return (
      <div className={`grp ${type}`} key={type}>
        <button className={`gh${now ? '' : amb(items.map((i) => i.id))}`} data-act="tog" aria-expanded={now} onClick={() => toggle(key, now)}><Icon name="chev" cls="cv" />{word}<span className="n">{`\u00b7 ${items.length}`}</span></button>
        {now && list(key, type === 'term' ? nested(items) : items.map((i) => [i, 0]), word.toLowerCase())}
      </div>
    );
  };
  const inside = (b: Branch) => (
    <>
      {group(b, 'term')}{group(b, 'metric')}
      {!find && kind === 'all' && (b.also > 0 ? <p className="also">{`${b.items.length ? 'Also uses' : 'Uses'} ${plural(b.also, 'shared item')}`}</p> : !b.items.length && <p className="also">No entities or metrics yet</p>)}
    </>
  );
  /** The line for an area or a model: the arrow opens and closes it, the name shows it on the map. */
  const head = (key: string, icon: 'area' | 'model', id: string, name: string, count: number, now: boolean, hint: string) => (
    <span className={`hd ${icon}${hint}`}>
      <button className="tw" data-act="tog" aria-expanded={now} aria-label={`Show or hide what is in ${name}`} onClick={() => toggle(key, now)}><Icon name="chev" cls="cv" /></button>
      <button className="to" data-v={id} aria-current={s.sel === id} title={`${name}. ${icon === 'area' ? 'Business area' : 'Semantic model'}`} onClick={() => go(id)}>
        <span className={`tile ${icon}`}><Icon name={icon} label={icon === 'area' ? 'Business area' : 'Semantic model'} /></span><span className="nm">{name}</span><span className="n">{count}</span>
      </button>
    </span>
  );
  const branch = (b: Branch) => {
    if (!b.model) return <div className="br loose" key={b.key}>{inside(b)}</div>;
    const now = isOpen('b:' + b.key);
    return <div className="br" key={b.key}><h3>{head('b:' + b.key, 'model', b.model.id, b.model.name, b.items.length, now, now ? amb([b.model.id]) : amb(idsOf(b)))}</h3>{now && <div className="in">{inside(b)}</div>}</div>;
  };
  const topOpen = isOpen('shared');

  return (
    <nav className="rail" id="rail" aria-label="Areas, models, entities and metrics">
      <div className="flt">
        <div className="fi"><Icon name="find" /><input id="navq" type="search" placeholder="Filter tree..." aria-label="Filter tree" autoComplete="off" value={q} onChange={(ev) => setFind(ev.target.value)} /></div>
        <div className="seg" role="group" aria-label="Show">{KINDS.map(([k, label]) => <button key={k} data-kind={k} aria-pressed={kind === k} onClick={() => change((n) => { n.kind = k; })}>{label}</button>)}</div>
      </div>
      <div className="tree" ref={box}>
        {shared.length > 0 && (
          <section className="shd">
            <h2><button className={topOpen ? '' : amb(shared.map((i) => i.id)).trim()} data-act="tog" aria-expanded={topOpen} onClick={() => toggle('shared', topOpen)}><Icon name="chev" cls="cv" /><Icon name="shared" />Shared across models<span className="n">{shared.length}</span></button></h2>
            {topOpen && list('shared', shared.map((i) => [i, 0]), 'shared items', true)}
          </section>
        )}
        {areas.map((a) => {
          const one = a.solo ? a.branches[0] : undefined, key = 'a:' + a.key, now = isOpen(key), ids = a.branches.flatMap(idsOf), count = a.branches.reduce((n, b) => n + b.items.length, 0);
          return (
            <section className={`ar${one ? ' solo' : ''}`} key={a.key}>
              <h2>{one ? head(key, 'model', one.model!.id, one.model!.name, count, now, now ? amb([one.model!.id]) : amb(ids)) : head(key, 'area', 'a_' + a.name, a.name, count, now, now ? '' : amb(ids))}</h2>
              {now && (one ? <div className="in">{inside(one)}</div> : a.branches.map(branch))}
            </section>
          );
        })}
        {!shared.length && !areas.length && <p className="also none">{find ? `Nothing here matches "${q.trim()}".` : kind === 'shared' ? 'Nothing is shared across models yet.' : 'Nothing of this kind yet.'}{find && <> <button className="link" onClick={() => setFind('')}>Clear filter</button></>}</p>}
      </div>
    </nav>
  );
}
