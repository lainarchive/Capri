export const TEAM_SETTINGS_EVENT = "capri-team-settings-updated";

export interface TeamSettingsView {
  server_url: string;
  display_name: string;
  has_token: boolean;
  shared_count: number;
  unshared: number;
}

export interface TeamMessage {
  id: string;
  role: "user" | "assistant" | "teammate";
  author: string;
  content: string;
  created_at: number;
}

export interface TeamThread {
  id: string;
  title: string;
  owner: string;
  updated_at: number;
  messages: TeamMessage[];
}

export interface TeamThreadSummary {
  id: string;
  title: string;
  owner: string;
  updated_at: number;
  message_count: number;
}

export function configuredTeam(settings: TeamSettingsView): boolean {
  return !!settings.server_url && settings.has_token;
}
