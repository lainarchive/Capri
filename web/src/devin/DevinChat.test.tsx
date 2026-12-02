import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";

const { capriApi } = vi.hoisted(() => ({ capriApi: vi.fn() }));
vi.mock("../lib/capriApi", () => ({ capriApi }));

import {
  DevinChatContent,
  isConversationChangedError,
  listDevinMessages,
  mergeDevinMessages,
  removeOptimisticMessage,
  restoreDraftAfterFailedSend,
  sendDevinMessage,
} from "./DevinChat";
import type { DevinMessage, DevinSettingsView } from "./types";

const settings: DevinSettingsView = {
  org_id: "org-abc",
  bot_id: "bot-abc",
  session_id: "devin-xyz",
  has_key: true,
};

const message = (event_id: string, source: DevinMessage["source"], text = event_id): DevinMessage => ({
  created_at: 1_700_000_000,
  event_id,
  message: text,
  source,
});

describe("Devin chat", () => {
  it("renders user and Devin messages with their identity and timestamps", () => {
    const html = renderToStaticMarkup(
      <DevinChatContent
        settings={settings}
        messages={[message("user-1", "user", "Hello"), message("devin-1", "devin", "**Welcome**")]}
      />,
    );
    expect(html).toContain('class="devin-message user"');
    expect(html).toContain('class="devin-message devin"');
    expect(html).toContain("Hello");
    expect(html).toContain("<strong>Welcome</strong>");
    expect(html).toContain("Bot ID: bot-abc");
    expect(html).toContain("<time dateTime=");
  });

  it("sends and polls the Capri API, using the stored cursor", async () => {
    capriApi.mockResolvedValueOnce(undefined);
    await sendDevinMessage("hello");
    expect(capriApi).toHaveBeenCalledWith("POST", "/api/devin/messages", { message: "hello" });

    capriApi.mockResolvedValueOnce({ items: [message("new-1", "devin")], end_cursor: "cursor /1" });
    const page = await listDevinMessages("cursor /1");
    expect(capriApi).toHaveBeenLastCalledWith("GET", "/api/devin/messages?after=cursor%20%2F1");
    expect(page.items[0].event_id).toBe("new-1");
  });

  it("appends polled items without duplicating event IDs", () => {
    const existing = [message("same", "devin", "old"), message("user", "user")];
    const updated = mergeDevinMessages(existing, [message("same", "devin", "updated"), message("new", "user")]);
    expect(updated.map((item) => item.event_id)).toEqual(["same", "user", "new"]);
    expect(updated[0].message).toBe("updated");
  });

  it("rolls back a failed optimistic send and restores only an empty draft", () => {
    const optimistic = { ...message("local-1", "user", "retry me"), optimistic: true };
    const messages = [message("existing", "devin"), optimistic];

    expect(removeOptimisticMessage(messages, optimistic.event_id).map((item) => item.event_id)).toEqual(["existing"]);
    expect(restoreDraftAfterFailedSend("", optimistic.message)).toBe("retry me");
    expect(restoreDraftAfterFailedSend("new draft", optimistic.message)).toBe("new draft");
  });

  it("shows API errors and the conversation-changed recovery action", () => {
    const error = 'Capri API returned 409 Conflict: {"error":"changed","code":"conversation_changed"}';
    expect(isConversationChangedError(error)).toBe(true);
    const html = renderToStaticMarkup(
      <DevinChatContent
        settings={settings}
        messages={[]}
        error={error}
        conversationChanged
      />,
    );
    expect(html).toContain("Capri&#x27;s conversation changed — paste the new session ID in Settings &gt; Devin");
    expect(html).toContain("Settings &gt; Devin</button>");
    const ordinary = renderToStaticMarkup(<DevinChatContent settings={settings} messages={[]} error="API unavailable" />);
    expect(ordinary).toContain("API unavailable");
  });
});
