import { useEffect, useState } from "react";
import { capriApi } from "../../lib/capriApi";

type BrowserSettings = { engine: "chrome" | "lightpanda"; status: string };

export function BrowserPage() {
  const [settings, setSettings] = useState<BrowserSettings>({ engine: "chrome", status: "Checking…" });
  const [output, setOutput] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const refresh = async () => setSettings(await capriApi<BrowserSettings>("GET", "/api/browser"));
  useEffect(() => { void refresh().catch((reason) => setError(String(reason))); }, []);
  const engine = async (value: BrowserSettings["engine"]) => {
    setSettings((current) => ({ ...current, engine: value }));
    try {
      await capriApi("PUT", "/api/browser", { engine: value });
    } catch (reason) {
      setError(String(reason));
      await refresh();
    }
  };
  const install = async () => {
    setBusy(true);
    setError("");
    setOutput("Installing agent-browser…");
    try {
      const result = await capriApi<{ output: string }>("POST", "/api/browser/install");
      setOutput(result.output);
      await refresh();
    } catch (reason) {
      setError(String(reason));
      setOutput("");
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="settings-browser" data-testid="browser-settings">
      <h2>Browser</h2>
      <div className="set-row"><span>agent-browser</span><span>{settings.status}</span></div>
      <button type="button" className="st-btn primary" disabled={busy} onClick={() => void install()}>Install</button>
      <label className="set-row">
        <span>Engine</span>
        <select aria-label="Browser engine" value={settings.engine} onChange={(event) => void engine(event.target.value as BrowserSettings["engine"])}>
          <option value="chrome">Chrome</option>
          <option value="lightpanda">Lightpanda</option>
        </select>
      </label>
      {output && <pre className="settings-browser-output">{output}</pre>}
      {error && <p role="alert">{error}</p>}
    </section>
  );
}
