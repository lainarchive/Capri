import { ArrowRight, ChevronUp, Plus, X } from 'lucide-react';
import { useMemo, useState } from 'react';
import type { Provider, Step } from '@/api';
import { providerName } from '@/lib/format';
import { Button, Input, Popover, PopoverContent, PopoverTrigger } from './ui';
import { Monogram } from './Monogram';

export function RoutePicker({ providers, route, onChange }: {
  providers: Provider[];
  route: Step[];
  onChange: (route: Step[]) => void;
}) {
  const [filter, setFilter] = useState('');
  const options = useMemo(() => {
    const q = filter.toLowerCase();
    return providers
      .filter((p) => p.kind !== 'cli' || p.available)
      .flatMap((p) => p.models.map((model) => ({ provider: p, model })))
      .filter(({ provider, model }) => !q || `${provider.name} ${model}`.toLowerCase().includes(q))
      .slice(0, 60);
  }, [providers, filter]);

  const move = (i: number) => {
    const next = [...route];
    [next[i - 1], next[i]] = [next[i], next[i - 1]];
    onChange(next);
  };

  return (
    <Popover>
      <PopoverTrigger asChild>
        <button
          type="button"
          className="flex min-w-0 items-center gap-1 rounded-md px-1.5 py-1 text-[12.5px] text-muted hover:bg-raised hover:text-fg"
          aria-label="Choose route"
        >
          {route.length === 0 && <span>Choose a model</span>}
          {route.map((step, i) => {
            const p = providers.find((x) => x.id === step.provider_id);
            return (
              <span key={i} className="flex min-w-0 items-center gap-1">
                {i > 0 && <ArrowRight size={12} className="shrink-0 opacity-60" />}
                <Monogram provider={p} name={providerName(providers, step.provider_id)} size={16} lead={i === 0} />
                <span className={i === 0 ? 'truncate text-fg' : 'truncate'}>
                  {p?.kind === 'cli' ? p.name : step.model}
                </span>
              </span>
            );
          })}
        </button>
      </PopoverTrigger>
      <PopoverContent align="start" className="w-[340px]">
        <div className="px-2 pb-1 pt-1.5 text-[12px] font-medium text-muted">Route, tried in order</div>
        {route.length === 0 && <p className="px-2 pb-2 text-[12.5px] text-muted">Pick a model below. Add more to fall back when one fails.</p>}
        <ol className="grid gap-0.5 pb-1">
          {route.map((step, i) => (
            <li key={i} className="group flex items-center gap-2 rounded-md px-2 py-1 hover:bg-raised">
              <span className="w-3 font-mono text-2xs text-muted">{i + 1}</span>
              <Monogram provider={providers.find((p) => p.id === step.provider_id)} name="?" size={18} />
              <span className="min-w-0 flex-1 truncate text-[12.5px]">
                {providerName(providers, step.provider_id)} <span className="text-muted">· {step.model}</span>
              </span>
              {i > 0 && (
                <Button variant="quiet" size="icon" className="h-6 w-6" aria-label="Move up" onClick={() => move(i)}>
                  <ChevronUp size={13} />
                </Button>
              )}
              <Button variant="quiet" size="icon" className="h-6 w-6" aria-label="Remove" onClick={() => onChange(route.filter((_, j) => j !== i))}>
                <X size={13} />
              </Button>
            </li>
          ))}
        </ol>
        <div className="border-t border-line p-1.5">
          <Input autoFocus placeholder="Add provider or model" value={filter} onChange={(e) => setFilter(e.target.value)} />
        </div>
        <ul className="max-h-60 overflow-y-auto pb-1">
          {options.map(({ provider, model }) => (
            <li key={provider.id + model}>
              <button
                type="button"
                className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12.5px] hover:bg-raised"
                onClick={() => onChange([...route, { provider_id: provider.id, model }])}
              >
                <Monogram provider={provider} size={18} />
                <span className="min-w-0 flex-1 truncate">
                  {provider.name} {provider.kind !== 'cli' && <span className="text-muted">· {model}</span>}
                </span>
                <Plus size={13} className="text-muted" />
              </button>
            </li>
          ))}
          {options.length === 0 && (
            <li className="px-2 py-2 text-[12.5px] text-muted">
              No models yet. Add an endpoint in Settings, or install a CLI agent.
            </li>
          )}
        </ul>
      </PopoverContent>
    </Popover>
  );
}
