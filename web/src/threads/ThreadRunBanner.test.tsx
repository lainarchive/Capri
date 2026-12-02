import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { ThreadRunBanner } from "./ThreadRunBanner";

describe("main chat run banner", () => {
  it("shows resume and dismiss actions for an interrupted run", () => {
    const html = renderToStaticMarkup(
      <ThreadRunBanner
        run={{ started_at: 1, status: "interrupted", reason: "Capri closed", resumes: 0 }}
        onResume={vi.fn()}
        onDismiss={vi.fn()}
        testId="main-chat-run-banner"
      />,
    );
    expect(html).toContain('data-testid="main-chat-run-banner"');
    expect(html).toContain("Capri closed");
    expect(html).toContain("Resume");
    expect(html).toContain("Dismiss");
  });
});
