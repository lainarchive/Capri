import { describe, expect, it } from "vitest";
import { transparentPanelSrcdoc } from "./panelSrcdoc";

describe("plugin panel srcdoc", () => {
  it("makes the document root transparent without overriding panel body styling", () => {
    const srcdoc = transparentPanelSrcdoc(
      "<!doctype html><html><head><style>body{background:#111}</style></head><body>panel</body></html>",
    );
    expect(srcdoc).toContain(
      "<head><style>html{color-scheme:dark}html,body{background-color:transparent!important;background:transparent!important}</style><style>body{background:#111}</style></head>",
    );
  });

  it("adds a head with a transparent root style to documents without one", () => {
    expect(transparentPanelSrcdoc("<html><body>panel</body></html>")).toContain(
      "<html><head><style>html{color-scheme:dark}html,body{background-color:transparent!important;background:transparent!important}</style></head><body>panel</body></html>",
    );
  });
});
