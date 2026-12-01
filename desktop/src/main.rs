#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    error::Error,
    io::ErrorKind,
    net::TcpListener,
};

#[cfg(debug_assertions)]
use std::path::PathBuf;

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use uuid::Uuid;

fn main() {
    let result = tauri::Builder::default()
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
    let mut web_dir = resource_dir.join("web");
    #[cfg(debug_assertions)]
    if !web_dir.join("index.html").is_file() {
        web_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web/dist");
    }

    let listener = match TcpListener::bind(("127.0.0.1", 8787)) {
        Ok(listener) => listener,
        Err(error) if error.kind() == ErrorKind::AddrInUse => {
            TcpListener::bind(("127.0.0.1", 0))?
        }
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
    WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
        .title("Relay")
        .decorations(false)
        .inner_size(1440.0, 900.0)
        .min_inner_size(960.0, 600.0)
        .center()
        .build()?;
    Ok(())
}
