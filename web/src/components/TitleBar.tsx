import { PanelLeft, PanelRight, Plus, X } from 'lucide-react';
import type { Provider, ThreadSummary } from '@/api';
import { cn, isMac } from '@/lib/utils';
import { Button } from './ui';
import { Monogram } from './Monogram';

interface Props {
  tabs: ThreadSummary[];
  activeId: string | null;
  providers: Provider[];
  onSelect: (id: string) => void;
  onClose: (id: string) => void;
  onNew: () => void;
  onSidebar: () => void;
  onInspector: () => void;
}

export function TitleBar({ tabs, activeId, providers, onSelect, onClose, onNew, onSidebar, onInspector }: Props) {
  return (
    <div className="flex h-11 shrink-0 items-center gap-1 px-3">
      <span className="mr-3 flex gap-2" aria-hidden>
        <i className="h-3 w-3 rounded-full bg-[#ff5f57]" />
        <i className="h-3 w-3 rounded-full bg-[#febc2e]" />
        <i className="h-3 w-3 rounded-full bg-[#28c840]" />
      </span>
      <Button variant="quiet" size="icon" aria-label="Toggle sidebar" onClick={onSidebar}>
        <PanelLeft size={15} />
      </Button>
      <div className="ml-2 flex min-w-0 flex-1 items-center gap-1 overflow-x-auto" role="tablist" aria-label="Open threads">
        {tabs.map((t) => {
          const active = t.id === activeId;
          const lead = providers.find((p) => p.id === t.route[0]?.provider_id);
          return (
            <div
              key={t.id}
              className={cn(
                'group flex h-7 min-w-0 max-w-[200px] shrink-0 items-center gap-1.5 rounded-[8px] pl-2 pr-1 text-[12.5px] text-muted',
                active ? 'bg-surface text-fg shadow-sm' : 'hover:bg-raised hover:text-fg',
              )}
            >
              <button type="button" role="tab" aria-selected={active} className="flex min-w-0 items-center gap-1.5" onClick={() => onSelect(t.id)}>
                <Monogram provider={lead} name="?" size={15} />
                <span className="truncate">{t.title || 'New thread'}</span>
              </button>
              <button
                type="button"
                aria-label={`Close ${t.title || 'thread'}`}
                onClick={() => onClose(t.id)}
                className={cn('rounded-[5px] p-0.5 hover:bg-raised', !active && 'opacity-0 group-hover:opacity-100 focus-visible:opacity-100')}
              >
                <X size={12} />
              </button>
            </div>
          );
        })}
        <Button variant="quiet" size="icon" aria-label="New thread" title={`New thread (${isMac ? '⌃⌥N' : 'Alt+N'})`} onClick={onNew}>
          <Plus size={15} />
        </Button>
      </div>
      <Button variant="quiet" size="icon" aria-label="Toggle route panel" onClick={onInspector}>
        <PanelRight size={15} />
      </Button>
    </div>
  );
}
