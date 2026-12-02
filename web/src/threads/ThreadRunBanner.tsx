import { t } from "../i18n";
import type { ThreadRow } from "./types";

export function ThreadRunBanner({
  run,
  onResume,
  onDismiss,
  testId,
}: {
  run: NonNullable<ThreadRow["run"]>;
  onResume: () => void;
  onDismiss: () => void;
  testId: string;
}) {
  if (run.status !== "paused" && run.status !== "interrupted") return null;
  return (
    <div className="thread-run-banner" role="status" data-testid={testId}>
      <span>{t(run.status === "paused" ? "thread.runPaused" : "thread.runInterrupted", { reason: run.reason || "" })}</span>
      <button type="button" className="st-btn" onClick={onResume}>{t("thread.resume")}</button>
      <button type="button" className="st-btn" onClick={onDismiss}>{t("thread.dismiss")}</button>
    </div>
  );
}
