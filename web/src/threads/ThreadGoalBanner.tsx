import type { ThreadGoal } from "../lib/protocol";

export function ThreadGoalBanner({ goal, onStop }: { goal: ThreadGoal; onStop: () => void }) {
  return (
    <section className="thread-goal-banner" data-testid="goal-banner">
      <div>
        <strong>{goal.objective}</strong>
        <span>turn {goal.turns}/{goal.max_turns}</span>
        <span className={`thread-goal-status status-${goal.status}`}>{goal.status}</span>
      </div>
      {goal.last_check && <details><summary>Last check</summary><pre>{goal.last_check}</pre></details>}
      {goal.status === "active" && <button type="button" onClick={onStop}>Stop goal</button>}
    </section>
  );
}
