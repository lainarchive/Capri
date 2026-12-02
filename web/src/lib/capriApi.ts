import { invoke } from "@tauri-apps/api/core";

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function capriApi<T>(method: string, path: string, body?: unknown): Promise<T> {
  if (inTauri()) {
    return invoke<T>("capri_api", { method, path, ...(body === undefined ? {} : { body }) });
  }

  const response = await fetch(path, {
    method,
    headers: { "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
    credentials: "same-origin",
  });
  const text = await response.text();
  let result: unknown;
  if (text.trim()) {
    try {
      result = JSON.parse(text);
    } catch {
      if (response.ok) throw new Error("Capri API returned invalid JSON.");
    }
  }
  if (!response.ok) {
    const message = result && typeof result === "object" && "error" in result
      && typeof result.error === "string"
      ? result.error
      : `Capri API returned ${response.status} ${response.statusText}`;
    throw new Error(message);
  }
  return result as T;
}
