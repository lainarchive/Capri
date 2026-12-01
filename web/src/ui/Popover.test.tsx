// @vitest-environment happy-dom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Popover } from "./Popover";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Popover", () => {
  it("flips above its anchor when there is not enough room below", () => {
    Object.defineProperty(window, "innerHeight", { configurable: true, value: 1000 });
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (this.classList.contains("ui-pop")) {
        return { x: 0, y: 0, top: 0, right: 320, bottom: 240, left: 0, width: 320, height: 240, toJSON: () => ({}) };
      }
      return { x: 0, y: 900, top: 900, right: 400, bottom: 940, left: 0, width: 400, height: 40, toJSON: () => ({}) };
    });
    render(<div><Popover open side="auto" onClose={() => {}}>Models</Popover></div>);
    expect(screen.getByRole("dialog").classList.contains("ui-pop-top")).toBe(true);
  });
});
