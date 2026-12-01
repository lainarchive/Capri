import { describe, expect, it } from "vitest";
import type { ModelProvider } from "../lib/protocol";
import { compareProviderLabel, compareRouteLabel } from "./compareLabels";

describe("compare provider labels", () => {
  const providers: ModelProvider[] = [
    { slug: "uuid-one", name: "Biggie", base_url: "https://api.biggie.example/v1", models: ["deepseek-v4.1-flash"] },
    { slug: "uuid-two", name: "Biggie", base_url: "https://biggie-proxy.example/v1", models: ["deepseek-v4.1-flash"] },
    { slug: "openrouter", name: "OpenRouter", base_url: "https://openrouter.ai/api/v1", models: ["qwen"] },
  ];

  it("uses provider names and adds only the host when names collide", () => {
    expect(compareProviderLabel(providers, "uuid-one")).toBe("Biggie · api.biggie.example");
    expect(compareRouteLabel({ provider: "uuid-two", model: "deepseek-v4.1-flash" }, providers))
      .toBe("Biggie · biggie-proxy.example · deepseek-v4.1-flash");
    expect(compareProviderLabel(providers, "openrouter")).toBe("OpenRouter");
  });
});
