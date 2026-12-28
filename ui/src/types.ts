/* ---------- API shapes (see the app API contract) ---------- */
export type ServedState = 'auto' | 'certified' | 'conflicted';

export interface OntModel {
  modelId: string; name: string; workspaceName?: string; domain?: string; namespace?: string | null;
  status?: string; refreshGen?: string; locked?: boolean;
}
export interface OntConcept {
  id: string; name: string; description?: string; synonyms?: string[]; namespace?: string | null; extends?: string | null;
  bindings?: { modelId: string; table: string }[]; state?: ServedState; locked?: boolean;
}
export interface OntMetric {
  id: string; name: string; description?: string; synonyms?: string[]; namespace?: string | null; unit?: string | null;
  ownerModelId?: string | null; ownerTeam?: string | null; safety?: { additivity?: string };
  bindings?: { modelId: string; table: string; measure: string; role?: string; defaultDateAxis?: string | null; formulaSummary?: string | null }[];
  state?: ServedState; locked?: boolean;
}
export interface OntLink {
  id: string; conceptId?: string; predicate?: string | null; inversePredicate?: string | null;
  fromConceptId?: string | null; toConceptId?: string | null; joinSafety?: string; description?: string; state?: ServedState;
}
export interface OntRule {
  id: string; name: string; statement: string; namespace?: string | null; scope: string; targets?: string[];
  severity: string; tags?: string[]; state?: ServedState; locked?: boolean; provenance?: { actor?: string; updatedAt?: string };
}
export interface Ontology {
  version?: string; namespaces?: { id: string; name: string; ownerTeam?: string | null }[];
  models?: OntModel[]; concepts?: OntConcept[]; metrics?: OntMetric[]; links?: OntLink[]; rules?: OntRule[];
}
export interface ApiConflict { id: string; kind: string; title?: string; leftId: string; rightId?: string | null; summary?: string }
export interface ApiMissingWord { term: string; count: number; suggestedTargetId?: string | null; suggestedTargetName?: string | null; suggestedTargetKind?: string | null }
export interface ApiCheckpoint { name: string; version?: string; sha256?: string; createdAt?: string; creator?: string; description?: string }
export interface Snapshot {
  etag: string; version?: string; source?: string; sourcePath?: string | null; workspace?: string; ontology?: Ontology;
  conflicts?: ApiConflict[]; missingWords?: ApiMissingWord[]; checkpoints?: ApiCheckpoint[];
  ai?: { mode?: string; udfConfigured?: boolean; notebookConfigured?: boolean; externalMcpTools?: number; capabilities?: { semanticSearch?: boolean; piiCheck?: boolean; executiveBriefs?: boolean; sayItSeeIt?: boolean } };
  mcp?: { httpEndpoint?: string | null; tools?: string[] };
}
export type Patch = { op: string } & Record<string, unknown>;
export interface PlanResult {
  ok: boolean; base_etag: string; candidate_sha256: string; plan_sha256: string;
  validation?: { ok: boolean; errors?: unknown[]; warnings?: unknown[] };
  plan?: { risk_score?: number; risk_level?: string; breaking_changes?: string[]; locked_violations?: string[] };
  affected_ids?: string[]; affected_models?: string[]; protected_hits?: string[]; plain_summary?: string;
}
export interface PublishRequest {
  base_etag: string; candidate_sha256: string; plan_sha256: string; checkpoint_name: string; checkpoint_note: string;
  creator?: string; force_locked: boolean;
}
export interface ApiFigure { ok?: boolean; metric_id?: string; value?: number | null; formatted?: string | null; model_name?: string; measure?: string; checked_at?: string; error?: string }
export interface CompareFigures { left: ApiFigure; right: ApiFigure; note?: string }
export interface ApiPath {
  found: boolean; hops?: number; nodes?: ({ id: string; name?: string } | string)[];
  edges?: { from: string; to: string; predicate?: string; inverse_predicate?: string; can_filter_cross_model?: boolean; description?: string }[];
}

/* ---------- Fabric Local AI: it suggests, the reviewed plan decides ---------- */
export interface AiMatch { id: string; kind?: string; name?: string; score?: number; reason?: string }
export interface BriefRequest { kind: 'ripple' | 'conflict'; plan_sha256?: string; candidate_sha256?: string; left_id?: string; right_id?: string; audience?: string }
export interface BriefResult { ok: boolean; source?: string; suggested?: boolean; audited?: boolean; queued?: boolean; text?: string; plan_sha256?: string | null }
export interface SuggestResult { ok: boolean; source?: string; summary?: string; patches?: Patch[]; unmatched?: string[]; plan_preview?: PlanResult | null }
export interface StagedText { label: string; text: string }
export interface Finding { label: string; kind: string; snippet: string; suggestion: string }
export interface PiiResult { ok: boolean; source?: string; clean: boolean; findings?: Finding[] }
/** A sentence turned into edits: values for the sentence builder, plus patches it has no box for. */
export interface Drafted { items: Record<string, { set: Record<string, Value>; more: Patch[] }>; unmatched: string[] }

