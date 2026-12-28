import type { Engine } from './engine';
import type { AiMatch, Drafted, Finding, Patch, Slot, StagedText, Value } from './types';

/* Fixed rules that run in the page: for the sample workspace, and when Fabric Local AI is switched off. No model, no network. */

const words = (t: string) => t.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter((x) => x.length > 2).map((x) => x.replace(/(?<=\w{3})s$/, ''));

/* ---------- related meanings ---------- */
const ALIKE = [
  'sale revenue turnover taking income earning', 'profit margin markup', 'customer client buyer shopper account', 'stock inventory product item good', 'supplier vendor manufacturer',
  'delivery shipment freight shipping consignment', 'order booking purchase basket', 'region territory area', 'invoice bill billing', 'warehouse depot site',
].map((x) => x.split(' '));

export function relatedTo(e: Engine, query: string, limit: number): AiMatch[] {
  const asked = words(query), near = new Set(ALIKE.filter((g) => g.some((x) => asked.includes(x))).flat());
  const score = (id: string) => {
    const name = words(e.name(id)), also = e.synOf(id).flatMap(words), text = words(e.item(id).desc);
    return asked.reduce((n, x) => n + (name.includes(x) ? 3 : also.includes(x) ? 2 : text.includes(x) ? 1 : 0), 0) + (name.some((x) => near.has(x)) ? 2 : also.some((x) => near.has(x)) ? 1 : 0);
  };
  return e.things().map((i) => ({ id: i.id, score: score(i.id) })).filter((x) => x.score > 0)
    .sort((a, b) => b.score - a.score || Number(e.status(b.id) === 'ok') - Number(e.status(a.id) === 'ok')).slice(0, limit);
}

