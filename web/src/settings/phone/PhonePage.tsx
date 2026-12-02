import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { CopyButton } from "../../chat/parts/Copy";
import { isDesktop } from "../accounts/native";
import { Toggle } from "../../pages/kit";
import "./phone.css";

export type PhoneAccessUrl = { label: "wifi" | "tailscale"; url: string };
export type PhoneAccessStatus = { on: boolean; port: number; urls: PhoneAccessUrl[]; qrSvg: string };

const OFF: PhoneAccessStatus = { on: false, port: 0, urls: [], qrSvg: "" };

export async function phoneAccessStatus(): Promise<PhoneAccessStatus> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<PhoneAccessStatus>("phone_access_status");
}

export async function setPhoneAccess(on: boolean): Promise<PhoneAccessStatus> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<PhoneAccessStatus>("phone_access_set", { on });
}

export function PhonePage() {
  const desktop = isDesktop();
  const [status, setStatus] = useState(OFF);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!desktop) return;
    let current = true;
    void phoneAccessStatus().then(
      (value) => current && setStatus(value),
      (reason: unknown) => current && setError(String(reason)),
    );
    return () => {
      current = false;
    };
  }, [desktop]);

  const change = async (on: boolean) => {
    setBusy(true);
    setError("");
    try {
      setStatus(await setPhoneAccess(on));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };

  if (!desktop) {
    return <p className="phone-browser-hint" data-testid="phone-browser-hint">{t("phone.browserHint")}</p>;
  }
  return <PhonePageContent status={status} busy={busy} error={error} onChange={(on) => void change(on)} />;
}

export function PhonePageContent({
  status,
  busy = false,
  error = "",
  onChange,
}: {
  status: PhoneAccessStatus;
  busy?: boolean;
  error?: string;
  onChange: (on: boolean) => void;
}) {
  return (
    <div className="st-page st-wide phone-page" data-testid="phone-settings-page">
      <div className="st-gh">{t("phone.title")}</div>
      {error && <p role="alert" className="st-upd-note err">{error}</p>}
      <div className="st-grp">
        <div className="st-row">
          <div className="st-k">
            <b>{t("phone.enable")}</b>
            <span>{t("phone.enableHint")}</span>
          </div>
          <div className="st-v">
            <Toggle
              on={status.on}
              label={t("phone.enable")}
              onChange={onChange}
              disabled={busy}
              testId="phone-access-toggle"
            />
          </div>
        </div>
      </div>
      {status.on && (
        <section className="phone-pairing" aria-label={t("phone.pairing")}>
          <p className="phone-hint">{t("phone.networkHint")}</p>
          {status.qrSvg ? (
            <div className="phone-qr">
              <img
                alt={t("phone.qrAlt")}
                src={`data:image/svg+xml;utf8,${encodeURIComponent(status.qrSvg)}`}
                data-testid="phone-qr"
              />
            </div>
          ) : (
            <p className="phone-no-addresses">{t("phone.noAddresses")}</p>
          )}
          {status.urls.length > 0 && (
            <div className="phone-urls">
              {status.urls.map((row) => (
                <div className="phone-url" key={`${row.label}:${row.url}`} data-testid="phone-url">
                  <div className="phone-url-content">
                    <span className="phone-url-label">{t(row.label === "wifi" ? "phone.wifi" : "phone.tailscale")}</span>
                    <code>{row.url}</code>
                  </div>
                  <CopyButton className="phone-copy" text={() => row.url} testId="phone-copy" />
                </div>
              ))}
            </div>
          )}
          <p className="phone-revoke-hint">{t("phone.revokeHint")}</p>
        </section>
      )}
    </div>
  );
}
