use std::{error::Error, net::SocketAddr, path::PathBuf};

use relay::{api, store::Store};
use tokio::net::TcpListener;
use tower_http::services::{ServeDir, ServeFile};

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("Relay failed: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let address = std::env::var("RELAY_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8787".into())
        .parse::<SocketAddr>()?;
    let data_dir = data_dir()?;
    let web_dir = std::env::var_os("RELAY_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("./web/dist"));
    let allowed_hosts = std::env::var("RELAY_ALLOWED_HOSTS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(str::to_owned)
        .collect();
    let store = Store::open(&data_dir).await?;
    let api = api::router(store, allowed_hosts)?;
    let static_files =
        ServeDir::new(&web_dir).not_found_service(ServeFile::new(web_dir.join("index.html")));
    let app = api.fallback_service(static_files);
    let listener = TcpListener::bind(address).await?;
    println!("Relay listening on http://{address}");
    axum::serve(listener, app).await?;
    Ok(())
}

fn data_dir() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(path) = std::env::var_os("RELAY_DATA_DIR") {
        return Ok(PathBuf::from(path));
    }
    if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        return Ok(PathBuf::from(path).join("relay"));
    }
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    Ok(PathBuf::from(home).join(".local/share/relay"))
}
