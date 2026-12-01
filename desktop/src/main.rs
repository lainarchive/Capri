#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{error::Error, io::ErrorKind, net::TcpListener};

#[cfg(debug_assertions)]
use std::path::PathBuf;

use serde::Serialize;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, webview::NewWindowResponse};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use uuid::Uuid;

fn main() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            app_version,
            check_update,
            install_update
        ])
        .setup(setup)
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("Relay failed to start: {error}");
        std::process::exit(1);
    }
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn Error>> {
    let data_dir = relay::server::default_data_dir()?;
    let resource_dir = app.path().resource_dir()?;
    let web_dir = resource_dir.join("web");
    #[cfg(debug_assertions)]
    let web_dir = if web_dir.join("index.html").is_file() {
        web_dir
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web/dist")
    };

    let listener = match TcpListener::bind(("127.0.0.1", 8787)) {
        Ok(listener) => listener,
        Err(error) if error.kind() == ErrorKind::AddrInUse => TcpListener::bind(("127.0.0.1", 0))?,
        Err(error) => return Err(error.into()),
    };
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let access_token = Uuid::new_v4().to_string();
    let router = tauri::async_runtime::block_on(relay::server::app(
        &data_dir,
        &web_dir,
        Vec::new(),
        Some(access_token.clone()),
    ))?;
    let app_handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let listener = match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("Relay server failed: {error}");
                app_handle.exit(1);
                return;
            }
        };
        if let Err(error) = axum::serve(listener, router).await {
            eprintln!("Relay server failed: {error}");
            app_handle.exit(1);
        }
    });

    let url = format!("http://127.0.0.1:{port}/?token={access_token}").parse()?;
    let opener_handle = app.handle().clone();
    WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
        .title("Relay")
        .decorations(false)
        .inner_size(1440.0, 900.0)
        .min_inner_size(960.0, 600.0)
        .center()
        .on_navigation({
            let opener_handle = opener_handle.clone();
            move |url| {
                if is_relay_url(url, port) {
                    true
                } else {
                    open_external_url(&opener_handle, url);
                    false
                }
            }
        })
        .on_new_window(move |url, _features| {
            if is_relay_url(&url, port) {
                NewWindowResponse::Allow
            } else {
                open_external_url(&opener_handle, &url);
                NewWindowResponse::Deny
            }
        })
        .build()?;
    Ok(())
}

#[derive(Serialize)]
struct UpdateInfo {
    version: String,
    notes: String,
}

#[tauri::command]
fn app_version(app: tauri::AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
async fn check_update(app: tauri::AppHandle) -> Result<Option<UpdateInfo>, String> {
    let updater = app
        .updater_builder()
        .build()
        .map_err(|error| error.to_string())?;
    let update = updater.check().await.map_err(|error| error.to_string())?;
    Ok(update.map(|update| UpdateInfo {
        version: update.version,
        notes: update.body.unwrap_or_default(),
    }))
}

#[tauri::command]
async fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    let updater = app
        .updater_builder()
        .build()
        .map_err(|error| error.to_string())?;
    let update = updater
        .check()
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "No update is available.".to_owned())?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|error| error.to_string())?;
    tauri::process::restart(&app.env());
}

fn is_relay_url(url: &url::Url, port: u16) -> bool {
    url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port() == Some(port)
}

fn open_external_url(app: &tauri::AppHandle, url: &url::Url) {
    if let Err(error) = app.opener().open_url(url.as_str(), None::<&str>) {
        eprintln!("Could not open external link: {error}");
    }
}
