import type { ReactNode } from 'react';
import { useApp } from '../app-context';

const PATHS: Record<string, ReactNode> = {
  ok: <path d="m3.5 8.5 3 3 6-7" />,
  rev: <><circle cx="8" cy="8" r="6" /><path d="M8 5v3.5M8 11v.1" /></>,
  auto: <circle cx="8" cy="8" r="4" />,
  lock: <><rect x="3.5" y="7" width="9" height="6.5" rx="1.5" /><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" /></>,
  back: <path d="M9.5 3.5 5 8l4.5 4.5" />,
  chev: <path d="M6 3.5 10.5 8 6 12.5" />,
  swap: <path d="M3 5.5h9.5L10 3M13 10.5H3.5L6 13" />,
  path: <><rect x="1.5" y="5.5" width="4" height="5" rx="1" /><rect x="10.5" y="5.5" width="4" height="5" rx="1" /><path d="M5.5 8h5" /></>,
  eye: <><path d="M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8Z" /><circle cx="8" cy="8" r="2" /></>,
  pulse: <path d="M1.5 8.5h3l2-5 3 9 2-4h3" />,
  area: <path d="M1.5 4.5a1 1 0 0 1 1-1h3.4l1.6 1.8h6a1 1 0 0 1 1 1v5.7a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1Z" />,
  model: <><ellipse cx="8" cy="3.8" rx="5" ry="2" /><path d="M3 3.8v8.4c0 1.1 2.2 2 5 2s5-.9 5-2V3.8M3 8c0 1.1 2.2 2 5 2s5-.9 5-2" /></>,
  term: <path d="M8 1.8 13.5 5v6L8 14.2 2.5 11V5ZM2.7 5.1 8 8.1l5.3-3M8 8.1v6" />,
  metric: <path d="M3.5 13V9M8 13V3M12.5 13V6.5" />,
  shared: <><circle cx="5.8" cy="8" r="4.1" /><circle cx="10.2" cy="8" r="4.1" /></>,
  rules: <path d="M3 4h10M3 8h10M3 12h6" />,
  find: <><circle cx="7" cy="7" r="4.5" /><path d="m10.5 10.5 3.5 3.5" /></>,
};
export const iconShape = (name: string) => PATHS[name];
export const Icon = ({ name, label, cls = '' }: { name: string; label?: string; cls?: string }) => (
  <svg className={`i ${cls}`} viewBox="0 0 16 16" {...(label ? { role: 'img', 'aria-label': label } : { 'aria-hidden': true })}>{PATHS[name]}</svg>
);

export function Badge({ id }: { id: string }) {
  const { e } = useApp(), s = e.status(id);
  if (s === 'ok') return <span className="bdg ok"><Icon name="ok" />Certified</span>;
  if (s === 'rev') return <span className="bdg rev">Needs review</span>;
  if (s === 'auto') return <span className="bdg plain">Not certified yet</span>;
  return <span className="bdg plain">{`Use ${e.officialArea(id)} version`}</span>;
}
export const Suggested = () => <span className="bdg sug">Suggested</span>;
export const Queued = () => <span className="muted queued">Draft queued in Fabric Local AI; template shown now.</span>;
export const Strong = ({ children }: { children: ReactNode }) => <b style={{ fontWeight: 600 }}>{children}</b>;
