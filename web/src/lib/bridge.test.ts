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
