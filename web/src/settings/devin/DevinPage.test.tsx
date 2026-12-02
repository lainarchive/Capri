import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";

const { capriApi } = vi.hoisted(() => ({ capriApi: vi.fn() }));
vi.mock("../../lib/capriApi", () => ({ capriApi }));

import { clearDevinKey, DevinSettingsFields, saveDevinSettings } from "./DevinPage";
import { isDevinConfigured, type DevinSettingsView } from "../../devin/types";

const settings: DevinSettingsView = {
  org_id: "org-abc",
  bot_id: "bot-abc",
  session_id: "devin-xyz",
  has_key: true,
};

describe("Devin settings", () => {
  it("saves IDs and an optional API key without returning the secret", async () => {
    capriApi.mockResolvedValue({ ...settings, has_key: true });
    await saveDevinSettings(settings, "private-key");
    expect(capriApi).toHaveBeenCalledWith("PUT", "/api/settings/devin", {
      org_id: "org-abc",
      bot_id: "bot-abc",
      session_id: "devin-xyz",
      api_key: "private-key",
    });
  });

  it("clears the saved API key with an empty value", async () => {
    capriApi.mockResolvedValue({ ...settings, has_key: false });
    await clearDevinKey(settings);
    expect(capriApi).toHaveBeenCalledWith("PUT", "/api/settings/devin", {
      org_id: "org-abc",
      bot_id: "bot-abc",
      session_id: "devin-xyz",
      api_key: "",
    });
  });

  it("shows the saved state without exposing the password", () => {
    const html = renderToStaticMarkup(<DevinSettingsFields settings={settings} apiKey="" />);
    expect(html).toContain("Saved");
    expect(html).toContain('type="password"');
    expect(html).toContain('aria-label="Bot ID"');
    expect(html).toContain('aria-label="Current conversation session ID"');
    expect(html).toContain(">Clear</button>");
    expect(html).toContain("https://docs.devin.ai/api-reference/personal-access-tokens");
  });

  it("only enables the sidebar chat when the key and both required IDs are present", () => {
    expect(isDevinConfigured(settings)).toBe(true);
    expect(isDevinConfigured({ ...settings, has_key: false })).toBe(false);
    expect(isDevinConfigured({ ...settings, bot_id: "" })).toBe(false);
    expect(isDevinConfigured({ ...settings, org_id: "" })).toBe(false);
  });
});
