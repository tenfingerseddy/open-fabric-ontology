import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { useApp } from '../app-context';
import type { Engine } from '../engine';
import type { Impact } from '../types';
import { iconShape } from './bits';

/* Always drawn left to right in four columns, so the same item lands in the same place every time. */
const FIRST = 4;
const HEAD = '600 14px', BODY = '400 12.5px', PILL = '600 11.5px';
const measure = document.createElement('canvas').getContext('2d')!;
const width = (t: string, font: string) => { measure.font = `${font} "Segoe UI",Selawik,system-ui,sans-serif`; return measure.measureText(t).width; };
function wrap(text: string, max: number, font: string, hard = max) {
  const out: string[] = [];
  let line = '';
  for (let word of text.split(' ')) {
    if (line && width(`${line} ${word}`, font) > max) { out.push(line); line = ''; }
    /* very long single words, such as raw model names, are cut to fit */
    while (!line && word.length > 4 && width(word, font) > hard) { let n = word.length - 1; while (n > 3 && width(word.slice(0, n), font) > hard) n--; out.push(word.slice(0, n)); word = word.slice(n); }
    line = line ? `${line} ${word}` : word;
  }
  out.push(line);
  return out;
}

type Conn = { id: string; verb: string; back: string; filters: boolean };
interface Box { key: string; id?: string; col: 'part' | 'sel' | 'con' | 'from' | 'path' | 'more'; x: number; y: number; w: number; h: number; cap: string; lines: string[]; lh: number; conn?: Conn; loose?: boolean }
interface Drawing { heads: ReactNode[]; links: ReactNode[]; boxes: Box[] }

function makeBox(e: Engine, id: string, col: Box['col'], x: number, w: number, cap: string, label?: string): Box {
  const big = col === 'sel', lines = wrap(label ?? (big ? e.name(id) : e.full(id)), w - 20 - (e.item(id)?.locked ? 16 : 0), big ? HEAD : BODY, w - 14).slice(0, 8), lh = big ? 18 : 16;
  return { key: id, id, col, x, y: 0, w, cap, lines, lh, h: lines.length * lh + (cap ? 15 : 0) + (big ? 20 : 15) };
}
function stack(boxes: Box[], H: number, top: number) {
  const sum = boxes.reduce((s, b) => s + b.h, 0), gap = Math.min(30, Math.max(5, (H - sum) / (boxes.length + 1)));
  let y = top + Math.max(0, (H - sum - gap * (boxes.length - 1)) / 2);
  for (const b of boxes) { b.y = y; y += b.h + gap; }
}
/** Splits a long list into pages that fit the height of the map. */
function pagesOf(boxes: Box[], H: number) {
  const pages: Box[][] = [[]];
  let used = 0;
  boxes.forEach((b, i) => {
    const pill = i === boxes.length - 1 && pages.length === 1 ? 0 : 33;
    if (used && used + b.h + pill > H) { pages.push([]); used = 0; }
    pages.at(-1)!.push(b); used += b.h + 5;
  });
  return pages;
}
const filterText = (f: boolean) => (f ? 'Can filter across models' : 'Describes a connection');

