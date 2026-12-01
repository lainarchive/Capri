import { invoke } from "@tauri-apps/api/core";

import type { BridgeError, BridgeEvent, EventName, EventOf, Op, OpParams, OpResult } from "./protocol";
import { modeIsKnown, modeKnown, remoteOnly } from "../app/remote";
import { t } from "../i18n";
import { mayRefuse, remoteRefusal } from "./remoteOps";

export type BridgeStatus = "connecting" | "open" | "closed";

export const DEFAULT_BRIDGE_URL = "ws://127.0.0.1:5308/?token=dev";

/** The browser stand-in, configured endpoint or development default. */
export async function resolveBridgeUrl(): Promise<string> {
  const host = typeof window !== "undefined"
      ? (window as {
          __CAPRI_BRIDGE_URL__?: () => Promise<string>;
          __TAURI_INTERNALS__?: unknown;
        })
    : undefined;
  const standIn = host?.__CAPRI_BRIDGE_URL__;
  if (standIn) return standIn();
  if (host?.__TAURI_INTERNALS__) return invoke<string>("capri_bridge_endpoint");
  const fromEnv = import.meta.env?.VITE_CAPRI_BRIDGE as string | undefined;
  if (fromEnv) return fromEnv;
  if (typeof window !== "undefined" && /^https?:$/.test(window.location.protocol)) {
    const scheme = window.location.protocol === "https:" ? "wss" : "ws";
    const token = new URLSearchParams(window.location.search).get("token");
    return `${scheme}://${window.location.host}/bridge${token === null ? "" : `?token=${encodeURIComponent(token)}`}`;
  }
  return DEFAULT_BRIDGE_URL;
}

const REQUEST_TIMEOUT_MS = 30_000;

type Pending = { resolve: (v: never) => void; reject: (e: BridgeError) => void; timer: ReturnType<typeof setTimeout> };
type Handler<K extends EventName> = (ev: EventOf<K>) => void;

export interface BridgeOptions {
  /** Override URL resolution (tests). A function is asked again before every dial, as `resolveBridgeUrl` is. */
  url?: string | (() => Promise<string>);
  /** Override the WebSocket constructor (tests). */
  WebSocketImpl?: typeof WebSocket;
  /** Backoff bounds in ms. */
  minDelay?: number;
  maxDelay?: number;
}

export class BridgeClient {
  status: BridgeStatus = "closed";
  private ws: WebSocket | null = null;
  private seq = 0;
  private pending = new Map<string, Pending>();
  private handlers = new Map<string, Set<(ev: never) => void>>();
  private statusHandlers = new Set<(s: BridgeStatus) => void>();
  private attempt = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private stopped = true;
  private firstOpen: { resolve: () => void; reject: (e: unknown) => void }[] = [];

  constructor(private opts: BridgeOptions = {}) {}

  /** Starts connecting and resolves on the first successful open. Keeps reconnecting afterwards. */
  connect(): Promise<void> {
    if (this.status === "open") return Promise.resolve();
    const p = new Promise<void>((resolve, reject) => this.firstOpen.push({ resolve, reject }));
    if (this.stopped) {
      this.stopped = false;
      void this.dial();
    }
    return p;
  }

  close(): void {
    this.stopped = true;
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    const ws = this.ws;
    this.ws = null;
    ws?.close();
    this.failPending({ code: "disconnected", message: "bridge connection closed" });
    this.setStatus("closed");
    const waiting = this.firstOpen.splice(0);
    for (const w of waiting) w.reject({ code: "disconnected", message: "bridge connection closed" });
  }

