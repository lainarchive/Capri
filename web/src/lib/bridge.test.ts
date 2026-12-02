// A bridge that died and came back listens on a new port with a new token: the client asks for the URL again before
// every dial instead of retrying the one it had.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import { BridgeClient, resolveBridgeUrl } from "./bridge";

class FakeSocket {
  static all: FakeSocket[] = [];
  readyState = 0;
  sent: string[] = [];
  onopen: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onmessage: ((m: { data: string }) => void) | null = null;
  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }
  send(data: string) {
    this.sent.push(data);
  }
  reply(data: unknown) {
    this.onmessage?.({ data: JSON.stringify(data) });
  }
  close() {
    this.readyState = 3;
  }
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
  drop() {
    this.readyState = 3;
    this.onclose?.();
  }
}

const OLD = "ws://127.0.0.1:51001/?token=aaa";
const NEW = "ws://127.0.0.1:51002/?token=bbb";
const win = globalThis as unknown as { window?: Record<string, unknown> };

beforeEach(() => {
  vi.useFakeTimers();
  FakeSocket.all = [];
  invokeMock.mockReset();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
  delete win.window;
});

const client = () => new BridgeClient({ WebSocketImpl: FakeSocket as unknown as typeof WebSocket, minDelay: 10, maxDelay: 40 });

describe("reconnect after the bridge comes back", () => {
  it("gets the current loopback endpoint from the Tauri command", async () => {
    const endpoint = "ws://127.0.0.1:8787/bridge?token=launch-token";
    invokeMock.mockResolvedValueOnce(endpoint);
    win.window = { __TAURI_INTERNALS__: {} };
    await expect(resolveBridgeUrl()).resolves.toBe(endpoint);
    expect(invokeMock).toHaveBeenCalledWith("capri_bridge_endpoint");
  });

  it("resolves standalone HTTP and HTTPS pages to their same-host bridge", async () => {
    win.window = { location: { protocol: "http:", host: "localhost:5207", search: "?token=launch%20token" } };
    await expect(resolveBridgeUrl()).resolves.toBe("ws://localhost:5207/bridge?token=launch%20token");
    win.window = { location: { protocol: "https:", host: "capri.example", search: "" } };
    await expect(resolveBridgeUrl()).resolves.toBe("wss://capri.example/bridge");
  });

  it("keeps the configured endpoint ahead of the browser location", async () => {
    vi.stubEnv("VITE_CAPRI_BRIDGE", "wss://configured.example/bridge");
    win.window = { location: { protocol: "https:", host: "capri.example", search: "" } };
    await expect(resolveBridgeUrl()).resolves.toBe("wss://configured.example/bridge");
  });

  it("in the e2e page: asks the __CAPRI_BRIDGE_URL__ stand-in again", async () => {
    let url = OLD;
    const standIn = vi.fn(async () => url);
    win.window = { __CAPRI_BRIDGE_URL__: standIn };
    const b = client();
    const opened = b.connect();
    await vi.advanceTimersByTimeAsync(0);
    FakeSocket.all[0].open();
    await opened;
    url = NEW;
    FakeSocket.all[0].drop();
    await vi.advanceTimersByTimeAsync(50);
    expect(standIn).toHaveBeenCalledTimes(2);
    expect(FakeSocket.all.map((s) => s.url)).toEqual([OLD, NEW]);
    b.close();
  });

  it("a fixed URL option stays fixed (peers, tests)", async () => {
    const b = new BridgeClient({ url: OLD, WebSocketImpl: FakeSocket as unknown as typeof WebSocket, minDelay: 10, maxDelay: 40 });
    const opened = b.connect();
    await vi.advanceTimersByTimeAsync(0);
    FakeSocket.all[0].open();
    await opened;
    FakeSocket.all[0].drop();
    await vi.advanceTimersByTimeAsync(50);
    expect(FakeSocket.all.map((s) => s.url)).toEqual([OLD, OLD]);
    b.close();
  });
});