/* ---------- say it, see it ---------- */
const OPS: [RegExp, string][] = [[/^(at least|no less than|a minimum of|minimum)$/i, 'at least'], [/^(more than|over|above|greater than)$/i, 'more than'], [/^(at most|no more than|up to)$/i, 'at most'], [/^(less than|under|below)$/i, 'less than']];
const COMPARE = /\b(at least|no less than|a minimum of|minimum|no more than|more than|over|above|greater than|at most|up to|less than|under|below)\s+(\D{0,3}\d[\d,.]*)\s*(k|m|thousand|million)?\b/i;
const SET_TO = /\b(?:to|is|of|=)\s+(\D{0,3}\d[\d,.]*)\s*(k|m|thousand|million)?\b/i;
const OUT = /\b(?:exclud\w*|leav\w* out|without|ignor\w*|remov\w*)\b/i, IN = /\b(?:includ\w*|keep\w*|count\w*|add\w*)\b/i;
const RULE = /^(?:exclude|leave out|include|count|never|always|only|do not|don't|must)\b/i;
const has = (text: string, part: string) => new RegExp(`(?<![\\p{L}\\p{N}])${part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?![\\p{L}\\p{N}])`, 'iu').test(text);

/** Reads plain sentences against the choices this item really has. Anything it cannot place is handed back, never guessed. */
export function readWording(e: Engine, id: string, prompt: string): Drafted {
  const set: Record<string, Value> = {}, more: Patch[] = [], unmatched: string[] = [], slots = e.slots(id), slot = (k: string) => slots.find((x) => x.key === k), kind = e.item(id).type === 'metric' ? 'metric' : 'concept';
  const pick = (s: Slot | undefined, text: string) => [...(s?.options ?? [])].filter(Boolean).sort((a, b) => (s!.labels?.[b] ?? b).length - (s!.labels?.[a] ?? a).length).find((o) => has(text, s!.labels?.[o] ?? o));
  for (const raw of prompt.split(/(?<=[.;!?])\s+|\n+/)) {
    const line = raw.trim().replace(/[.;!?]+$/, '');
    if (!line) continue;
    const before = JSON.stringify([set, more]), put = (k: string, v?: Value) => { if (v !== undefined) set[k] = v; };
    const alias = /\b(?:also (?:called|known as)|another name(?: for it)? is)\s+["']?([^"']+?)["']?$/i.exec(line), means = slot('desc') && /(?:\bmeans|^meaning(?: is)?:?|^description:?)\s+(.+)$/i.exec(line);
    if (alias) more.push({ op: 'add_synonym', target_kind: kind, target_id: id, synonym: alias[1] });
    else if (means) put('desc', `${means[1][0].toUpperCase()}${means[1].slice(1)}.`);
    else {
      let text = line.replace(e.name(id), 'it');
      const type = /\b(?:type|kind) of (.+?)(?= (?:where|with|that|when)\b|,|$)/i.exec(text), owner = /\b(?:owned by|owner (?:is|to)|belongs to|looked after by)\s+(.+)$/i.exec(text);
      if (type) { put('parent', pick(slot('parent'), type[1])); text = text.replace(type[0], ''); }
      if (owner) { put('owner', pick(slot('owner'), owner[1])); text = text.replace(owner[0], ''); }
      if (slot('val')?.input === 'number') {
        const c = COMPARE.exec(text), n = c ?? SET_TO.exec(text), [digits, unit] = c ? [c[2], c[3]] : [n?.[1], n?.[2]];
        const value = digits ? +digits.replace(/[^\d.]/g, '').replace(/\.$/, '') * (/^k|^t/i.test(unit ?? '') ? 1e3 : /^m/i.test(unit ?? '') ? 1e6 : 1) : NaN;
        if (!Number.isNaN(value)) { put('field', pick(slot('field'), text)); put('val', value.toString()); if (c) put('op', OPS.find(([x]) => x.test(c[1]))?.[1]); }
      }
      for (const s of slots) {
        if (['parent', 'owner', 'field', 'op'].includes(s.key) || s.input) continue;
        if (s.options) put(s.key, pick(s, text));
        const named = s.chips?.filter((x) => has(text, x) || has(text, x.replace(/s$/, ''))) ?? [], now = (set[s.key] ?? e.val(id, s.key)) as string[];
        if (named.length && OUT.test(text)) put(s.key, s.chips!.filter((x) => now.includes(x) || named.includes(x)));
        else if (named.length && IN.test(text)) put(s.key, s.chips!.filter((x) => now.includes(x) && !named.includes(x)));
      }
    }
    if (JSON.stringify([set, more]) !== before) continue;
    if (RULE.test(line)) more.push({ op: 'upsert_rule', rule: { id: `rule.${id.replace(/^\w+\./, '')}_${words(line).join('_').slice(0, 40)}`, name: line.slice(0, 60), statement: `${line}.`, scope: kind, targets: [id], severity: 'must' } });
    else unmatched.push(line);
  }
  return { items: Object.keys(set).length || more.length ? { [id]: { set, more } } : {}, unmatched };
}

/* ---------- personal details ---------- */
const luhn = (t: string) => [...t.replace(/\D/g, '')].reverse().reduce((n, x, i) => n + (i % 2 ? (+x * 2 > 9 ? +x * 2 - 9 : +x * 2) : +x), 0) % 10 === 0;
const LOOKS: [string, RegExp, string, ((t: string) => boolean)?][] = [
  ['email', /[\w.+-]+@[\w-]+(?:\.[\w-]+)+/g, 'Remove the personal email before saving to shared OneLake.'],
  ['card', /\b\d(?:[ -]?\d){12,18}\b/g, 'Remove the card number before saving to shared OneLake.', luhn],
  ['phone', /(?<![\w$,.])(?:\+\d{1,3}[ -]?(?:\(0\)[ -]?)?\d(?:[ -]?\d){7,10}|\(?0[2-478]\)?(?:[ -]?\d){8})(?![\w,])/g, 'Remove the phone number before saving to shared OneLake.'],
];
export const personalDetails = (texts: StagedText[]): Finding[] =>
  texts.flatMap(({ label, text }) => LOOKS.flatMap(([kind, look, suggestion, real]) => (text.match(look) ?? []).filter((x) => !real || real(x)).map((snippet) => ({ label, kind, snippet: snippet.trim(), suggestion }))));
