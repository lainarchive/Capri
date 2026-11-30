import { Check, RefreshCw, Trash2 } from 'lucide-react';
import { useState, type FormEvent } from 'react';
import { api, type Kind, type Provider } from '@/api';
import { cn } from '@/lib/utils';
import { Button, Dialog, Field, Input } from './ui';
import { Monogram } from './Monogram';

type Tab = 'endpoints' | 'agents' | 'appearance';

export function Settings({ open, onOpenChange, providers, onChanged, dark, onDark }: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  providers: Provider[];
  onChanged: () => void;
  dark: boolean;
  onDark: (dark: boolean) => void;
}) {
  const [tab, setTab] = useState<Tab>('endpoints');
  const tabs: [Tab, string][] = [
    ['endpoints', 'Endpoints'],
    ['agents', 'CLI agents'],
    ['appearance', 'Appearance'],
  ];
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Settings" className="h-[600px]">
      <div className="flex min-h-0 flex-1">
        <nav className="w-44 shrink-0 border-r border-line bg-sidebar p-2" aria-label="Settings sections">
          {tabs.map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => setTab(id)}
              aria-current={tab === id ? 'page' : undefined}
              className={cn('block w-full rounded-md px-2.5 py-1.5 text-left text-[13px] hover:bg-raised', tab === id && 'bg-raised font-medium')}
            >
              {label}
            </button>
          ))}
        </nav>
        <div className="min-w-0 flex-1 overflow-y-auto p-5">
          {tab === 'endpoints' && <Endpoints providers={providers.filter((p) => p.kind !== 'cli')} onChanged={onChanged} />}
          {tab === 'agents' && <Agents providers={providers.filter((p) => p.kind === 'cli')} />}
          {tab === 'appearance' && (
            <section>
              <h2 className="text-[14px] font-semibold">Theme</h2>
              <div className="mt-3 flex gap-2">
                {[false, true].map((d) => (
                  <Button key={String(d)} variant={dark === d ? 'primary' : 'outline'} onClick={() => onDark(d)}>
                    {d ? 'Dark' : 'Light'}
                  </Button>
                ))}
              </div>
            </section>
          )}
        </div>
      </div>
    </Dialog>
  );
}

const presets: { label: string; kind: Kind; base_url: string }[] = [
  { label: 'OpenRouter', kind: 'openai', base_url: 'https://openrouter.ai/api/v1' },
  { label: 'Ollama', kind: 'openai', base_url: 'http://localhost:11434/v1' },
  { label: 'LM Studio', kind: 'openai', base_url: 'http://localhost:1234/v1' },
  { label: 'Groq', kind: 'openai', base_url: 'https://api.groq.com/openai/v1' },
  { label: 'DeepSeek', kind: 'openai', base_url: 'https://api.deepseek.com/v1' },
  { label: 'Anthropic', kind: 'anthropic', base_url: 'https://api.anthropic.com' },
];

