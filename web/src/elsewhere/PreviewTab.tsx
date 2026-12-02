import { useEffect, useState, type FormEvent } from "react";
import { capriApi, capriApiRaw, openCapriExternal } from "../lib/capriApi";
import { previewStorageKey, savePreviewUrl } from "../threads/preview";
import type { Bot } from "../lib/protocol";
import { useStore } from "../state/store";
import "./preview.css";

const LOOPBACK = new Set(["localhost", "127.0.0.1", "[::1]", "::1"]);

function localUrl(value: string): boolean {
  try {
    const url = new URL(value);
    return url.protocol === "http:" && LOOPBACK.has(url.hostname);
  } catch {
    return false;
  }
}

function externalUrl(value: string): boolean {
  try {
    const url = new URL(value);
    return (url.protocol === "http:" || url.protocol === "https:") && !url.username && !url.password;
  } catch {
    return false;
  }
}

export function PreviewTab({ bot }: { bot: Bot }) {
  const s = useStore();
  const thread = s.ui.thread;
  const key = thread ? previewStorageKey(bot.name, thread) : "";
  const [url, setUrl] = useState(() => key ? localStorage.getItem(key) ?? "" : "");
  const [source, setSource] = useState("");
  const [contentType, setContentType] = useState("");
  const [error, setError] = useState("");
  const [editing, setEditing] = useState(false);
  const [content, setContent] = useState("");
  const [reload, setReload] = useState(0);
  const [frameError, setFrameError] = useState(false);
  const projectPath = !/^https?:\/\//i.test(url);
  const desktop = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  useEffect(() => {
    if (!key) return;
    const saved = localStorage.getItem(key) ?? "";
    setUrl(saved);
    setSource("");
  }, [key]);

  useEffect(() => {
    if (!url || !thread) return;
    let live = true;
    let objectUrl: string | null = null;
    setError("");
    setFrameError(false);
    setSource("");
    setContentType("");
    setContent("");
    setEditing(false);
    if (/^https?:\/\//i.test(url)) {
      if (!localUrl(url) || (!desktop && localUrl(url))) {
        setSource("");
        return () => {};
      }
      setSource(url);
      setContentType("text/html");
      return () => {};
    }
    void capriApiRaw(`/api/threads/${encodeURIComponent(thread)}/raw?path=${encodeURIComponent(url)}`)
      .then(({ bytes, contentType: type }) => {
        if (!live) return;
        setContentType(type);
        objectUrl = URL.createObjectURL(new Blob([bytes], { type }));
        setSource(objectUrl);
        if (type.startsWith("text/") || type === "application/json") setContent(new TextDecoder().decode(bytes));
      })
      .catch((reason: unknown) => live && setError(reason instanceof Error ? reason.message : String(reason)));
    return () => {
      live = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [url, thread, desktop, reload]);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const value = url.trim();
    if (!/^https?:\/\//i.test(value) && !value) return;
    if (thread) savePreviewUrl(bot.name, thread, value);
    setUrl(value);
  };

  const save = async () => {
    if (!thread) return;
    try {
      await capriApi("PUT", `/api/threads/${encodeURIComponent(thread)}/raw?path=${encodeURIComponent(url)}`, { content });
      setEditing(false);
      setReload((value) => value + 1);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };

  const openExternally = () => {
    if (source.startsWith("blob:")) window.open(source, "_blank", "noopener,noreferrer");
    else openCapriExternal(url);
  };
  const editable = projectPath && /^(text\/|application\/json)/.test(contentType);
  return (
    <section className="preview-tab" data-testid="preview-tab">
      <form className="preview-bar" onSubmit={submit}>
        <input aria-label="Preview URL or project path" value={url} onChange={(event) => setUrl(event.target.value)} placeholder="URL or project file path" />
        <button type="submit" className="ui-btn">Open</button>
        {source && <button type="button" className="ui-btn" onClick={() => setReload((value) => value + 1)}>Reload</button>}
        {externalUrl(url) && <button type="button" className="ui-btn" onClick={() => openCapriExternal(url)}>Open externally</button>}
        {contentType === "application/pdf" && source && <button type="button" className="ui-btn" onClick={openExternally}>Open externally</button>}
        {editable && <button type="button" className="ui-btn" onClick={() => setEditing((value) => !value)}>{editing ? "Preview" : "Edit"}</button>}
        {editing && <button type="button" className="ui-btn" onClick={() => void save()}>Save</button>}
      </form>
      {!desktop && /^https?:\/\//i.test(url) && localUrl(url) && <p className="preview-note">Dev server previews work in the desktop app.</p>}
      {error && <p role="alert" className="preview-error">{error}</p>}
      {editing ? <textarea className="preview-editor" value={content} onChange={(event) => setContent(event.target.value)} /> :
        source && <iframe title="Project preview" src={source} sandbox={contentType.startsWith("text/html") ? "allow-scripts" : undefined} onError={() => setFrameError(true)} />}
      {frameError && <p role="alert" className="preview-error">This preview could not be rendered.</p>}
    </section>
  );
}
