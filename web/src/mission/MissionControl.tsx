import { useEffect, useMemo, useState } from "react";
import { useStore, selectAsks } from "../state/store";
import { rowStatus } from "../threads/ThreadTree";
import { formatChatCost } from "../chat/ContextMeter";
import { Avatar } from "../ui";
import { t } from "../i18n";
import { threadKey } from "../threads/types";
import { Seg } from "../chat/model/Seg";
import type { ThreadCost, ContextMeter as Context } from "../lib/protocol";
import type { ThreadStatus } from "../threads/status";
import "./mission.css";

const basename = (path: string) => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
export function isLiveThread(row: { running?: boolean; last?: number }, needs: boolean, now = Date.now()) {
  return !!row.running || needs || now - (row.last ?? 0) * 1000 < 24 * 60 * 60 * 1000;
}

export function missionThreads(
  bots: ReturnType<typeof useStore>["bots"],
  threads: ReturnType<typeof useStore>["threads"],
  filter: "live" | "all",
  needs: (bot: string, thread: string) => boolean,
  now = Date.now(),
) {
  return bots.flatMap((bot) => (threads[bot.name] ?? [])
    .filter((row) => filter === "all" || isLiveThread(row, needs(bot.name, row.thread), now))
    .map((row) => ({ bot, row })));
}

export function openMissionThread(open: (bot: string, thread: string) => unknown, bot: string, thread: string) {
  return open(bot, thread);
}

export function missionStatus(status: ThreadStatus) {
  if (status === "running") return { label: t("mission.running"), className: "running" };
  if (status === "needs_you") return { label: t("mission.needsYou"), className: "needs-you" };
  if (status === "failed") return { label: t("mission.error"), className: "error" };
  return { label: t("mission.idle"), className: "idle" };
}

export function missionTokenLabel(tokens: number): string {
  return tokens >= 1000 ? `${(tokens / 1000).toFixed(1)}k` : tokens.toLocaleString();
}

function MissionUsage({ bot, thread }: { bot: string; thread: string }) {
  const s = useStore();
  const [usage, setUsage] = useState<{ context: Context | null; cost: ThreadCost } | null>(null);
  useEffect(() => {
    let active = true;
    void s.usage(bot, thread).then((result) => active && setUsage(result), () => active && setUsage(null));
    return () => { active = false; };
  }, [bot, thread, s.usage]);
  if (!usage) return null;
  const tokens = usage.context?.last_prompt_tokens ?? usage.cost.by_model.reduce((sum, row) => sum + row.input + row.output, 0);
  const costTitle = usage.cost.total === null ? t("ctx.noPrice") : usage.cost.unpriced_tokens ? t("ctx.partialPrice", { tokens: usage.cost.unpriced_tokens.toLocaleString() }) : t("ctx.cost");
  return <div className="mission-usage">
    <span>{t("mission.tokens", { tokens: missionTokenLabel(tokens) })}</span>
    <span aria-hidden>·</span>
    <span title={costTitle}>{formatChatCost(usage.cost.total)}</span>
  </div>;
}

export function MissionControl() {
  const s = useStore();
  const [filter, setFilter] = useState<"live" | "all">("live");
  const asks = selectAsks(s);
  const rows = useMemo(() => missionThreads(s.bots, s.threads, filter, (bot, thread) =>
    asks.some((ask) => ask.bot === threadKey(bot, thread))), [s.bots, s.threads, asks, filter]);
  return (
    <section className="mission" data-testid="mission-control">
      <header><div><h1>{t("mission.title")}</h1><p>{t("mission.subtitle")}</p></div>
        <Seg small label={t("mission.filter")} value={filter} options={[
          { value: "live", label: t("mission.live") },
          { value: "all", label: t("mission.all") },
        ]} onChange={(value) => setFilter(value as "live" | "all")} testId="mission-filter" />
      </header>
      <div className="mission-grid">
        {rows.map(({ bot, row }) => {
          const chat = s.chats[`fold:${bot.name}:${row.thread}`];
          const status = rowStatus(s, bot.name, row);
          const line = chat?.turn ? chat.turn.status : [...(chat?.messages ?? [])].reverse().find((message) => message.role === "assistant")?.text || row.preview;
          const ask = asks.find((item) => item.bot === threadKey(bot.name, row.thread));
          const badge = missionStatus(status);
          return <article className="mission-card" key={`${bot.name}:${row.thread}`} data-testid="mission-card">
            <button className="mission-open" type="button" onClick={() => void openMissionThread(s.openThread, bot.name, row.thread)}>
              <div className="mission-title"><Avatar bot={bot.name} size={24} /><b>{row.title}</b><span className={`mission-status ${badge.className}`}>{badge.label}</span></div>
              <div className="mission-meta">{bot.display_name || bot.name}{row.cwd ? ` · ${basename(row.cwd)}` : ""} · {row.model || bot.model}</div>
              <p>{line || t("mission.empty")}</p>
              <MissionUsage bot={bot.name} thread={row.thread} />
            </button>
            {ask && <button type="button" onClick={() => void s.jumpToAsk(ask.bot, ask.item.id)}>{t("mission.needsYou")}</button>}
          </article>;
        })}
      </div>
    </section>
  );
}
