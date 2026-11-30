import { ArrowUp, Check, Copy, CornerDownRight, FileText, FolderOpen, Square, Terminal, Trash2, Wrench } from 'lucide-react';
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import type { McpServer, Message, Provider, Step, Thread, ToolRun } from '@/api';
import { seconds } from '@/lib/format';
import { Button, Switch } from './ui';
import { Monogram } from './Monogram';
import { RoutePicker } from './RoutePicker';

export interface Live {
  text: string;
  provider_name?: string;
  model?: string;
  notes: string[];
  tools: (ToolRun & { pending?: boolean })[];
  approvals: { id: string; name: string; args: unknown }[];
}

interface Props {
  thread: Thread | null;
  providers: Provider[];
  mcpServers: McpServer[];
  route: Step[];
  folder: string;
  live: Live | null;
  error: string | null;
  onRoute: (route: Step[]) => void;
  onFolder: (dir: string) => void;
  onSend: (text: string) => void;
  onStop: () => void;
  onDelete: () => void;
  onApproval: (callId: string, allow: boolean) => void;
  onAutoApprove: (enabled: boolean) => void;
}

export function ThreadView(props: Props) {
  const {
    thread,
    providers,
    mcpServers,
    route,
    folder,
    live,
    error,
    onRoute,
    onFolder,
    onSend,
    onStop,
    onDelete,
    onApproval,
    onAutoApprove,
  } = props;
  const [draft, setDraft] = useState('');
  const scroller = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    scroller.current?.scrollTo({ top: scroller.current.scrollHeight });
  }, [thread?.messages.length, live?.text, live?.tools.length, live?.approvals.length, error]);

  useEffect(() => input.current?.focus(), [thread?.id]);

  const submit = () => {
    const text = draft.trim();
    if (!text || live || route.length === 0) return;
    onSend(text);
    setDraft('');
  };

  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      submit();
    }
  };

  const messages = thread?.messages ?? [];
  const empty = messages.length === 0 && !live;

  return (
    <main className="flex min-w-0 flex-1 flex-col overflow-hidden rounded-[12px] border border-line bg-surface shadow-sm">
      <header className="flex h-11 shrink-0 items-center gap-3 px-4">
        <h1 className="sr-only">{thread?.title || 'New thread'}</h1>
        <label className="flex min-w-0 flex-1 items-center gap-1.5 rounded-md px-1.5 py-1 text-muted hover:bg-raised focus-within:bg-raised">
          <FolderOpen size={13} className="shrink-0" />
          <input
            value={folder}
            onChange={(e) => onFolder(e.target.value)}
            placeholder="Project folder (optional)"
            aria-label="Project folder"
            spellCheck={false}
            className="min-w-0 flex-1 bg-transparent font-mono text-[12px] text-fg placeholder:font-sans placeholder:text-muted focus:outline-none"
          />
        </label>
        {thread && (
          <Button variant="quiet" size="icon" className="shrink-0" aria-label="Delete thread" onClick={onDelete}>
            <Trash2 size={14} />
          </Button>
        )}
      </header>

      <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto w-full max-w-[740px] px-6 pb-8 pt-2">
          {empty && <Intro providers={providers} />}
          {messages.map((m) => (
            <Bubble key={m.id} message={m} providers={providers} mcpServers={mcpServers} />
          ))}
          {live && <LiveReply live={live} mcpServers={mcpServers} onApproval={onApproval} />}
          {error && (
            <p role="alert" className="mt-4 rounded-md border border-line bg-surface px-3 py-2 text-[13px] text-danger">
              {error}
            </p>
          )}
        </div>
      </div>

      <div className="shrink-0 px-6 pb-5">
        <div className="mx-auto w-full max-w-[740px] rounded-[16px] border border-line bg-surface shadow-[0_10px_30px_-14px_rgba(15,25,45,0.35)] focus-within:border-accent">
          <textarea
            ref={input}
            rows={Math.min(8, Math.max(2, draft.split('\n').length))}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={onKey}
            aria-label="Message"
            placeholder={route.length ? 'Ask, plan, or hand off a task' : 'Choose a model first'}
            className="block w-full resize-none bg-transparent px-4 pt-3 text-[14px] leading-6 placeholder:text-muted focus:outline-none"
          />
          <div className="flex items-center gap-2 px-2 pb-2">
            <RoutePicker providers={providers} route={route} onChange={onRoute} />
            {thread && (
              <div className="flex items-center gap-1.5 text-[11px] text-muted">
                <Switch
                  checked={thread.auto_approve}
                  onChange={onAutoApprove}
                  label="Auto-approve tools"
                />
                Auto-approve
              </div>
            )}
            <span className="ml-auto hidden text-2xs text-muted xl:inline">Shift+Enter for a new line</span>
            {live ? (
              <Button variant="outline" size="icon" className="rounded-full" aria-label="Stop" onClick={onStop}>
                <Square size={12} fill="currentColor" />
              </Button>
            ) : (
              <Button variant="primary" size="icon" className="rounded-full" aria-label="Send" disabled={!draft.trim() || route.length === 0} onClick={submit}>
                <ArrowUp size={15} />
              </Button>
            )}
          </div>
        </div>
      </div>
    </main>
  );
}

