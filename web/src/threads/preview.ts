import { threadKey } from "./types";

export const previewStorageKey = (bot: string, thread: string) => `capri.preview.${threadKey(bot, thread)}`;

export function savePreviewUrl(bot: string, thread: string, url: string): void {
  localStorage.setItem(previewStorageKey(bot, thread), url);
}

export function firstLoopbackUrl(text: string): string | null {
  const match = text.match(/https?:\/\/(localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\]):\d+\S*/);
  return match ? match[0].replace(/^(https?:\/\/)0\.0\.0\.0:/, "$1localhost:") : null;
}

export function previewableFile(path: string): boolean {
  return /\.(html?|pdf|png|jpe?g|gif|webp|svg|txt|md|json|css|js|ts)$/i.test(path);
}
