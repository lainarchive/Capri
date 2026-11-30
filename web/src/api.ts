export type Kind = 'openai' | 'anthropic' | 'cli';

export interface Provider {
  id: string;
  kind: Kind;
  name: string;
  base_url: string | null;
  has_key: boolean;
  models: string[];
  cli: string | null;
  available: boolean;
}

export interface Step { provider_id: string; model: string }

export interface Message {
  id: string;
  role: 'user' | 'assistant';
  content: string;
  provider_id?: string | null;
  provider_name?: string | null;
  model?: string | null;
  duration_ms?: number | null;
  notes: string[];
  created_at: number;
}

export interface Thread {
  id: string;
  title: string;
  project_dir: string | null;
  route: Step[];
  messages: Message[];
  created_at: number;
  updated_at: number;
}

export interface ThreadSummary {
  id: string;
  title: string;
  project_dir: string | null;
  route: Step[];
  updated_at: number;
  last_message: string;
  message_count: number;
}

export type StreamEvent =
  | { type: 'user'; message: Message }
  | { type: 'attempt'; provider_id: string; provider_name: string; model: string }
  | { type: 'delta'; text: string }
  | { type: 'fallback'; provider_name: string; model: string; error: string }
  | { type: 'done'; message: Message }
  | { type: 'error'; error: string };

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    headers: body === undefined ? undefined : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!res.ok) throw new Error(await reason(res));
  const text = await res.text();
  return (text ? JSON.parse(text) : null) as T;
}

async function reason(res: Response) {
  try {
    const data = await res.json();
    if (typeof data?.error === 'string') return data.error;
  } catch {
    // body was not JSON
  }
  return `Request failed (${res.status})`;
}

export const api = {
  providers: () => call<Provider[]>('GET', '/api/providers'),
  addProvider: (p: { kind: Kind; name: string; base_url: string; api_key?: string }) =>
    call<Provider>('POST', '/api/providers', p),
  updateProvider: (id: string, p: { name?: string; base_url?: string; api_key?: string }) =>
    call<Provider>('PATCH', `/api/providers/${id}`, p),
  removeProvider: (id: string) => call<null>('DELETE', `/api/providers/${id}`),
  refreshModels: (id: string) => call<Provider>('POST', `/api/providers/${id}/models`),
  testProvider: (p: { kind: Kind; base_url: string; api_key?: string }) =>
    call<{ ok: boolean; models: string[] }>('POST', '/api/providers/test', p),
  threads: () => call<ThreadSummary[]>('GET', '/api/threads'),
  thread: (id: string) => call<Thread>('GET', `/api/threads/${id}`),
  createThread: (t: { title?: string; project_dir?: string; route: Step[] }) =>
    call<Thread>('POST', '/api/threads', t),
  updateThread: (id: string, t: { title?: string; project_dir?: string; route?: Step[] }) =>
    call<Thread>('PATCH', `/api/threads/${id}`, t),
  removeThread: (id: string) => call<null>('DELETE', `/api/threads/${id}`),
};

export async function send(id: string, content: string, onEvent: (e: StreamEvent) => void, signal: AbortSignal) {
  const res = await fetch(`/api/threads/${id}/messages`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ content }),
    signal,
  });
  if (!res.ok || !res.body) throw new Error(await reason(res));
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
  let buffer = '';
  for (;;) {
    const { value, done } = await reader.read();
    if (done) return;
    buffer += value.replace(/\r\n/g, '\n');
    let end;
    while ((end = buffer.indexOf('\n\n')) >= 0) {
      const chunk = buffer.slice(0, end);
      buffer = buffer.slice(end + 2);
      const data = chunk
        .split('\n')
        .filter((line) => line.startsWith('data:'))
        .map((line) => line.slice(5).replace(/^ /, ''))
        .join('\n');
      if (data) onEvent(JSON.parse(data));
    }
  }
}