function drawPath(e: Engine, W: number, H: number, top: number, ids: string[], hops: { verb: string; back: string; filters: boolean }[], names: Record<string, string>, rev: boolean): Drawing {
  const n = ids.length, links: ReactNode[] = [], box = (id: string, x: number, w: number) => makeBox(e, id, 'path', x, w, '', e.item(id) ? undefined : (names[id] ?? id));
  if (n > 3) { /* long paths read top to bottom so verbs keep their room */
    const w = 190, x = Math.round(W / 2 - w / 2 - 60), c = x + w / 2, boxes = ids.map((id) => box(id, x, w)), sum = boxes.reduce((t, b) => t + b.h, 0);
    const gap = Math.min(64, (H + 20 - sum) / (n - 1));
    let y = top + Math.max(0, (H + 20 - sum - gap * (n - 1)) / 2) - 10;
    boxes.forEach((b) => { b.y = y; y += b.h + gap; });
    hops.forEach((h, i) => {
      const y1 = boxes[i].y + boxes[i].h, y2 = boxes[i + 1].y, m = (y1 + y2) / 2, t = rev ? h.back : h.verb, tx = filterText(h.filters), vx = c + 14, px = vx + width(t, '600 13.5px') + 10;
      links.push(<g key={i}>
        <path className={`ln ${h.filters ? '' : 'd'}`} d={`M${c} ${y1 + (rev ? 7 : 2)}V${y2 - (rev ? 2 : 7)}`} /><path className="ah" d={rev ? `M${c} ${y1 + 2}l-4 7h8z` : `M${c} ${y2 - 2}l-4-7h8z`} />
        <text className="vb" style={{ fontSize: 13.5, fontWeight: 600 }} x={vx} y={m + 5}>{t}</text>
        <g className={`pb ${h.filters ? 'f' : 'd'}`}><rect x={px} y={m - 10} width={width(tx, PILL) + 18} height="21" rx="10" /><text x={px + 9} y={m + 4.5}>{tx}</text></g>
      </g>);
    });
    return { heads: [], links, boxes };
  }
  const bw = Math.min(150, (W - 28) * 0.2), gap = n > 1 ? (W - 28 - n * bw) / (n - 1) : 0, y = top + H / 2 - 10;
  const boxes = ids.map((id, i) => { const b = box(id, 14 + i * (bw + gap), bw); b.y = y - b.h / 2; return b; });
  hops.forEach((h, i) => {
    const x1 = boxes[i].x + bw, x2 = boxes[i + 1].x, m = (x1 + x2) / 2, ls = wrap(filterText(h.filters), gap - 34, PILL), pw = Math.max(...ls.map((l) => width(l, PILL))) + 18;
    links.push(<g key={i}>
      <path className={`ln ${h.filters ? '' : 'd'}`} d={`M${x1 + (rev ? 7 : 2)} ${y}H${x2 - (rev ? 2 : 7)}`} /><path className="ah" d={rev ? `M${x1 + 2} ${y}l7-4v8z` : `M${x2 - 2} ${y}l-7-4v8z`} />
      <text className="vb" style={{ fontSize: 14, fontWeight: 600 }} textAnchor="middle" x={m} y={y - 10}>{rev ? h.back : h.verb}</text>
      <g className={`pb ${h.filters ? 'f' : 'd'}`}><rect x={m - pw / 2} y={y + 12} width={pw} height={ls.length * 15 + 7} rx="10" />{ls.map((l, j) => <text key={j} textAnchor="middle" x={m} y={y + 27 + j * 15}>{l}</text>)}</g>
    </g>);
  });
  return { heads: [], links, boxes };
}

