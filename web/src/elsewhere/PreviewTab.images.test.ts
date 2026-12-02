import { describe, expect, it } from "vitest";
import { isPreviewImage } from "./PreviewTab";

describe("image previews", () => {
  it("renders supported image MIME types without an iframe", () => {
    for (const type of ["image/png", "image/jpeg", "image/gif", "image/webp", "image/svg+xml"]) {
      expect(isPreviewImage(type)).toBe(true);
    }
    expect(isPreviewImage("application/pdf")).toBe(false);
    expect(isPreviewImage("text/html")).toBe(false);
  });
});
