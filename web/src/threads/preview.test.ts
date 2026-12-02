import { describe, expect, it } from "vitest";
import { firstLoopbackUrl, previewableFile } from "./preview";

describe("thread preview helpers", () => {
  it("extracts the first supported loopback URL and normalizes a wildcard bind", () => {
    expect(firstLoopbackUrl("server at http://0.0.0.0:3000/ then http://localhost:4000")).toBe("http://localhost:3000/");
    expect(firstLoopbackUrl("ready at https://[::1]:5173/")).toBe("https://[::1]:5173/");
    expect(firstLoopbackUrl("http://example.com:3000")).toBeNull();
  });

  it("limits Preview actions to supported project-file types", () => {
    for (const path of ["index.html", "report.pdf", "image.webp", "notes.md", "app.ts"]) {
      expect(previewableFile(path)).toBe(true);
    }
    expect(previewableFile("archive.zip")).toBe(false);
  });
});
