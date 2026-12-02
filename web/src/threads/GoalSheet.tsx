import { useEffect, useState } from "react";
import { capriApi } from "../lib/capriApi";

export function goalScriptsProjectPath(thread: {
  project_dir?: string | null;
  worktree?: { repo: string } | null;
}): string | undefined {
  return thread.worktree?.repo ?? thread.project_dir ?? undefined;
}

export function GoalSheet({
  thread,
  objective: initialObjective,
  onCancel,
  onStart,
}: {
  thread: string;
  objective: string;
  onCancel: () => void;
  onStart: (objective: string, check: string | null, maxTurns: number) => Promise<void>;
}) {
  const [objective, setObjective] = useState(initialObjective);
  const [check, setCheck] = useState("");
  const [maxTurns, setMaxTurns] = useState(20);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let active = true;
    void (async () => {
      try {
        const data = await capriApi<{
          project_dir?: string | null;
          worktree?: { repo: string } | null;
        }>("GET", `/api/threads/${encodeURIComponent(thread)}`);
        const project = goalScriptsProjectPath(data);
        if (!project) return;
        const scripts = await capriApi<{ check?: string | null; run?: string | null }>(
          "GET",
          `/api/projects/scripts?project=${encodeURIComponent(project)}`,
        );
        if (active) setCheck(scripts.check || scripts.run || "");
      } catch {
        if (active) setCheck("");
      }
    })();
    return () => { active = false; };
  }, [thread]);

  return (
    <div className="compare-picker-backdrop" role="presentation" onMouseDown={(event) => event.target === event.currentTarget && onCancel()}>
      <section className="compare-picker goal-sheet" role="dialog" aria-modal="true" aria-labelledby="goal-sheet-title" data-testid="goal-sheet">
        <h2 id="goal-sheet-title">Goal mode</h2>
        <label><span>Objective</span><textarea autoFocus value={objective} onChange={(event) => setObjective(event.target.value)} /></label>
        <label><span>Check command (optional)</span><input value={check} onChange={(event) => setCheck(event.target.value)} /></label>
        <label><span>Maximum turns</span><input type="number" min={1} max={100} value={maxTurns} onChange={(event) => setMaxTurns(Number(event.target.value))} /></label>
        {error && <div role="alert" className="msg-err">{error}</div>}
        <div className="goal-sheet-actions">
          <button type="button" onClick={onCancel}>Cancel</button>
          <button
            type="button"
            className="primary"
            disabled={saving || !objective.trim() || !Number.isFinite(maxTurns) || maxTurns < 1}
            onClick={() => {
              setSaving(true);
              setError("");
              void onStart(objective.trim(), check.trim() || null, Math.min(100, Math.floor(maxTurns)))
                .catch((reason) => setError(reason instanceof Error ? reason.message : String(reason)))
                .finally(() => setSaving(false));
            }}
          >
            Start
          </button>
        </div>
      </section>
    </div>
  );
}
