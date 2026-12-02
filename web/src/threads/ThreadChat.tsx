// A thread of a bot in the main column: the bot's own header, timeline and composer, fed by the thread's chat
// (`fold:<bot>:<thread>`). Same Chat parts as the main chat; only where the words go differs.
import { useEffect, useState } from "react";
import { capriApi } from "../lib/capriApi";
import { selectAsks, useStore } from "../state/store";
import type { Bot } from "../lib/protocol";
import { Timeline } from "../chat/parts/Timeline";
import { Composer } from "../chat/parts/Composer";
import { LostTurnBlock } from "../chat/parts/LostTurnBlock";
import { promptsOf } from "../chat/parts/promptHistory";
import { ContextMeter } from "../chat/ContextMeter";
import { Avatar } from "../ui";
import { t } from "../i18n";
import { threadKey } from "./types";
import { parseCommands, type AgentCommand } from "../chat/parts/commands";
import { rowStatus } from "./ThreadTree";
import { StatusGlyph } from "./StatusGlyph";
import { TerminalToggle } from "../chat/parts/TerminalToggle";
import { slots } from "../features";
import { ThreadReview } from "./ThreadReview";
import { TeamShareToggle } from "../team/TeamShareToggle";

export function ThreadChat({ bot, thread, hideHeader = false }: { bot: Bot; thread: string; hideHeader?: boolean }) {
  const s = useStore();
  const key = threadKey(bot.name, thread);
  const chat = s.chats[key];
  const [commands, setCommands] = useState<{ bot: string; rows: AgentCommand[] } | null>(null);
  const [setupNotice, setSetupNotice] = useState<{ status: string; output: string } | null>(null);
  useEffect(() => {
    let active = true;
    void s.slashCommands(bot.name).then((rows) => {
      if (active) setCommands({ bot: bot.name, rows: parseCommands(rows) });
    });
    return () => {
      active = false;
    };
  }, [bot.name, s.slashCommands]);
  useEffect(() => {
    let active = true;
    let timer = 0;
    const poll = async () => {
      try {
        const data = await capriApi<{ setup_notice?: { status: string; output: string } | null }>("GET", `/api/threads/${encodeURIComponent(thread)}`);
        if (!active) return;
        const notice = data.setup_notice ?? null;
        setSetupNotice(notice);
        if (notice?.status === "Setup running") timer = window.setTimeout(poll, 1000);
      } catch {
        if (active) setSetupNotice(null);
      }
    };
    void poll();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [thread]);
  const row = (s.threads[bot.name] ?? []).find((r) => r.thread === thread);
  const title = row?.title || t("thread.untitled");
  const away = s.conn !== "open";
  // the thread's chat stands in for a bot in the timeline and composer (its key, the bot's own picture and model)
  const as: Bot = { ...bot, name: key, model: chat?.model || bot.model, running: !!chat?.turn };
  const botCommands = commands?.bot === bot.name ? commands.rows : undefined;
  const reviewMode = s.ui.look.reviewMode && !!s.ui.reviewMode[key];
  const Picker = slots.modelPicker;
  return (
    <>
      {!hideHeader && <header className="head th-head" data-testid="thread-header">
        <button type="button" className="who-btn" onClick={() => void s.openThread(bot.name, null)} title={bot.display_name} data-testid="thread-back">
          <Avatar bot={bot.name} size={26} />
          <span className="head-title th-head-bot">{bot.display_name}</span>
        </button>
        <span className="th-head-sep" aria-hidden="true">
          /
        </span>
        {row && <StatusGlyph status={rowStatus(s, bot.name, row)} />}
        <span className="head-title th-head-title" data-testid="thread-title" title={title}>
          {title}
        </span>
        {row?.cwd && s.ui.look.reviewMode && <div role="group" aria-label={t("review.mode")} className="thread-mode">
          <button type="button" aria-pressed={!reviewMode} onClick={() => s.setReviewMode(bot.name, thread, false)}>{t("review.chat")}</button>
          <button type="button" aria-pressed={reviewMode} onClick={() => s.setReviewMode(bot.name, thread, true)}>{t("review.review")}</button>
        </div>}
        <div className="head-right">
          {row && <TeamShareToggle threadId={thread} shared={!!row.shared} />}
          <ContextMeter bot={bot} compact />
          {s.ui.look.layout === "codex" && <TerminalToggle />}
        </div>
      </header>}
      <div className="pane" data-pane={key} data-testid="thread-chat" data-thread={thread}>
        {setupNotice && <div className="thread-setup-notice" role="status" data-testid="setup-notice">
          <strong>{setupNotice.status}</strong>
          {setupNotice.output && <pre>{setupNotice.output}</pre>}
        </div>}
        {row?.run && (row.run.status === "paused" || row.run.status === "interrupted") && (
          <div className="thread-run-banner" role="status" data-testid="thread-run-banner">
            <span>{t(row.run.status === "paused" ? "thread.runPaused" : "thread.runInterrupted", { reason: row.run.reason || "" })}</span>
            <button type="button" className="st-btn" onClick={() => void s.resumeThread(bot.name, thread)}>{t("thread.resume")}</button>
            <button type="button" className="st-btn" onClick={() => void s.dismissThreadRun(bot.name, thread)}>{t("thread.dismiss")}</button>
          </div>
        )}
        {reviewMode && row?.cwd ? <ThreadReview bot={bot.name} thread={thread} /> : <>
        <Timeline
          bot={as}
          face={<Avatar bot={bot.name} size={28} />}
          connectionNotice={false}
          emptyHint={
            !chat?.turn && (
              <div className="th-empty" data-testid="thread-empty">
                {t("thread.newHint", { name: bot.display_name })}
              </div>
            )
          }
        />
        <LostTurnBlock bot={bot.name} session={thread} name={bot.display_name} chat={chat} offline={bot.status === "offline"} />
        </>}
        <Composer
          key={key}
          bot={as}
          voice={bot}
          modelPicker={Picker ? <Picker bot={bot} chat={chat} session={thread} /> : undefined}
          threadAccess={{ bot: bot.name, thread }}
          showModes
          modeBot={bot.name}
          modeSession={thread}
          commands={botCommands}
          running={!!chat?.turn}
          asking={selectAsks(s).some((a) => a.bot === key)}
          history={promptsOf(chat?.items)}
          offline={bot.status === "offline" || away}
          offlineText={away ? t("chat.connecting") : undefined}
          onSend={(text) => void s.threadSend(bot.name, thread, text)}
          onSendFiles={(text, files) => s.threadSendWithFiles(bot.name, thread, text, files)}
          onCompare={(text, routes) => s.compareThreads({
            bot: bot.name,
            text,
            routes,
            from_thread: thread,
          })}
          onStop={() => void s.threadInterrupt(bot.name, thread)}
          // `./thread` here opens a sibling thread under the same bot, as it does in the bot's main chat
          onNewThread={bot.status === "offline" ? undefined : (first) => s.newThreadWith(bot.name, first)}
        />
      </div>
    </>
  );
}
