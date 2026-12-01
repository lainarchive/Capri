import { useCallback, useEffect, useRef, useState } from 'react';
import { api, send, type McpServer, type Provider, type Step, type Thread, type ThreadSummary } from '@/api';
import { Settings } from '@/components/Settings';
import { Inspector } from '@/components/Inspector';
import { Rail } from '@/components/Rail';
import { Sidebar } from '@/components/Sidebar';
import { TitleBar } from '@/components/TitleBar';
import { ThreadView, type Live } from '@/components/ThreadView';
import { isMac } from '@/lib/utils';

const stored = localStorage.getItem('relay.theme');
document.documentElement.classList.toggle('dark', stored !== 'light');

export function App() {
  const [dark, setDarkState] = useState(stored !== 'light');
  const [providers, setProviders] = useState<Provider[]>([]);
  const [mcpServers, setMcpServers] = useState<McpServer[]>([]);
  const [threads, setThreads] = useState<ThreadSummary[]>([]);
  const [thread, setThread] = useState<Thread | null>(null);
  const [route, setRoute] = useState<Step[]>([]);
  const [folder, setFolder] = useState('');
  const [live, setLive] = useState<Live | null>(null);
  const [liveId, setLiveId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [tabs, setTabs] = useState<string[]>([]);
  const [sidebarOpen, setSidebarOpen] = useState(() => matchMedia('(min-width: 768px)').matches);
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const abort = useRef<AbortController | null>(null);
  const search = useRef<HTMLInputElement>(null);

  const setDark = (d: boolean) => {
    setDarkState(d);
    document.documentElement.classList.toggle('dark', d);
    localStorage.setItem('relay.theme', d ? 'dark' : 'light');
  };

  const loadProviders = useCallback(() => api.providers().then(setProviders).catch((e) => setError(e.message)), []);
  const loadMcpServers = useCallback(() => api.mcpServers().then(setMcpServers).catch((e) => setError(e.message)), []);
  const loadSettings = useCallback(() => {
    loadProviders();
    loadMcpServers();
  }, [loadMcpServers, loadProviders]);
  const loadThreads = useCallback(() => api.threads().then(setThreads).catch((e) => setError(e.message)), []);

  useEffect(() => {
    loadSettings();
    loadThreads();
  }, [loadSettings, loadThreads]);

  useEffect(() => {
    if (settingsOpen) loadProviders();
  }, [settingsOpen, loadProviders]);

  useEffect(() => {
    const onFocus = () => loadProviders();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [loadProviders]);

  useEffect(() => {
    if (thread || route.length) return;
    const first = providers.find((p) => (p.kind !== 'cli' || p.available) && p.models.length);
    if (first) setRoute([{ provider_id: first.id, model: first.models[0] }]);
  }, [providers, thread, route.length]);

  const startNew = useCallback(() => {
    abort.current?.abort();
    setThread(null);
    setError(null);
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const isNewThreadShortcut = isMac
        ? e.code === 'KeyN' && e.ctrlKey && e.altKey && !e.metaKey
        : e.altKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === 'n';
      if (isNewThreadShortcut) {
        e.preventDefault();
        startNew();
        return;
      }
      if (!(e.ctrlKey || e.metaKey)) return;
      if (e.key === 'k') {
        e.preventDefault();
        setSidebarOpen(true);
        requestAnimationFrame(() => search.current?.focus());
      } else if (e.key === ',') {
        e.preventDefault();
        setSettingsOpen(true);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [startNew]);

  const open = async (id: string) => {
    setError(null);
    try {
      const t = await api.thread(id);
      setThread(t);
      setTabs((ids) => (ids.includes(id) ? ids : [...ids, id]));
      setRoute(t.route);
      setFolder(t.project_dir ?? '');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const changeRoute = (next: Step[]) => {
    setRoute(next);
    if (thread) api.updateThread(thread.id, { route: next }).then(loadThreads).catch((e) => setError(e.message));
  };

  const saveFolder = (dir: string) => {
    setFolder(dir);
    if (thread) api.updateThread(thread.id, { project_dir: dir }).then(loadThreads).catch((e) => setError(e.message));
  };

  const onSend = async (text: string) => {
    setError(null);
    const controller = new AbortController();
    abort.current = controller;
    let current = thread;
    try {
      if (!current) {
        current = await api.createThread({ route, project_dir: folder.trim() || undefined });
        setThread(current);
        const created = current.id;
        setTabs((ids) => [...ids, created]);
      }
      const id = current.id;
      setLive({ text: '', notes: [], tools: [], approvals: [] });
      setLiveId(id);
      await send(
        id,
        text,
        (e) => {
          if (e.type === 'user') setThread((t) => (t && t.id === id ? { ...t, messages: [...t.messages, e.message] } : t));
          else if (e.type === 'attempt') setLive((l) => l && { ...l, text: '', tools: [], approvals: [], provider_name: e.provider_name, model: e.model });
          else if (e.type === 'delta') setLive((l) => l && { ...l, text: l.text + e.text });
          else if (e.type === 'approval')
            setLive((l) => l && { ...l, approvals: [...l.approvals, { id: e.id, name: e.name, args: e.args }] });
          else if (e.type === 'tool')
            setLive((l) => l && {
              ...l,
              tools: [...l.tools, { id: e.id, name: e.name, args: e.args, ok: true, output: '', pending: true }],
            });
          else if (e.type === 'tool_result')
            setLive((l) => {
              if (!l) return l;
              const existing = l.tools.some((tool) => tool.id === e.id);
              const approval = l.approvals.find((item) => item.id === e.id);
              return {
                ...l,
                tools: existing
                  ? l.tools.map((tool) => (tool.id === e.id ? { ...tool, ok: e.ok, output: e.output, pending: false } : tool))
                  : [...l.tools, { id: e.id, name: approval?.name ?? 'tool', args: approval?.args ?? {}, ok: e.ok, output: e.output }],
                approvals: l.approvals.filter((item) => item.id !== e.id),
              };
            });
          else if (e.type === 'fallback')
            setLive((l) => l && { ...l, notes: [...l.notes, `${e.provider_name}: ${e.error}`] });
          else if (e.type === 'done') {
            setThread((t) => (t && t.id === id ? { ...t, messages: [...t.messages, e.message] } : t));
            setLive(null);
          } else if (e.type === 'error') {
            setError(e.error);
            setLive(null);
          }
        },
        controller.signal,
      );
    } catch (e) {
      if (!controller.signal.aborted) setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLive(null);
      setLiveId(null);
      loadThreads();
      if (current) api.thread(current.id).then((t) => setThread((now) => (now?.id === t.id ? t : now))).catch(() => undefined);
    }
  };

  const remove = async () => {
    if (!thread) return;
    const id = thread.id;
    await api.removeThread(id).catch((e) => setError(e.message));
    setTabs((ids) => ids.filter((t) => t !== id));
    setThread(null);
    loadThreads();
  };

  const resolveApproval = (callId: string, allow: boolean) => {
    if (!thread) return;
    api.approve(thread.id, callId, allow)
      .then(() => setLive((current) => current && {
        ...current,
        approvals: current.approvals.filter((item) => item.id !== callId),
      }))
      .catch((e) => setError(e instanceof Error ? e.message : String(e)));
  };

  const setAutoApprove = (enabled: boolean) => {
    if (!thread) return;
    setThread({ ...thread, auto_approve: enabled });
    api.updateThread(thread.id, { auto_approve: enabled })
      .then(setThread)
      .catch((e) => setError(e instanceof Error ? e.message : String(e)));
  };

  const closeTab = (id: string) => {
    const rest = tabs.filter((t) => t !== id);
    setTabs(rest);
    if (thread?.id !== id) return;
    if (rest.length) open(rest[rest.length - 1]);
    else startNew();
  };
  const tabSummaries = tabs.flatMap((id) => threads.filter((t) => t.id === id));

  return (
    <div className="h-full p-2.5">
      <div className="glass flex h-full flex-col overflow-hidden rounded-[14px]">
        <TitleBar
          tabs={tabSummaries}
          activeId={thread?.id ?? null}
          providers={providers}
          onSelect={open}
          onClose={closeTab}
          onNew={startNew}
          onSidebar={() => setSidebarOpen(!sidebarOpen)}
          onInspector={() => setInspectorOpen(!inspectorOpen)}
        />
        <div className="flex min-h-0 flex-1">
          <Rail
            dark={dark}
            onNew={startNew}
            onSearch={() => {
              setSidebarOpen(true);
              requestAnimationFrame(() => search.current?.focus());
            }}
            onSettings={() => setSettingsOpen(true)}
            onTheme={() => setDark(!dark)}
          />
          {sidebarOpen && (
            <Sidebar
              ref={search}
              providers={providers}
              threads={threads}
              activeId={thread?.id ?? null}
              liveId={liveId}
              query={query}
              onQuery={setQuery}
              onSelect={open}
              onNew={startNew}
              onSettings={() => setSettingsOpen(true)}
            />
          )}
          <div className="flex min-w-0 flex-1 pb-2 pr-2">
            <ThreadView
              thread={thread}
              providers={providers}
              mcpServers={mcpServers}
              route={route}
              folder={folder}
              live={live}
              error={error}
              onRoute={changeRoute}
              onFolder={saveFolder}
              onSend={onSend}
              onStop={() => abort.current?.abort()}
              onDelete={remove}
              onApproval={resolveApproval}
              onAutoApprove={setAutoApprove}
            />
          </div>
          {inspectorOpen && <Inspector route={route} providers={providers} thread={thread} live={live} folder={folder} />}
        </div>
      </div>
      <Settings
        open={settingsOpen}
        onOpenChange={setSettingsOpen}
        providers={providers}
        onChanged={loadSettings}
        dark={dark}
        onDark={setDark}
      />
    </div>
  );
}
