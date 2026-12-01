import { useEffect, useState } from "react";
import { t } from "../i18n";
import type { Bot, ContextMeter as Meter, ThreadCost } from "../lib/protocol";
import { useStore } from "../state/store";
import { threadKey } from "../threads/types";
import "./context-meter.css";

export function formatChatCost(cost: number | null): string {
  if (cost === null) return "—";
  return `$${cost.toFixed(cost > 0 && cost < 0.01 ? 4 : 2)}`;
}

export function formatModelUsage(row: ThreadCost["by_model"][number]): string {
  return `${t("ctx.totals", { input: row.input.toLocaleString(), output: row.output.toLocaleString() })} · ${formatChatCost(row.cost)}`;
}

export function ContextMeter({ bot, compact = false, session: requestedSession }: { bot: Bot; compact?: boolean; session?: string }) {
  const s = useStore();
  const session = requestedSession ?? s.ui.thread;
  const chat = s.chats[session ? threadKey(bot.name, session) : bot.name];
  const [usage, setUsage] = useState<{ context: Meter | null; cost: ThreadCost } | null>(null);
  useEffect(() => {
    let current = true;
    void s.usage(bot.name, session ?? undefined).then(
      (result) => current && setUsage(result),
      () => current && setUsage(null),
    );
    return () => {
      current = false;
    };
  }, [bot.name, session, chat?.loaded, chat?.turn?.id, chat?.turn?.endedAt, chat?.lastTurn?.endedAt, chat?.messages.length, s.usage]);
  const meter = usage?.context;
  if (!meter) return null;
  const percent = meter.percent;
  const label = percent === null
    ? t("ctx.promptUnavailable", { tokens: meter.last_prompt_tokens.toLocaleString() })
    : t("ctx.prompt", {
      used: meter.last_prompt_tokens.toLocaleString(),
      total: meter.context_length?.toLocaleString() ?? "",
      percent,
    });
  const cost = usage.cost;
  const costLabel = formatChatCost(cost.total);
  const costTitle = cost.total === null
    ? t("ctx.noPrice")
    : cost.unpriced_tokens
      ? t("ctx.partialPrice", { tokens: cost.unpriced_tokens.toLocaleString() })
      : t("ctx.cost");
  return (
    <div className={`context-meter${compact ? " compact" : ""}`} title={`${label}\n${costTitle}`} aria-label={`${label}; ${costTitle}`} data-testid="context-meter">
      <svg className="context-meter-ring" viewBox="0 0 24 24" aria-hidden="true">
        <circle className="context-meter-track" cx="12" cy="12" r="9" />
        {percent !== null && <circle className="context-meter-value" cx="12" cy="12" r="9" strokeDasharray={`${percent} 100`} />}
      </svg>
      <span className="context-meter-text">
        {compact ? (
          <>
            <span>{meter.last_prompt_tokens.toLocaleString()}</span>
            <span className="context-meter-cost" title={costTitle}>{costLabel}</span>
          </>
        ) : (
          <>
            <span>{label}</span>
            <span>{t("ctx.totals", {
              input: meter.input_tokens.toLocaleString(),
              output: meter.output_tokens.toLocaleString(),
            })}</span>
            <section className="context-meter-usage" data-testid="usage-costs">
              <b>{t("ctx.cost")}</b>
              {cost.by_model.map((row) => (
                <div key={`${row.provider}:${row.model}`} title={row.cost === null ? t("ctx.noPrice") : undefined}>
                  <span>{row.provider} · {row.model}</span>
                  <span>{formatModelUsage(row)}</span>
                </div>
              ))}
              {!cost.by_model.length && <div>{formatChatCost(cost.total)}</div>}
            </section>
          </>
        )}
      </span>
    </div>
  );
}
