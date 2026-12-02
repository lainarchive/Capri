import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import { capriApi } from "./capriApi";

describe("Capri API transport", () => {
  beforeEach(() => {
    invoke.mockReset();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("uses the Tauri command when running in the desktop app", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    invoke.mockResolvedValue({ ok: true });

    await expect(capriApi("POST", "/api/example", { value: 1 })).resolves.toEqual({ ok: true });
    expect(invoke).toHaveBeenCalledWith("capri_api", {
      method: "POST",
      path: "/api/example",
      body: { value: 1 },
    });
  });

  it("uses same-origin JSON fetch in a browser and accepts an empty response", async () => {
    vi.stubGlobal("window", {});
    const fetch = vi.fn().mockResolvedValue({
      ok: true,
      status: 204,
      statusText: "No Content",
      text: async () => "",
    });
    vi.stubGlobal("fetch", fetch);

    await expect(capriApi("PUT", "/api/settings", { name: "Capri" })).resolves.toBeUndefined();
    expect(fetch).toHaveBeenCalledWith("/api/settings", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "Capri" }),
      credentials: "same-origin",
    });
    expect(invoke).not.toHaveBeenCalled();
  });

  it("surfaces the server error message from browser responses", async () => {
    vi.stubGlobal("window", {});
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue({
      ok: false,
      status: 401,
      statusText: "Unauthorized",
      text: async () => JSON.stringify({ error: "Phone access was revoked." }),
    }));

    await expect(capriApi("GET", "/api/health")).rejects.toThrow("Phone access was revoked.");
  });
});
