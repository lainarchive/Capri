import { useState } from "react";
import { selectAsks, selectSidebarBots, useStore } from "../state/store";
import { Avatar, PlusIcon, GearIcon } from "../ui";
import { slots } from "../features";
import { threadKey } from "../threads/types";
import { CodexSidebar } from "./CodexSidebar";
import { t } from "../i18n";
import "./botRail.css";

export function selectRailBot(select: (bot: string) => void, bot: string) { select(bot); }

export function railNeedsCount(asks: string[], bot: string, threads: string[]) {
  const keys = new Set([bot, ...threads]);
  return asks.filter((key) => keys.has(key)).length;
}

export function BotRail() {
  const s = useStore();
  const [adding, setAdding] = useState(false);
  const bots = selectSidebarBots(s);
  const asks = selectAsks(s);
  const AddBot = slots.addBot;
  return (
    <div className="bot-rail-layout" data-testid="bot-rail">
      <nav className="bot-rail-icons" aria-label={t("nav.bots")}>
        <div className="bot-rail-lights" aria-hidden="true"><i /><i /><i /></div>
        {bots.map((bot) => {
          const threadKeys = (s.threads[bot.name] ?? []).map((row) => threadKey(bot.name, row.thread));
          const needsCount = railNeedsCount(asks.map((ask) => ask.bot), bot.name, threadKeys);
          return <button key={bot.name} type="button" className={s.selectedBot === bot.name ? "on" : ""} title={bot.display_name || bot.name} aria-label={bot.display_name || bot.name} aria-pressed={s.selectedBot === bot.name} onClick={() => selectRailBot((name) => void s.selectBot(name), bot.name)}>
            <Avatar bot={bot.name} size={34} />
            {s.chats[bot.name]?.turn || (s.threads[bot.name] ?? []).some((row) => row.running) ? <i className="running" role="img" aria-label={t("live.running")} /> : null}
            {needsCount > 0 && <span className="needs-count" role="img" aria-label={`${needsCount} ${t("mission.needsYou")}`}>{needsCount}</span>}
          </button>
        })}
        <div className="bot-rail-add">
          <button type="button" title={t("nav.addBot")} aria-label={t("nav.addBot")} onClick={() => setAdding(true)}><PlusIcon /></button>
          {adding && AddBot && <AddBot onClose={() => setAdding(false)} />}
        </div>
        <span className="bot-rail-spacer" />
        <button type="button" title={t("nav.settings")} aria-label={t("nav.settings")} onClick={() => s.openSettings()}><GearIcon /></button>
      </nav>
      <CodexSidebar rail />
    </div>
  );
}