function Endpoints({ providers, onChanged }: { providers: Provider[]; onChanged: () => void }) {
  const [kind, setKind] = useState<Kind>('openai');
  const [name, setName] = useState('');
  const [baseUrl, setBaseUrl] = useState('');
  const [key, setKey] = useState('');
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);

  const run = async (job: () => Promise<void>) => {
    setBusy(true);
    setStatus(null);
    try {
      await job();
    } catch (e) {
      setStatus({ ok: false, text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(false);
    }
  };

  const test = () =>
    run(async () => {
      const r = await api.testProvider({ kind, base_url: baseUrl, api_key: key || undefined });
      setStatus({ ok: true, text: `Connected. ${r.models.length} models available.` });
    });

  const save = (e: FormEvent) => {
    e.preventDefault();
    run(async () => {
      const p = await api.addProvider({ kind, name: name.trim(), base_url: baseUrl.trim(), api_key: key || undefined });
      await api.refreshModels(p.id).catch(() => undefined);
      setName('');
      setBaseUrl('');
      setKey('');
      setStatus({ ok: true, text: `Added ${p.name}.` });
      onChanged();
    });
  };

  return (
    <div className="grid gap-6">
      <section>
        <h2 className="text-[14px] font-semibold">Connected endpoints</h2>
        <p className="mt-0.5 text-[12.5px] text-muted">Keys stay on this machine and are never sent back to the window.</p>
        <ul className="mt-3 divide-y divide-line rounded-md border border-line">
          {providers.length === 0 && <li className="px-3 py-3 text-[12.5px] text-muted">No endpoints yet.</li>}
          {providers.map((p) => (
            <li key={p.id} className="flex items-center gap-3 px-3 py-2">
              <Monogram provider={p} />
              <div className="min-w-0 flex-1">
                <div className="truncate text-[13px] font-medium">{p.name}</div>
                <div className="truncate font-mono text-2xs text-muted">
                  {p.base_url} · {p.kind === 'anthropic' ? 'Anthropic API' : 'OpenAI API'} · {p.models.length} models
                  {p.has_key ? ' · key set' : ''}
                </div>
              </div>
              <Button variant="quiet" size="icon" aria-label={`Refresh models for ${p.name}`} onClick={() => run(async () => { await api.refreshModels(p.id); onChanged(); })}>
                <RefreshCw size={13} />
              </Button>
              <Button variant="danger" size="icon" aria-label={`Remove ${p.name}`} onClick={() => run(async () => { await api.removeProvider(p.id); onChanged(); })}>
                <Trash2 size={13} />
              </Button>
            </li>
          ))}
        </ul>
      </section>

      <form onSubmit={save} className="grid gap-3">
        <h2 className="text-[14px] font-semibold">Add an endpoint</h2>
        <div className="flex flex-wrap gap-1.5">
          {presets.map((p) => (
            <Button
              key={p.label}
              type="button"
              size="sm"
              onClick={() => {
                setKind(p.kind);
                setBaseUrl(p.base_url);
                if (!name) setName(p.label);
              }}
            >
              {p.label}
            </Button>
          ))}
        </div>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Name">
            <Input required value={name} onChange={(e) => setName(e.target.value)} placeholder="Home server" />
          </Field>
          <Field label="API shape">
            <select
              value={kind}
              onChange={(e) => setKind(e.target.value as Kind)}
              className="h-8 rounded-md border border-line bg-surface px-2 text-[13px] focus:border-accent focus:outline-none"
            >
              <option value="openai">OpenAI compatible</option>
              <option value="anthropic">Anthropic compatible</option>
            </select>
          </Field>
        </div>
        <Field label="Base URL" hint={kind === 'openai' ? 'Include the version path, e.g. /v1.' : 'Without /v1; Relay adds /v1/messages.'}>
          <Input required type="url" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://llm.example.com/v1" spellCheck={false} className="font-mono" />
        </Field>
        <Field label="API key" hint="Leave empty for local servers that don't need one.">
          <Input type="password" value={key} onChange={(e) => setKey(e.target.value)} autoComplete="off" />
        </Field>
        <div className="flex items-center gap-2">
          <Button type="button" disabled={busy || !baseUrl} onClick={test}>
            Test connection
          </Button>
          <Button type="submit" variant="primary" disabled={busy}>
            Add endpoint
          </Button>
          {status && (
            <span role="status" className={cn('text-[12.5px]', status.ok ? 'text-ok' : 'text-danger')}>
              {status.text}
            </span>
          )}
        </div>
      </form>
    </div>
  );
}

function Agents({ providers }: { providers: Provider[] }) {
  return (
    <section>
      <h2 className="text-[14px] font-semibold">CLI agents</h2>
      <p className="mt-0.5 max-w-[60ch] text-[12.5px] text-muted">
        Relay looks for these on your PATH and runs them inside the thread's project folder, using whatever login each one already has.
      </p>
      <ul className="mt-3 divide-y divide-line rounded-md border border-line">
        {providers.map((p) => (
          <li key={p.id} className="flex items-center gap-3 px-3 py-2">
            <Monogram provider={p} />
            <span className="flex-1 text-[13px]">{p.name}</span>
            <span className="font-mono text-2xs text-muted">{p.cli}</span>
            {p.available ? (
              <span className="flex items-center gap-1 text-[12px] text-ok">
                <Check size={13} /> Found
              </span>
            ) : (
              <span className="text-[12px] text-muted">Not installed</span>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
