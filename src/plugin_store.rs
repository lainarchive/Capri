use std::{
    collections::HashSet,
    net::IpAddr,
    path::{Path, PathBuf},
    time::Duration,
};

use reqwest::{Client, Response, Url};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::fs;
use uuid::Uuid;

use crate::{
    plugin::{self, PluginView},
    store::Store,
};

pub const INDEX_URL: &str =
    "https://raw.githubusercontent.com/lainarchive/Capri/main/plugins/index.json";
const INDEX_LIMIT: usize = 1024 * 1024;
const FILE_LIMIT: usize = 2 * 1024 * 1024;
const FILE_COUNT_LIMIT: usize = 64;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const MANIFEST_NAME: &str = "capri-plugin.json";

#[derive(Debug, Error)]
pub enum PluginStoreError {
    #[error("Plugin store request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Plugin store returned HTTP status {0}.")]
    Status(u16),
    #[error("Plugin store I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Plugin store index JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Invalid plugin store entry: {0}")]
    Invalid(String),
    #[error(transparent)]
    Plugin(#[from] plugin::PluginError),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreIndex {
    pub version: u32,
    pub plugins: Vec<StoreEntry>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub files: Vec<StoreFile>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreFile {
    pub path: String,
    pub url: String,
    pub sha256: String,
}

pub async fn fetch_index(client: &Client) -> Result<StoreIndex, PluginStoreError> {
    fetch_index_at(client, &configured_index_url()).await
}

pub(crate) async fn fetch_index_at(
    client: &Client,
    url: &str,
) -> Result<StoreIndex, PluginStoreError> {
    let response = client.get(url).timeout(REQUEST_TIMEOUT).send().await?;
    ensure_success(&response)?;
    let body = bounded_body(response, INDEX_LIMIT, "Plugin store index exceeds 1 MB.").await?;
    let index: StoreIndex = serde_json::from_slice(&body)?;
    if index.version != 1 {
        return Err(PluginStoreError::Invalid(format!(
            "Unsupported plugin store index version {}.",
            index.version
        )));
    }
    Ok(index)
}

pub async fn install(
    store: &Store,
    client: &Client,
    entry: &StoreEntry,
) -> Result<PluginView, PluginStoreError> {
    validate_entry(entry)?;
    if let Some(installed) = plugin::list(store)
        .await?
        .into_iter()
        .find(|plugin| plugin.id == entry.id)
        && version_newer(&installed.version, &entry.version)
        && !version_newer(&entry.version, &installed.version)
    {
        return Err(PluginStoreError::Invalid(format!(
            "Installed version {} is newer than the store's {}.",
            installed.version, entry.version
        )));
    }
    let temporary_root = store.data_dir().join("tmp");
    fs::create_dir_all(&temporary_root).await?;
    let staging = temporary_root.join(format!("store-{}", Uuid::new_v4()));
    fs::create_dir(&staging).await?;

    let result = install_staged(store, client, entry, &staging).await;
    let cleanup = fs::remove_dir_all(&staging).await;
    match result {
        Err(error) => Err(error),
        Ok(plugin) => {
            cleanup?;
            Ok(plugin)
        }
    }
}

async fn install_staged(
    store: &Store,
    client: &Client,
    entry: &StoreEntry,
    staging: &Path,
) -> Result<PluginView, PluginStoreError> {
    for file in &entry.files {
        let response = client
            .get(&file.url)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        ensure_success(&response)?;
        let bytes = bounded_body(
            response,
            FILE_LIMIT,
            &format!("Plugin file '{}' exceeds 2 MB.", file.path),
        )
        .await?;
        if sha256_hex(&bytes) != file.sha256 {
            return Err(PluginStoreError::Invalid(format!(
                "SHA-256 mismatch for plugin file '{}'.",
                file.path
            )));
        }
        let path = staging.join(PathBuf::from(&file.path));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).await?;
        }
        fs::write(path, &bytes).await?;
    }

