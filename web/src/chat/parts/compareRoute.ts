import type { Bot } from "../../lib/protocol";

type RouteChat = { provider?: string; model?: string };
type ModelOptions = { current: { provider: string; model: string } } | undefined;

export function compareRouteFor(
  chatKey: string,
  chats: Record<string, RouteChat | undefined>,
  models: ModelOptions,
  bot: Pick<Bot, "provider" | "model">,
) {
  return {
    provider: chats[chatKey]?.provider || models?.current.provider || bot.provider,
    model: chats[chatKey]?.model || models?.current.model || bot.model,
  };
}