describe("a request the client refuses before the socket", () => {
  it("is marked sent: false; one lost with the socket is not", async () => {
    const b = new BridgeClient({ url: OLD, WebSocketImpl: FakeSocket as unknown as typeof WebSocket, minDelay: 10, maxDelay: 40 });
    await expect(b.request("bots.list")).rejects.toEqual({ code: "disconnected", message: "bridge is not connected", sent: false });
    const opened = b.connect();
    await vi.advanceTimersByTimeAsync(0);
    FakeSocket.all[0].open();
    await opened;
    const lost = b.request("bots.list");
    FakeSocket.all[0].drop();
    const err = await lost.catch((e: unknown) => e);
    expect(err).toMatchObject({ code: "disconnected" });
    expect((err as { sent?: unknown }).sent).toBeUndefined();
    b.close();
  });
});

describe("plugin bridge requests", () => {
  it("settles every plugins.* operation when the bridge replies", async () => {
    const b = new BridgeClient({ url: OLD, WebSocketImpl: FakeSocket as unknown as typeof WebSocket });
    const opened = b.connect();
    await vi.advanceTimersByTimeAsync(0);
    const socket = FakeSocket.all[0];
    socket.open();
    await opened;
    const requests = [
      () => b.request("plugins.list", { bot: "" }),
      () => b.request("plugins.catalog", {}),
      () => b.request("plugins.inspect", { bot: "", id: "word-count" }),
      () => b.request("plugins.install", { bot: "", path: "/tmp/word-count" }),
      () => b.request("plugins.toggle", { bot: "", id: "word-count", enabled: true }),
      () => b.request("plugins.update", { bot: "Capri", name: "word-count" }),
      () => b.request("plugins.reload", { bot: "" }),
      () => b.request("plugins.remove", { bot: "", id: "word-count" }),
      () => b.request("plugins.panel", { bot: "", id: "word-count", panel: "summary" }),
      () => b.request("plugins.store_install", { id: "word-count" }),
    ];
    for (const [index, send] of requests.entries()) {
      const pending = send();
      const frame = JSON.parse(socket.sent.at(-1) ?? "{}") as { id: string };
      if ([2, 4, 7, 8, 9].includes(index)) {
        expect(frame).toMatchObject({ id: expect.stringMatching(/^r\d+$/), plugin_id: "word-count" });
      }
      socket.reply({ id: frame.id, ok: true, result: {} });
      await expect(pending).resolves.toEqual({});
    }
    b.close();
  });

  it("keeps app and automation target ids separate from request ids", async () => {
    const b = new BridgeClient({ url: OLD, WebSocketImpl: FakeSocket as unknown as typeof WebSocket });
    const opened = b.connect();
    await vi.advanceTimersByTimeAsync(0);
    const socket = FakeSocket.all[0];
    socket.open();
    await opened;
    const requests = [
      { send: () => b.request("apps.tools", { id: "memory" }), field: "app_id", value: "memory" },
      { send: () => b.request("apps.toggle", { id: "memory", enabled: true }), field: "app_id", value: "memory" },
      { send: () => b.request("apps.remove", { id: "memory" }), field: "app_id", value: "memory" },
      { send: () => b.request("automations.run_now", { id: "morning" }), field: "automation_id", value: "morning" },
      { send: () => b.request("automations.pause", { id: "morning" }), field: "automation_id", value: "morning" },
      { send: () => b.request("automations.resume", { id: "morning" }), field: "automation_id", value: "morning" },
      { send: () => b.request("automations.remove", { id: "morning" }), field: "automation_id", value: "morning" },
    ];
    for (const request of requests) {
      const pending = request.send();
      const frame = JSON.parse(socket.sent.at(-1) ?? "{}") as Record<string, unknown>;
      expect(frame.id).toMatch(/^r\d+$/);
      expect(frame[request.field]).toBe(request.value);
      socket.reply({ id: frame.id, ok: true, result: {} });
      await expect(pending).resolves.toEqual({});
    }
    b.close();
  });

  it("rejects an unanswered request after 30 seconds and cleans it up", async () => {
    const b = new BridgeClient({ url: OLD, WebSocketImpl: FakeSocket as unknown as typeof WebSocket });
    const opened = b.connect();
    await vi.advanceTimersByTimeAsync(0);
    FakeSocket.all[0].open();
    await opened;
    const pending = b.request("plugins.reload", { bot: "" });
    const rejection = pending.catch((error: unknown) => error);
    await vi.advanceTimersByTimeAsync(30_000);
    await expect(rejection).resolves.toMatchObject({
      code: "timeout",
      message: "Bridge request timed out after 30 seconds.",
    });
    b.close();
  });
});
