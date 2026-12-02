import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { TypecheckCard } from "./Timeline";

describe("typecheck card", () => {
  it("shows filtered diagnostics and the collapsed output", () => {
    const html = renderToStaticMarkup(
      <TypecheckCard
        item={{
          kind: "typecheck",
          id: "check-1",
          ts: 1,
          command: "npx tsc --noEmit",
          count: 2,
          lines: ["src/main.ts(2,4): error TS1000"],
        }}
      />,
    );
    expect(html).toContain("Typecheck: 2 problems");
    expect(html).toContain("src/main.ts(2,4): error TS1000");
    expect(html).toContain("<details>");
  });

  it("labels a passing check clean", () => {
    const html = renderToStaticMarkup(
      <TypecheckCard
        item={{ kind: "typecheck", id: "check-2", ts: 1, command: "cargo check", count: 0, lines: [] }}
      />,
    );
    expect(html).toContain("Typecheck clean ✓");
  });

  it("labels a check skipped for low autonomy", () => {
    const html = renderToStaticMarkup(
      <TypecheckCard
        item={{ kind: "typecheck", id: "check-3", ts: 1, command: "cargo check", count: 0, lines: [], skipped: true }}
      />,
    );
    expect(html).toContain("Check skipped: needs Medium or High autonomy");
  });

  it("shows unscoped command failures instead of a clean result", () => {
    const html = renderToStaticMarkup(
      <TypecheckCard
        item={{
          kind: "typecheck",
          id: "check-4",
          ts: 1,
          command: "cargo check",
          count: 0,
          lines: ["could not compile"],
          failed: true,
        }}
      />,
    );
    expect(html).toContain("Check failed (not in files you changed)");
    expect(html).toContain("could not compile");
  });
});
