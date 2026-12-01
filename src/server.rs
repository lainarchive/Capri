use std::path::{Path, PathBuf};

use axum::Router;
use tower_http::services::{ServeDir, ServeFile};

use crate::{Result, api, store::Store};

pub async fn app(data_dir: &Path, web_dir: &Path, allowed_hosts: Vec<String>) -> Result<Router> {
    let store = Store::open(data_dir).await?;
    let api = api::router(store, allowed_hosts)?;
    let static_files =
        ServeDir::new(web_dir).not_found_service(ServeFile::new(web_dir.join("index.html")));
    Ok(api.fallback_service(static_files))
}

pub fn default_data_dir() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("RELAY_DATA_DIR") {
        return Ok(PathBuf::from(path));
    }
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("APPDATA") {
        return Ok(PathBuf::from(path).join("Relay"));
    }
    if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        return Ok(PathBuf::from(path).join("relay"));
    }
    std::env::var_os("HOME")
        .map(|path| PathBuf::from(path).join(".local/share/relay"))
        .ok_or_else(|| crate::Error::Invalid("HOME is not set.".into()))
}
