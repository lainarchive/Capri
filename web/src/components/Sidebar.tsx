import { Moon, Plus, Search, Settings, Sun } from 'lucide-react';
import { forwardRef } from 'react';
import type { Provider, ThreadSummary } from '@/api';
import { ago, folderName, providerName } from '@/lib/format';
import { cn } from '@/lib/utils';
import { Button, Kbd } from './ui';
import { Monogram } from './Monogram';

interface Props {
  providers: Provider[];
  threads: ThreadSummary[];
  activeId: string | null;
  liveId: string | null;
  query: string;
  onQuery: (q: string) => void;
  onSelect: (id: string) => void;
  onNew: () => void;
  onSettings: () => void;
  dark: boolean;
  onTheme: () => void;
}

export const Sidebar = forwardRef<HTMLInputElement, Props>(function Sidebar(props, searchRef) {
  const { providers, threads, activeId, liveId, query, onQuery, onSelect, onNew, onSettings, dark, onTheme } = props;
  const q = query.toLowerCase();
  const shown = threads.filter((t) => !q || `${t.title} ${t.last_message} ${t.project_dir ?? ''}`.toLowerCase().includes(q));
  const groups = new Map<string, ThreadSummary[]>();
  for (const t of shown) {
    const key = folderName(t.project_dir);
    groups.set(key, [...(groups.get(key) ?? []), t]);
  }
  const agents = providers.filter((p) => p.kind !== 'cli' || p.available);

  return (
    <aside className="flex h-full w-[264px] shrink-0 flex-col border-r border-line bg-sidebar">
      <div className="flex h-12 items-center gap-2 px-4">
        <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden className="text-accent">
          <path d="M4 7h9a4 4 0 0 1 0 8H9m0 0 3-3m-3 3 3 3" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
        <span className="text-[14px] font-semibold tracking-tight">Relay</span>
        <Button variant="quiet" size="icon" className="ml-auto" aria-label="New thread" title="New thread (Ctrl+N)" onClick={onNew}>
          <Plus size={16} />
        </Button>
      </div>

      <div className="px-3 pb-2">
        <label className="flex h-8 items-center gap-2 rounded-md border border-line bg-bg px-2.5 text-muted focus-within:border-accent">
          <Search size={14} />
          <input
            ref={searchRef}
            value={query}
            onChange={(e) => onQuery(e.target.value)}
            placeholder="Search threads"
            className="min-w-0 flex-1 bg-transparent text-[13px] text-fg placeholder:text-muted focus:outline-none"
          />
          <Kbd>Ctrl K</Kbd>
        </label>
      </div>

      <nav className="min-h-0 flex-1 overflow-y-auto px-2 pb-3" aria-label="Threads">
        <Section title="Agents">
          {agents.length === 0 && <p className="px-2 py-1 text-[12.5px] text-muted">Nothing connected yet.</p>}
          {agents.map((p) => (
            <button key={p.id} type="button" onClick={onSettings} className="flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-left hover:bg-raised">
              <Monogram provider={p} />
              <span className="min-w-0 flex-1 truncate text-[13px]">{p.name}</span>
              <span className="font-mono text-2xs text-muted">{p.kind === 'cli' ? 'cli' : `${p.models.length} models`}</span>
            </button>
          ))}
        </Section>

        {[...groups].map(([folder, items]) => (
          <Section key={folder} title={folder}>
            {items.map((t) => {
              const lead = t.route[0];
              const live = t.id === liveId;
              return (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => onSelect(t.id)}
                  aria-current={t.id === activeId ? 'page' : undefined}
                  className={cn(
                    'grid w-full grid-cols-[1fr_auto] gap-x-2 rounded-md px-2 py-1.5 text-left hover:bg-raised',
                    t.id === activeId && 'bg-raised',
                  )}
                >
                  <span className="truncate text-[13px]">{t.title || 'New thread'}</span>
                  <span className="flex items-center gap-1.5 font-mono text-2xs text-muted">
                    {live && <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-ok" aria-label="Running" />}
                    {ago(t.updated_at)}
                  </span>
                  <span className="col-span-2 truncate text-2xs text-muted">
                    {lead ? t.route.map((s) => providerName(providers, s.provider_id)).join(' → ') : 'No route'}
                  </span>
                </button>
              );
            })}
          </Section>
        ))}
        {threads.length > 0 && shown.length === 0 && <p className="px-2 py-3 text-[12.5px] text-muted">No threads match.</p>}
      </nav>

      <div className="flex items-center gap-1 border-t border-line p-2">
        <Button variant="quiet" size="sm" className="flex-1 justify-start" onClick={onSettings}>
          <Settings size={14} /> Settings
        </Button>
        <Button variant="quiet" size="icon" aria-label={dark ? 'Use light theme' : 'Use dark theme'} onClick={onTheme}>
          {dark ? <Sun size={14} /> : <Moon size={14} />}
        </Button>
      </div>
    </aside>
  );
});

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="mt-3">
      <div className="truncate px-2 pb-1 text-[12px] font-medium text-muted">{title}</div>
      <div className="grid gap-px">{children}</div>
    </div>
  );
}
