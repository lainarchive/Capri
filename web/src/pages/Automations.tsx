import { useEffect, useState, type FormEvent } from "react";
import type { Automation } from "../lib/protocol";
import { useStore } from "../state/store";
import { t } from "../i18n";
import { PageHead, errorLine } from "./kit";
import { RunOnce } from "./RunOnce";
import { watchOf } from "./watch";
import "./pages.css";

const when = (value: number | null) => value ? new Date(value).toLocaleString() : "—";

export function statusOf(automation: Automation): string {
  if (automation.paused || !automation.enabled) return t("auto.statusPaused");
  if (watchOf(automation)?.state === "not_readable" || automation.last_status === "error") return t("auto.statusFailed");
  return automation.last_status ?? t("auto.statusNever");
}

export function AutomationsPage() {
  const s = useStore();
  const [adding, setAdding] = useState(false);
  const [bot, setBot] = useState("");
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [schedule, setSchedule] = useState("daily 09:00");
  const [mode, setMode] = useState<"plan" | "build">("plan");
  const [goalCheck, setGoalCheck] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void s.loadAutomations();
    if (!bot && s.bots[0]) setBot(s.bots[0].name);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const add = async (event: FormEvent) => {
    event.preventDefault();
    if (!bot || !name.trim() || !prompt.trim()) return;
    setBusy("new");
    setError(null);
    try {
      await s.addAutomation({ bot, name: name.trim(), prompt: prompt.trim(), schedule: schedule.trim(), mode, goal_check: goalCheck.trim() || null });
      setName("");
      setPrompt("");
      setGoalCheck("");
      setAdding(false);
    } catch (reason) {
      setError(errorLine(reason, "Capri"));
    } finally {
      setBusy(null);
    }
  };

  const automations = (s.automations ?? []).filter((automation) => !s.ui.automationsBot || automation.bot === s.ui.automationsBot);

  const act = async (automation: Automation, action: "pause" | "resume" | "remove") => {
    setBusy(automation.id);
    setError(null);
    try {
      await s.automationDo(automation.bot, automation.id, action);
    } catch (reason) {
      setError(errorLine(reason, automation.name));
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="pg automation-page" data-testid="automations">
      <PageHead
        title={t("auto.title")}
        sub={t("auto.pageSub")}
        right={<button type="button" className="pg-btn pri" onClick={() => setAdding((value) => !value)} data-testid="auto-new">{adding ? t("page.cancel") : t("auto.add")}</button>}
      />
      <div className="pg-body">
        <div className="pg-scroll">
          {error && <p className="pg-err" role="alert" data-testid="automation-error">{error}</p>}
          {adding && (
            <form className="automation-form" onSubmit={(event) => void add(event)}>
              <label>{t("auto.name")}<input value={name} onChange={(event) => setName(event.target.value)} required /></label>
              <label>{t("auto.bot")}
                <select value={bot} onChange={(event) => setBot(event.target.value)}>
                  {s.bots.map((item) => <option key={item.name} value={item.name}>{item.display_name}</option>)}
                </select>
              </label>
              <label>{t("auto.schedule")}<input value={schedule} onChange={(event) => setSchedule(event.target.value)} placeholder={t("auto.schedulePlaceholder")} required /></label>
              <p className="apps-muted">{t("auto.scheduleHint")}</p>
              <label>{t("auto.mode")}
                <select value={mode} onChange={(event) => setMode(event.target.value as "plan" | "build")}>
                  <option value="plan">{t("auto.plan")}</option>
                  <option value="build">{t("auto.build")}</option>
                </select>
              </label>
              <label>{t("auto.prompt")}<textarea value={prompt} onChange={(event) => setPrompt(event.target.value)} rows={3} required /></label>
              <label>Check command<textarea value={goalCheck} onChange={(event) => setGoalCheck(event.target.value)} rows={2} /></label>
              <div className="pg-btns">
                <button type="button" className="pg-btn" onClick={() => setAdding(false)}>{t("page.cancel")}</button>
                <button type="submit" className="pg-btn pri" disabled={busy === "new"}>{busy === "new" ? t("auto.saving") : t("auto.save")}</button>
              </div>
            </form>
          )}
          {automations.length === 0 ? (
            <div className="pg-empty" data-testid="auto-empty">
              <b>{t("auto.empty")}</b>
              <span>{t("auto.emptyHint")}</span>
            </div>
          ) : (
            <div className="automation-list" data-testid="auto-list">
              {automations.map((automation) => {
                const owner = s.bots.find((item) => item.name === automation.bot);
                const running = busy === automation.id;
                return (
                  <article className="automation-row" key={automation.id} data-testid={`automation-${automation.id}`}>
                    <div className="automation-main">
                      <div className="automation-title">
                        <strong>{automation.name}</strong>
                        <span className={`automation-status${automation.enabled ? " on" : ""}`}>{automation.last_status ?? (automation.enabled ? t("auto.statusScheduled") : t("auto.statusPaused"))}</span>
                      </div>
                      <p>{automation.prompt}</p>
                      {automation.goal_check && <p className="automation-meta">Goal check: {automation.goal_check}</p>}
                      {automation.memory && <div className="automation-memory"><strong>Remember last run</strong><pre>{automation.memory}</pre><button type="button" className="pg-btn" onClick={() => void s.clearAutomationMemory(automation.id)}>Clear</button></div>}
                      {automation.last_error && <p className="automation-error" role="alert" data-testid={`automation-error-${automation.id}`}>{automation.last_error}</p>}
                      <div className="automation-meta">
                        <span>{owner?.display_name ?? automation.bot}</span>
                        <span>{automation.schedule}</span>
                        <span>{automation.mode === "plan" ? t("auto.plan") : t("auto.build")}</span>
                        <span>{t("auto.nextLabel", { when: when(automation.enabled ? automation.next_run : null) })}</span>
                      </div>
                    </div>
                    <div className="automation-actions">
                      <RunOnce label={t("auto.run")} onRun={() => void s.runAutomation(automation.id)} resetKey={automation.id} testId={`auto-run-${automation.id}`} />
                      <button type="button" className="pg-btn" disabled={running} onClick={() => void act(automation, automation.enabled ? "pause" : "resume")}>{automation.enabled ? t("auto.pause") : t("auto.resume")}</button>
                      <button type="button" className="pg-btn danger" disabled={running} onClick={() => void act(automation, "remove")}>{t("apps.remove")}</button>
                    </div>
                  </article>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
