import { describe, expect, it } from "vitest";
import type { Turn } from "../state/store";
import { changedFileCounts, changedFiles } from "./changedFiles";

describe("Codex changed files", () => {
  it("counts unique files using the latest per-file diff in the turn", () => {
    const turn = {
      id: "turn-1",
      steps: [
        {
          id: "write-1",
          name: "write_file",
          detail: "a.ts",
          startedAt: 0,
          diff: [{ path: "a.ts", added: 2, removed: 1, lines: ["+first"] }],
        },
        {
          id: "patch-1",
          name: "patch",
          detail: "b.ts",
          startedAt: 1,
          diff: [
            { path: "a.ts", added: 3, removed: 0, lines: ["+latest"] },
            { path: "b.ts", added: 1, removed: 2, lines: ["-old", "+new"] },
          ],
        },
      ],
    } as Turn;
    const files = changedFiles(turn);
    expect(changedFileCounts(files)).toEqual({ files: 2, added: 4, removed: 2 });
  });
});
