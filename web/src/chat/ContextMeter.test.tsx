// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { ContextMeter, formatChatCost } from "./ContextMeter";
import type { Bot } from "../lib/protocol";

const mocks = vi.hoisted(() => ({
  usage: vi.fn(),
  state: { ui: { thread: null }, chats: {} as Record<string, unknown> },
}));

vi.mock("../state/store", () => ({ useStore: () => ({ ...mocks.state, usage: mocks.usage }) }));

describe("formatChatCost", () => {
  it("keeps free, small, and regular prices distinguishable", () => {
    expect(formatChatCost(0)).toBe("$0.00");
    expect(formatChatCost(0.0042)).toBe("$0.0042");
    expect(formatChatCost(1.234)).toBe("$1.23");
    expect(formatChatCost(null)).toBe("—");
  });
});

describe("ContextMeter usage details", () => {
  it("lists the priced model rows in the Details usage section", async () => {
    mocks.usage.mockResolvedValue({
      context: { input_tokens: 20, output_tokens: 4, last_prompt_tokens: 20, context_length: null, percent: null },
      cost: {
        total: 0.0042,
        unpriced_tokens: 0,
        by_model: [{ provider: "openrouter", model: "model-a", input: 20, output: 4, cost: 0.0042 }],
      },
    });
    const bot: Bot = {
      name: "capri",
      display_name: "Capri",
      is_default: true,
      model: "model-a",
      provider: "openrouter",
      description: "",
      status: "online",
      running: false,
    };
    render(<ContextMeter bot={bot} />);
    expect(await screen.findByTestId("usage-costs")).toBeTruthy();
    expect(screen.getByText("openrouter · model-a")).toBeTruthy();
    expect(screen.getByText("20 in · 4 out · $0.0042")).toBeTruthy();
  });
});
