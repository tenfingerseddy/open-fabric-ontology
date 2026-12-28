import { createContext, useContext, useEffect, useState, type RefObject } from 'react';
import type { Engine } from './engine';
import type { HostAdapter } from './host';
import type { BriefRequest, Hop, PlanResult, State, Tab, Value, World } from './types';

export type PlanState = { key: string; result?: PlanResult; error?: string } | null;
export interface PathState { hops: Hop[] | null; waiting: boolean; names: Record<string, string>; error?: string }

/** One object handed to every screen: what to draw, and what a click does. */
export interface AppApi {
  w: World; s: State; e: Engine; live: boolean;
  /** Edit a copy of the screen state. */
  act(edit: (s: State) => void): void;
  toast(text: string): void;
  go(id: string, noBack?: boolean): void;
  openTab(tab: Tab): void;
  edit(key: string, v: Value): void;
  resetDraft(): void;
  /** Turn a plain sentence into a draft. Never publishes. */
  describe(wording: string): void;
  /** Who answers the small helpers. Null for sample data, or when a person switched Fabric Local AI off: fixed rules in the page answer instead. */
  helper: HostAdapter | null;
  decide(key: string, choice: string): void;
  undo(): void;
  toggleAi(): void;
  ask(word: string): void;
  checkFigure(): void;
  checkPair(): void;
  path: PathState;
  mapPlan: PlanState; allPlan: PlanState; tickedPlan: PlanState;
  publish(): void; restore(i: number): void; busy: boolean;
  loadTurtle(signal: AbortSignal): Promise<string>;
}
export const AppContext = createContext<AppApi>(null!);
export const useApp = () => useContext(AppContext);

/** A suggested brief for one plan or one conflict. The fixed template stays on screen until a checked one arrives, or for good. */
export function useBrief(req: BriefRequest | null): { text?: string; queued?: boolean } {
  const { w, s, helper } = useApp(), ai = w.source?.ai, able = ai?.capabilities?.executiveBriefs ?? !!ai?.notebookConfigured;
  const key = req && helper && s.ai && able ? JSON.stringify(req) : '', [got, setGot] = useState<{ key: string; text?: string; queued?: boolean }>({ key: '' });
  useEffect(() => {
    if (!key) return;
    const ctl = new AbortController(), asked = JSON.parse(key) as BriefRequest;
    helper!.aiBrief(asked, ctl.signal).then((r) => {
      /* only wording that was checked against this exact plan may be shown as suggested */
      const mine = !asked.plan_sha256 || !r.plan_sha256 || r.plan_sha256 === asked.plan_sha256, checked = r.ok && mine && r.suggested === true && r.audited === true && !!r.text;
      setGot({ key, text: checked ? r.text : undefined, queued: !checked && r.queued === true });
    }, () => { /* the template is already on screen */ });
    return () => ctl.abort();
  }, [key]);
  return key && got.key === key ? got : {};
}

/** Close a popover on a click elsewhere or on Escape. */
export function useAway(refs: RefObject<HTMLElement | null>[], close: () => void) {
  useEffect(() => {
    const away = (ev: MouseEvent) => { if (!refs.some((r) => r.current?.contains(ev.target as Node))) close(); }, esc = (ev: KeyboardEvent) => { if (ev.key === 'Escape') close(); };
    document.addEventListener('mousedown', away); document.addEventListener('keydown', esc);
    return () => { document.removeEventListener('mousedown', away); document.removeEventListener('keydown', esc); };
  }, []);
}