/* ---------- what the screens draw (same shape for sample and real workspaces) ---------- */
export type Value = string | string[];
export interface Slot {
  key: string; label: string; value: Value;
  options?: string[]; labels?: Record<string, string>; chips?: string[]; input?: 'number' | 'text';
  /** Changing it moves no figures (for example the owner). */
  soft?: boolean;
}
export type ItemType = 'term' | 'metric' | 'model' | 'area';
export type Status = 'ok' | 'rev' | 'auto' | 'old';
export interface Rule { when: string; text: string; from?: string; draft?: boolean }
export interface Item {
  id: string; name: string; type: ItemType; area: string; status: Status; models: string[];
  desc: string; short: string; syn: string[]; who: string; keeper: string;
  sentence?: (string | Slot)[]; rules: Rule[]; ioTitle: string; io: [string, string][];
  parent?: string; from?: string[]; ruleParents?: string[]; locked?: boolean; note?: string;
  /** Rules written for this item itself, not for its whole model or team. */
  ownRules?: number;
  sample?: [string, string];
}
/** `filters`: a pick on one side narrows figures on the other. Otherwise the link only describes. */
export interface Edge { a: string; verb: string; back: string; z: string; filters: boolean }
export interface Hop { a: string; z: string; verb: string; back: string; filters: boolean }
export interface Cite { quote: string; tag: string; source: string; via?: string }
export type Cell = (string | { phrase: string })[];
export interface Choice { title: string; detail: string; risk: number; hits: string[]; done: string }
export interface Compare {
  key: string; kind: 'duplicate' | 'drift'; short: string; title: string; sub: string;
  a: string; b: string; left: string; right: string; winners: ('left' | 'right')[];
  headBadges: [Status | null, Status | null];
  rows: [string, Cell, Cell][]; cites: Record<string, Cite[][]>; statusRow: [string, string];
  ai?: string; plain?: string; choices: Record<string, Choice>; newName: string;
  drift?: { text: string; certified?: string; now?: string; added?: string; ai?: string; plain: string };
}
export interface Request { word: string; count: number; to: string; suggested?: boolean; ai?: string; plain?: string; mine?: boolean }
export interface Version { name: string; date: string; who: string; note: string; current: boolean; undo: string[]; saved?: Saved }
export interface Saved { pub: Record<string, Record<string, Value>>; dec: Record<string, Decision>; words: string[] }
export interface Decision { v: string; pub?: boolean }
export interface World {
  live: boolean; etag: string; title: string; items: Record<string, Item>; edges: Edge[];
  /** What each item is worked out from. Drives Ripple. */
  deps: Record<string, string[]>;
  areas: string[]; compares: Compare[]; requests: Request[]; versions: Version[];
  startAt: string; startPath: [string, string] | null; modelName: Record<string, string>;
  aiReady: boolean; sourcePath: string; tools: string[]; setup: Record<string, string>; source?: Snapshot;
}

export type Figure = 'wait' | { big: string; sub: string; at: string } | { error: string };
export type PairFigure = 'wait' | { left: string; leftSub: string; right: string; rightSub: string; lead: string; note: string; foot: string } | { error: string };
export type Tab = 'map' | 'decide' | 'publish';
/** The list on the left: what is typed, which kind is shown, and what a person opened or closed. */
export type NavKind = 'all' | 'term' | 'metric' | 'shared';
export interface Nav { q: string; kind: NavKind; open: Record<string, boolean> }
export interface State {
  nav: Nav;
  tab: Tab; sel: string; back: string[]; page: number; rev: boolean; path: [string, string] | null; preview: boolean; ai: boolean;
  drafts: Record<string, Record<string, Value>>; pub: Record<string, Record<string, Value>>;
  tick: Record<string, boolean>; team: string[]; teamDone: string[];
  dec: Record<string, Decision>; undo: { key: string; text: string } | null; names: Record<string, string>;
  live: Record<string, Figure>; fig: PairFigure | null; cite: string | null; cmp: string; review: string | null;
  /** What came of the last "Describe a change" on this item. */
  said: { id: string; state: 'wait' | 'drafted' | 'none'; text: string; unmatched: string[] } | null;
  reqs: Request[]; versions: Version[]; tech: boolean; restore: number | null; ckName: string; ckNote: string;
}
export interface Impact { hit: Set<string>; metrics: string[]; models: string[]; locked: string[]; summary?: string }
export interface Change { id: string; title: string; detail: string; by: string; risk: number; figures: boolean; hits: string[]; on: boolean }