  request<K extends Op>(op: K, params?: OpParams<K>): Promise<OpResult<K>> {
    // Remote-only mode's one outgoing filter (rule 47, remoteOps.ts): an op that could carry this computer's folder,
    // path or file bytes waits until the mode is known, and on a server it is refused here, before the socket
    if (mayRefuse(op) && !modeIsKnown()) return modeKnown().then(() => this.request(op, params));
    if (remoteOnly()) {
      const why = remoteRefusal(op, params as Record<string, unknown> | undefined);
      if (why) return Promise.reject<OpResult<K>>({ code: "remote_only", message: t(why), sent: false });
    }
    const ws = this.ws;
    if (!ws || ws.readyState !== 1) {
      // `sent: false`: refused here, so the bridge never saw it (a request lost with the socket has no such mark)
      return Promise.reject<OpResult<K>>({ code: "disconnected", message: "bridge is not connected", sent: false });
    }
    const id = `r${++this.seq}`;
    return new Promise<OpResult<K>>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject({ code: "timeout", message: "Bridge request timed out after 30 seconds." });
      }, REQUEST_TIMEOUT_MS);
      this.pending.set(id, { resolve: resolve as (v: never) => void, reject, timer });
      try {
        const wireParams = { ...(params ?? {}) } as Record<string, unknown>;
        if (op.startsWith("plugins.") && typeof wireParams.id === "string") {
          wireParams.plugin_id = wireParams.id;
          delete wireParams.id;
        }
        if (op.startsWith("apps.") && typeof wireParams.id === "string") {
          wireParams.app_id = wireParams.id;
          delete wireParams.id;
        }
        if (op.startsWith("automations.") && typeof wireParams.id === "string") {
          wireParams.automation_id = wireParams.id;
          delete wireParams.id;
        }
        ws.send(JSON.stringify({ ...wireParams, id, op }));
      } catch {
        clearTimeout(timer);
        this.pending.delete(id);
        reject({ code: "send_failed", message: "Could not send bridge request." });
      }
    });
  }

  on<K extends EventName>(event: K, handler: Handler<K>): () => void {
    let set = this.handlers.get(event);
    if (!set) this.handlers.set(event, (set = new Set()));
    set.add(handler as (ev: never) => void);
    return () => set!.delete(handler as (ev: never) => void);
  }

  /** Every event, whatever its type. */
  onAny(handler: (ev: BridgeEvent) => void): () => void {
    return this.on("*" as EventName, handler as Handler<EventName>);
  }

  onStatus(handler: (s: BridgeStatus) => void): () => void {
    this.statusHandlers.add(handler);
    return () => this.statusHandlers.delete(handler);
  }

  private setStatus(s: BridgeStatus) {
    if (this.status === s) return;
    this.status = s;
    for (const h of [...this.statusHandlers]) h(s);
  }

  private async dial(): Promise<void> {
    if (this.stopped) return;
    this.setStatus("connecting");
    let url: string;
    try {
      const u = this.opts.url;
      url = typeof u === "string" ? u : u ? await u() : await resolveBridgeUrl();
    } catch {
      this.scheduleReconnect();
      return;
    }
    if (this.stopped) return;
    const WS = this.opts.WebSocketImpl ?? WebSocket;
    let ws: WebSocket;
    try {
      ws = new WS(url);
    } catch {
      this.scheduleReconnect();
      return;
    }
    this.ws = ws;
    ws.onopen = () => {
      if (this.ws !== ws) return;
      this.attempt = 0;
      this.setStatus("open");
      for (const w of this.firstOpen.splice(0)) w.resolve();
    };
    ws.onmessage = (m) => this.onFrame(typeof m.data === "string" ? m.data : String(m.data));
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.failPending({ code: "disconnected", message: "bridge connection lost" });
      this.scheduleReconnect();
    };
    ws.onerror = () => {
      /* onclose follows */
    };
  }

  private scheduleReconnect() {
    if (this.stopped) return;
    this.setStatus("closed");
    const min = this.opts.minDelay ?? 250;
    const max = this.opts.maxDelay ?? 5000;
    const delay = Math.min(max, min * 2 ** this.attempt);
    this.attempt += 1;
    this.timer = setTimeout(() => {
      this.timer = null;
      void this.dial();
    }, delay);
  }

  private failPending(err: BridgeError) {
    const all = [...this.pending.values()];
    this.pending.clear();
    for (const p of all) {
      clearTimeout(p.timer);
      p.reject(err);
    }
  }

  private onFrame(raw: string) {
    let msg: Record<string, unknown>;
    try {
      msg = JSON.parse(raw);
    } catch {
      return;
    }
    if (typeof msg !== "object" || msg === null) return;
    if (typeof msg.event === "string") {
      const ev = msg as unknown as BridgeEvent;
      for (const key of [ev.event, "*"]) {
        const set = this.handlers.get(key);
        if (set) for (const h of [...set]) h(ev as never);
      }
      return;
    }
    if (typeof msg.id === "string") {
      const p = this.pending.get(msg.id);
      if (!p) return;
      this.pending.delete(msg.id);
      clearTimeout(p.timer);
      if (msg.ok) p.resolve(msg.result as never);
      else p.reject((msg.error as BridgeError) ?? { code: "unknown", message: "request failed" });
    }
  }
}
