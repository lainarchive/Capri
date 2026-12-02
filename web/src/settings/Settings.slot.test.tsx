import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AppPagesNav } from "./Settings.slot";

describe("Settings navigation", () => {
  it("renders the Team entry", () => {
    const html = renderToStaticMarkup(<AppPagesNav current="team" onPick={() => {}} />);
    expect(html).toContain('data-testid="settings-nav-team"');
    expect(html).toContain(">Team</button>");
  });
});
