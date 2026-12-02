import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

const { capriApi } = vi.hoisted(() => ({ capriApi: vi.fn() }));
vi.mock("../lib/capriApi", () => ({ capriApi }));

import {
  saveTeamSettings,
  teamServerChangeWarning,
  teamSettingsSaveStatus,
  TeamServerChangeWarning,
  testTeamSettings,
} from "./TeamSettingsPage";
import { setThreadShared, teamShareChecked } from "./TeamShareToggle";
import { focusTeamComment, restoreTeamDraft, TeamTranscript } from "./TeamThreadView";
import type { TeamThread } from "./types";

describe("team threads", () => {
  it("saves the Team settings through the settings route", async () => {
    capriApi.mockResolvedValue({
      server_url: "https://team.example",
      display_name: "Jaden",
      has_token: true,
      shared_count: 0,
      unshared: 2,
    });
    const saved = await saveTeamSettings("https://team.example", "private-token", "Jaden");
    expect(capriApi).toHaveBeenCalledWith("PUT", "/api/team/settings", {
      server_url: "https://team.example",
      token: "private-token",
      display_name: "Jaden",
    });
    expect(teamSettingsSaveStatus(saved.unshared)).toBe("Sharing turned off for 2 threads.");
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

  it("warns before saving a changed server URL with shared threads", () => {
    const markup = renderToStaticMarkup(
      <TeamServerChangeWarning
        serverUrl="https://new.example"
        savedServerUrl="https://old.example"
        sharedCount={3}
      />,
    );
    expect(markup).toContain("Changing the server turns off sharing for 3 threads.");
    expect(teamServerChangeWarning("https://team.example", "https://team.example/", 2)).toBe("");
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

  it("renders user messages as Devin-style bubbles", () => {
    const thread: TeamThread = {
      id: "thread-1",
      title: "Review",
      owner: "Jaden",
      updated_at: 10,
      messages: [
        { id: "user-1", role: "user", author: "Jaden", content: "Question", created_at: 10 },
        { id: "assistant-1", role: "assistant", author: "Model", content: "**Answer**", created_at: 11 },
      ],
    };
    const markup = renderToStaticMarkup(<TeamTranscript thread={thread} />);
    expect(markup).toContain('class="devin-message user"');
    expect(markup).toContain('class="devin-message devin"');
    expect(markup).toContain("<strong>Answer</strong>");
    expect(markup).toContain("Model");
  });

  it("focuses the comment textarea when the composer container is clicked", () => {
    const focus = vi.fn();
    const currentTarget = { querySelector: vi.fn(() => ({ focus })) };
    focusTeamComment({ currentTarget } as unknown as Parameters<typeof focusTeamComment>[0]);
    expect(currentTarget.querySelector).toHaveBeenCalledWith("textarea");
    expect(focus).toHaveBeenCalledOnce();
  });
});
