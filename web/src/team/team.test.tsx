import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

const { capriApi } = vi.hoisted(() => ({ capriApi: vi.fn() }));
vi.mock("../lib/capriApi", () => ({ capriApi }));

import { saveTeamSettings, testTeamSettings } from "./TeamSettingsPage";
import { setThreadShared, teamShareChecked } from "./TeamShareToggle";
import { restoreTeamDraft, TeamTranscript } from "./TeamThreadView";
import type { TeamThread } from "./types";

describe("team threads", () => {
  it("saves the Team settings through the settings route", async () => {
    capriApi.mockResolvedValue({
      server_url: "https://team.example",
      display_name: "Jaden",
      has_token: true,
    });
    await saveTeamSettings("https://team.example", "private-token", "Jaden");
    expect(capriApi).toHaveBeenCalledWith("PUT", "/api/team/settings", {
      server_url: "https://team.example",
      token: "private-token",
      display_name: "Jaden",
    });
  });

  it("calls the share route for a thread", async () => {
    capriApi.mockResolvedValue({ shared: true });
    await setThreadShared("thread-1", true);
    expect(capriApi).toHaveBeenCalledWith(
      "PUT",
      "/api/threads/thread-1/share",
      { shared: true },
    );
  });

  it("tests the unsaved Team form values", async () => {
    capriApi.mockResolvedValue({ ok: true });
    await testTeamSettings("http://127.0.0.1:8790", "form-token");
    expect(capriApi).toHaveBeenCalledWith("POST", "/api/team/test", {
      server_url: "http://127.0.0.1:8790",
      token: "form-token",
    });
  });

  it("keeps a new unshared thread unchecked after sharing another thread", () => {
    const sharedA = { threadId: "A", shared: true };
    expect(teamShareChecked(sharedA, "B", false)).toBe(false);
  });

  it("renders the transcript authors and restores a failed comment draft", () => {
    const thread: TeamThread = {
      id: "thread-1",
      title: "Review",
      owner: "Jaden",
      updated_at: 10,
      messages: [{
        id: "message-1",
        role: "teammate",
        author: "Riley",
        content: "Looks good.",
        created_at: 10,
      }],
    };
    const markup = renderToStaticMarkup(<TeamTranscript thread={thread} />);
    expect(markup).toContain("Riley");
    expect(markup).toContain("Looks good.");
    expect(restoreTeamDraft("", "Try again")).toBe("Try again");
    expect(restoreTeamDraft("Newer draft", "Try again")).toBe("Newer draft");
  });
});
