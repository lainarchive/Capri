import { describe, expect, it } from "vitest";
import { t } from "../i18n";
import { createLine, refusalLine } from "./NewBot";

describe("the New agent card's refusals use Relay wording", () => {
  it("does not echo Hermes, OMH, or bot terminology from stable failure codes", () => {
    const lines = [
      createLine({ outcome: "failed", reason: "no_hermes", line: "Hermes is not on this computer." }, "x"),
      createLine({ outcome: "failed", reason: "exit", code: 2, line: "Hermes exited with code 2." }, "x"),
      createLine({ outcome: "unconfirmed", reason: "left", leftovers: ["profiles/x"], said: "", line: "omher could not confirm" }, "x"),
      createLine({ outcome: "unconfirmed", reason: "running", leftovers: [], said: "", line: "omher could not confirm" }, "x"),
      refusalLine({ code: "busy", message: "omher is still making another bot" }, "x"),
      refusalLine({ code: "exists", message: "A folder named x is already under Hermes' profiles." }, "x"),
    ];
    for (const line of lines) expect(line).not.toMatch(/hermes|omher|oh-my-hermes|\bbots?\b/i);
  });

  it("a bad_request refusal names the rule the name broke: reserved, omh-tui, or the name rule", () => {
    expect(refusalLine({ code: "bad_request", message: "root is a name Hermes keeps for itself." }, "root")).toBe(t("ab.nameReserved", { name: "root" }));
    expect(refusalLine({ code: "bad_request", message: "omh-tui is oh-my-hermes' own TUI profile." }, "omh-tui")).toBe(t("ab.nameOmh", { name: "omh-tui" }));
    expect(refusalLine({ code: "bad_request", message: "Use lowercase letters" }, "a b")).toBe(t("ab.nameRule"));
  });

  it("Hermes' own words and unknown errors pass through", () => {
    expect(createLine({ outcome: "failed", reason: "hermes", line: "Error: boom" }, "x")).toBe("Error: boom");
    expect(refusalLine({ code: "weird", message: "odd" }, "x")).toBe("odd");
    expect(createLine({ outcome: "unconfirmed", reason: "running", said: "why", line: "" }, "pr")).toContain("\nwhy");
  });
});
