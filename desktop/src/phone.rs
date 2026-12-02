use std::{
    net::{IpAddr, Ipv4Addr, UdpSocket},
    process::Stdio,
    time::Duration,
};

use qrcode::{render::svg, QrCode};
use serde::Serialize;
use tauri::{AppHandle, State};
use tokio::{net::TcpListener, process::Command, sync::Mutex, task::JoinHandle, time::timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const PHONE_PORT: u16 = 8788;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PhoneUrl {
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PhoneAccessStatus {
    pub on: bool,
    pub port: u16,
    pub urls: Vec<PhoneUrl>,
    pub qr_svg: String,
}

struct PhoneRuntime {
    task: Option<JoinHandle<()>>,
    revoked: Option<CancellationToken>,
    status: PhoneAccessStatus,
}

impl Default for PhoneRuntime {
    fn default() -> Self {
        Self {
            task: None,
            revoked: None,
            status: PhoneAccessStatus {
                on: false,
                port: 0,
                urls: Vec::new(),
                qr_svg: String::new(),
            },
        }
    }
}

#[derive(Default)]
pub struct PhoneAccessState {
    runtime: Mutex<PhoneRuntime>,
}

#[tauri::command]
pub async fn phone_access_status(
    state: State<'_, PhoneAccessState>,
) -> Result<PhoneAccessStatus, String> {
    Ok(state.runtime.lock().await.status.clone())
}

#[tauri::command]
pub async fn phone_access_set(
    app: AppHandle,
    state: State<'_, PhoneAccessState>,
    server_state: State<'_, capri::api::AppState>,
    on: bool,
) -> Result<PhoneAccessStatus, String> {
    let mut runtime = state.runtime.lock().await;
    if !on {
        if let Some(revoked) = runtime.revoked.take() {
            revoked.cancel();
        }
        if let Some(task) = runtime.task.take() {
            task.abort();
        }
        runtime.status = PhoneRuntime::default().status;
        return Ok(runtime.status.clone());
    }
    if runtime.status.on {
        return Ok(runtime.status.clone());
    }

    let wifi = lan_ipv4();
    let tailscale = tailscale_ipv4().await;
    let listener = match TcpListener::bind(("0.0.0.0", PHONE_PORT)).await {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            TcpListener::bind(("0.0.0.0", 0))
                .await
                .map_err(|error| error.to_string())?
        }
        Err(error) => return Err(error.to_string()),
    };
    let port = listener
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    let token = Uuid::new_v4().to_string();
    let urls = phone_urls(port, &token, wifi, tailscale);
    let qr_svg = match urls.first() {
        Some(url) => make_qr_svg(&url.url)?,
        None => String::new(),
    };
    let allowed_hosts = allowed_hosts(wifi, tailscale);
    let (_, web_dir) = super::capri_server_dirs(&app).map_err(|error| error.to_string())?;
    let revoked = CancellationToken::new();
    let router = capri::server::router(
        server_state.inner().clone(),
        &web_dir,
        allowed_hosts,
        Some(token),
        Some(revoked.clone()),
    )
    .map_err(|error| error.to_string())?;
    let task = tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, router).await {
            eprintln!("Capri phone server failed: {error}");
        }
    });
    runtime.task = Some(task);
    runtime.revoked = Some(revoked);
    runtime.status = PhoneAccessStatus {
        on: true,
        port,
        urls,
        qr_svg,
    };
    Ok(runtime.status.clone())
}

fn lan_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("192.0.2.1", 80)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

async fn tailscale_ipv4() -> Option<Ipv4Addr> {
    let mut command = Command::new("tailscale");
    command
        .args(["ip", "-4"])
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = timeout(Duration::from_secs(2), command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8(output.stdout).ok()?;
    stdout.lines().next()?.trim().parse().ok()
}

fn allowed_hosts(wifi: Option<Ipv4Addr>, tailscale: Option<Ipv4Addr>) -> Vec<String> {
    let mut hosts = Vec::new();
    for ip in [wifi, tailscale].into_iter().flatten() {
        let host = ip.to_string();
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

fn phone_urls(
    port: u16,
    token: &str,
    wifi: Option<Ipv4Addr>,
    tailscale: Option<Ipv4Addr>,
) -> Vec<PhoneUrl> {
    let mut urls = Vec::new();
    if let Some(ip) = wifi {
        urls.push(PhoneUrl {
            label: "wifi".into(),
            url: format!("http://{ip}:{port}/?token={token}"),
        });
    }
    if let Some(ip) = tailscale {
        if Some(ip) != wifi {
            urls.push(PhoneUrl {
                label: "tailscale".into(),
                url: format!("http://{ip}:{port}/?token={token}"),
            });
        }
    }
    urls
}

fn make_qr_svg(value: &str) -> Result<String, String> {
    let code = QrCode::new(value.as_bytes()).map_err(|error| error.to_string())?;
    Ok(code.render::<svg::Color>().build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_urls_and_allowed_hosts_use_detected_ipv4_addresses() {
        let wifi = Ipv4Addr::new(192, 168, 1, 21);
        let tailscale = Ipv4Addr::new(100, 77, 5, 2);
        assert_eq!(
            phone_urls(8788, "token-123", Some(wifi), Some(tailscale)),
            vec![
                PhoneUrl {
                    label: "wifi".into(),
                    url: "http://192.168.1.21:8788/?token=token-123".into(),
                },
                PhoneUrl {
                    label: "tailscale".into(),
                    url: "http://100.77.5.2:8788/?token=token-123".into(),
                },
            ]
        );
        assert_eq!(
            allowed_hosts(Some(wifi), Some(tailscale)),
            vec!["192.168.1.21", "100.77.5.2"]
        );
        assert_eq!(allowed_hosts(Some(wifi), Some(wifi)), vec!["192.168.1.21"]);
    }

    #[test]
    fn qr_svg_is_nonempty_svg() {
        let svg = make_qr_svg("http://192.168.1.21:8788/?token=token-123").expect("QR SVG");
        assert!(!svg.is_empty());
        assert!(svg.starts_with("<?xml") || svg.starts_with("<svg"));
    }
}
