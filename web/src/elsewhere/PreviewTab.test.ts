import { describe, expect, it } from "vitest";
import { previewSandbox } from "./PreviewTab";

describe("preview sandbox", () => {
  it("keeps project HTML sandboxed without making loopback dev servers opaque", () => {
    expect(previewSandbox(true, "text/html")).toBe("allow-scripts");
    expect(previewSandbox(false, "text/html")).toBeUndefined();
    const loopback = previewSandbox(false, "text/html", "http://localhost:5175");
    expect(loopback).toBe("allow-scripts allow-same-origin allow-forms allow-popups allow-modals");
    expect(loopback).not.toContain("allow-top-navigation");
  });
});
