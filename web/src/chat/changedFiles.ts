import type { DiffFile } from "../lib/protocol";
import type { Turn } from "../state/store";

export function changedFiles(turn: Turn): DiffFile[] {
  const files = new Map<string, DiffFile>();
  for (const step of turn.steps) for (const file of step.diff ?? []) files.set(file.path, file);
  return [...files.values()];
}

export function changedFileCounts(files: DiffFile[]) {
  return files.reduce(
    (counts, file) => ({
      files: counts.files + 1,
      added: counts.added + (file.added ?? 0),
      removed: counts.removed + (file.removed ?? 0),
    }),
    { files: 0, added: 0, removed: 0 },
  );
}
