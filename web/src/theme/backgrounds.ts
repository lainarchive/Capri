// Wallpapers behind the Tahoe Glass window, plus one image the person imports (kept in localStorage on this computer).
import type { Key } from "../i18n";
import glass from "../assets/backgrounds/glass.webp";
import glassThumb from "../assets/backgrounds/glass-thumb.webp";
import capri from "../assets/backgrounds/capri.webp";
import capriThumb from "../assets/backgrounds/capri-thumb.webp";
import rain from "../assets/backgrounds/rain.webp";
import rainThumb from "../assets/backgrounds/rain-thumb.webp";
import aurora from "../assets/backgrounds/aurora.webp";
import auroraThumb from "../assets/backgrounds/aurora-thumb.webp";
import orbs from "../assets/backgrounds/orbs.webp";
import orbsThumb from "../assets/backgrounds/orbs-thumb.webp";
import shards from "../assets/backgrounds/shards.webp";
import shardsThumb from "../assets/backgrounds/shards-thumb.webp";
import skyline from "../assets/backgrounds/skyline.webp";
import skylineThumb from "../assets/backgrounds/skyline-thumb.webp";
import nebula from "../assets/backgrounds/nebula.webp";
import nebulaThumb from "../assets/backgrounds/nebula-thumb.webp";
import daylight from "../assets/backgrounds/daylight.webp";
import daylightThumb from "../assets/backgrounds/daylight-thumb.webp";

export interface Background {
  id: string;
  name: Key;
  image: string;
  thumb: string;
}

export const BACKGROUNDS: Background[] = [
  { id: "glass", name: "look.bgGlass", image: glass, thumb: glassThumb },
  { id: "aurora", name: "look.bgAurora", image: aurora, thumb: auroraThumb },
  { id: "orbs", name: "look.bgOrbs", image: orbs, thumb: orbsThumb },
  { id: "shards", name: "look.bgShards", image: shards, thumb: shardsThumb },
  { id: "nebula", name: "look.bgNebula", image: nebula, thumb: nebulaThumb },
  { id: "rain", name: "look.bgRain", image: rain, thumb: rainThumb },
  { id: "skyline", name: "look.bgSkyline", image: skyline, thumb: skylineThumb },
  { id: "capri", name: "look.bgCapri", image: capri, thumb: capriThumb },
  { id: "daylight", name: "look.bgDaylight", image: daylight, thumb: daylightThumb },
];

export const CUSTOM_BACKGROUND_KEY = "capri.background.custom";
export const BACKGROUND_EVENT = "capri-background";
const CUSTOM_MAX_SIDE = 2560;

export function isBackgroundId(id: unknown): id is string {
  return id === "default" || id === "custom" || BACKGROUNDS.some((background) => background.id === id);
}

export function readCustomBackground(): string | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage.getItem(CUSTOM_BACKGROUND_KEY);
  } catch {
    return null;
  }
}

/** The image URL for a background choice, or null for the built-in gradient. */
export function backgroundImage(id: string, custom: string | null): string | null {
  if (id === "custom") return custom;
  return BACKGROUNDS.find((background) => background.id === id)?.image ?? null;
}

/** Largest size that fits CUSTOM_MAX_SIDE on both sides, keeping the aspect ratio. */
export function fitSize(width: number, height: number, max = CUSTOM_MAX_SIDE): { width: number; height: number } {
  const scale = Math.min(1, max / Math.max(width, height));
  return { width: Math.round(width * scale), height: Math.round(height * scale) };
}

/** Shrinks an imported image to a JPEG data URL and saves it; false when the image can't be read or stored. */
export async function importBackground(file: File): Promise<boolean> {
  try {
    const bitmap = await createImageBitmap(file);
    const size = fitSize(bitmap.width, bitmap.height);
    const canvas = document.createElement("canvas");
    canvas.width = size.width;
    canvas.height = size.height;
    canvas.getContext("2d")?.drawImage(bitmap, 0, 0, size.width, size.height);
    bitmap.close();
    localStorage.setItem(CUSTOM_BACKGROUND_KEY, canvas.toDataURL("image/jpeg", 0.86));
    window.dispatchEvent(new Event(BACKGROUND_EVENT));
    return true;
  } catch {
    return false;
  }
}
