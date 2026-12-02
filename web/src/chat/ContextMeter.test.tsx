import { describe, expect, it, vi } from "vitest";
import { formatChatCost, formatModelUsage } from "./ContextMeter";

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
  it("formats the priced per-model row used by the Details usage section", () => {
    expect(formatModelUsage({ provider: "openrouter", model: "model-a", input: 20, output: 4, cost: 0.0042 })).toBe("20 in · 4 out · $0.0042");
  });
});
