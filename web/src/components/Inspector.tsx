import { FolderOpen } from 'lucide-react';
import type { Provider, Step, Thread } from '@/api';
import { providerName, seconds } from '@/lib/format';
import { cn } from '@/lib/utils';
import { Monogram } from './Monogram';
import type { Live } from './ThreadView';

type State = { tone: 'ok' | 'danger' | 'live' | 'idle'; label: string; detail?: string };

export function stepStates(route: Step[], providers: Provider[], thread: Thread | null, live: Live | null): State[] {
  const last = [...(thread?.messages ?? [])].reverse().find((m) => m.role === 'assistant');
  return route.map((step) => {
    const name = providerName(providers, step.provider_id);
    if (live) {
      if (live.provider_name === name && live.model === step.model) return { tone: 'live', label: 'Running' };
      const failed = live.notes.find((n) => n.startsWith(`${name}:`));
      return failed ? { tone: 'danger', label: 'Skipped', detail: failed.slice(name.length + 1).trim() } : { tone: 'idle', label: 'Waiting' };
    }
    if (!last) return { tone: 'idle', label: 'Not run yet' };
    if (last.provider_id === step.provider_id && last.model === step.model)
      return { tone: 'ok', label: last.duration_ms != null ? `Answered in ${seconds(last.duration_ms)}` : 'Answered' };
    const failed = last.notes.find((n) => n.startsWith(`${name}:`));
    if (failed) return { tone: 'danger', label: 'Skipped', detail: failed.slice(name.length + 1).trim() };
    return { tone: 'idle', label: 'Not needed' };
  });
}

export function Inspector({ route, providers, thread, live, folder }: {
  route: Step[];
  providers: Provider[];
  thread: Thread | null;
  live: Live | null;
  folder: string;
}) {
  const states = stepStates(route, providers, thread, live);
  return (
    <aside className="flex w-[290px] max-xl:hidden shrink-0 flex-col gap-6 overflow-y-auto px-4 pb-4 pt-3" aria-label="Route">
      <section>
        <h2 className="mb-2 text-[12px] font-medium text-muted">Route, tried in order</h2>
        {route.length === 0 && <p className="text-[12.5px] text-muted">No stops yet. Pick a model in the composer.</p>}
        <ol className="grid gap-1">
          {route.map((step, i) => {
            const p = providers.find((x) => x.id === step.provider_id);
            const s = states[i];
            return (
              <li key={`${step.provider_id}-${step.model}-${i}`} className="rounded-[10px] bg-surface px-3 py-2 shadow-sm">
                <div className="flex items-center gap-2">
                  <Monogram provider={p} size={18} lead={i === 0} />
                  <span className="min-w-0 flex-1 truncate text-[13px] font-medium">{providerName(providers, step.provider_id)}</span>
                  <span
                    className={cn(
                      'h-2 w-2 shrink-0 rounded-full',
                      s.tone === 'ok' && 'bg-ok',
                      s.tone === 'danger' && 'bg-danger',
                      s.tone === 'live' && 'animate-pulse bg-ok',
                      s.tone === 'idle' && 'bg-line',
                    )}
                    aria-hidden
                  />
                </div>
                <div className="mt-0.5 truncate pl-[26px] font-mono text-2xs text-muted">{step.model}</div>
                <div className={cn('pl-[26px] text-[12px]', s.tone === 'danger' ? 'text-danger' : 'text-muted')}>{s.label}</div>
                {s.detail && <div className="pl-[26px] text-[12px] text-muted">{s.detail}</div>}
              </li>
            );
          })}
        </ol>
      </section>
      <section>
        <h2 className="mb-2 text-[12px] font-medium text-muted">Project</h2>
        <div className="flex items-start gap-2 rounded-[10px] bg-surface px-3 py-2 text-[12.5px] shadow-sm">
          <FolderOpen size={14} className="mt-[3px] shrink-0 text-muted" />
          <span className="min-w-0 break-all font-mono text-[12px]">{folder || 'No folder. CLI agents run in Relay’s own directory.'}</span>
        </div>
        {thread && (
          <p className="mt-2 px-1 text-[12px] text-muted">
            {thread.messages.length} messages
          </p>
        )}
      </section>
    </aside>
  );
}
