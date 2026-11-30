import type { Provider } from '@/api';

export function ago(ms: number) {
  const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (s < 60) return 'now';
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

export function seconds(ms: number) {
  return ms < 10000 ? `${(ms / 1000).toFixed(1)}s` : `${Math.round(ms / 1000)}s`;
}

export function folderName(dir: string | null) {
  if (!dir) return 'Scratch';
  return dir.replace(/\/+$/, '').split('/').pop() || dir;
}

export function initials(name: string) {
  const words = name.replace(/[^\p{L}\p{N} ]/gu, ' ').trim().split(/\s+/);
  return (words.length > 1 ? words[0][0] + words[1][0] : name.slice(0, 2)).toUpperCase();
}

export function providerName(providers: Provider[], id: string) {
  return providers.find((p) => p.id === id)?.name ?? 'Removed provider';
}
