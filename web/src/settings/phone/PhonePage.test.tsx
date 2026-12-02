import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { PhonePage, PhonePageContent, phoneAccessStatus, type PhoneAccessStatus } from "./PhonePage";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

describe("Phone settings", () => {
  beforeEach(() => vi.clearAllMocks());

  it("asks to pair from Capri on the computer outside Tauri", () => {
    const html = renderToStaticMarkup(<PhonePage />);
    expect(html).toContain("Pair a phone from Capri on your computer.");
  });

  it("renders the QR image and URL returned by the phone-access command", async () => {
    const response: PhoneAccessStatus = {
      on: true,
      port: 8788,
      urls: [{ label: "wifi", url: "http://192.168.1.21:8788/?token=token-123" }],
      qrSvg: "<svg><path /></svg>",
    };
    vi.mocked(invoke).mockResolvedValue(response as never);

    const status = await phoneAccessStatus();
    const html = renderToStaticMarkup(<PhonePageContent status={status} onChange={() => {}} />);
    expect(html).toContain('data-testid="phone-qr"');
    expect(html).toContain('src="data:image/svg+xml;utf8,%3Csvg%3E%3Cpath%20%2F%3E%3C%2Fsvg%3E"');
    expect(html).toContain("http://192.168.1.21:8788/?token=token-123");
    expect(html).toContain("Phone on the same Wi-Fi, or Tailscale.");
    expect(html).toContain("Anyone with this link can use Capri. Turn this off to revoke it.");
  });
});
