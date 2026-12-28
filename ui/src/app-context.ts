import { createContext, useContext } from 'react';
import type { Engine } from './engine';
import type { Hop, PlanResult, State, Tab, Value, World } from './types';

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
