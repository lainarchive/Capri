import { useEffect, useMemo, useReducer, useState } from "react";
import { getStore, useStore } from "../state/store";
import { capriApi } from "../lib/capriApi";
import { Toggle } from "../pages/kit";
import { t, type Key } from "../i18n";
import { refreshBotsAfterProviderMutation } from "../settings/providers/ProvidersPage";
import { markSetupDone, SETUP_DONE_KEY, SETUP_LAST_STEP, SETUP_OPEN_EVENT, setupWizardReducer, shouldAutoShowSetup, type SetupProvider } from "./setup";
import capriMark from "../assets/capri-mark.png";
import "./setup.css";

type LocalProvider = { id: "ollama" | "lmstudio" | "vllm"; running: boolean; base_url: string; models: string[] };
export type ProviderDraft = { name: string; kind: "openai" | "anthropic"; base_url: string; api_key: string };

const PRESETS = [
  { id: "openrouter", key: "setup.openrouter" as Key, name: "OpenRouter", kind: "openai", base_url: "https://openrouter.ai/api/v1" },
  { id: "openai", key: "setup.openai" as Key, name: "OpenAI", kind: "openai", base_url: "https://api.openai.com/v1" },
  { id: "anthropic", key: "setup.anthropic" as Key, name: "Anthropic", kind: "anthropic", base_url: "https://api.anthropic.com" },
  { id: "google", key: "setup.google" as Key, name: "Google AI Studio", kind: "openai", base_url: "https://generativelanguage.googleapis.com/v1beta/openai/" },
] as const;
const LOCAL_PRESETS: Record<LocalProvider["id"], { name: string; base_url: string }> = {
  ollama: { name: "Ollama", base_url: "http://localhost:11434/v1/" },
  lmstudio: { name: "LM Studio", base_url: "http://localhost:1234/v1/" },
  vllm: { name: "vLLM", base_url: "http://localhost:8000/v1/" },
};

export function providerDraftForPreset(current: ProviderDraft, id: string): ProviderDraft {
  const choice = PRESETS.find((item) => item.id === id);
  const local = LOCAL_PRESETS[id as LocalProvider["id"]];
  return {
    ...current,
    name: choice?.name ?? local?.name ?? (id === "custom" ? "Custom" : "Ollama"),
    kind: choice?.kind ?? "openai",
    base_url: choice?.base_url ?? local?.base_url ?? (id === "custom" ? "" : "http://localhost:11434/v1/"),
    api_key: "",
  };
}

export function providerDraftForChoice(
  currentPreset: string,
  id: string,
  current: ProviderDraft,
): ProviderDraft | null {
  return id === currentPreset ? null : providerDraftForPreset(current, id);
}

const LAYOUT_KEYS: Record<"omher" | "codex" | "rail", Key> = {
  omher: "setup.layout.omher",
  codex: "setup.layout.codex",
  rail: "setup.layout.rail",
};

export async function connectProviderWithModels(
  draft: ProviderDraft,
  providerId: string | null,
  onSaved: (provider: SetupProvider) => void,
): Promise<SetupProvider> {
  const apiKey = draft.api_key;
  const name = draft.name.trim();
  const baseUrl = draft.base_url.trim();
  const body = providerId
    ? { name, base_url: baseUrl, enabled: true, ...(apiKey.trim() ? { api_key: apiKey } : {}) }
    : { kind: draft.kind, name, enabled: true, base_url: baseUrl, models: [], ...(apiKey.trim() ? { api_key: apiKey } : {}) };
  let saved: SetupProvider | undefined;
  let refreshed: SetupProvider | undefined;
  await refreshBotsAfterProviderMutation(async () => {
    saved = await capriApi<SetupProvider>(
      providerId ? "PATCH" : "POST",
      providerId ? `/api/providers/${encodeURIComponent(providerId)}` : "/api/providers",
      body,
    );
    onSaved(saved);
    refreshed = await capriApi<SetupProvider>("POST", `/api/providers/${encodeURIComponent(saved.id)}/models`);
    onSaved(refreshed);
  });
  if (!refreshed) throw new Error("Provider models could not be refreshed.");
  return refreshed;
}

export function canContinueFromProviderStep(
  providerId: string | null,
  connectedProvider: SetupProvider | null,
): boolean {
  return providerId !== null && connectedProvider !== null;
}

