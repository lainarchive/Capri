import { describe, expect, it } from "vitest";
import { mediaBlob } from "./Media";

describe("media blobs", () => {
  it("decodes base64 bytes directly into the requested MIME type", async () => {
    const blob = mediaBlob("AAH/", "image/png");
    expect(blob.type).toBe("image/png");
    expect([...new Uint8Array(await blob.arrayBuffer())]).toEqual([0, 1, 255]);
  });
});