function Intro({ providers }: { providers: Provider[] }) {
  const ready = providers.filter((p) => p.kind !== 'cli' || p.available);
  return (
    <div className="pt-[14vh]">
      <h2 className="text-[22px] font-semibold tracking-tight">What are we working on?</h2>
      <p className="mt-1.5 max-w-[52ch] text-[13.5px] text-muted">
        Point a thread at a project folder, pick a route, and Relay runs it through your CLI agents or any endpoint you have
        connected. When the first stop fails, the next one picks up.
      </p>
      {ready.length > 0 && (
        <div className="mt-6 flex flex-wrap gap-2">
          {ready.slice(0, 8).map((p) => (
            <span key={p.id} className="flex items-center gap-2 rounded-md border border-line bg-surface px-2 py-1 text-[12.5px]">
              <Monogram provider={p} size={18} />
              {p.name}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

function Bubble({ message, providers, mcpServers }: { message: Message; providers: Provider[]; mcpServers: McpServer[] }) {
  if (message.role === 'user') {
    return (
      <div className="mb-6 flex justify-end">
        <div className="max-w-[80%] whitespace-pre-wrap rounded-[14px] bg-raised px-3.5 py-2 text-[14px]">{message.content}</div>
      </div>
    );
  }
  const provider = providers.find((p) => p.id === message.provider_id);
  return (
    <article className="mb-8">
      <div className="mb-1.5 flex items-center gap-2 text-2xs text-muted">
        <Monogram provider={provider} name={message.provider_name ?? '?'} size={18} />
        <span className="text-[12.5px]">
          Answered by <span className="font-medium text-fg">{message.provider_name}</span>
          {message.duration_ms != null && <> in {seconds(message.duration_ms)}</>}
        </span>
        {message.model && message.model !== 'default' && <span className="font-mono">{message.model}</span>}
      </div>
      {message.notes.map((n, i) => (
        <Note key={i} text={n} />
      ))}
      {message.tools && <ToolRows tools={message.tools} mcpServers={mcpServers} />}
      <div className="prose-relay">
        <ReactMarkdown remarkPlugins={[remarkGfm]}>{message.content}</ReactMarkdown>
      </div>
      <Actions message={message} />
    </article>
  );
}

function LiveReply({
  live,
  mcpServers,
  onApproval,
}: {
  live: Live;
  mcpServers: McpServer[];
  onApproval: (callId: string, allow: boolean) => void;
}) {
  return (
    <article className="mb-8" aria-live="polite">
      <div className="mb-1.5 flex items-center gap-2 text-2xs text-muted">
        <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-ok" />
        <span className="text-[12px] font-medium text-fg">{live.provider_name ?? 'Starting'}</span>
        {live.model && live.model !== 'default' && <span className="font-mono">{live.model}</span>}
      </div>
      {live.notes.map((n, i) => (
        <Note key={i} text={n} />
      ))}
      {live.approvals.map((approval) => (
        <div key={approval.id} className="my-2 rounded-md border border-accent/30 bg-raised px-3 py-2 text-[12.5px]">
          <div className="flex flex-wrap items-center gap-2">
            <span className="min-w-0 flex-1 font-medium">{toolLabel(approval.name, approval.args, 'approval', mcpServers)}?</span>
            <Button size="sm" variant="primary" onClick={() => onApproval(approval.id, true)}>Allow</Button>
            <Button size="sm" variant="outline" onClick={() => onApproval(approval.id, false)}>Deny</Button>
          </div>
          <ApprovalDetails name={approval.name} args={approval.args} />
        </div>
      ))}
      {live.tools.length > 0 && <ToolRows tools={live.tools} mcpServers={mcpServers} />}
      <div className="prose-relay caret whitespace-pre-wrap">{live.text}</div>
    </article>
  );
}

function ToolRows({ tools, mcpServers }: { tools: (ToolRun & { pending?: boolean })[]; mcpServers: McpServer[] }) {
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  return (
    <div className="my-2 grid gap-1">
      {tools.map((tool) => {
        const isExpanded = expanded.has(tool.id);
        const state: ToolLabelState = tool.pending ? 'pending' : tool.ok ? 'done' : tool.output === 'The user declined this tool call.' ? 'declined' : 'failed';
        return (
          <div key={tool.id} className="rounded-md border border-line bg-raised/60 px-2.5 py-1.5 text-[12px]">
            <button
              type="button"
              aria-expanded={isExpanded}
              onClick={() => setExpanded((current) => {
                const next = new Set(current);
                if (next.has(tool.id)) next.delete(tool.id);
                else next.add(tool.id);
                return next;
              })}
              className="flex w-full items-center gap-2 text-left"
            >
              <ToolIcon name={tool.name} />
              <span className="min-w-0 flex-1 truncate">{toolLabel(tool.name, tool.args, state, mcpServers)}</span>
              <span
                aria-label={tool.pending ? 'Running' : tool.ok ? 'Succeeded' : 'Failed'}
                className={`h-1.5 w-1.5 shrink-0 rounded-full ${tool.pending ? 'animate-pulse bg-muted' : tool.ok ? 'bg-ok' : 'bg-danger'}`}
              />
            </button>
            {isExpanded && (
              <div className="mt-2 grid gap-2 border-t border-line pt-2">
                <pre className="overflow-x-auto whitespace-pre-wrap font-mono text-2xs text-muted">{JSON.stringify(tool.args, null, 2)}</pre>
                {tool.output && <pre className="max-h-48 overflow-auto whitespace-pre-wrap font-mono text-2xs text-fg">{tool.output}</pre>}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}

function ToolIcon({ name }: { name: string }) {
  if (name === 'read_file' || name === 'write_file') return <FileText size={13} className="shrink-0 text-muted" />;
  if (name === 'run_command') return <Terminal size={13} className="shrink-0 text-muted" />;
  if (name === 'list_dir') return <FolderOpen size={13} className="shrink-0 text-muted" />;
  return <Wrench size={13} className="shrink-0 text-muted" />;
}

type ToolLabelState = 'approval' | 'pending' | 'done' | 'failed' | 'declined';

function toolLabel(name: string, args: unknown, state: ToolLabelState, mcpServers: McpServer[]): string {
  const value = args && typeof args === 'object' ? (args as Record<string, unknown>) : {};
  let action: string;
  let past: string;
  let negative: string;
  if (name === 'read_file') {
    const path = String(value.path ?? 'file');
    action = `Read ${path}`;
    past = action;
    negative = `read ${path}`;
  } else if (name === 'list_dir') {
    const path = String(value.path ?? 'directory');
    action = `List ${path}`;
    past = `Listed ${path}`;
    negative = `list ${path}`;
  } else if (name === 'write_file') {
    const path = String(value.path ?? 'file');
    action = `Write ${path}`;
    past = `Wrote ${path}`;
    negative = `write ${path}`;
  } else if (name === 'run_command') {
    const command = `\`${String(value.command ?? 'command')}\``;
    action = `Run ${command}`;
    past = `Ran ${command}`;
    negative = `run ${command}`;
  } else {
    const match = name.match(/^mcp__(.+?)__(.+)$/);
    if (!match) return name;
    const server = mcpServers.find((item) => item.id === match[1])?.name ?? match[1];
    action = `Use ${match[2]} from ${server}`;
    past = `Used ${match[2]} from ${server}`;
    negative = `use ${match[2]} from ${server}`;
  }
  if (state === 'done') return past;
  if (state === 'failed') return `Couldn't ${negative}`;
  if (state === 'declined') return `Declined: ${negative}`;
  return action;
}

function ApprovalDetails({ name, args }: { name: string; args: unknown }) {
  const value = args && typeof args === 'object' ? (args as Record<string, unknown>) : {};
  if (name === 'write_file') {
    return (
      <div className="mt-2 grid gap-1 text-2xs">
        <span>Path: <code className="font-mono">{String(value.path ?? 'file')}</code></span>
        <pre className="max-h-48 overflow-auto whitespace-pre-wrap break-words rounded bg-surface p-2 font-mono">{String(value.content ?? '')}</pre>
      </div>
    );
  }
  if (name === 'run_command') {
    return <pre className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap break-words rounded bg-surface p-2 font-mono text-2xs">{String(value.command ?? '')}</pre>;
  }
  if (name.startsWith('mcp__')) {
    return <pre className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap break-words rounded bg-surface p-2 font-mono text-2xs">{JSON.stringify(args, null, 2)}</pre>;
  }
  return null;
}

function Note({ text }: { text: string }) {
  return (
    <p className="mb-1.5 flex items-start gap-1.5 text-[12.5px] text-muted">
      <CornerDownRight size={13} className="mt-[5px] shrink-0" />
      <span>Skipped {text}</span>
    </p>
  );
}

function Actions({ message }: { message: Message }) {
  const [copied, setCopied] = useState(false);
  const copy = () =>
    navigator.clipboard
      .writeText(message.content)
      .then(() => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1500);
      })
      .catch(() => undefined);
  const time = new Date(message.created_at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  return (
    <div className="mt-1 flex items-center gap-1 text-2xs text-muted">
      {navigator.clipboard && (
        <Button variant="quiet" size="icon" aria-label={copied ? 'Copied' : 'Copy reply'} onClick={copy}>
          {copied ? <Check size={13} /> : <Copy size={13} />}
        </Button>
      )}
      <span className="font-mono">{time}</span>
    </div>
  );
}
