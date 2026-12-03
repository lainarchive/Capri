import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { capriApi } from "../../lib/capriApi";
import { getStore } from "../../state/store";

type Provider = {
  id: string;
  kind: "openai" | "anthropic" | "cli";
  name: string;
  enabled: boolean;
  base_url: string | null;
  has_key: boolean;
  models: string[];
  prices: Record<string, { input_per_mtok: number; output_per_mtok: number }>;
  pool?: string | null;
  limits?: { five_hour_tokens?: number | null; weekly_tokens?: number | null } | null;
};

export type OllamaStatus = { running: boolean; models: string[] };
type LocalProvider = { id: "ollama" | "lmstudio" | "vllm"; running: boolean; base_url: string; models: string[] };
type PoolMember = {
  id: string;
  name: string;
  enabled: boolean;
  five_hour_tokens: number;
  weekly_tokens: number;
  limits?: { five_hour_tokens?: number | null; weekly_tokens?: number | null } | null;
  cooldown_remaining_ms?: number | null;
  reset_at_ms?: number | null;
  runs_out_in_ms?: number | null;
};
type Pool = { name: string; members: PoolMember[] };
type Lane = "quick" | "deep" | "visual" | "review";
type LaneRoute = { provider_id: string; model: string };
type Lanes = Partial<Record<Lane, LaneRoute[]>>;
const LANE_LABELS: { id: Lane; label: string }[] = [
  { id: "quick", label: "Quick" },
  { id: "deep", label: "Deep" },
  { id: "visual", label: "Visual" },
  { id: "review", label: "Review" },
];

type Draft = {
  kind: "openai" | "anthropic";
  name: string;
  enabled: boolean;
  base_url: string;
  api_key: string;
  models: string;
  price_model: string;
  price_input: string;
  price_output: string;
  pool: string;
  limit_five_hour: string;
  limit_weekly: string;
};
const blank: Draft = {
  kind: "openai", name: "", enabled: true, base_url: "", api_key: "", models: "",
  price_model: "", price_input: "", price_output: "", pool: "", limit_five_hour: "", limit_weekly: "",
};

export async function refreshBotsAfterProviderMutation(change: () => Promise<unknown>): Promise<void> {
  await change();
  await getStore().actions.reloadBots();
}

