import { useEffect, useState } from "react";
import { t } from "../i18n";
import type { Bot, ContextMeter as Meter } from "../lib/protocol";
import { useStore } from "../state/store";
import { threadKey } from "../threads/types";
import "./context-meter.css";

export function ContextMeter({ bot, compact = false }: { bot: Bot; compact?: boolean }) {
  const s = useStore();
  const session = s.ui.thread;
  const chat = s.chats[session ? threadKey(bot.name, session) : bot.name];
  const [meter, setMeter] = useState<Meter | null>(null);
  useEffect(() => {
    let current = true;
    void s.usage(bot.name, session ?? undefined).then(
      (result) => current && setMeter(result.context),
      () => current && setMeter(null),
    );
    return () => {
      current = false;
    };
  }, [bot.name, session, chat?.loaded, chat?.turn?.id, chat?.turn?.endedAt, chat?.lastTurn?.endedAt, chat?.messages.length, s.usage]);
  if (!meter) return null;
  const percent = meter.percent;
  const label = percent === null
    ? t("ctx.promptUnavailable", { tokens: meter.last_prompt_tokens.toLocaleString() })
    : t("ctx.prompt", {
      used: meter.last_prompt_tokens.toLocaleString(),
      total: meter.context_length?.toLocaleString() ?? "",
      percent,
    });
  return (
    <div className={`context-meter${compact ? " compact" : ""}`} title={label} aria-label={label} data-testid="context-meter">
      <svg className="context-meter-ring" viewBox="0 0 24 24" aria-hidden="true">
        <circle className="context-meter-track" cx="12" cy="12" r="9" />
        {percent !== null && <circle className="context-meter-value" cx="12" cy="12" r="9" strokeDasharray={`${percent} 100`} />}
      </svg>
      <span className="context-meter-text">
        {compact ? meter.last_prompt_tokens.toLocaleString() : (
          <>
            <span>{label}</span>
            <span>{t("ctx.totals", {
              input: meter.input_tokens.toLocaleString(),
              output: meter.output_tokens.toLocaleString(),
            })}</span>
          </>
        )}
      </span>
    </div>
  );
}
