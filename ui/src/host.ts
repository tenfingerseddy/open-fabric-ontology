import type { ApiFigure, ApiMissingWord, ApiPath, CompareFigures, Patch, PlanResult, PublishRequest, Snapshot } from './types';

/** Everything the app asks of the outside world. Nothing here runs a live query unless a person clicks. */
export interface HostAdapter {
  snapshot(signal?: AbortSignal): Promise<Snapshot>;
  planDraft(baseEtag: string, patches: Patch[], signal?: AbortSignal): Promise<PlanResult>;
  publishDraft(req: PublishRequest): Promise<{ ok: boolean; etag?: string; version?: string }>;
  restore(checkpoint: string, baseEtag: string): Promise<{ ok: boolean; etag?: string }>;
  liveFigure(metricId: string, signal?: AbortSignal): Promise<ApiFigure>;
  compareLive(left: string, right: string, signal?: AbortSignal): Promise<CompareFigures>;
  missingWord(term: string): Promise<{ count: number; missingWords?: ApiMissingWord[] }>;
  graphPath(from: string, to: string, signal?: AbortSignal): Promise<ApiPath>;
  exportTurtle(signal?: AbortSignal): Promise<string>;
}

export class HostError extends Error {
  constructor(readonly status: number, message: string) { super(message); }
}

/** Optional hook for a page that embeds this app: another address, or a sign-in token. */
declare global {
  interface Window { openFabricOntologyHost?: { baseUrl?: string; getToken?: () => Promise<string | null> | string | null } }
}

class HttpHost implements HostAdapter {
  private async send(path: string, init: RequestInit = {}): Promise<Response> {
    const host = window.openFabricOntologyHost, token = await host?.getToken?.(), headers = new Headers(init.headers);
    if (token) headers.set('Authorization', `Bearer ${token}`);
    let res: Response;
    try {
      res = await fetch(`${(host?.baseUrl ?? '').replace(/\/$/, '')}${path}`, { ...init, headers, credentials: 'same-origin' });
    } catch (e) {
      if (isAbort(e)) throw e;
      throw new HostError(0, 'The ontology service did not answer.');
    }
    if (res.ok) return res;
    const body = await res.json().catch(() => null);
    throw new HostError(res.status, String(body?.message ?? (typeof body?.error === 'string' ? body.error : '') ?? '') || `The ontology service answered with code ${res.status}.`);
  }
  private get = async <T,>(path: string, signal?: AbortSignal) => (await this.send(path, { signal, cache: 'no-cache' })).json() as Promise<T>;
  private post = async <T,>(path: string, body: unknown, signal?: AbortSignal) =>
    (await this.send(path, { method: 'POST', signal, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })).json() as Promise<T>;

  snapshot = (signal?: AbortSignal) => this.get<Snapshot>('/v1/app/snapshot', signal);
  planDraft = (base_etag: string, patches: Patch[], signal?: AbortSignal) => this.post<PlanResult>('/v1/ontology/plan-draft', { base_etag, patches }, signal);
  publishDraft = (req: PublishRequest) => this.post<{ ok: boolean }>('/v1/ontology/publish-draft', req);
  restore = (checkpoint_name: string, base_etag: string) => this.post<{ ok: boolean }>('/v1/app/restore', { checkpoint_name, base_etag });
  liveFigure = (metric_id: string, signal?: AbortSignal) => this.post<ApiFigure>('/v1/app/live-figure', { metric_id }, signal);
  compareLive = (left_metric_id: string, right_metric_id: string, signal?: AbortSignal) => this.post<CompareFigures>('/v1/app/compare-live', { left_metric_id, right_metric_id }, signal);
  missingWord = (term: string) => this.post<{ count: number; missingWords?: ApiMissingWord[] }>('/v1/app/missing-word', { term });
  graphPath = (from: string, to: string, signal?: AbortSignal) => this.post<ApiPath>('/v1/app/graph-path', { from, to, max_hops: 6 }, signal);
  exportTurtle = async (signal?: AbortSignal) => (await this.send('/v1/app/export?format=turtle', { signal })).text();
}

export const isAbort = (e: unknown) => e instanceof DOMException && e.name === 'AbortError';
export const isDemo = () => location.protocol === 'file:' || new URLSearchParams(location.search).get('demo') === '1';
/** Real workspace over HTTP, or null for the sample workspace, which needs no service at all. */
export const createHost = (): HostAdapter | null => (isDemo() ? null : new HttpHost());