    let manifest = plugin::read_manifest(staging).await?;
    if manifest.id != entry.id || manifest.version != entry.version {
        return Err(PluginStoreError::Invalid(
            "Plugin manifest id and version must match the store entry.".into(),
        ));
    }
    Ok(plugin::install(store, staging, true).await?)
}

fn validate_entry(entry: &StoreEntry) -> Result<(), PluginStoreError> {
    if !valid_store_id(&entry.id) {
        return Err(PluginStoreError::Invalid(
            "Plugin store id must match [a-z0-9-]{1,64}.".into(),
        ));
    }
    if entry.files.len() > FILE_COUNT_LIMIT {
        return Err(PluginStoreError::Invalid(
            "Plugin store entries may contain at most 64 files.".into(),
        ));
    }
    let mut paths = HashSet::new();
    let mut has_manifest = false;
    for file in &entry.files {
        if !valid_relative_path(&file.path) {
            return Err(PluginStoreError::Invalid(format!(
                "Invalid plugin store path '{}'.",
                file.path
            )));
        }
        if !paths.insert(file.path.as_str()) {
            return Err(PluginStoreError::Invalid(format!(
                "Duplicate plugin store path '{}'.",
                file.path
            )));
        }
        validate_file_url(&file.url)?;
        if !valid_sha256(&file.sha256) {
            return Err(PluginStoreError::Invalid(format!(
                "Invalid SHA-256 for plugin file '{}'.",
                file.path
            )));
        }
        has_manifest |= file.path == MANIFEST_NAME;
    }
    if !has_manifest {
        return Err(PluginStoreError::Invalid(
            "Plugin store entry must include capri-plugin.json.".into(),
        ));
    }
    Ok(())
}

pub(crate) fn version_newer(candidate: &str, installed: &str) -> bool {
    fn parts(version: &str) -> (&str, Option<&str>) {
        let Some((index, separator)) = version
            .char_indices()
            .find(|(_, character)| matches!(*character, '-' | '+'))
        else {
            return (version, None);
        };
        let core = &version[..index];
        if separator == '-' {
            let suffix = &version[index + 1..];
            let prerelease = match suffix.split_once('+') {
                Some((prerelease, _)) => prerelease,
                None => suffix,
            };
            (core, Some(prerelease))
        } else {
            (core, None)
        }
    }

    fn numeric_parts(version: &str) -> Option<Vec<&str>> {
        let parts = version.split('.').collect::<Vec<_>>();
        parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then_some(parts)
    }
    let (candidate_core, candidate_prerelease) = parts(candidate);
    let (installed_core, installed_prerelease) = parts(installed);
    let (Some(candidate_parts), Some(installed_parts)) =
        (numeric_parts(candidate_core), numeric_parts(installed_core))
    else {
        return candidate != installed;
    };
    for index in 0..candidate_parts.len().max(installed_parts.len()) {
        let candidate_part = match candidate_parts.get(index) {
            Some(part) => *part,
            None => "0",
        }
        .trim_start_matches('0');
        let installed_part = match installed_parts.get(index) {
            Some(part) => *part,
            None => "0",
        }
        .trim_start_matches('0');
        let candidate_part = if candidate_part.is_empty() {
            "0"
        } else {
            candidate_part
        };
        let installed_part = if installed_part.is_empty() {
            "0"
        } else {
            installed_part
        };
        if candidate_part.len() != installed_part.len() {
            return candidate_part.len() > installed_part.len();
        }
        if candidate_part != installed_part {
            return candidate_part > installed_part;
        }
    }
    match (candidate_prerelease, installed_prerelease) {
        (None, Some(_)) => true,
        (Some(_), None) | (None, None) => false,
        (Some(candidate), Some(installed)) => candidate > installed,
    }
}

