import { useEffect } from "react";
import type { Bot } from "../lib/protocol";
import { ContextMeter } from "../chat/ContextMeter";
import { ThreadChat } from "./ThreadChat";
import { getStore, useStore, type Store } from "../state/store";
import { threadKey, type ThreadRow } from "./types";
import { compareRouteLabel } from "./compareLabels";
import { t } from "../i18n";
import "./compareView.css";

export function ensureCompareThreads(store: Store, bot: string, threads: string[]): Promise<void> {
  const pending = threads.filter((thread) => {
    const chat = store.getState().chats[threadKey(bot, thread)];
    return !chat?.loaded || !!chat.openError;
  });
  return Promise.all(pending.map((thread) => store.actions.ensureThreadLoaded(bot, thread))).then(() => {});
}

function ComparePairLoader({ bot, pairKey }: { bot: string; pairKey: string }) {
  useEffect(() => {
    const threads = pairKey ? pairKey.split("\u0000") : [];
    void ensureCompareThreads(getStore(), bot, threads);
  }, [bot, pairKey]);
  return null;
}

export function CompareView({ bot, rows }: { bot: Bot; rows: ThreadRow[] }) {
  const s = useStore();
  const pair = rows.slice(0, 2);
  const pairKey = pair.map((row) => row.thread).join("\u0000");
  const providers = s.models[bot.name]?.providers ?? [];
  const running = pair.some((row) => !!s.chats[threadKey(bot.name, row.thread)]?.turn || row.running);
  return (
    <div className="compare-view" data-testid="compare-view">
      {pair.map((row) => {
        const chat = s.chats[threadKey(bot.name, row.thread)];
        const provider = chat?.provider || row.provider || bot.provider;
        const model = chat?.model || row.model || bot.model;
        const label = compareRouteLabel({ provider, model }, providers);
        return (
          <section className="compare-column" key={row.thread} data-testid="compare-column" data-thread={row.thread}>
            <header className="compare-column-head">
              <strong title={label}>{label}</strong>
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
      <ComparePairLoader bot={bot.name} pairKey={pairKey} />
    </div>
  );
}