export function ProvidersPage() {
  const [providers, setProviders] = useState<Provider[]>([]);
  const [draft, setDraft] = useState<Draft>(blank);
  const [editing, setEditing] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [ollama, setOllama] = useState<OllamaStatus | null>(null);
  const [ollamaError, setOllamaError] = useState("");
  const [pullModel, setPullModel] = useState("");
  const [ollamaBusy, setOllamaBusy] = useState(false);
  const [localProviders, setLocalProviders] = useState<LocalProvider[]>([]);
  const [pools, setPools] = useState<Pool[]>([]);
  const [now, setNow] = useState(Date.now());
  const [localBusy, setLocalBusy] = useState<string | null>(null);
  const [lanes, setLanes] = useState<Lanes>({});
  const [laneError, setLaneError] = useState("");
  const [laneBusy, setLaneBusy] = useState(false);
  const load = async () => setProviders((await capriApi<Provider[]>("GET", "/api/providers")).filter((provider) => provider.kind !== "cli"));
  const loadOllama = async () => setOllama(await capriApi<OllamaStatus>("GET", "/api/ollama"));
  const loadLocalProviders = async () => setLocalProviders(await capriApi<LocalProvider[]>("GET", "/api/local-providers"));
  const loadPools = async () => setPools((await capriApi<{ pools: Pool[] }>("GET", "/api/pools")).pools);
  const loadLanes = async () => setLanes(await capriApi<Lanes>("GET", "/api/lanes"));
  useEffect(() => {
    void load().catch((reason: unknown) => setError(String(reason)));
    void loadOllama().catch((reason: unknown) => setOllamaError(String(reason)));
    void loadLocalProviders().catch((reason: unknown) => setError(String(reason)));
    void loadPools().catch((reason: unknown) => setError(String(reason)));
    void loadLanes().catch((reason: unknown) => setLaneError(String(reason)));
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  const saveLane = async (lane: Lane, route: LaneRoute | null) => {
    const next = { ...lanes, [lane]: route ? [route] : [] };
    setLaneBusy(true);
    setLaneError("");
    try {
      await capriApi("PUT", "/api/lanes", next);
      setLanes(next);
    } catch (reason) {
      setLaneError(String(reason));
    } finally {
      setLaneBusy(false);
    }
  };
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) => setDraft((current) => ({ ...current, [key]: value }));
  const save = async () => {
    setBusy(true);
    setError("");
    try {
      const body = {
        kind: draft.kind,
        name: draft.name.trim(),
        enabled: draft.enabled,
        base_url: draft.base_url.trim(),
        models: draft.models.split(",").map((model) => model.trim()).filter(Boolean),
        pool: draft.pool.trim(),
        limits: {
          five_hour_tokens: parseTokenLimit(draft.limit_five_hour),
          weekly_tokens: parseTokenLimit(draft.limit_weekly),
        },
        ...(draft.api_key.trim() ? { api_key: draft.api_key } : {}),
        ...(editing ? { prices: editedProviderPrices() } : {}),
      };
      await refreshBotsAfterProviderMutation(() =>
        editing
          ? capriApi("PATCH", `/api/providers/${encodeURIComponent(editing)}`, body)
          : capriApi("POST", "/api/providers", body),
      );
      setDraft(blank);
      setEditing(null);
      await load();
      await loadPools();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  const editedProviderPrices = () => {
    const prices = { ...(providers.find((provider) => provider.id === editing)?.prices ?? {}) };
    const model = draft.price_model;
    const input = draft.price_input.trim();
    const output = draft.price_output.trim();
    if (model && input !== "" && output !== "") {
      const inputPerMtok = Number(input);
      const outputPerMtok = Number(output);
      if (!Number.isFinite(inputPerMtok) || inputPerMtok < 0 || !Number.isFinite(outputPerMtok) || outputPerMtok < 0) {
        throw new Error(t("provider.priceInvalid"));
      }
      prices[model] = { input_per_mtok: inputPerMtok, output_per_mtok: outputPerMtok };
    } else if (model) {
      delete prices[model];
    }
    return prices;
  };
  const edit = (provider: Provider) => {
    const priceModel = provider.models.find((model) => provider.prices[model]) ?? provider.models[0] ?? "";
    const price = provider.prices[priceModel];
    setEditing(provider.id);
    setDraft({
      kind: provider.kind === "anthropic" ? "anthropic" : "openai",
      name: provider.name,
      enabled: provider.enabled,
      base_url: provider.base_url ?? "",
      api_key: "",
      models: provider.models.join(", "),
      price_model: priceModel,
      price_input: price ? String(price.input_per_mtok) : "",
      price_output: price ? String(price.output_per_mtok) : "",
      pool: provider.pool ?? "",
      limit_five_hour: provider.limits?.five_hour_tokens ? String(provider.limits.five_hour_tokens) : "",
      limit_weekly: provider.limits?.weekly_tokens ? String(provider.limits.weekly_tokens) : "",
    });
  };
  const remove = async (provider: Provider) => {
    setError("");
    try {
      await capriApi("DELETE", `/api/providers/${encodeURIComponent(provider.id)}`);
      await load();
      await loadPools();
      } catch (reason) {
        setError(String(reason));
    }
  };
  const refresh = async (provider: Provider) => {
    setError("");
    try {
      await capriApi("POST", `/api/providers/${encodeURIComponent(provider.id)}/models`);
      await load();
    } catch (reason) {
      setError(String(reason));
    }
  };
  const toggle = async (provider: Provider) => {
    setError("");
    try {
      await refreshBotsAfterProviderMutation(() =>
        capriApi("PATCH", `/api/providers/${encodeURIComponent(provider.id)}`, { enabled: !provider.enabled }),
      );
      await load();
      await loadPools();
    } catch (reason) {
      setError(String(reason));
    }
  };
  const clearKey = async () => {
    if (!editing) return;
    setError("");
    try {
      await capriApi("PATCH", `/api/providers/${encodeURIComponent(editing)}`, { api_key: "" });
      await load();
    } catch (reason) {
      setError(String(reason));
    }
  };
  const connectOllama = async () => {
    setOllamaBusy(true);
    setOllamaError("");
    try {
      await refreshBotsAfterProviderMutation(() => capriApi("POST", "/api/ollama/connect"));
      await Promise.all([load(), loadOllama()]);
    } catch (reason) {
      setOllamaError(String(reason));
    } finally {
      setOllamaBusy(false);
    }
  };
  const pullOllama = async () => {
    setOllamaBusy(true);
    setOllamaError("");
    try {
      let status: OllamaStatus | undefined;
      await refreshBotsAfterProviderMutation(async () => {
        status = await capriApi<OllamaStatus>("POST", "/api/ollama/pull", { model: pullModel.trim() });
      });
      if (status) setOllama(status);
      await load();
    } catch (reason) {
      setOllamaError(String(reason));
    } finally {
      setOllamaBusy(false);
    }
  };
  const connectLocal = async (id: LocalProvider["id"]) => {
    setLocalBusy(id);
    setError("");
    try {
      await refreshBotsAfterProviderMutation(() => capriApi("POST", `/api/local-providers/${id}/connect`));
      await Promise.all([load(), loadLocalProviders()]);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setLocalBusy(null);
    }
  };
  const editedProvider = providers.find((provider) => provider.id === editing);
  return (
    <div className="st-page st-wide" data-testid="providers-page">
      <OllamaCard
        status={ollama}
        connected={providers.some((provider) => provider.id === "ollama")}
        busy={ollamaBusy}
        error={ollamaError}
        model={pullModel}
        onModelChange={setPullModel}
        onConnect={() => void connectOllama()}
        onPull={() => void pullOllama()}
      />
      <div className="st-gh">Local providers</div>
      <div className="st-grp" data-testid="local-providers">
        {localProviders.filter((local) => local.id !== "ollama").map((local) => {
          const connected = providers.some((provider) => provider.id === local.id);
          const name = local.id === "lmstudio" ? "LM Studio" : local.id === "vllm" ? "vLLM" : "Ollama";
          return <div className="st-row" key={local.id}>
            <div className="st-k"><b>{name}</b><span>{local.base_url} · {local.running ? local.models.join(", ") || t("provider.noModels") : "Not detected"}</span></div>
            <div className="st-v">{connected ? <span className="st-val">Connected</span> : <button className="st-btn" type="button" disabled={!local.running || localBusy === local.id} onClick={() => void connectLocal(local.id)}>{localBusy === local.id ? "Connecting…" : "Connect"}</button>}</div>
          </div>;
        })}
      </div>
      <ModelLanesCard providers={providers} lanes={lanes} error={laneError} busy={laneBusy} onChange={saveLane} />
      <div className="st-gh">{t("provider.title")}</div>
      {error && <p role="alert" className="st-upd-note err">{error}</p>}
      <div className="st-grp">
        <div className="st-row"><div className="st-k"><b>{t("provider.kind")}</b></div><div className="st-v"><select className="bots-q" aria-label={t("provider.kind")} value={draft.kind} onChange={(event) => set("kind", event.target.value as Draft["kind"])}><option value="openai">{t("provider.openaiCompatible")}</option><option value="anthropic">{t("provider.anthropic")}</option></select></div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.name")}</b></div><div className="st-v"><input className="bots-q" aria-label={t("provider.name")} value={draft.name} onChange={(event) => set("name", event.target.value)} /></div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.baseUrl")}</b></div><div className="st-v"><input className="bots-q" aria-label={t("provider.baseUrl")} type="url" value={draft.base_url} onChange={(event) => set("base_url", event.target.value)} /></div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.apiKey")}</b><span>{editing ? (editedProvider?.has_key ? t("provider.keySet") : t("provider.keyNotSet")) : t("provider.writeOnly")}</span></div><div className="st-v st-pair"><input className="bots-q" aria-label={t("provider.apiKey")} type="password" autoComplete="new-password" value={draft.api_key} onChange={(event) => set("api_key", event.target.value)} />{editing && editedProvider?.has_key && <button className="st-btn" type="button" onClick={() => void clearKey()}>{t("provider.clearKey")}</button>}</div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.models")}</b><span>{t("provider.modelsHint")}</span></div><div className="st-v"><input className="bots-q" aria-label={t("provider.models")} value={draft.models} onChange={(event) => set("models", event.target.value)} /></div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.pool")}</b></div><div className="st-v"><input className="bots-q" aria-label={t("provider.pool")} value={draft.pool} onChange={(event) => set("pool", event.target.value)} /></div></div>
        <div className="st-row">
          <div className="st-k"><b>{t("provider.tokenLimits")}</b></div>
          <div className="st-v st-pair">
            <input className="bots-q" aria-label={t("provider.limit5h")} placeholder={t("provider.limit5h")} type="number" min="1" step="1" value={draft.limit_five_hour} onChange={(event) => set("limit_five_hour", event.target.value)} />
            <input className="bots-q" aria-label={t("provider.limitWeekly")} placeholder={t("provider.limitWeekly")} type="number" min="1" step="1" value={draft.limit_weekly} onChange={(event) => set("limit_weekly", event.target.value)} />
          </div>
        </div>
        {editing && draft.models.split(",").map((model) => model.trim()).filter(Boolean).length > 0 && (
          <div className="st-row">
            <div className="st-k"><b>{t("provider.pricePerMtok")}</b><span>{t("provider.priceHint")}</span></div>
            <div className="st-v st-pair">
              <select
                className="bots-q"
                aria-label={t("provider.priceModel")}
                value={draft.price_model}
                onChange={(event) => {
                  const price = editedProvider?.prices[event.target.value];
                  setDraft((current) => ({
                    ...current,
                    price_model: event.target.value,
                    price_input: price ? String(price.input_per_mtok) : "",
                    price_output: price ? String(price.output_per_mtok) : "",
                  }));
                }}
              >
                {draft.models.split(",").map((model) => model.trim()).filter(Boolean).map((model) => <option key={model} value={model}>{model}</option>)}
              </select>
              <input className="bots-q" aria-label={t("provider.priceInput")} placeholder={t("provider.priceInputShort")} type="number" min="0" step="any" value={draft.price_input} onChange={(event) => set("price_input", event.target.value)} />
              <input className="bots-q" aria-label={t("provider.priceOutput")} placeholder={t("provider.priceOutputShort")} type="number" min="0" step="any" value={draft.price_output} onChange={(event) => set("price_output", event.target.value)} />
            </div>
          </div>
        )}
        <div className="st-row"><div className="st-k"><b>{t("provider.enabled")}</b></div><div className="st-v"><label><input type="checkbox" checked={draft.enabled} onChange={(event) => set("enabled", event.target.checked)} /> {draft.enabled ? t("provider.enabledOn") : t("provider.enabledOff")}</label></div></div>
        <div className="st-row"><div className="st-k" /><div className="st-v st-pair"><button className="st-btn" type="button" disabled={busy || !draft.name.trim() || !draft.base_url.trim()} onClick={() => void save()}>{editing ? t("provider.save") : t("provider.add")}</button>{editing && <button className="st-btn" type="button" onClick={() => { setDraft(blank); setEditing(null); }}>{t("provider.cancel")}</button>}</div></div>
      </div>
      {pools.length > 0 && (
        <>
          <div className="st-gh">{t("provider.pools")}</div>
          <div className="st-grp" data-testid="provider-pools">
            {pools.map((pool) => (
              <div className="pool-card" key={pool.name}>
                <b>{pool.name}</b>
                {pool.members.map((member) => (
                  <div className="pool-member" key={member.id}>
                    <div className="pool-member-head">
                      <span>{member.name}</span>
                      {!member.enabled && <small>{t("provider.enabledOff")}</small>}
                      {member.reset_at_ms != null && member.reset_at_ms > now && (
                        <small>{t("provider.cooldown", { time: formatPoolTime(member.reset_at_ms - now) })}</small>
                      )}
                    </div>
                    <PoolUsage label={t("provider.usage5h")} used={member.five_hour_tokens} limit={member.limits?.five_hour_tokens ?? null} />
                    <PoolUsage label={t("provider.usageWeekly")} used={member.weekly_tokens} limit={member.limits?.weekly_tokens ?? null} />
                    {member.runs_out_in_ms != null && <small>{t("provider.runsOut", { time: formatPoolTime(member.runs_out_in_ms) })}</small>}
                  </div>
                ))}
              </div>
            ))}
          </div>
        </>
      )}
      <div className="st-gh">{t("provider.configured")}</div>
      <div className="st-grp">
        {providers.map((provider) => (
          <div className="st-row" key={provider.id}>
            <div className="st-k"><b>{provider.name}</b><span>{provider.base_url} · {provider.models.join(", ") || t("provider.noModels")} · {provider.has_key ? t("provider.keySet") : t("provider.keyNotSet")}</span></div>
            <div className="st-v st-pair"><label><input type="checkbox" aria-label={`${t("provider.enabled")} ${provider.name}`} checked={provider.enabled} onChange={() => void toggle(provider)} /> {t("provider.enabled")}</label><button className="st-btn" type="button" onClick={() => void refresh(provider)}>{t("provider.refresh")}</button><button className="st-btn" type="button" onClick={() => edit(provider)}>{t("provider.edit")}</button><button className="st-btn" type="button" onClick={() => void remove(provider)}>{t("provider.delete")}</button></div>
          </div>
        ))}
        {!providers.length && <div className="st-row"><div className="st-k"><span>{t("provider.empty")}</span></div></div>}
      </div>
    </div>
  );
}