fn valid_store_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn valid_relative_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && !(bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

fn validate_file_url(value: &str) -> Result<(), PluginStoreError> {
    let url = Url::parse(value)
        .map_err(|_| PluginStoreError::Invalid("Plugin file URL is invalid.".into()))?;
    let has_credentials = !url.username().is_empty() || url.password().is_some();
    let host = url.host_str().unwrap_or_default();
    let loopback = host
        .parse::<IpAddr>()
        .is_ok_and(|address| address.is_loopback())
        || host.eq_ignore_ascii_case("localhost")
        || host.eq_ignore_ascii_case("localhost.")
        || host.to_ascii_lowercase().ends_with(".localhost");
    if has_credentials || !(url.scheme() == "https" || (url.scheme() == "http" && loopback)) {
        return Err(PluginStoreError::Invalid(
            "Plugin file URLs must use HTTPS; HTTP is allowed only for loopback hosts.".into(),
        ));
    }
    Ok(())
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn ensure_success(response: &reqwest::Response) -> Result<(), PluginStoreError> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(PluginStoreError::Status(response.status().as_u16()))
    }
}

async fn bounded_body(
    mut response: Response,
    limit: usize,
    error: &str,
) -> Result<Vec<u8>, PluginStoreError> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(PluginStoreError::Invalid(error.into()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(PluginStoreError::Invalid(error.into()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub(crate) fn configured_index_url() -> String {
    let override_url = if cfg!(debug_assertions) {
        std::env::var("CAPRI_PLUGIN_INDEX_URL").ok()
    } else {
        None
    };
    select_index_url(cfg!(debug_assertions), override_url.as_deref()).to_owned()
}

fn select_index_url(debug_build: bool, env_url: Option<&str>) -> &str {
    match (debug_build, env_url) {
        (true, Some(url)) => match Url::parse(url) {
            Ok(parsed)
                if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() =>
            {
                url
            }
            _ => INDEX_URL,
        },
        _ => INDEX_URL,
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, sync::Arc};

    use axum::{
        Router,
        body::Body,
        extract::{OriginalUri, State},
        http::StatusCode,
        response::{IntoResponse, Response},
        routing::get,
    };
    use serde_json::json;
    use tokio::{net::TcpListener, task::JoinHandle};

    use super::*;

    const TEST_MANIFEST: &str = r#"{"id":"word-count","name":"Word Count","version":"1.0.0","description":"Count words.","tools":[],"skills":[],"mcp":[],"panels":[]}"#;
    const COUNT_SCRIPT: &[u8] = b"export default 1;\n";

    async fn mock_store(files: Vec<(&str, Vec<u8>)>) -> (String, JoinHandle<()>) {
        let files = Arc::new(
            files
                .into_iter()
                .map(|(path, bytes)| (path.to_owned(), bytes))
                .collect::<HashMap<_, _>>(),
        );
        let app = Router::new()
            .route("/{*path}", get(serve_file))
            .with_state(files);
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("mock listener");
        let address = listener.local_addr().expect("mock address");
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("mock server");
        });
        (format!("http://{address}"), server)
    }

    async fn serve_file(
        State(files): State<Arc<HashMap<String, Vec<u8>>>>,
        OriginalUri(uri): OriginalUri,
    ) -> Response {
        match files.get(uri.path()) {
            Some(bytes) => (StatusCode::OK, Body::from(bytes.clone())).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        }
    }

    fn sample_manifest(id: &str, version: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "id":id,
            "name":"Word Count",
            "version":version,
            "description":"Count words.",
            "tools":[],
            "skills":[],
            "mcp":[],
            "panels":[]
        }))
        .expect("manifest JSON")
    }

    fn entry(base: &str, files: &[(&str, &[u8])]) -> StoreEntry {
        StoreEntry {
            id: "word-count".into(),
            name: "Word Count".into(),
            version: "1.0.0".into(),
            description: "Count words.".into(),
            author: "Capri".into(),
            files: files
                .iter()
                .map(|(path, bytes)| StoreFile {
                    path: path.trim_start_matches('/').into(),
                    url: format!("{base}{path}"),
                    sha256: sha256_hex(bytes),
                })
                .collect(),
        }
    }

    async fn assert_staging_is_empty(data_dir: &Path) {
        let mut entries = fs::read_dir(data_dir.join("tmp"))
            .await
            .expect("staging parent exists");
        assert!(
            entries
                .next_entry()
                .await
                .expect("read staging parent")
                .is_none()
        );
    }

    #[test]
    fn index_url_override_is_debug_only_and_must_be_http() {
        assert_eq!(
            select_index_url(true, Some("http://127.0.0.1:8912/index.json")),
            "http://127.0.0.1:8912/index.json"
        );
        assert_eq!(
            select_index_url(false, Some("https://example.test/index")),
            INDEX_URL
        );
        assert_eq!(select_index_url(true, Some("file:///tmp/index")), INDEX_URL);
    }

    #[test]
    fn version_newer_compares_numeric_parts_and_prereleases() {
        assert!(version_newer("1.10.0", "1.9.0"));
        assert!(!version_newer("1.0", "1.0.0"));
        assert!(version_newer("1.0.0", "1.0.0-rc.1"));
        assert!(version_newer("1.0.0-rc.2", "1.0.0-rc.1"));
        assert!(!version_newer("1.0.0-rc.1", "1.0.0"));
        assert!(!version_newer("1.0.0+build.2", "1.0.0+build.1"));
    }

    #[test]
    fn version_newer_falls_back_for_non_numeric_versions() {
        assert!(version_newer("beta.2", "beta.1"));
        assert!(version_newer("beta.1", "beta.2"));
        assert!(!version_newer("beta.1", "beta.1"));
    }

    #[tokio::test]
    async fn installs_hashed_plugin_disabled_and_removes_staging() {
        let manifest = sample_manifest("word-count", "1.0.0");
        let (base, server) = mock_store(vec![
            ("/capri-plugin.json", manifest.clone()),
            ("/count.mjs", COUNT_SCRIPT.to_vec()),
        ])
        .await;
        let entry = entry(
            &base,
            &[
                ("/capri-plugin.json", &manifest),
                ("/count.mjs", COUNT_SCRIPT),
            ],
        );
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        let plugin = install(&store, &Client::new(), &entry)
            .await
            .expect("install");

        assert_eq!(plugin.id, "word-count");
        assert!(!plugin.enabled);
        assert!(
            !crate::plugin::list(&store)
                .await
                .expect("installed plugins")[0]
                .enabled
        );
        assert_staging_is_empty(store.data_dir()).await;
        server.abort();
    }

    #[tokio::test]
    async fn release_and_non_numeric_versions_are_not_refused_as_downgrades() {
        for (installed_version, store_version) in [("1.0.0-rc.1", "1.0.0"), ("beta.2", "beta.1")] {
            let installed_manifest = sample_manifest("word-count", installed_version);
            let store_manifest = sample_manifest("word-count", store_version);
            let (base, server) = mock_store(vec![
                ("/installed.json", installed_manifest.clone()),
                ("/store.json", store_manifest.clone()),
                ("/count.mjs", COUNT_SCRIPT.to_vec()),
            ])
            .await;
            let data = tempfile::tempdir().expect("data directory");
            let store = Store::open(data.path()).await.expect("store");
            let mut installed_entry = entry(
                &base,
                &[
                    ("/installed.json", &installed_manifest),
                    ("/count.mjs", COUNT_SCRIPT),
                ],
            );
            installed_entry.files[0].path = MANIFEST_NAME.into();
            installed_entry.version = installed_version.into();
            install(&store, &Client::new(), &installed_entry)
                .await
                .expect("install existing version");

            let mut store_entry = entry(
                &base,
                &[
                    ("/store.json", &store_manifest),
                    ("/count.mjs", COUNT_SCRIPT),
                ],
            );
            store_entry.files[0].path = MANIFEST_NAME.into();
            store_entry.version = store_version.into();
            install(&store, &Client::new(), &store_entry)
                .await
                .expect("install store version");
            let plugins = plugin::list(&store).await.expect("list installed plugins");
            assert_eq!(plugins[0].version, store_version);
            server.abort();
        }
    }

    #[tokio::test]
    async fn refuses_to_downgrade_an_installed_plugin() {
        let installed_manifest = sample_manifest("word-count", "1.10.0");
        let (base, server) = mock_store(vec![
            ("/capri-plugin.json", installed_manifest.clone()),
            ("/count.mjs", COUNT_SCRIPT.to_vec()),
        ])
        .await;
        let mut installed_entry = entry(
            &base,
            &[
                ("/capri-plugin.json", &installed_manifest),
                ("/count.mjs", COUNT_SCRIPT),
            ],
        );
        installed_entry.version = "1.10.0".into();
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        install(&store, &Client::new(), &installed_entry)
            .await
            .expect("initial install");

        let older_manifest = sample_manifest("word-count", "1.9.0");
        let mut older_entry = entry(
            "https://example.test",
            &[
                ("/capri-plugin.json", &older_manifest),
                ("/count.mjs", COUNT_SCRIPT),
            ],
        );
        older_entry.version = "1.9.0".into();
        let error = install(&store, &Client::new(), &older_entry)
            .await
            .err()
            .expect("downgrade rejected");

        assert!(
            error
                .to_string()
                .contains("Installed version 1.10.0 is newer than the store's 1.9.0.")
        );
        assert_staging_is_empty(store.data_dir()).await;
        server.abort();
    }

    #[tokio::test]
    async fn rejects_hash_mismatch_and_cleans_staging() {
        let manifest = sample_manifest("word-count", "1.0.0");
        let (base, server) = mock_store(vec![
            ("/capri-plugin.json", manifest.clone()),
            ("/count.mjs", COUNT_SCRIPT.to_vec()),
        ])
        .await;
        let mut entry = entry(
            &base,
            &[
                ("/capri-plugin.json", &manifest),
                ("/count.mjs", COUNT_SCRIPT),
            ],
        );
        entry.files[1].sha256 = "0".repeat(64);
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");

        let error = install(&store, &Client::new(), &entry)
            .await
            .err()
            .expect("hash mismatch");
        assert!(error.to_string().contains("SHA-256 mismatch"));
        assert_staging_is_empty(store.data_dir()).await;
        server.abort();
    }

    #[tokio::test]
    async fn rejects_parent_and_absolute_paths() {
        for path in ["../x", "/etc/passwd"] {
            let mut entry = entry(
                "https://example.test",
                &[("/capri-plugin.json", TEST_MANIFEST.as_bytes())],
            );
            entry.files[0].path = path.into();
            let data = tempfile::tempdir().expect("data directory");
            let store = Store::open(data.path()).await.expect("store");
            assert!(install(&store, &Client::new(), &entry).await.is_err());
        }
    }

    #[tokio::test]
    async fn rejects_non_loopback_http_urls() {
        let mut entry = entry(
            "http://example.test",
            &[("/capri-plugin.json", TEST_MANIFEST.as_bytes())],
        );
        entry.files[0].url = "http://example.test/capri-plugin.json".into();
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        assert!(
            install(&store, &Client::new(), &entry)
                .await
                .err()
                .expect("non-loopback HTTP")
                .to_string()
                .contains("HTTPS")
        );
    }

    #[tokio::test]
    async fn rejects_oversized_files_while_reading_the_response() {
        let manifest = sample_manifest("word-count", "1.0.0");
        let oversized = vec![b'x'; FILE_LIMIT + 1];
        let (base, server) = mock_store(vec![
            ("/capri-plugin.json", manifest.clone()),
            ("/large.bin", oversized.clone()),
        ])
        .await;
        let entry = entry(
            &base,
            &[
                ("/capri-plugin.json", &manifest),
                ("/large.bin", &oversized),
            ],
        );
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        let error = install(&store, &Client::new(), &entry)
            .await
            .err()
            .expect("oversized file");

        assert!(error.to_string().contains("exceeds 2 MB"));
        assert_staging_is_empty(store.data_dir()).await;
        server.abort();
    }

    #[tokio::test]
    async fn rejects_id_or_version_mismatches_and_cleans_staging() {
        for (entry_id, entry_version, manifest) in [
            (
                "another-plugin",
                "1.0.0",
                sample_manifest("word-count", "1.0.0"),
            ),
            (
                "word-count",
                "2.0.0",
                sample_manifest("word-count", "1.0.0"),
            ),
        ] {
            let (base, server) = mock_store(vec![("/capri-plugin.json", manifest.clone())]).await;
            let mut entry = entry(&base, &[("/capri-plugin.json", &manifest)]);
            entry.id = entry_id.into();
            entry.version = entry_version.into();
            let data = tempfile::tempdir().expect("data directory");
            let store = Store::open(data.path()).await.expect("store");

            assert!(
                install(&store, &Client::new(), &entry)
                    .await
                    .err()
                    .expect("manifest mismatch")
                    .to_string()
                    .contains("manifest id and version")
            );
            assert_staging_is_empty(store.data_dir()).await;
            server.abort();
        }
    }

    #[tokio::test]
    async fn requires_the_manifest_file() {
        let (base, server) = mock_store(vec![("/count.mjs", COUNT_SCRIPT.to_vec())]).await;
        let entry = entry(&base, &[("/count.mjs", COUNT_SCRIPT)]);
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        assert!(
            install(&store, &Client::new(), &entry)
                .await
                .err()
                .expect("missing manifest")
                .to_string()
                .contains("must include capri-plugin.json")
        );
        server.abort();
    }

    #[tokio::test]
    async fn fetch_index_rejects_unsupported_versions_and_large_bodies() {
        let (base, server) = mock_store(vec![(
            "/index.json",
            br#"{"version":2,"plugins":[]}"#.to_vec(),
        )])
        .await;
        assert!(
            fetch_index_at(&Client::new(), &format!("{base}/index.json"))
                .await
                .expect_err("unsupported version")
                .to_string()
                .contains("Unsupported plugin store index version")
        );
        server.abort();

        let (base, server) = mock_store(vec![("/index.json", vec![b' '; INDEX_LIMIT + 1])]).await;
        assert!(
            fetch_index_at(&Client::new(), &format!("{base}/index.json"))
                .await
                .expect_err("oversized index")
                .to_string()
                .contains("exceeds 1 MB")
        );
        server.abort();

        let (base, server) = mock_store(Vec::new()).await;
        assert!(
            fetch_index_at(&Client::new(), &format!("{base}/missing.json"))
                .await
                .expect_err("non-success status")
                .to_string()
                .contains("HTTP status 404")
        );
        server.abort();
    }

    #[tokio::test]
    async fn committed_index_hashes_match_the_example_plugin_files() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let index: StoreIndex = serde_json::from_slice(
            &fs::read(root.join("plugins/index.json"))
                .await
                .expect("index"),
        )
        .expect("valid index");
        assert_eq!(index.version, 1);
        let entry = index
            .plugins
            .iter()
            .find(|entry| entry.id == "word-count")
            .expect("word-count entry");
        let mut paths = entry
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>();
        paths.sort_unstable();
        assert_eq!(
            paths,
            vec!["SKILL.md", "capri-plugin.json", "count.mjs", "panel.html"]
        );
        let plugin_dir = root.join("examples/plugins/word-count");
        for file in &entry.files {
            let bytes = fs::read(plugin_dir.join(&file.path))
                .await
                .expect("example file");
            assert_eq!(sha256_hex(&bytes), file.sha256, "{}", file.path);
        }
    }
}
