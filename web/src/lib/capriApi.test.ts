import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import { capriApi } from "./capriApi";
import { DevinChatContent, isConversationChangedError } from "../devin/DevinChat";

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

  it("preserves the conversation-changed code from browser errors for session recovery", async () => {
    vi.stubGlobal("window", {});
    const body = JSON.stringify({
      error: "Capri's conversation changed — paste the new session ID in Settings > Devin.",
      code: "conversation_changed",
    });
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue({
      ok: false,
      status: 404,
      statusText: "Not Found",
      text: async () => body,
    }));

    const error = await capriApi("GET", "/api/devin/messages").then(
      () => undefined,
      (reason: unknown) => reason,
    );
    expect(error).toBeInstanceOf(Error);
    expect(String(error)).toContain(`Capri API returned 404 Not Found: ${body}`);
    expect(isConversationChangedError(error)).toBe(true);

    const html = renderToStaticMarkup(
      createElement(DevinChatContent, {
        settings: { org_id: "org-abc", bot_id: "bot-abc", session_id: "", has_key: true },
        messages: [],
        error: String(error),
        conversationChanged: isConversationChangedError(error),
      }),
    );
    expect(html).toContain("Settings &gt; Devin</button>");
  });
});
