use std::{error::Error, net::SocketAddr, path::PathBuf};

use relay::server;
use tokio::net::TcpListener;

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
    let data_dir = server::default_data_dir()?;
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
    let access_token = std::env::var("RELAY_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    let app = server::app(&data_dir, &web_dir, allowed_hosts, access_token).await?;
    let listener = TcpListener::bind(address).await?;
    println!("Relay listening on http://{address}");
    axum::serve(listener, app).await?;
    Ok(())
}
