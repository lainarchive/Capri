import { invoke } from "@tauri-apps/api/core";

export function capriApi<T>(method: string, path: string, body?: unknown): Promise<T> {
  return invoke<T>("capri_api", { method, path, ...(body === undefined ? {} : { body }) });
}