const doneValue = () => {
  try {
    return localStorage.getItem(SETUP_DONE_KEY);
  } catch {
    return null;
  }
};

export function SetupWizard() {
  const s = useStore();
  const [wizard, dispatchWizard] = useReducer(setupWizardReducer, { open: false, step: 0 });
  const { open, step } = wizard;
  const [providers, setProviders] = useState<SetupProvider[]>([]);
  const [localProviders, setLocalProviders] = useState<LocalProvider[]>([]);
  const [preset, setPreset] = useState("openrouter");
  const [draft, setDraft] = useState<ProviderDraft>({
    name: PRESETS[0].name,
    kind: PRESETS[0].kind,
    base_url: PRESETS[0].base_url,
    api_key: "",
  });
  const [providerId, setProviderId] = useState<string | null>(null);
  const [connectedProvider, setConnectedProvider] = useState<SetupProvider | null>(null);
  const [providerMessage, setProviderMessage] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [modelQuery, setModelQuery] = useState("");
  const [selectedModel, setSelectedModel] = useState("");
  const [cliBusy, setCliBusy] = useState<string | null>(null);
  const [cliError, setCliError] = useState("");

  const reloadProviders = async () => setProviders(await capriApi<SetupProvider[]>("GET", "/api/providers"));
  const reset = () => {
    setPreset("openrouter");
    setDraft({
      name: PRESETS[0].name,
      kind: PRESETS[0].kind,
      base_url: PRESETS[0].base_url,
      api_key: "",
    });
    setProviderId(null);
    setConnectedProvider(null);
    setProviderMessage("");
    setError("");
    setModelQuery("");
    setSelectedModel("");
  };

  useEffect(() => {
    let live = true;
    const load = async (autoOpen: boolean) => {
      const [providerResult, localResult] = await Promise.allSettled([
        capriApi<SetupProvider[]>("GET", "/api/providers"),
        capriApi<LocalProvider[]>("GET", "/api/local-providers"),
      ]);
      if (!live) return;
      if (providerResult.status === "fulfilled") {
        setProviders(providerResult.value);
        if (autoOpen && shouldAutoShowSetup(doneValue(), providerResult.value)) dispatchWizard("open");
      }
      if (localResult.status === "fulfilled") setLocalProviders(localResult.value);
    };
    const show = () => {
      reset();
      dispatchWizard("open");
      void load(false);
    };
    window.addEventListener(SETUP_OPEN_EVENT, show);
    void load(true);
    return () => {
      live = false;
      window.removeEventListener(SETUP_OPEN_EVENT, show);
    };
  }, []);

  const models = connectedProvider?.models ?? [];
  const visibleModels = useMemo(() => {
    const query = modelQuery.trim().toLocaleLowerCase();
    return query ? models.filter((model) => model.toLocaleLowerCase().includes(query)) : models;
  }, [modelQuery, models]);
  const cliProviders = providers.filter((provider) => provider.kind === "cli");
  const bot = s.bots.find((candidate) => candidate.name === s.selectedBot) ?? s.bots.find((candidate) => candidate.is_default) ?? s.bots[0];

  const finish = () => {
    markSetupDone();
    dispatchWizard("finish");
  };

  const choosePreset = (id: string) => {
    const nextDraft = providerDraftForChoice(preset, id, draft);
    if (!nextDraft) return;
    setPreset(id);
    setProviderId(null);
    setConnectedProvider(null);
    setProviderMessage("");
    setError("");
    setDraft(nextDraft);
  };

  const connect = async () => {
    setBusy(true);
    setProviderMessage("");
    setError("");
    try {
      const localProvider = localProviders.find((provider) => provider.id === preset);
      if (localProvider) {
        if (!localProvider.running) throw new Error(`${LOCAL_PRESETS[localProvider.id].name} is not running.`);
        let saved: SetupProvider | undefined;
        await refreshBotsAfterProviderMutation(async () => {
          saved = await capriApi<SetupProvider>("POST", `/api/local-providers/${localProvider.id}/connect`);
          setProviderId(saved.id);
          setConnectedProvider(saved);
          setProviders((current) => [...current.filter((provider) => provider.id !== saved!.id), saved!]);
        });
        if (!saved) throw new Error(`${LOCAL_PRESETS[localProvider.id].name} could not be connected.`);
        setProviderMessage(t("setup.modelsFound", { n: saved.models.length }));
      } else {
        const refreshed = await connectProviderWithModels(draft, providerId, (saved) => {
          setProviderId(saved.id);
          setProviders((current) => [...current.filter((provider) => provider.id !== saved.id), saved]);
        });
        setConnectedProvider(refreshed);
        setProviders((current) => [...current.filter((provider) => provider.id !== refreshed.id), refreshed]);
        setProviderMessage(t("setup.modelsFound", { n: refreshed.models.length }));
      }
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };

  const chooseModel = async (model: string) => {
    if (!bot || !connectedProvider) return;
    await s.setModel({ model, provider: connectedProvider.id }, bot.name);
    const current = getStore().getState().chats[bot.name];
    if (current?.model === model && current.provider === connectedProvider.id) {
      setSelectedModel(model);
      setError("");
    } else {
      setError(getStore().getState().lastError || t("setup.modelFailed"));
    }
  };

  const toggleCli = async (provider: SetupProvider, enabled: boolean) => {
    setCliBusy(provider.id);
    setCliError("");
    try {
      await refreshBotsAfterProviderMutation(() =>
        capriApi("PATCH", `/api/providers/${encodeURIComponent(provider.id)}`, { enabled }),
      );
      await reloadProviders();
    } catch (reason) {
      setCliError(String(reason));
    } finally {
      setCliBusy(null);
    }
  };

  if (!open) return null;

  return (
    <div className="setup-scrim">
      <section className="setup-card" role="dialog" aria-modal="true" aria-labelledby="setup-title" data-testid="setup-wizard">
        <header className="setup-head">
          <div className="setup-progress">
            <div className="setup-dots" aria-hidden="true">
              {Array.from({ length: 5 }, (_, index) => <span key={index} className={index === step ? "on" : index < step ? "past" : ""} />)}
            </div>
            <span>{t("setup.step", { n: step + 1, total: 5 })}</span>
          </div>
          <button className="setup-skip" type="button" onClick={finish}>{t("setup.skip")}</button>
        </header>
        <div className="setup-body">
          {step === 0 ? (
            <div className="setup-welcome">
              <img src={capriMark} alt="" />
              <h1 id="setup-title">{t("setup.welcome")}</h1>
              <p>{t("setup.welcomeHint")}</p>
              <div className="setup-layouts" role="group" aria-label={t("setup.layout")}>
                {(["omher", "codex", "rail"] as const).map((layout) => (
                  <button
                    key={layout}
                    type="button"
                    className={s.ui.look.layout === layout ? "on" : ""}
                    aria-pressed={s.ui.look.layout === layout}
                    onClick={() => s.setLook({ layout })}
                  >
                    {t(LAYOUT_KEYS[layout])}
                  </button>
                ))}
              </div>
            </div>
          ) : step === 1 ? (
            <>
              <h1 id="setup-title">{t("setup.providerTitle")}</h1>
              <p className="setup-intro">{t("setup.providerHint")}</p>
              <div className="setup-presets">
                {PRESETS.map((item) => (
                  <button key={item.id} className={preset === item.id ? "on" : ""} type="button" aria-pressed={preset === item.id} onClick={() => choosePreset(item.id)}>
                  {t(item.key)}
                  </button>
                ))}
                {localProviders.map((provider) => <button key={provider.id} className={preset === provider.id ? "on" : ""} type="button" aria-pressed={preset === provider.id} onClick={() => choosePreset(provider.id)}>
                  {LOCAL_PRESETS[provider.id].name}{provider.running ? "" : " · not detected"}
                </button>)}
                <button className={preset === "custom" ? "on" : ""} type="button" aria-pressed={preset === "custom"} onClick={() => choosePreset("custom")}>
                  {t("setup.custom")}
                </button>
              </div>
              {localProviders.some((provider) => provider.id === preset) ? (
                <p className="setup-hint">{localProviders.find((provider) => provider.id === preset)?.models.join(", ") || "Connect to use the detected local provider."}</p>
              ) : (
                <div className="setup-fields">
                  {preset === "custom" && (
                    <>
                      <label>{t("provider.name")}<input value={draft.name} onChange={(event) => setDraft({ ...draft, name: event.target.value })} /></label>
                      <label>{t("provider.kind")}
                        <select value={draft.kind} onChange={(event) => setDraft({ ...draft, kind: event.target.value as ProviderDraft["kind"] })}>
                          <option value="openai">{t("provider.openaiCompatible")}</option>
                          <option value="anthropic">{t("provider.anthropic")}</option>
                        </select>
                      </label>
                      <label>{t("provider.baseUrl")}<input value={draft.base_url} onChange={(event) => setDraft({ ...draft, base_url: event.target.value })} /></label>
                    </>
                  )}
                  <label>{t("provider.apiKey")}<input type="password" autoComplete="new-password" value={draft.api_key} onChange={(event) => setDraft({ ...draft, api_key: event.target.value })} /></label>
                </div>
              )}
              <div className="setup-connect">
                <button className="setup-primary" type="button" disabled={busy || (preset === "custom" && !draft.base_url.trim()) || (localProviders.some((provider) => provider.id === preset && !provider.running))} onClick={() => void connect()}>
                  {busy ? t("setup.connecting") : t("setup.connect")}
                </button>
                {providerMessage && <span role="status">{providerMessage}</span>}
                {error && <span className="setup-error" role="alert">{error}</span>}
              </div>
            </>
          ) : step === 2 ? (
            <>
              <h1 id="setup-title">{t("setup.modelTitle")}</h1>
              <p className="setup-intro">{connectedProvider ? t("setup.modelHint", { provider: connectedProvider.name }) : t("setup.noProviderModels")}</p>
              {connectedProvider && models.length > 0 && (
                <>
                  <input className="setup-model-search" aria-label={t("setup.searchModels")} placeholder={t("setup.searchModels")} value={modelQuery} onChange={(event) => setModelQuery(event.target.value)} />
                  <div className="setup-models">
                    {visibleModels.map((model) => (
                      <button key={model} type="button" className={selectedModel === model ? "on" : ""} aria-pressed={selectedModel === model} onClick={() => void chooseModel(model)}>
                        <span>{model}</span>{selectedModel === model && <span>{t("setup.defaultModel")}</span>}
                      </button>
                    ))}
                    {visibleModels.length === 0 && <p>{t("setup.noMatchingModels")}</p>}
                  </div>
                </>
              )}
              {error && <p className="setup-error" role="alert">{error}</p>}
            </>
          ) : step === 3 ? (
            <>
              <h1 id="setup-title">{t("setup.agentsTitle")}</h1>
              <p className="setup-intro">{t("setup.agentsHint")}</p>
              <div className="setup-agents">
                {cliProviders.map((provider) => (
                  <div className="setup-agent" key={provider.id}>
                    <div><b>{provider.name}</b><span>{provider.available ? t("setup.agentInstalled") : t("setup.agentUnavailable")}</span></div>
                    <Toggle
                      on={provider.enabled}
                      label={t("setup.agentEnable", { name: provider.name })}
                      disabled={cliBusy === provider.id}
                      onChange={(enabled) => void toggleCli(provider, enabled)}
                    />
                  </div>
                ))}
                {cliProviders.length === 0 && <p>{t("setup.noAgents")}</p>}
                {cliError && <p className="setup-error" role="alert">{cliError}</p>}
              </div>
            </>
          ) : (
            <div className="setup-done">
              <img src={capriMark} alt="" />
              <h1 id="setup-title">{t("setup.done")}</h1>
              <p>{t("setup.doneHint")}</p>
            </div>
          )}
        </div>
        <footer className="setup-foot">
          <button className="setup-secondary" type="button" disabled={step === 0} onClick={() => dispatchWizard("back")}>{t("setup.back")}</button>
          {step < SETUP_LAST_STEP ? (
            <button
              className="setup-primary"
              type="button"
              disabled={step === 1 && !canContinueFromProviderStep(providerId, connectedProvider)}
              onClick={() => dispatchWizard("next")}
            >
              {t("setup.next")}
            </button>
          ) : (
            <button className="setup-primary" type="button" onClick={finish}>{t("setup.finish")}</button>
          )}
        </footer>
      </section>
    </div>
  );
}
