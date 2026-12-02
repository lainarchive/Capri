export const SETUP_DONE_KEY = "capri.setup.done";
export const SETUP_OPEN_EVENT = "capri:open-setup";

export type SetupProvider = {
  id: string;
  kind: string;
  name: string;
  enabled: boolean;
  models: string[];
  available?: boolean;
};

export function shouldAutoShowSetup(done: string | null, providers: readonly Pick<SetupProvider, "kind">[]): boolean {
  return done === null && !providers.some((provider) => provider.kind !== "cli");
}

export function markSetupDone(storage?: Pick<Storage, "setItem">): void {
  try {
    (storage ?? localStorage).setItem(SETUP_DONE_KEY, "1");
  } catch {
    // Storage can be unavailable in restricted browser contexts.
  }
}

export function reopenSetupWizard(): void {
  try {
    localStorage.removeItem(SETUP_DONE_KEY);
  } catch {
    // The event still opens the wizard when storage is unavailable.
  }
  if (typeof window !== "undefined") window.dispatchEvent(new Event(SETUP_OPEN_EVENT));
}
