import { afterEach, describe, expect, it } from "vitest";
import { BACKGROUNDS, CUSTOM_BACKGROUND_KEY, backgroundImage, fitSize, isBackgroundId, readCustomBackground } from "./backgrounds";

const memory = new Map<string, string>();
Object.defineProperty(globalThis, "localStorage", {
  configurable: true,
  value: {
    getItem: (key: string) => memory.get(key) ?? null,
    setItem: (key: string, value: string) => memory.set(key, value),
    removeItem: (key: string) => memory.delete(key),
  },
});

describe("backgrounds", () => {
  afterEach(() => memory.clear());

  it("accepts built-in, default and custom ids only", () => {
    expect(BACKGROUNDS.length).toBeGreaterThanOrEqual(9);
    expect(new Set(BACKGROUNDS.map((background) => background.id)).size).toBe(BACKGROUNDS.length);
    for (const id of ["default", "custom", "glass", "daylight"]) expect(isBackgroundId(id)).toBe(true);
    for (const id of ["", "nope", 3, null]) expect(isBackgroundId(id)).toBe(false);
  });

  it("maps a choice to its image, the custom image, or none", () => {
    expect(backgroundImage("default", "data:x")).toBeNull();
    expect(backgroundImage("custom", null)).toBeNull();
    expect(backgroundImage("custom", "data:image/jpeg;base64,AA")).toBe("data:image/jpeg;base64,AA");
    expect(backgroundImage("glass", null)).toBe(BACKGROUNDS[0].image);
  });

  it("reads the imported image from storage", () => {
    expect(readCustomBackground()).toBeNull();
    localStorage.setItem(CUSTOM_BACKGROUND_KEY, "data:image/jpeg;base64,AA");
    expect(readCustomBackground()).toBe("data:image/jpeg;base64,AA");
  });

  it("shrinks large imports to fit and keeps small ones", () => {
    expect(fitSize(5120, 2880)).toEqual({ width: 2560, height: 1440 });
    expect(fitSize(1000, 4000)).toEqual({ width: 640, height: 2560 });
    expect(fitSize(800, 600)).toEqual({ width: 800, height: 600 });
  });
});
