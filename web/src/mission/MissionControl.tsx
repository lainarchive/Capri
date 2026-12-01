import { useMemo, useState } from "react";
import { useStore, selectAsks } from "../state/store";
import { rowStatus } from "../threads/ThreadTree";
import { ContextMeter } from "../chat/ContextMeter";
import { Avatar } from "../ui";
import { t } from "../i18n";
import { threadKey } from "../threads/types";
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

export function MissionControl() {
  const s = useStore();
  const [filter, setFilter] = useState<"live" | "all">("live");
  const asks = selectAsks(s);
  const rows = useMemo(() => missionThreads(s.bots, s.threads, filter, (bot, thread) =>
    asks.some((ask) => ask.bot === threadKey(bot, thread))), [s.bots, s.threads, asks, filter]);
  return (
    <section className="mission" data-testid="mission-control">
      <header><div><h1>{t("mission.title")}</h1><p>{t("mission.subtitle")}</p></div>
        <div role="group" aria-label={t("mission.filter")}>
          <button type="button" aria-pressed={filter === "live"} onClick={() => setFilter("live")}>{t("mission.live")}</button>
          <button type="button" aria-pressed={filter === "all"} onClick={() => setFilter("all")}>{t("mission.all")}</button>
        </div>
      </header>
      <div className="mission-grid">
        {rows.map(({ bot, row }) => {
          const chat = s.chats[`fold:${bot.name}:${row.thread}`];
          const status = rowStatus(s, bot.name, row);
          const line = chat?.turn ? chat.turn.status : [...(chat?.messages ?? [])].reverse().find((message) => message.role === "assistant")?.text || row.preview;
          const ask = asks.find((item) => item.bot === threadKey(bot.name, row.thread));
          return <article className="mission-card" key={`${bot.name}:${row.thread}`} data-testid="mission-card">
            <button className="mission-open" type="button" onClick={() => void openMissionThread(s.openThread, bot.name, row.thread)}>
              <div className="mission-title"><Avatar bot={bot.name} size={24} /><b>{row.title}</b><span className={`mission-dot ${status}`} /></div>
              <div className="mission-meta">{bot.display_name || bot.name}{row.cwd ? ` · ${basename(row.cwd)}` : ""} · {row.model || bot.model}</div>
              <p>{line || t("mission.empty")}</p>
              <ContextMeter bot={bot} compact session={row.thread} />
            </button>
            {ask && <button type="button" onClick={() => void s.jumpToAsk(ask.bot, ask.item.id)}>{t("mission.needsYou")}</button>}
          </article>;
        })}
      </div>
    </section>
  );
}
