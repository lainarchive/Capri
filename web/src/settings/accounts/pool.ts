import { t } from "../../i18n";
import { clock } from "../../sidebar/usageFormat";

export type PoolStatus = "ok" | "exhausted" | "dead" | "unknown";

export interface PoolCredential {
  n: number;
  label: string;
  auth_type: string;
  entry_id: string;
  priority: number;
  source: string;
  status: PoolStatus;
  reason?: string;
  retry_at_text?: string;
  retry_at?: number;
  current: boolean;
}

export interface PoolProvider {
  id: string;
  credentials: PoolCredential[];
}

export interface PoolRead {
  bot: string;
  provider: string;
  via_cpa: boolean;
  version: string;
  providers: PoolProvider[];
  free: { id: string; label: string }[];
  error?: string;
}

export function poolWaitWords(read: PoolRead | null | undefined, now: number): string | null {
  if (!read || read.via_cpa || read.error) return null;
  const creds = read.providers.find((p) => p.id === read.provider)?.credentials ?? [];
  if (creds.length === 0 || creds.some((c) => c.status === "ok")) return null;
  const spent = creds.filter((c) => c.status === "exhausted" && (c.retry_at !== undefined || c.retry_at_text));
  if (spent.length === 0) return null;
  const timed = spent.filter((c) => c.retry_at !== undefined).sort((a, b) => a.retry_at! - b.retry_at!);
  if (timed.length > 0) return timed[0].retry_at! <= now ? t("items.poolReady") : t("items.poolBackAt", { at: clock(timed[0].retry_at!, now) });
  return t("items.poolLeft", { left: spent[0].retry_at_text! });
}
