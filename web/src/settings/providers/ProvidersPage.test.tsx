import { beforeEach, describe, expect, it, vi } from "vitest";

const { reloadBots } = vi.hoisted(() => ({ reloadBots: vi.fn() }));
vi.mock("../../state/store", () => ({ getStore: () => ({ actions: { reloadBots } }) }));

import { refreshBotsAfterProviderMutation } from "./ProvidersPage";

describe("provider mutations", () => {
  beforeEach(() => reloadBots.mockReset());

  it("re-reads bots after saving a provider", async () => {
    const save = vi.fn(async () => undefined);

    await refreshBotsAfterProviderMutation(save);

    expect(save).toHaveBeenCalledOnce();
    expect(reloadBots).toHaveBeenCalledOnce();
    expect(save.mock.invocationCallOrder[0]).toBeLessThan(reloadBots.mock.invocationCallOrder[0]);
  });
});