function drawEgo(e: Engine, W: number, H: number, top: number, r: Impact | null): Drawing {
  const { sel, page, rev } = e.s, me = e.item(sel), biz = !!me.sentence, heads: ReactNode[] = [], links: ReactNode[] = [], amb = (id?: string) => !!r && !!id && r.hit.has(id);
  const extra = Math.max(0, W - 628), g1 = 20 + extra * 0.05, g2 = 106 + extra * 0.05, room = W - 28 - 2 * g1 - g2, w = [0.215, 0.25, 0.28, 0.255].map((f) => Math.floor(room * f));
  const X = [14, 14 + w[0] + g1, 14 + w[0] + g1 + w[1] + g2, 14 + w[0] + g1 + w[1] + g2 + w[2] + g1];
  ['Part of', 'Selected', 'Connects to', 'Comes from'].forEach((h, i) => heads.push(<text key={h} className="colh" x={X[i]} y="22">{h}</text>));

  const A = me.type === 'area' ? [] : [makeBox(e, 'a_' + me.area, 'part', X[0], w[0], 'Business area')];
  if (me.parent) A.push(makeBox(e, me.parent, 'part', X[0], w[0], 'Is a type of'));
  const s = makeBox(e, sel, 'sel', X[1], w[1], e.kind(sel));

  const cs: Conn[] = e.connections(sel), also = e.w.live ? 'also affects' : 'also moves';
  for (const m of r?.metrics ?? []) if (m !== sel && !cs.some((c) => c.id === m) && !me.from?.includes(m)) cs.push({ id: m, verb: also, back: also, filters: true });
  /* A fact entity can have many links and many measures. Its first page always shows two of the measures too. */
  if (e.w.live && cs.length > FIRST + 1 && !cs.slice(0, FIRST).some((c) => e.item(c.id).type === 'metric')) {
    const lead = cs.filter((c) => e.item(c.id).type === 'metric').slice(0, 2);
    if (lead.length) cs.splice(0, cs.length, ...cs.filter((c) => !lead.includes(c)).slice(0, FIRST - lead.length), ...lead, ...cs.filter((c) => !lead.includes(c)).slice(FIRST - lead.length));
  }
  const toBox = (c: Conn): Box => ({ ...makeBox(e, c.id, 'con', X[2], w[2], ''), conn: c });
  const forced = !!r && r.metrics.length > 0 && cs.some((c) => amb(c.id)), many = cs.length > FIRST + 1;
  let C = cs.map(toBox), pill = '';
  if (many && !forced && page === 0) { C = C.slice(0, FIRST); pill = `+${cs.length - FIRST} more`; }
  else {
    const pages = pagesOf(forced ? [...C].sort((a, b) => Number(amb(b.id)) - Number(amb(a.id))) : C, H);
    if (pages.length === 1) { if (many && !forced) pill = 'Show fewer'; }
    else {
      const at = forced ? page % pages.length : Math.min(page, pages.length) - 1, rest = pages.slice(at + 1).reduce((n, p) => n + p.length, 0);
      C = pages[at]; pill = rest ? `+${rest} more` : forced ? 'Show first' : 'Show fewer';
    }
  }
  if (pill) C.push({ key: 'more', col: 'more', x: X[2], y: 0, w: Math.min(w[2], 96), h: 28, cap: '', lines: [pill], lh: 16 });

  let D = [...me.models.filter((m) => e.item('m_' + m)).map((m) => makeBox(e, 'm_' + m, 'from', X[3], w[3], 'Semantic model')), ...(me.from ?? []).map((f) => makeBox(e, f, 'from', X[3], w[3], 'Official metric'))];
  if (r && biz) for (const m of r.models) if (!me.models.includes(m) && e.item('m_' + m)) D.push({ ...makeBox(e, 'm_' + m, 'from', X[3], w[3], 'Also affected'), loose: true });
  const fits = pagesOf(D, H)[0];
  if (fits.length < D.length) { heads.push(<text key="dmore" className="none" x={X[3] + 80} y="22">{`${fits.length} of ${D.length}`}</text>); D = fits; }
  for (const col of [A, [s], C, D]) stack(col, H, top);
  const none = (key: string, x: number, t: string) => heads.push(<text key={key} className="none" x={x} y={top + H / 2 + 4}>{t}</text>);
  if (!A.length) none('na', X[0], 'Top level');
  if (!C.length) none('nc', X[2], 'No links yet');
  if (!D.length) none('nd', X[3], me.type === 'model' ? 'This is a source' : 'See each item');

  const sy = s.y + s.h / 2, sx = s.x + s.w;
  const elbow = (x1: number, y1: number, xt: number, x2: number, y2: number) => {
    const d = y2 - y1, q = Math.min(7, Math.abs(d) / 2), k = Math.sign(d);
    return Math.abs(d) < 1.5 ? `M${x1} ${y1}H${x2}` : `M${x1} ${y1}H${xt - q}Q${xt} ${y1} ${xt} ${y1 + k * q}V${y2 - k * q}Q${xt} ${y2} ${xt + q} ${y2}H${x2}`;
  };
  A.forEach((b) => links.push(<path key={'a' + b.key} className={`ln ${r ? 'fade' : ''}`} d={elbow(b.x + b.w, b.y + b.h / 2, s.x - g1 / 2, s.x, sy)} />));
  const drawn = C.filter((b) => b.conn), ordered = [...drawn.filter((b) => !amb(b.id)), ...drawn.filter((b) => amb(b.id))];
  ordered.forEach((b) => {
    const y = b.y + b.h / 2, xt = sx + 13, cl = r ? (amb(b.id) ? 'amb' : 'fade') : '', c = b.conn!;
    links.push(<g key={'c' + b.key} className={cl === 'fade' ? 'fade' : ''}>
      <path className={`ln ${c.filters ? '' : 'd'} ${cl}`} d={elbow(sx + (rev ? 6 : 0), sy, xt, b.x - (rev ? 0 : 6), y)} />
      {!rev && <path className={`ah ${cl}`} d={`M${b.x - 1} ${y}l-7-4v8z`} />}
      <text className={`vb ${cl}`} x={xt + 6} y={y - 6}>{wrap(rev ? c.back : c.verb, g2 - 24, '400 12px')[0]}</text>
    </g>);
  });
  if (rev && ordered.length) links.push(<path key="rev" className={`ah ${r?.metrics.length ? 'amb' : ''}`} d={`M${sx + 1} ${sy}l7-4v8z`} />);
  /* sources join from the right, along the foot of the map, so they never cross a verb */
  if (D.length) {
    const foot = Math.min(top + H + 4, Math.max(...[s, ...C, ...D].map((b) => b.y + b.h)) + 9), xt = X[3] - g1 / 2, mx = s.x + s.w / 2;
    D.filter((b) => !b.loose).forEach((b) => {
      const y = b.y + b.h / 2;
      links.push(<path key={'d' + b.key} className={`ln ${r ? (amb(b.id) ? 'amb' : 'fade') : ''}`} d={`M${b.x} ${y}H${xt + 6}Q${xt} ${y} ${xt} ${y + 6}V${foot - 6}Q${xt} ${foot} ${xt - 6} ${foot}H${mx + 6}Q${mx} ${foot} ${mx} ${foot - 6}V${s.y + s.h}`} />);
    });
  }
  return { heads, links, boxes: [...A, s, ...C, ...D] };
}

