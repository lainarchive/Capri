import type { Bot } from "../lib/protocol";
import { ContextMeter } from "../chat/ContextMeter";
import { ThreadChat } from "./ThreadChat";
import { useStore } from "../state/store";
import { threadKey, type ThreadRow } from "./types";
import { t } from "../i18n";
import "./compareView.css";

export function CompareView({ bot, rows }: { bot: Bot; rows: ThreadRow[] }) {
  const s = useStore();
  const pair = rows.slice(0, 2);
  const running = pair.some((row) => !!s.chats[threadKey(bot.name, row.thread)]?.turn || row.running);
  return (
    <div className="compare-view" data-testid="compare-view">
      {pair.map((row) => {
        const chat = s.chats[threadKey(bot.name, row.thread)];
        const provider = chat?.provider || row.provider || bot.provider;
        const model = chat?.model || row.model || bot.model;
        return (
          <section className="compare-column" key={row.thread} data-testid="compare-column" data-thread={row.thread}>
            <header className="compare-column-head">
              <strong title={`${provider} · ${model}`}>{provider} · {model}</strong>
              <span className={`compare-running${chat?.turn || row.running ? " on" : ""}`}>
                {chat?.turn || row.running ? t("compare.running") : t("compare.ready")}
              </span>
              <ContextMeter bot={bot} compact session={row.thread} />
              <button
                type="button"
                disabled={running}
                onClick={() => void s.keepCompare(bot.name, row.thread)}
                data-testid={`compare-keep-${row.thread}`}
              >
                {t("compare.keep")}
              </button>
            </header>
            <ThreadChat bot={bot} thread={row.thread} hideHeader />
          </section>
        );
      })}
    </div>
  );
}