export function ModelLanesCard({
  providers,
  lanes,
  error,
  busy,
  onChange,
}: {
  providers: Provider[];
  lanes: Lanes;
  error: string;
  busy: boolean;
  onChange: (lane: Lane, route: LaneRoute | null) => void;
}) {
  const options = providers.filter((provider) => provider.enabled);
  return (
    <>
      <div className="st-gh">Model lanes</div>
      {error && <p role="alert" className="st-upd-note err">{error}</p>}
      <div className="st-grp" data-testid="model-lanes">
        {LANE_LABELS.map(({ id, label }) => {
          const selected = lanes[id]?.[0] ?? null;
          const value = selected ? JSON.stringify([selected.provider_id, selected.model]) : "";
          return (
            <div className="st-row" key={id}>
              <div className="st-k"><b>{label}</b></div>
              <div className="st-v">
                <select
                  className="bots-q"
                  aria-label={`${label} model lane`}
                  value={value}
                  disabled={busy}
                  onChange={(event) => {
                    if (!event.target.value) return onChange(id, null);
                    try {
                      const [provider_id, model] = JSON.parse(event.target.value) as [string, string];
                      onChange(id, { provider_id, model });
                    } catch {
                      onChange(id, null);
                    }
                  }}
                >
                  <option value="">Thread's model</option>
                  {options.flatMap((provider) => provider.models.map((model) => (
                    <option key={`${provider.id}:${model}`} value={JSON.stringify([provider.id, model])}>
                      {provider.name} · {model}
                    </option>
                  )))}
                </select>
              </div>
            </div>
          );
        })}
      </div>
    </>
  );
}