export function EgoMap() {
  const { e, s, act, go, path } = useApp(), host = useRef<HTMLDivElement>(null), [size, setSize] = useState({ w: 0, h: 0 }), [, fontsIn] = useState(0);
  useLayoutEffect(() => {
    const el = host.current!, read = () => setSize((z) => (z.w === el.clientWidth && z.h === el.clientHeight ? z : { w: el.clientWidth, h: el.clientHeight })), ro = new ResizeObserver(read);
    read(); ro.observe(el);
    document.fonts?.ready.then(() => fontsIn(1));
    return () => ro.disconnect();
  }, []);
  const r = e.ripple(), top = 34, H = size.h - top - 34;
  let d: Drawing = { heads: [], links: [], boxes: [] };
  if (size.w && H > 0) {
    if (s.path) d = drawPath(e, size.w, H, top, path.hops?.length ? [path.hops[0].a, ...path.hops.map((h) => h.z)] : [s.path[0]], path.hops ?? [], path.names, s.rev);
    else d = drawEgo(e, size.w, H, top, r);
  }
  const press = (b: Box) => (b.col === 'more' ? act((x) => { const last = /^Show/.test(b.lines[0]); x.page = last ? 0 : x.page + 1; }) : e.item(b.id!) && go(b.id!));
  return (
    <div className="canvas" id="canvas" ref={host}>
      <svg className="map" id="svg" role="group" aria-label="Map of connections">
        <g id="heads">{d.heads}</g>
        <g id="links"><g className="links" key={`${s.sel}|${s.page}|${s.rev}|${s.path}|${!!r}`}>{d.links}</g></g>
        <g id="boxes">
          {d.boxes.map((b) => {
            const more = b.col === 'more', hot = !more && amb(r, b.id!), cap = b.cap ? 11 : 0, y0 = (b.col === 'sel' ? 10 : 7.5) + cap, delay = { sel: 0, con: 0.09, from: 0.2 }[b.col as string] ?? 0;
            return (
              <g key={b.key} role="button" tabIndex={0} data-act={more ? 'more' : 'go'} data-v={b.id ?? ''}
                className={`box ${more ? 'more' : (e.item(b.id!)?.type ?? 'term')}${b.col === 'sel' ? ' sel' : ''}${hot ? ' amb' : r && !more ? ' fade' : ''}`}
                aria-label={more ? b.lines[0] : e.item(b.id!) ? `${e.full(b.id!)}, ${e.kind(b.id!)}${hot ? ', will change' : ''}` : b.lines.join(' ')}
                style={{ transform: `translate(${b.x}px,${b.y}px)`, transitionDelay: hot ? `${delay}s` : '0s' }}
                onClick={() => press(b)} onKeyDown={(ev) => { if (ev.key === 'Enter' || ev.key === ' ') { ev.preventDefault(); press(b); } }}>
                <rect width={b.w} height={b.h} rx={more ? 14 : 6} />
                {b.cap && <text className="cap" x="10" y={y0}>{b.cap}</text>}
                {b.lines.map((l, j) => <text key={j} x={more ? b.w / 2 : 10} textAnchor={more ? 'middle' : undefined} y={y0 + (b.cap ? 4 : 0) + b.lh * 0.77 + j * b.lh}>{l}</text>)}
                {!more && e.item(b.id!)?.locked && <g className="lock" transform={`translate(${b.w - 21} 7) scale(.85)`}><title>Protected</title>{iconShape('lock')}</g>}
              </g>
            );
          })}
        </g>
      </svg>
      <div className="legend" id="legend">{!s.path && <><span><i />Can filter across models</span><span><i className="d" />Describes a connection</span><span><i className="m" />Official metric</span></>}</div>
    </div>
  );
}
const amb = (r: Impact | null, id: string) => !!r && r.hit.has(id);
