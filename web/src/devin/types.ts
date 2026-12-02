export type DevinSettingsView = {
  org_id: string;
  bot_id: string;
  session_id: string;
  has_key: boolean;
};

export type DevinMessage = {
  created_at: number;
  event_id: string;
  message: string;
  source: "devin" | "user";
  origin?: string;
  user_id?: string | number;
  username?: string;
  optimistic?: boolean;
};

export type DevinMessagesResponse = {
  items: DevinMessage[];
  end_cursor: string | null;
};

export const DEVIN_SETTINGS_EVENT = "capri:devin-settings-updated";

export function isDevinConfigured(settings: DevinSettingsView): boolean {
  return settings.has_key && !!settings.org_id && !!settings.bot_id;
}
