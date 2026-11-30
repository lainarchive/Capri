import { Check, RefreshCw, Trash2 } from 'lucide-react';
import { useEffect, useState, type FormEvent } from 'react';
import { api, type Kind, type McpServer, type McpTransportInput, type Provider } from '@/api';
import { cn } from '@/lib/utils';
import { Button, Dialog, Field, Input, Switch } from './ui';
import { Monogram } from './Monogram';

type Tab = 'endpoints' | 'agents' | 'mcp' | 'appearance';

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
    ['mcp', 'MCP servers'],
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
          {tab === 'mcp' && <McpServers onChanged={onChanged} />}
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

function McpServers({ onChanged }: { onChanged: () => void }) {
  const [servers, setServers] = useState<McpServer[]>([]);
  const [name, setName] = useState('');
  const [transportType, setTransportType] = useState<'stdio' | 'http'>('stdio');
  const [command, setCommand] = useState('');
  const [args, setArgs] = useState('');
  const [env, setEnv] = useState('');
  const [url, setUrl] = useState('');
  const [headers, setHeaders] = useState('');
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);
  const [checks, setChecks] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);

  const refresh = () => api.mcpServers().then(setServers);
  useEffect(() => {
    refresh().catch((e) => setStatus({ ok: false, text: e instanceof Error ? e.message : String(e) }));
  }, []);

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

  const save = (event: FormEvent) => {
    event.preventDefault();
    run(async () => {
      const transport: McpTransportInput =
        transportType === 'stdio'
          ? {
              type: 'stdio',
              command: command.trim(),
              args: args.split('\n').map((line) => line.trim()).filter(Boolean),
              env: parseKeyValues(env, '='),
            }
          : { type: 'http', url: url.trim(), headers: parseKeyValues(headers, ':') };
      await api.addMcpServer({ name: name.trim(), transport });
      setName('');
      setCommand('');
      setArgs('');
      setEnv('');
      setUrl('');
      setHeaders('');
      await refresh();
      onChanged();
      setStatus({ ok: true, text: 'MCP server added.' });
    });
  };

  const check = (server: McpServer) =>
    run(async () => {
      try {
        const tools = await api.mcpTools(server.id);
        setChecks((current) => ({
          ...current,
          [server.id]: `${tools.length} ${tools.length === 1 ? 'tool' : 'tools'} available.`,
        }));
      } catch (e) {
        setChecks((current) => ({
          ...current,
          [server.id]: e instanceof Error ? e.message : String(e),
        }));
      }
    });

  return (
    <div className="grid gap-6">
      <section>
        <h2 className="text-[14px] font-semibold">Connected MCP servers</h2>
        <p className="mt-0.5 text-[12.5px] text-muted">Secret values stay on this machine. Saved keys are shown as set, never revealed.</p>
        <ul className="mt-3 divide-y divide-line rounded-md border border-line">
          {servers.length === 0 && <li className="px-3 py-3 text-[12.5px] text-muted">No MCP servers yet.</li>}
          {servers.map((server) => {
            const keys = server.transport.type === 'stdio' ? server.transport.env_keys : server.transport.header_keys;
            return (
              <li key={server.id} className="flex items-start gap-3 px-3 py-2.5">
                <Switch
                  checked={server.enabled}
                  label={`Enable ${server.name}`}
                  onChange={(enabled) =>
                    run(async () => {
                      const updated = await api.updateMcpServer(server.id, { enabled });
                      setServers((current) => current.map((item) => (item.id === server.id ? updated : item)));
                      onChanged();
                    })
                  }
                />
                <div className="min-w-0 flex-1">
                  <div className="truncate text-[13px] font-medium">{server.name}</div>
                  <div className="truncate font-mono text-2xs text-muted">
                    {server.transport.type === 'stdio'
                      ? `${server.transport.command} ${server.transport.args.join(' ')}`
                      : server.transport.url}
                  </div>
                  {keys.length > 0 && (
                    <div className="mt-1 flex flex-wrap gap-1 text-2xs text-muted">
                      {keys.map((key) => <span key={key} className="rounded bg-raised px-1.5 py-0.5">{key} · set</span>)}
                    </div>
                  )}
                  {checks[server.id] && <p role="status" className="mt-1 text-[12px] text-muted">{checks[server.id]}</p>}
                </div>
                <Button size="sm" variant="outline" disabled={busy} onClick={() => check(server)}>Check</Button>
                <Button
                  variant="danger"
                  size="icon"
                  aria-label={`Remove ${server.name}`}
                  disabled={busy}
                  onClick={() => run(async () => {
                    await api.removeMcpServer(server.id);
                    await refresh();
                    onChanged();
                  })}
                >
                  <Trash2 size={13} />
                </Button>
              </li>
            );
          })}
        </ul>
      </section>

      <form onSubmit={save} className="grid gap-3">
        <h2 className="text-[14px] font-semibold">Add an MCP server</h2>
        <Field label="Name">
          <Input required value={name} onChange={(e) => setName(e.target.value)} placeholder="Workspace tools" />
        </Field>
        <Field label="Connection type">
          <select
            value={transportType}
            onChange={(e) => setTransportType(e.target.value as 'stdio' | 'http')}
            className="h-8 rounded-md border border-line bg-surface px-2 text-[13px] focus:border-accent focus:outline-none"
          >
            <option value="stdio">Local command</option>
            <option value="http">URL</option>
          </select>
        </Field>
        {transportType === 'stdio' ? (
          <>
            <Field label="Command">
              <Input required value={command} onChange={(e) => setCommand(e.target.value)} placeholder="npx" spellCheck={false} />
            </Field>
            <Field label="Arguments" hint="One argument per line.">
              <textarea value={args} onChange={(e) => setArgs(e.target.value)} rows={3} className="w-full rounded-md border border-line bg-surface px-2 py-1.5 font-mono text-[12px] focus:border-accent focus:outline-none" />
            </Field>
            <Field label="Environment" hint="KEY=VALUE, one per line. Existing values are never shown.">
              <textarea value={env} onChange={(e) => setEnv(e.target.value)} rows={3} className="w-full rounded-md border border-line bg-surface px-2 py-1.5 font-mono text-[12px] focus:border-accent focus:outline-none" />
            </Field>
          </>
        ) : (
          <>
            <Field label="Server URL">
              <Input required type="url" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://tools.example.com/mcp" spellCheck={false} className="font-mono" />
            </Field>
            <Field label="Headers" hint="Name: value, one per line. Existing values are never shown.">
              <textarea value={headers} onChange={(e) => setHeaders(e.target.value)} rows={3} className="w-full rounded-md border border-line bg-surface px-2 py-1.5 font-mono text-[12px] focus:border-accent focus:outline-none" />
            </Field>
          </>
        )}
        <div className="flex items-center gap-2">
          <Button type="submit" variant="primary" disabled={busy}>Add server</Button>
          {status && <span role="status" className={cn('text-[12.5px]', status.ok ? 'text-ok' : 'text-danger')}>{status.text}</span>}
        </div>
      </form>
    </div>
  );
}

function parseKeyValues(input: string, separator: '=' | ':'): Record<string, string> {
  return input.split('\n').reduce<Record<string, string>>((values, line) => {
    const index = line.indexOf(separator);
    if (index > 0) values[line.slice(0, index).trim()] = line.slice(index + 1).trim();
    return values;
  }, {});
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
