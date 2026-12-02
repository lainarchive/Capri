import { describe, expect, it } from "vitest";
import { decodePreviewText } from "./PreviewTab";

describe("text preview decoding", () => {
  it("rejects invalid UTF-8 instead of enabling editing", () => {
    expect(decodePreviewText(new Uint8Array([65, 66]))).toBe("AB");
    expect(decodePreviewText(new Uint8Array([0xc3, 0x28]))).toBeNull();
  });
});
