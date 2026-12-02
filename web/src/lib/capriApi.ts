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
    const status = `${response.status}${response.statusText ? ` ${response.statusText}` : ""}`;
    throw new Error(`Capri API returned ${status}: ${text}`);
  }
  return result as T;
}

export async function capriApiRaw(path: string): Promise<{ contentType: string; etag?: string; bytes: Uint8Array }> {
  if (inTauri()) {
    const [contentType, etag, bytes] = await invoke<[string, string | null, number[]]>("capri_api_raw", { path });
    return { contentType, etag: etag ?? undefined, bytes: Uint8Array.from(bytes) };
  }
  const response = await fetch(path, { credentials: "same-origin" });
  if (!response.ok) throw new Error(`Capri API returned ${response.status}${response.statusText ? ` ${response.statusText}` : ""}.`);
  return {
    contentType: response.headers.get("content-type") ?? "application/octet-stream",
    etag: response.headers.get("etag") ?? undefined,
    bytes: new Uint8Array(await response.arrayBuffer()),
  };
}

export function openCapriExternal(url: string): void {
  if (inTauri()) void invoke("open_external", { url });
  else window.open(url, "_blank", "noopener,noreferrer");
}
