import { useEffect, useState, type FormEvent } from "react";
import { capriApi, capriApiRaw, openCapriExternal } from "../lib/capriApi";
import { previewStorageKey, savePreviewUrl } from "../threads/preview";
import type { Bot } from "../lib/protocol";
import { useStore } from "../state/store";
import { IconButton, Spinner } from "../ui";
import "./preview.css";

const STALE_SAVE_MESSAGE = "This file changed since you opened it. Reload to see the new version.";
const LOOPBACK = new Set(["localhost", "127.0.0.1", "[::1]", "::1"]);
const LOOPBACK_SANDBOX = "allow-scripts allow-same-origin allow-forms allow-popups allow-modals";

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

export function previewSandbox(projectPath: boolean, contentType: string, url = "") {
  if (localUrl(url)) return LOOPBACK_SANDBOX;
  return projectPath && contentType.startsWith("text/html") ? "allow-scripts" : undefined;
}

export function isPreviewImage(contentType: string) {
  return contentType.startsWith("image/");
}

export function decodePreviewText(bytes: Uint8Array): string | null {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    return null;
  }
}

function PreviewIcon({ kind }: { kind: "reload" | "external" | "edit" | "preview" }) {
  const paths = {
    reload: <><path d="M20 7v5h-5" /><path d="M20 12a8 8 0 1 1-2.34-5.66L20 9" /></>,
    external: <><path d="M14 4h6v6" /><path d="m20 4-9 9" /><path d="M18 13v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h6" /></>,
    edit: <><path d="m14 5 5 5" /><path d="M4 20l4.5-1 10-10a2.12 2.12 0 0 0-3-3l-10 10L4 20Z" /></>,
    preview: <><path d="M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6-10-6-10-6Z" /><circle cx="12" cy="12" r="2.5" /></>,
  };
  return <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden>{paths[kind]}</svg>;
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
  const [etag, setEtag] = useState("");
  const [validText, setValidText] = useState(false);
  const [reload, setReload] = useState(0);
  const [frameError, setFrameError] = useState(false);
  const [loading, setLoading] = useState(false);
  const projectPath = !/^https?:\/\//i.test(url);
  const desktop = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  useEffect(() => {
    if (!key) {
      setSource("");
      return;
    }
    const saved = localStorage.getItem(key) ?? "";
    setUrl(saved);
    setSource("");
  }, [key]);

  useEffect(() => {
    if (!url || !thread) {
      setSource("");
      setContentType("");
      setLoading(false);
      return;
    }
    let live = true;
    let objectUrl: string | null = null;
    setError("");
    setFrameError(false);
    setSource("");
    setContentType("");
    setContent("");
    setEtag("");
    setValidText(false);
    setEditing(false);
    setLoading(false);
    if (/^https?:\/\//i.test(url)) {
      if (!localUrl(url) || (!desktop && localUrl(url))) {
        setSource("");
        return () => {};
      }
      setLoading(true);
      setSource(url);
      setContentType("text/html");
      return () => {};
    }
    setLoading(true);
    void capriApiRaw(`/api/threads/${encodeURIComponent(thread)}/raw?path=${encodeURIComponent(url)}`)
      .then(async ({ bytes, contentType: type, etag: fileEtag }) => {
        if (!live) return;
        setContentType(type);
        setEtag(fileEtag ?? "");
        objectUrl = URL.createObjectURL(new Blob([bytes], { type }));
        setSource(objectUrl);
        if (type.startsWith("text/") || type === "application/json") {
          const text = decodePreviewText(bytes);
          if (text === null) {
            setError("This file is not valid UTF-8 and can only be previewed.");
          } else {
            setContent(text);
            setValidText(true);
          }
        }
      })
      .catch((reason: unknown) => {
        if (!live) return;
        setLoading(false);
        setError(reason instanceof Error ? reason.message : String(reason));
      });
    return () => {
      live = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [url, thread, desktop, reload]);

  useEffect(() => {
    if (!loading || !source) return;
    const timer = window.setTimeout(() => setLoading(false), 2500);
    return () => window.clearTimeout(timer);
  }, [loading, source]);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const value = url.trim();
    if (!value) return;
    if (thread) savePreviewUrl(bot.name, thread, value);
    setUrl(value);
  };

  const save = async () => {
    if (!thread) return;
    try {
      await capriApi("PUT", `/api/threads/${encodeURIComponent(thread)}/raw?path=${encodeURIComponent(url)}`, { content, expected_etag: etag });
      setEditing(false);
      setReload((value) => value + 1);
    } catch (reason) {
      const message = reason instanceof Error ? reason.message : String(reason);
      setError(message.includes("409") ? STALE_SAVE_MESSAGE : message);
    }
  };

  const openExternally = () => {
    if (source.startsWith("blob:")) window.open(source, "_blank", "noopener,noreferrer");
    else openCapriExternal(url);
  };
  const editable = projectPath && validText && /^(text\/|application\/json)/.test(contentType);
  const sandbox = previewSandbox(projectPath, contentType, url);
  return (
    <section className="preview-tab" data-testid="preview-tab">
      <form className="preview-bar" onSubmit={submit}>
        <input className="bots-q preview-url" aria-label="Preview URL or project path" value={url} onChange={(event) => setUrl(event.target.value)} placeholder="URL or project file path" />
        <button type="submit" className="st-btn">Open</button>
        {source && <IconButton label="Reload" onClick={() => setReload((value) => value + 1)}><PreviewIcon kind="reload" /></IconButton>}
        {externalUrl(url) && <IconButton label="Open externally" onClick={() => openCapriExternal(url)}><PreviewIcon kind="external" /></IconButton>}
        {contentType === "application/pdf" && source && <IconButton label="Open PDF externally" onClick={openExternally}><PreviewIcon kind="external" /></IconButton>}
        {editable && <IconButton label={editing ? "Preview" : "Edit"} onClick={() => setEditing((value) => !value)}><PreviewIcon kind={editing ? "preview" : "edit"} /></IconButton>}
        {editing && <button type="button" className="st-btn primary preview-save" onClick={() => void save()}>Save</button>}
      </form>
      {!desktop && /^https?:\/\//i.test(url) && localUrl(url) && <p className="preview-note">Dev server previews work in the desktop app.</p>}
      {editing ? (
        <div className="preview-frame">
          {error && <div role="alert" className="preview-error">
            {error}
            {error === STALE_SAVE_MESSAGE && <button type="button" className="st-btn" onClick={() => {
              setError("");
              setEditing(false);
              setReload((value) => value + 1);
            }}>Reload</button>}
          </div>}
          <textarea className="preview-editor" spellCheck={false} value={content} onChange={(event) => setContent(event.target.value)} />
        </div>
      ) : (
        <div className="preview-frame" data-testid="preview-frame">
          {source && isPreviewImage(contentType) ? <img alt="Project preview" src={source} onLoad={() => { setLoading(false); setFrameError(false); }} onError={() => { setLoading(false); setFrameError(true); }} /> : null}
          {source && !isPreviewImage(contentType) ? <iframe title="Project preview" src={source} sandbox={sandbox} onLoad={() => { setLoading(false); setFrameError(false); }} onError={() => { setLoading(false); setFrameError(true); }} /> : null}
          {loading && <div className="preview-loading"><Spinner size={16} /><span>Loading…</span></div>}
          {error && <p role="alert" className="preview-error">{error}</p>}
          {frameError && <div role="alert" className="preview-error">This preview could not be rendered. {contentType === "application/pdf" && <button type="button" className="st-btn" onClick={openExternally}>Open externally</button>}</div>}
          {!source && !loading && !error && !frameError && <div className="preview-empty">{url ? "Use Open externally for non-local URLs." : "Enter a URL or project file path."}</div>}
        </div>
      )}
    </section>
  );
}
