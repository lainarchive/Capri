import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

class FakeSocket {
  static all: FakeSocket[] = [];
  readyState = 0;
  sent: string[] = [];
  onopen: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onmessage: ((message: { data: string }) => void) | null = null;

  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }

  send(data: string) {
    this.sent.push(data);
  }

  close() {
    this.readyState = 3;
  }

  reply(data: unknown) {
    this.onmessage?.({ data: JSON.stringify(data) });
  }
}

const win = globalThis as unknown as { window?: Record<string, unknown> };

beforeEach(() => {
  vi.resetModules();
  vi.useFakeTimers();
  FakeSocket.all = [];
  win.window = { __TAURI_INTERNALS__: {} };
});

afterEach(() => {
  vi.useRealTimers();
  delete win.window;
});

describe("Capri's local remote-mode default", () => {
  it("sends a mayRefuse request immediately in a Tauri-like window", async () => {
    const { BridgeClient } = await import("../lib/bridge");
    const bridge = new BridgeClient({
      url: "ws://127.0.0.1:8787/bridge?token=test",
      WebSocketImpl: FakeSocket as unknown as typeof WebSocket,
    });
    const opening = bridge.connect();
    await vi.advanceTimersByTimeAsync(0);
    const socket = FakeSocket.all[0];
    socket.readyState = 1;
    socket.onopen?.();
    await opening;

    const pending = bridge.request("plugins.install", { bot: "", path: "/tmp/plugin" });
    expect(JSON.parse(socket.sent[0] ?? "{}")).toMatchObject({ op: "plugins.install" });
    const frame = JSON.parse(socket.sent[0] ?? "{}") as { id: string };
    socket.reply({ id: frame.id, ok: true, result: {} });
    await expect(pending).resolves.toEqual({});
    bridge.close();
  });
});
