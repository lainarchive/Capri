import { useCallback, useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { capriApi } from "../lib/capriApi";
import { ArrowUp } from "../ui";
import { Markdown } from "../chat/parts/Markdown";
import { useStore } from "../state/store";
import { t } from "../i18n";
import capriMark from "../assets/capri-mark.png";
import type { DevinMessage, DevinMessagesResponse, DevinSettingsView } from "./types";
import "./devin.css";

const EMPTY_SETTINGS: DevinSettingsView = { org_id: "", bot_id: "", session_id: "", has_key: false };

export function listDevinMessages(after?: string): Promise<DevinMessagesResponse> {
  const path = after ? `/api/devin/messages?after=${encodeURIComponent(after)}` : "/api/devin/messages";
  return capriApi<DevinMessagesResponse>("GET", path);
}

export function sendDevinMessage(message: string): Promise<void> {
  return capriApi<void>("POST", "/api/devin/messages", { message });
}

export function mergeDevinMessages(current: DevinMessage[], incoming: DevinMessage[]): DevinMessage[] {
  const receivedUsers = incoming.filter((message) => message.source === "user");
  const milliseconds = (value: number) => value < 1_000_000_000_000 ? value * 1000 : value;
  const merged = new Map<string, DevinMessage>();
  for (const message of current) {
    const echoed = message.optimistic && receivedUsers.some((received) =>
      received.message === message.message
      && Math.abs(milliseconds(received.created_at) - milliseconds(message.created_at)) < 120_000,
    );
    if (!echoed) merged.set(message.event_id, message);
  }
  for (const message of incoming) merged.set(message.event_id, message);
  return [...merged.values()].sort((a, b) => milliseconds(a.created_at) - milliseconds(b.created_at));
}

export function removeOptimisticMessage(messages: DevinMessage[], eventId: string): DevinMessage[] {
  return messages.filter((message) => message.event_id !== eventId);
}

export function restoreDraftAfterFailedSend(currentDraft: string, failedDraft: string): string {
  return currentDraft || failedDraft;
}

export function isConversationChangedError(error: unknown): boolean {
  const text = String(error);
  const start = text.indexOf("{");
  if (start < 0) return false;
  try {
    return (JSON.parse(text.slice(start)) as { code?: unknown }).code === "conversation_changed";
  } catch {
    return false;
  }
}

function timestamp(createdAt: number): string {
  const milliseconds = createdAt < 1_000_000_000_000 ? createdAt * 1000 : createdAt;
  return new Date(milliseconds).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

function timestampIso(createdAt: number): string {
  const milliseconds = createdAt < 1_000_000_000_000 ? createdAt * 1000 : createdAt;
  return new Date(milliseconds).toISOString();
}

export function DevinChatContent({
  settings,
  messages,
  error = "",
  conversationChanged = false,
  draft = "",
  sending = false,
  onDraftChange = () => {},
  onSend = () => {},
  onOpenSettings = () => {},
}: {
  settings: DevinSettingsView;
  messages: DevinMessage[];
  error?: string;
  conversationChanged?: boolean;
  draft?: string;
  sending?: boolean;
  onDraftChange?: (value: string) => void;
  onSend?: () => void;
  onOpenSettings?: () => void;
}) {
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSend();
  };
  const keyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      onSend();
    }
  };
  return (
    <section className="devin-chat" data-testid="devin-chat">
      <header className="devin-chat-head">
        <img src={capriMark} alt="" />
        <div><h1>Capri</h1><p>{t("devin.bot")} · {t("devin.identity", { id: settings.bot_id || "—" })}</p></div>
      </header>
      {error && (
        <div className="devin-error" role="alert">
          {conversationChanged ? (
            <>
              <span>{t("devin.conversationChanged")}</span>
              <button type="button" onClick={onOpenSettings}>{t("devin.updateSession")}</button>
            </>
          ) : error}
        </div>
      )}
      <div className="devin-messages" data-testid="devin-messages" aria-live="polite">
        {messages.length === 0 ? <p className="devin-empty">{t("devin.empty")}</p> : messages.map((message) => (
          <article
            className={`devin-message ${message.source === "user" ? "user" : "devin"}${message.optimistic ? " optimistic" : ""}`}
            key={message.event_id}
            data-event-id={message.event_id}
          >
            <div className="devin-message-meta">
              <span>{message.source === "user" ? t("devin.you") : t("devin.bot")}</span>
              <time dateTime={timestampIso(message.created_at)}>{timestamp(message.created_at)}</time>
            </div>
            <div className="devin-message-body"><Markdown text={message.message} /></div>
          </article>
        ))}
      </div>
      <form className={`composer devin-composer${draft.trim() ? " has" : ""}`} onSubmit={submit}>
        <div className="composer-row">
          <textarea
            rows={1}
            maxLength={20_000}
            aria-label={t("devin.message")}
            placeholder={t("devin.message")}
            value={draft}
            onChange={(event) => onDraftChange(event.target.value)}
            onKeyDown={keyDown}
          />
          <button className="send" type="submit" aria-label={t("devin.send")} disabled={sending || !draft.trim()}>
            <ArrowUp />
          </button>
        </div>
      </form>
    </section>
  );
}

export function DevinChat() {
  const store = useStore();
  const [settings, setSettings] = useState(EMPTY_SETTINGS);
  const [messages, setMessages] = useState<DevinMessage[]>([]);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState("");
  const [sending, setSending] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const cursor = useRef<string | null>(null);
  const refreshing = useRef(false);
  const optimisticId = useRef(0);

  const refresh = useCallback(async () => {
    if (refreshing.current) return;
    refreshing.current = true;
    try {
      const response = await listDevinMessages(cursor.current ?? undefined);
      cursor.current = response.end_cursor;
      setMessages((current) => mergeDevinMessages(current, response.items));
      setError("");
    } catch (reason) {
      setError(String(reason));
    } finally {
      refreshing.current = false;
      setLoaded(true);
    }
  }, []);

  useEffect(() => {
    let live = true;
    void capriApi<DevinSettingsView>("GET", "/api/settings/devin")
      .then((value) => live && setSettings(value))
      .catch(() => {});
    void refresh();
    // shortcut: polling, switch to a stream if the API gets one
    const timer = window.setInterval(() => void refresh(), 4_000);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [refresh]);

  const send = async () => {
    const message = draft;
    if (!message.trim() || sending) return;
    const optimistic: DevinMessage = {
      created_at: Math.floor(Date.now() / 1000),
      event_id: `local-${Date.now()}-${optimisticId.current++}`,
      message,
      source: "user",
      optimistic: true,
    };
    setMessages((current) => [...current, optimistic]);
    setDraft("");
    setSending(true);
    setError("");
    try {
      await sendDevinMessage(message);
      await refresh();
    } catch (reason) {
      setMessages((current) => removeOptimisticMessage(current, optimistic.event_id));
      setDraft((current) => restoreDraftAfterFailedSend(current, message));
      setError(String(reason));
    } finally {
      setSending(false);
    }
  };

  return (
    <DevinChatContent
      settings={settings}
      messages={messages}
      error={error}
      conversationChanged={isConversationChangedError(error)}
      draft={draft}
      sending={!loaded || sending}
      onDraftChange={setDraft}
      onSend={() => void send()}
      onOpenSettings={() => store.openSettings("devin")}
    />
  );
}
