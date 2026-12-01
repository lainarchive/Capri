import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';

interface RelayDesktopWindowControls {
  close: () => Promise<void>;
  minimize: () => Promise<void>;
  toggleMaximize: () => Promise<void>;
}

declare global {
  interface Window {
    __TAURI__?: {
      window?: {
        getCurrentWindow?: () => RelayDesktopWindowControls;
      };
    };
  }
}

export const isMac = /Mac/.test(navigator.platform);

export function cn(...inputs: ClassValue[]) { return twMerge(clsx(inputs)); }

export function getDesktopWindow(): RelayDesktopWindowControls | null {
  return window.__TAURI__?.window?.getCurrentWindow?.() ?? null;
}
