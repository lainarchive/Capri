import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";

const { capriApi, reloadBots } = vi.hoisted(() => ({ capriApi: vi.fn(), reloadBots: vi.fn() }));
vi.mock("../../lib/capriApi", () => ({ capriApi }));
vi.mock("../../state/store", () => ({ getStore: () => ({ actions: { reloadBots } }) }));

import { OllamaCard, refreshBotsAfterProviderMutation } from "./ProvidersPage";

describe("provider mutations", () => {
  beforeEach(() => reloadBots.mockReset());

  it("re-reads bots after saving a provider", async () => {
    const save = vi.fn(async () => undefined);

    await refreshBotsAfterProviderMutation(save);

    expect(save).toHaveBeenCalledOnce();
    expect(reloadBots).toHaveBeenCalledOnce();
    expect(save.mock.invocationCallOrder[0]).toBeLessThan(reloadBots.mock.invocationCallOrder[0]);
  });

  it("shows a running Ollama service and its model count", () => {
    const html = renderToStaticMarkup(
      <OllamaCard
        status={{ running: true, models: ["llama3.2", "qwen3"] }}
        connected={false}
        busy={false}
        error=""
        model=""
        onModelChange={() => {}}
        onConnect={() => {}}
        onPull={() => {}}
      />,
    );

    expect(html).toContain("Ollama running · 2 models");
    expect(html).toContain(">Connect</button>");
    expect(html).toContain('placeholder="llama3.2"');
  });

  it("shows Connected instead of Connect when Ollama is configured", () => {
    const html = renderToStaticMarkup(
      <OllamaCard
        status={{ running: true, models: ["llama3.2"] }}
        connected
        busy={false}
        error=""
        model=""
        onModelChange={() => {}}
        onConnect={() => {}}
        onPull={() => {}}
      />,
    );

    expect(html).toContain(">Connected</span>");
    expect(html).not.toContain(">Connect</button>");
  });

  it("links to Ollama's download page when the service is not running", () => {
    const html = renderToStaticMarkup(
      <OllamaCard
        status={{ running: false, models: [] }}
        connected={false}
        busy={false}
        error=""
        model=""
        onModelChange={() => {}}
        onConnect={() => {}}
        onPull={() => {}}
      />,
    );

    expect(html).toContain("Ollama isn&#x27;t running on this computer");
    expect(html).toContain('href="https://ollama.com/download"');
  });
});
