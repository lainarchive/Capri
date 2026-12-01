import { beforeEach, describe, expect, it, vi } from "vitest";
import { capriApi } from "../../lib/capriApi";
import { saveVoiceSettings } from "./VoicePage";

vi.mock("../../lib/capriApi", () => ({ capriApi: vi.fn() }));

describe("voice settings", () => {
  beforeEach(() => vi.clearAllMocks());

  it("saves through the Capri API's supported PATCH method", () => {
    void saveVoiceSettings("openrouter", " whisper-1 ");
    expect(capriApi).toHaveBeenCalledWith("PATCH", "/api/settings/voice", {
      provider_id: "openrouter",
      model: "whisper-1",
    });
  });
});
