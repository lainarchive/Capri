import { beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../i18n";

const { capriApi, reloadBots } = vi.hoisted(() => ({ capriApi: vi.fn(), reloadBots: vi.fn() }));
vi.mock("../lib/capriApi", () => ({ capriApi }));
vi.mock("../state/store", () => ({ getStore: () => ({ actions: { reloadBots } }) }));

import { connectProviderWithModels, providerDraftForPreset } from "./SetupWizard";
import { markSetupDone, setupWizardReducer, shouldAutoShowSetup, type SetupWizardState } from "./setup";

describe("first-run setup", () => {
  beforeEach(() => {
    capriApi.mockReset();
    reloadBots.mockReset().mockResolvedValue(undefined);
  });

  it("shows when setup is unset and there are no non-CLI providers", () => {
    expect(shouldAutoShowSetup(null, [])).toBe(true);
    expect(shouldAutoShowSetup(null, [{ kind: "cli" }])).toBe(true);
  });

  it("stays hidden when setup is done or a provider already exists", () => {
    expect(shouldAutoShowSetup("1", [])).toBe(false);
    expect(shouldAutoShowSetup(null, [{ kind: "openai" }])).toBe(false);
  });

  it("Skip setup persists the completion flag", () => {
    const setItem = vi.fn();
    markSetupDone({ setItem });
    expect(setItem).toHaveBeenCalledWith("capri.setup.done", "1");
  });

  it("clears the API key when switching to any provider preset", () => {
    const draft = { name: "OpenAI", kind: "openai" as const, base_url: "https://api.openai.com/v1", api_key: "secret" };
    expect(providerDraftForPreset(draft, "anthropic").api_key).toBe("");
    expect(providerDraftForPreset(draft, "custom").api_key).toBe("");
    expect(providerDraftForPreset(draft, "ollama").api_key).toBe("");
  });

  it("keeps the wizard open from Agents through Done until Finish", () => {
    const agents: SetupWizardState = { open: true, step: 3 };
    const done = setupWizardReducer(agents, "next");

    expect(done).toEqual({ open: true, step: 4 });
    expect(t("setup.done")).toBe("You're set");
    expect(t("setup.finish")).toBe("Finish");
    expect(setupWizardReducer(done, "finish")).toEqual({ open: false, step: 4 });
  });

  it("creates the provider, refreshes its models and reports the count", async () => {
    const saved = { id: "provider-1", kind: "openai", name: "OpenRouter", enabled: true, models: [] };
    const refreshed = { ...saved, models: ["deepseek", "qwen"] };
    const order: string[] = [];
    capriApi.mockImplementation(async (_method: string, path: string) => {
      order.push(path);
      if (path === "/api/providers") return saved;
      if (path === "/api/providers/provider-1/models") return refreshed;
      throw new Error(`Unexpected API path: ${path}`);
    });
    reloadBots.mockImplementation(async () => { order.push("reload"); });
    const onSaved = vi.fn();

    const result = await connectProviderWithModels(
      { name: "OpenRouter", kind: "openai", base_url: "https://openrouter.ai/api/v1", api_key: "secret" },
      null,
      onSaved,
    );

    expect(capriApi).toHaveBeenNthCalledWith(1, "POST", "/api/providers", {
      kind: "openai",
      name: "OpenRouter",
      enabled: true,
      base_url: "https://openrouter.ai/api/v1",
      models: [],
      api_key: "secret",
    });
    expect(capriApi).toHaveBeenNthCalledWith(2, "POST", "/api/providers/provider-1/models");
    expect(onSaved).toHaveBeenCalledWith(saved);
    expect(result.models).toHaveLength(2);
    expect(t("setup.modelsFound", { n: result.models.length })).toBe("Found 2 models");
    expect(order).toEqual(["/api/providers", "/api/providers/provider-1/models", "reload"]);
    expect(reloadBots).toHaveBeenCalledOnce();
  });

  it("retries a saved provider with PATCH instead of creating a duplicate", async () => {
    const saved = { id: "provider-1", kind: "openai", name: "OpenRouter", enabled: true, models: [] };
    capriApi.mockImplementation(async (_method: string, path: string) => {
      if (path === "/api/providers/provider-1") return saved;
      if (path === "/api/providers/provider-1/models") return { ...saved, models: ["deepseek"] };
      throw new Error(`Unexpected API path: ${path}`);
    });

    await connectProviderWithModels(
      { name: "OpenRouter", kind: "openai", base_url: "https://openrouter.ai/api/v1", api_key: "" },
      "provider-1",
      () => {},
    );

    expect(capriApi).toHaveBeenNthCalledWith(1, "PATCH", "/api/providers/provider-1", {
      name: "OpenRouter",
      base_url: "https://openrouter.ai/api/v1",
      enabled: true,
    });
    expect(capriApi).toHaveBeenNthCalledWith(2, "POST", "/api/providers/provider-1/models");
    expect(capriApi.mock.calls.some(([method, path]) => method === "POST" && path === "/api/providers")).toBe(false);
  });
});
