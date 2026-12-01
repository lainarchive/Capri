import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  init: vi.fn(),
  render: vi.fn(),
}));

vi.mock("react-dom/client", () => ({
  createRoot: () => ({ render: mocks.render }),
}));
vi.mock("./app/App", () => ({ App: () => null }));
vi.mock("./sessions/sessions", () => ({
  getSessions: () => ({ reset: vi.fn().mockResolvedValue(undefined) }),
}));
vi.mock("./app/resumeBoot", () => ({ bootResume: vi.fn() }));
vi.mock("./app/sessionEnd", () => ({ listenSessionEnd: vi.fn() }));
vi.mock("./app/theme", () => ({ resolveTheme: () => "dark" }));
vi.mock("./state/store", () => ({
  getStore: () => ({ actions: { init: mocks.init } }),
  readTheme: () => "dark",
}));
vi.mock("./terminal/host", () => ({ learnThisHost: vi.fn() }));

describe("app startup", () => {
  beforeEach(() => {
    vi.resetModules();
    mocks.init.mockClear();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("initializes the chat bridge before rendering", async () => {
    vi.stubGlobal("document", {
      documentElement: { dataset: {} },
      getElementById: () => ({}),
    });

    await import("./main");

    expect(mocks.init).toHaveBeenCalledOnce();
    expect(mocks.render).toHaveBeenCalledOnce();
    expect(mocks.init.mock.invocationCallOrder[0]).toBeLessThan(mocks.render.mock.invocationCallOrder[0]);
  });
});
