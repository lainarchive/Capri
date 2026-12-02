import { useEffect, useState } from "react";
import "./chat.css";
import { selectAsks, useStore } from "../state/store";
import { parseCommands, type AgentCommand } from "./parts/commands";
import { Header } from "./parts/Header";
import { Timeline } from "./parts/Timeline";
import { Composer } from "./parts/Composer";
import { promptsOf } from "./parts/promptHistory";
import { LostTurnBlock } from "./parts/LostTurnBlock";
import { t } from "../i18n";
import { ThreadChat } from "../threads/ThreadChat";
import { ThreadRunBanner } from "../threads/ThreadRunBanner";
import { ThreadGoalBanner } from "../threads/ThreadGoalBanner";
import { CompareView } from "../threads/CompareView";
import { slots } from "../features";

/** The selected bot's one main chat: header, timeline, composer. */
export function Chat() {
  const s = useStore();
  const bot = s.bots.find((b) => b.name === s.selectedBot) ?? null;
  const [commands, setCommands] = useState<{ bot: string; rows: AgentCommand[] } | null>(null);
  useEffect(() => {
    if (!bot) return;
    let active = true;
    void s.slashCommands(bot.name).then((rows) => {
      if (active) setCommands({ bot: bot.name, rows: parseCommands(rows) });
    });
    return () => {
      active = false;
    };
  }, [bot?.name, s.slashCommands]);
  if (!bot) {
    // no bot at all: one line that says Hermes has none yet and where to connect one (the + menu), no command
    const none = s.conn === "open" && s.bots.length === 0;
    return (
      <div className="chat-empty" data-testid="chat-empty">
        {none ? (
          <span>{t("chat.noBotsHint")}</span>
        ) : s.conn === "open" ? (
          t("chat.pick")
        ) : (
          t("chat.connecting")
        )}
      </div>
    );
  }
  // a thread of this bot (sidebar tree): the same parts, fed by the thread's chat
  if (s.ui.thread) {
    const rows = s.threads[bot.name] ?? [];
    const selected = rows.find((row) => row.thread === s.ui.thread);
    const comparison = selected?.compare_group
      ? rows.filter((row) => row.compare_group === selected.compare_group)
      : [];
    if (comparison.length === 2) return <CompareView bot={bot} rows={comparison} />;
    return <ThreadChat bot={bot} thread={s.ui.thread} />;
  }
  const chat = s.chats[bot.name];
  const Picker = slots.modelPicker;
  const asking = selectAsks(s).some((a) => a.bot === bot.name);
  const botCommands = commands?.bot === bot.name ? commands.rows : undefined;
  // the bridge is away (it reconnects by itself): the composer says so and waits, like a bot that is offline
  const away = s.conn !== "open";
  return (
    <>
      <Header bot={bot} chat={chat} />
      <div className="pane" data-pane={bot.name}>
        {chat?.run && chat.sessionId && <ThreadRunBanner
          run={chat.run}
          onResume={() => void s.resumeThread(bot.name, chat.sessionId!)}
          onDismiss={() => void s.dismissThreadRun(bot.name, chat.sessionId!)}
          testId="main-chat-run-banner"
        />}
        {chat?.goal && chat.sessionId && <ThreadGoalBanner goal={chat.goal} onStop={() => void s.clearThreadGoal(bot.name, chat.sessionId!)} />}
        <Timeline bot={bot} />
        {/* Hermes lost a turn of this chat when it stopped mid-turn: the chat is paused until the person discards it */}
        <LostTurnBlock bot={bot.name} name={bot.display_name} chat={chat} offline={bot.status === "offline"} />
        <Composer
          key={bot.name}
          bot={bot}
          voice={bot}
          modelPicker={Picker ? <Picker bot={bot} chat={chat} /> : undefined}
          threadAccess={chat?.sessionId ? { bot: bot.name, thread: chat.sessionId } : undefined}
          commands={botCommands}
          skills
          plugins
          running={!!chat?.turn}
          asking={asking}
          offline={bot.status === "offline" || away}
          offlineText={away ? t("chat.connecting") : undefined}
          history={promptsOf(chat?.items)}
          onSend={(text) => void s.send(text)}
          onSendFiles={(text, files) => s.sendWithFiles(text, files)}
          onCompare={(text, routes) => s.compareThreads({ bot: bot.name, text, routes })}
          onStop={() => void s.interrupt()}
          onNewThread={bot.status === "offline" ? undefined : (first) => s.newThreadWith(bot.name, first)}
        />
      </div>
    </>
  );
}