function PoolUsage({ label, used, limit }: { label: string; used: number; limit: number | null }) {
  const percent = limit && limit > 0 ? Math.min(100, (used / limit) * 100) : 0;
  return (
    <div className="pool-usage">
      <div><span>{label}</span><span>{limit ? `${used.toLocaleString()} / ${limit.toLocaleString()}` : used.toLocaleString()}</span></div>
      {limit && <div className="pool-track"><span style={{ width: `${percent}%` }} /></div>}
    </div>
  );
}

function formatPoolTime(milliseconds: number): string {
  const seconds = Math.max(0, Math.ceil(milliseconds / 1000));
  if (seconds >= 3600) return `${Math.floor(seconds / 3600)}h ${Math.ceil((seconds % 3600) / 60)}m`;
  if (seconds >= 60) return `${Math.ceil(seconds / 60)}m`;
  return `${seconds}s`;
}

function parseTokenLimit(value: string): number | null {
  if (!value.trim()) return null;
  const parsed = Number(value);
  if (!Number.isSafeInteger(parsed) || parsed < 1) throw new Error(t("provider.limitInvalid"));
  return parsed;
}

export function OllamaCard({
  status,
  connected,
  busy,
  error,
  model,
  onModelChange,
  onConnect,
  onPull,
}: {
  status: OllamaStatus | null;
  connected: boolean;
  busy: boolean;
  error: string;
  model: string;
  onModelChange: (model: string) => void;
  onConnect: () => void;
  onPull: () => void;
}) {
  return (
    <>
      <div className="st-gh">{t("ollama.title")}</div>
      <div className="st-grp" data-testid="ollama-card">
        {status?.running ? (
          <>
            <div className="st-row">
              <div className="st-k"><b>{t("ollama.running", { n: status.models.length })}</b></div>
              <div className="st-v">
                {connected ? (
                  <span className="st-val">{t("ollama.connected")}</span>
                ) : (
                  <button className="st-btn" type="button" disabled={busy} onClick={onConnect}>{t("ollama.connect")}</button>
                )}
              </div>
            </div>
            <div className="st-row">
              <div className="st-k"><b>{t("ollama.pull")}</b></div>
              <div className="st-v st-pair">
                <input
                  className="bots-q"
                  aria-label={t("ollama.pull")}
                  placeholder="llama3.2"
                  value={model}
                  onChange={(event) => onModelChange(event.target.value)}
                />
                <button className="st-btn" type="button" disabled={busy || !model.trim()} onClick={onPull}>
                  {busy ? t("ollama.pulling") : t("ollama.pull")}
                </button>
              </div>
            </div>
          </>
        ) : status ? (
          <div className="st-row">
            <div className="st-k"><b>{t("ollama.notRunning")}</b></div>
            <div className="st-v"><a href="https://ollama.com/download" target="_blank" rel="noreferrer">{t("ollama.download")}</a></div>
          </div>
        ) : (
          <div className="st-row"><div className="st-k"><span>{t("ollama.checking")}</span></div></div>
        )}
        {error && <div className="st-row"><p role="alert" className="st-upd-note err">{error}</p></div>}
      </div>
    </>
  );
}
