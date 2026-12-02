import { useCallback, useEffect, useState, type FormEvent, type KeyboardEvent, type MouseEvent } from "react";
import { capriApi } from "../lib/capriApi";
import { ArrowUp } from "../ui";
import { Markdown } from "../chat/parts/Markdown";
import { useStore } from "../state/store";
import type { TeamThread } from "./types";
import "../devin/devin.css";
import "./team.css";

export function restoreTeamDraft(current: string, failed: string): string {
  return current || failed;
}

export function focusTeamComment(event: MouseEvent<HTMLFormElement>): void {
  event.currentTarget.querySelector("textarea")?.focus();
}

export function TeamTranscript({ thread }: { thread: TeamThread }) {
  return (
    <div className="team-transcript" data-testid="team-transcript" aria-live="polite">
      {thread.messages.map((message) => {
        const teammate = message.role === "teammate";
        const date = new Date(message.created_at < 1_000_000_000_000 ? message.created_at * 1000 : message.created_at);
        return (
          <article
            className={teammate ? "team-message teammate" : `devin-message ${message.role === "user" ? "user" : "devin"}`}
            key={message.id}
          >
            <div className={teammate ? "team-message-meta" : "devin-message-meta"}>
              {teammate ? (
                <>
                  <b>{message.author}</b>
                  <small className="team-message-kind">teammate</small>
                </>
              ) : <span>{message.author}</span>}
              <time dateTime={date.toISOString()}>
                {date.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}
              </time>
            </div>
            <div className={teammate ? "team-message-body" : "devin-message-body"}>
              <Markdown text={message.content} />
            </div>
          </article>
        );
      })}
    </div>
  );
}

export function TeamThreadView() {
  const s = useStore();
  const id = s.ui.teamThread;
  const [thread, setThread] = useState<TeamThread | null>(null);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState("");
  const [sending, setSending] = useState(false);

  const refresh = useCallback(async () => {
    if (!id) return;
    try {
      setThread(await capriApi<TeamThread>("GET", `/api/team/threads/${encodeURIComponent(id)}`));
      setError("");
    } catch (reason) {
      setError(String(reason));
    }
  }, [id]);

  useEffect(() => {
    setThread(null);
    setDraft("");
    setError("");
    void refresh();
    const timer = window.setInterval(() => void refresh(), 4_000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const send = async () => {
    const content = draft;
    if (!id || !content.trim() || sending) return;
    setDraft("");
    setSending(true);
    setError("");
    try {
      await capriApi("POST", `/api/team/threads/${encodeURIComponent(id)}/comments`, { content });
      await refresh();
    } catch (reason) {
      setDraft((current) => restoreTeamDraft(current, content));
      setError(String(reason));
    } finally {
      setSending(false);
    }
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    void send();
  };
  const keyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      void send();
    }
  };

  return (
    <section className="team-thread-view" data-testid="team-thread-view">
      <header className="head team-thread-head">
        <button type="button" className="team-back" onClick={() => s.closeSettings()}>Back</button>
        <span className="head-title">{thread?.title || "Team thread"}</span>
        <span className="team-thread-owner">{thread?.owner}</span>
      </header>
      {error && <div className="team-error" role="alert">{error}</div>}
      {thread ? <TeamTranscript thread={thread} /> : <div className="team-transcript" data-testid="team-transcript" />}
      <form
        className={`composer devin-composer team-comment${draft.trim() ? " has" : ""}`}
        onClick={focusTeamComment}
        onSubmit={submit}
      >
        <div className="composer-row">
          <textarea
            rows={1}
            value={draft}
            maxLength={64 * 1024}
            aria-label="Add a team comment"
            placeholder="Add a comment…"
            onChange={(event) => setDraft(event.target.value)}
            onKeyDown={keyDown}
          />
          <button className="send" type="submit" aria-label="Send comment" disabled={sending || !draft.trim()}>
            <ArrowUp />
          </button>
        </div>
      </form>
    </section>
  );
}
