use std::{
    collections::{BTreeMap, HashMap, HashSet},
    convert::Infallible,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path as PathParam, Query, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;
use tokio::{io::AsyncReadExt, process::Command};
use tokio_stream::{StreamExt, wrappers::UnboundedReceiverStream};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    Error, Result, command_path::resolve_executable, mcp,
    provider::{self, ChatMessage, ProviderKind, ProviderView},
    store::{
        Agent, Autonomy, ChatMessage as StoredMessage, Effort, GraphAttempt,
        GraphNode, GraphRun, Image, McpServer, McpTransport, Mode, BrowserEngine, BrowserSettings,
        DevinSettings, Provider, ProviderLimits, RouteEntry, SandboxSettings, Store, now_seconds,
        TeamSettings, Thread, ToolRun, Usage, VoiceSettings, now_ms,
    },
};

const BODY_LIMIT: usize = 24 * 1024 * 1024;
const READ_FILE_MAX_BYTES: usize = 256 * 1024;
const READ_FILE_TRUNCATION: &str = "\n[truncated]";
const TEAM_MESSAGE_MAX_BYTES: usize = 64 * 1024 - 1;
const TEAM_MESSAGE_TRUNCATION: &str = "\n…[truncated]";
const TEAM_PAYLOAD_MAX_BYTES: usize = 1536 * 1024;
const TEAM_MESSAGE_LIMIT: usize = 2_000;
static SANDBOX_RUN_ID: AtomicU64 = AtomicU64::new(0);
type ApprovalKey = (String, String);
pub(crate) type ApprovalMap = Arc<tokio::sync::Mutex<HashMap<ApprovalKey, oneshot::Sender<bool>>>>;
type ClarificationMap = Arc<tokio::sync::Mutex<HashMap<ApprovalKey, oneshot::Sender<String>>>>;
type TeamThreadLocks =
    Arc<tokio::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>;
type DesktopBridge = dyn Fn(&str, &Value) -> std::result::Result<Value, String> + Send + Sync;

fn new_team_thread_locks() -> TeamThreadLocks {
    Arc::new(tokio::sync::Mutex::new(HashMap::new()))
}

#[derive(Clone)]
pub struct AppState {
    pub(crate) store: Store,
    desktop_bridge: Option<Arc<DesktopBridge>>,
    client: reqwest::Client,
    models_dev_client: reqwest::Client,
    models_dev: ModelsDevCache,
    raw_file_lock: Arc<tokio::sync::Mutex<()>>,
    team_client: reqwest::Client,
    team_locks: TeamThreadLocks,
    running: Arc<Mutex<HashMap<String, CancellationToken>>>,
    pub(crate) approvals: ApprovalMap,
    pub(crate) session_auto_approve: Arc<tokio::sync::Mutex<HashSet<String>>>,
    pub(crate) cooldowns: Arc<tokio::sync::Mutex<HashMap<String, u64>>>,
    browser_origins: Arc<tokio::sync::Mutex<HashMap<String, bool>>>,
    clarifications: ClarificationMap,
}

#[derive(Clone, Copy, PartialEq)]
struct ModelMetadata {
    context_length: Option<u64>,
    price: Option<crate::store::ModelPrice>,
}

type ModelsDevCache = Arc<tokio::sync::Mutex<Option<(Instant, BTreeMap<String, ModelMetadata>)>>>;

#[derive(Deserialize)]
struct ModelsDevModel {
    id: Option<String>,
    canonical_model_id: Option<String>,
    limit: Option<ModelsDevLimit>,
    cost: Option<ModelsDevCost>,
}

#[derive(Deserialize)]
struct ModelsDevLimit {
    context: Option<u64>,
}

#[derive(Deserialize)]
struct ModelsDevCost {
    input: Option<f64>,
    output: Option<f64>,
}

#[derive(Deserialize)]
struct ModelsDevProvider {
    #[serde(default)]
    models: BTreeMap<String, ModelsDevModel>,
}

impl AppState {
    pub(crate) fn new(store: Store) -> Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(provider::CONNECT_TIMEOUT)
            .read_timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let models_dev_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let team_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("capri-team")
            .build()?;
        Ok(Self {
            store,
            desktop_bridge: None,
            client,
            models_dev_client,
            models_dev: Arc::new(tokio::sync::Mutex::new(None)),
            raw_file_lock: Arc::new(tokio::sync::Mutex::new(())),
            team_client,
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            browser_origins: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        })
    }

    pub fn with_desktop_bridge(
        mut self,
        handler: impl Fn(&str, &Value) -> std::result::Result<Value, String> + Send + Sync + 'static,
    ) -> Self {
        self.desktop_bridge = Some(Arc::new(handler));
        self
    }

    pub(crate) fn desktop_bridge(
        &self,
        op: &str,
        params: &Value,
    ) -> std::result::Result<Value, String> {
        let handler = self
            .desktop_bridge
            .as_ref()
            .ok_or_else(|| "This operation requires the Capri desktop app.".to_owned())?;
        handler(op, params)
    }
}

pub(crate) async fn bridge_voice_info(state: &AppState) -> Value {
    crate::voice::info(&state.store).await
}

pub(crate) async fn bridge_voice_transcribe(
    state: &AppState,
    data_base64: &str,
    mime: &str,
) -> std::result::Result<Value, String> {
    crate::voice::transcribe(&state.client, &state.store, data_base64, mime)
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
impl AppState {
    pub(crate) fn test(store: Store) -> Self {
        Self {
            store,
            desktop_bridge: None,
            client: reqwest::Client::new(),
            models_dev_client: reqwest::Client::new(),
            models_dev: Arc::new(tokio::sync::Mutex::new(None)),
            raw_file_lock: Arc::new(tokio::sync::Mutex::new(())),
            team_client: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent("capri-team")
                .build()
                .expect("team test client"),
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            browser_origins: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        }
    }
}

fn models_dev_catalog(
    providers: BTreeMap<String, ModelsDevProvider>,
) -> BTreeMap<String, ModelMetadata> {
    let mut catalog = BTreeMap::new();
    let mut ambiguous = HashSet::new();
    for provider in providers.into_values() {
        for (key, model) in provider.models {
            let metadata = ModelMetadata {
                context_length: model.limit.and_then(|limit| limit.context),
                price: model.cost.and_then(|cost| {
                    Some(crate::store::ModelPrice {
                        input_per_mtok: cost.input?,
                        output_per_mtok: cost.output?,
                    })
                }),
            };
            for alias in [
                Some(key.as_str()),
                model.id.as_deref(),
                model.canonical_model_id.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                let alias = alias.to_owned();
                if ambiguous.contains(&alias) {
                    continue;
                }
                match catalog.get(&alias).copied() {
                    Some(existing) if existing != metadata => {
                        catalog.remove(&alias);
                        ambiguous.insert(alias);
                    }
                    Some(_) => {}
                    None => {
                        catalog.insert(alias, metadata);
                    }
                }
            }
        }
    }
    catalog
}

fn models_dev_match(
    catalog: &BTreeMap<String, ModelMetadata>,
    model: &str,
) -> Option<ModelMetadata> {
    catalog
        .get(model)
        .copied()
        .or_else(|| model.rsplit_once('/').and_then(|(_, short)| catalog.get(short).copied()))
}

impl AppState {
    async fn models_dev(&self) -> Option<BTreeMap<String, ModelMetadata>> {
        let mut cache = self.models_dev.lock().await;
        if let Some((fetched_at, catalog)) = cache.as_ref()
            && fetched_at.elapsed() < Duration::from_secs(24 * 60 * 60)
        {
            return Some(catalog.clone());
        }
        let response = self
            .models_dev_client
            .get("https://models.dev/api.json")
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let providers = response.json::<BTreeMap<String, ModelsDevProvider>>().await.ok()?;
        let catalog = models_dev_catalog(providers);
        *cache = Some((Instant::now(), catalog.clone()));
        Some(catalog)
    }
}

struct RunningGuard {
    running: Arc<Mutex<HashMap<String, CancellationToken>>>,
    thread_id: String,
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        lock_running(&self.running).remove(&self.thread_id);
    }
}

fn lock_running(
    running: &Mutex<HashMap<String, CancellationToken>>,
) -> std::sync::MutexGuard<'_, HashMap<String, CancellationToken>> {
    match running.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(crate) fn thread_running(state: &AppState, id: &str) -> bool {
    lock_running(&state.running).contains_key(id)
}

pub fn router(store: Store, allowed_hosts: Vec<String>) -> Result<Router> {
    router_with_state(AppState::new(store)?, allowed_hosts)
}

pub(crate) fn router_with_state(state: AppState, allowed_hosts: Vec<String>) -> Result<Router> {
    let allowed_hosts = allowed_hosts
        .into_iter()
        .map(|host| {
            host.trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_ascii_lowercase()
        })
        .filter(|host| !host.is_empty())
        .collect();
    Ok(Router::new()
        .route("/bridge", get(crate::bridge::upgrade))
        .route("/api/health", get(health))
        .route("/api/providers", get(list_providers).post(create_provider))
        .route("/api/pools", get(get_pools))
        .route("/api/lanes", get(get_lanes).put(put_lanes))
        .route("/api/local-providers", get(local_providers))
        .route(
            "/api/local-providers/{id}/connect",
            post(connect_local_provider),
        )
        .route("/api/ollama", get(ollama_status))
        .route("/api/ollama/connect", post(ollama_connect))
        .route("/api/ollama/pull", post(ollama_pull))
        .route(
            "/api/settings/voice",
            get(get_voice_settings)
                .put(update_voice_settings)
                .patch(update_voice_settings),
        )
        .route(
            "/api/settings/devin",
            get(get_devin_settings).put(update_devin_settings),
        )
        .route(
            "/api/team/settings",
            get(get_team_settings).put(update_team_settings),
        )
        .route("/api/team/test", post(test_team_server))
        .route("/api/team/threads", get(list_team_threads))
        .route("/api/team/threads/{id}", get(get_team_thread))
        .route("/api/team/threads/{id}/comments", post(post_team_comment))
        .route("/api/threads/{id}/share", put(update_thread_sharing))
        .route(
            "/api/threads/{id}/goal",
            put(put_thread_goal).delete(delete_thread_goal),
        )
        .route("/api/threads/{id}/check-loop", put(put_thread_check_loop))
        .route(
            "/api/devin/messages",
            get(get_devin_messages).post(post_devin_message),
        )
        .route("/api/providers/test", post(test_provider))
        .route(
            "/api/sandbox",
            get(get_sandbox).put(update_sandbox),
        )
        .route("/api/sandbox/test", post(test_sandbox))
        .route(
            "/api/settings/general",
            get(get_general_settings).put(update_general_settings),
        )
        .route("/api/mcp", get(list_mcp_servers).post(create_mcp_server))
        .route(
            "/api/mcp/{id}",
            patch(patch_mcp_server).delete(delete_mcp_server),
        )
        .route("/api/mcp/{id}/tools", post(list_mcp_tools))
        .route(
            "/api/providers/{id}",
            patch(patch_provider).delete(delete_provider),
        )
        .route("/api/providers/{id}/models", post(refresh_models))
        .route("/api/agents", get(list_agents).post(create_agent))
        .route("/api/agents/{id}", patch(patch_agent).delete(delete_agent))
        .route("/api/threads", get(list_threads).post(create_thread))
        .route(
            "/api/projects/scripts",
            get(get_project_scripts).put(put_project_scripts),
        )
        .route(
            "/api/browser",
            get(get_browser_settings).put(put_browser_settings),
        )
        .route("/api/browser/install", post(install_browser))
        .route(
            "/api/threads/{id}",
            get(get_thread).patch(patch_thread).delete(delete_thread),
        )
        .route("/api/threads/{id}/messages", post(post_message))
        .route("/api/threads/{id}/resume", post(resume_thread))
        .route("/api/threads/{id}/run", axum::routing::delete(dismiss_thread_run))
        .route("/api/threads/{id}/stop", post(stop_thread))
        .route("/api/threads/{id}/shell", post(shell_thread))
        .route("/api/threads/{id}/files", get(search_thread_files))
        .route(
            "/api/threads/{id}/raw",
            get(get_thread_raw).put(put_thread_raw),
        )
        .route(
            "/api/threads/{id}/artifacts/{name}",
            get(get_thread_artifact),
        )
        .route("/api/threads/{id}/compact", post(compact_thread))
        .route("/api/threads/{id}/rewind", post(rewind_thread))
        .route(
            "/api/threads/{id}/approvals/{call_id}",
            post(resolve_approval),
        )
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(middleware::from_fn_with_state(allowed_hosts, host_guard))
        .with_state(state))
}

async fn host_guard(
    State(allowed_hosts): State<Vec<String>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<axum::http::uri::Authority>().ok())
        .map(|authority| {
            authority
                .host()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_ascii_lowercase()
        });
    let allowed = host.is_some_and(|host| {
        matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1")
            || allowed_hosts.iter().any(|allowed| allowed == &host)
    });
    if allowed {
        next.run(request).await
    } else {
        StatusCode::FORBIDDEN.into_response()
    }
}

#[derive(Debug)]
struct ApiError(Error);

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        Self(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message, code) = match self.0 {
            Error::Invalid(message) => (StatusCode::BAD_REQUEST, message, None),
            Error::NotFound(message) => (StatusCode::NOT_FOUND, message, None),
            Error::Busy(message) => (StatusCode::CONFLICT, message, None),
            Error::StaleFile(message) => (StatusCode::CONFLICT, message, None),
            Error::ConversationChanged => (
                StatusCode::CONFLICT,
                "Capri's conversation changed — paste the new session ID in Settings > Devin.".into(),
                Some("conversation_changed"),
            ),
            Error::Upstream(message) => (StatusCode::BAD_GATEWAY, message, None),
            Error::ProviderStatus { message, .. } => (StatusCode::BAD_GATEWAY, message, None),
            Error::Http(_) => (StatusCode::BAD_GATEWAY, "Provider request failed.".into(), None,
            ),
            Error::Io(_) | Error::Json(_) => (StatusCode::BAD_GATEWAY, "Storage operation failed.".into(), None,
            ),
        };
        let body = match code {
            Some(code) => json!({ "error": message, "code": code }),
            None => json!({ "error": message }),
        };
        (status, Json(body)).into_response()
    }
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

async fn ollama_status() -> Json<crate::ollama::Status> {
    Json(crate::ollama::local_status().await)
}

async fn ollama_connect(
    State(state): State<AppState>,
) -> std::result::Result<Json<ProviderView>, ApiError> {
    let provider = crate::ollama::connect(&state.store).await?;
    Ok(Json(provider::view(&provider)))
}

#[derive(Serialize)]
struct LocalProviderStatus {
    id: &'static str,
    running: bool,
    base_url: &'static str,
    models: Vec<String>,
}

async fn local_providers(State(state): State<AppState>) -> Json<Vec<LocalProviderStatus>> {
    let (ollama, lmstudio, vllm) = tokio::join!(
        probe_local_provider(&state, "ollama"),
        probe_local_provider(&state, "lmstudio"),
        probe_local_provider(&state, "vllm"),
    );
    Json(vec![ollama, lmstudio, vllm])
}

async fn probe_local_provider(state: &AppState, id: &'static str) -> LocalProviderStatus {
    let (base_url, endpoint, ollama) = match id {
        "ollama" => ("http://localhost:11434/v1", "http://localhost:11434/api/tags", true),
        "lmstudio" => ("http://localhost:1234/v1/", "http://localhost:1234/v1/models", false),
        _ => ("http://localhost:8000/v1/", "http://localhost:8000/v1/models", false),
    };
    probe_local_provider_at(state, id, base_url, endpoint, ollama).await
}

async fn probe_local_provider_at(
    state: &AppState,
    id: &'static str,
    base_url: &'static str,
    endpoint: &str,
    ollama: bool,
) -> LocalProviderStatus {
    let value = tokio::time::timeout(
        Duration::from_millis(1500),
        async {
            let response = state.client.get(endpoint).send().await.ok()?;
            if !response.status().is_success() {
                return None;
            }
            response.json::<Value>().await.ok()
        },
    )
    .await;
    let Some(value) = value.ok().flatten() else {
        return LocalProviderStatus {
            id,
            running: false,
            base_url,
            models: Vec::new(),
        };
    };
    let rows = if ollama {
        value.get("models").and_then(Value::as_array)
    } else {
        value.get("data").and_then(Value::as_array)
    };
    let models = rows
        .into_iter()
        .flatten()
        .filter_map(|row| {
            row.get("id")
                .or_else(|| row.get("name"))
                .or_else(|| row.get("model"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    LocalProviderStatus {
        id,
        running: true,
        base_url,
        models,
    }
}

async fn connect_local_provider(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<Json<ProviderView>, ApiError> {
    let id: &'static str = match id.as_str() {
        "ollama" => "ollama",
        "lmstudio" => "lmstudio",
        "vllm" => "vllm",
        _ => return Err(Error::NotFound("Local provider not found.".into()).into()),
    };
    let local = probe_local_provider(&state, id).await;
    if !local.running {
        return Err(Error::Upstream("Local provider is not running.".into()).into());
    }
    let name = match id {
        "ollama" => "Ollama",
        "lmstudio" => "LM Studio",
        _ => "vLLM",
    };
    let mut stored = state.store.state.lock().await;
    let provider = crate::ollama::upsert_openai_provider(
        &mut stored,
        id,
        name,
        local.base_url,
        local.models,
    );
    state.store.save(&stored).await?;
    Ok(Json(provider::view(&provider)))
}

#[derive(Deserialize)]
struct ProjectPathQuery {
    project: String,
}

async fn canonical_project_key(project: &str) -> Result<String> {
    let canonical = tokio::fs::canonicalize(project)
        .await
        .map_err(|_| Error::NotFound("Project folder not found.".into()))?;
    if !canonical.is_dir() {
        return Err(Error::Invalid("Project folder not found.".into()));
    }
    Ok(canonical.to_string_lossy().into_owned())
}

async fn get_project_scripts(
    State(state): State<AppState>,
    Query(query): Query<ProjectPathQuery>,
) -> std::result::Result<Json<crate::store::ProjectScripts>, ApiError> {
    let key = canonical_project_key(&query.project).await?;
    let mut scripts = state
        .store
        .state
        .lock()
        .await
        .project_scripts
        .get(&key)
        .cloned()
        .unwrap_or_default();
    if scripts.check.as_deref().is_none_or(|check| check.trim().is_empty()) {
        scripts.check = detect_project_check(Path::new(&key));
    }
    Ok(Json(scripts))
}

async fn put_project_scripts(
    State(state): State<AppState>,
    Query(query): Query<ProjectPathQuery>,
    Json(scripts): Json<crate::store::ProjectScripts>,
) -> std::result::Result<Json<crate::store::ProjectScripts>, ApiError> {
    let key = canonical_project_key(&query.project).await?;
    let mut scripts = scripts;
    scripts.check = scripts
        .check
        .take()
        .filter(|check| !check.trim().is_empty());
    let mut stored = state.store.state.lock().await;
    stored.project_scripts.insert(key, scripts.clone());
    state.store.save(&stored).await?;
    Ok(Json(scripts))
}

async fn get_browser_settings(
    State(state): State<AppState>,
) -> std::result::Result<Json<Value>, ApiError> {
    let settings = state.store.state.lock().await.browser.clone();
    let status = match resolve_executable("agent-browser") {
        Some(executable) => match tokio::time::timeout(
            Duration::from_secs(5),
            Command::new(executable).arg("--version").output(),
        )
        .await
        {
            Ok(Ok(output)) if output.status.success() => {
                let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                let version = version
                    .strip_prefix("agent-browser ")
                    .unwrap_or(&version);
                format!("agent-browser {version} found")
            }
            _ => "Not installed".into(),
        },
        None => "Not installed".into(),
    };
    Ok(Json(json!({"engine":settings.engine,"status":status})))
}

#[derive(Deserialize)]
struct BrowserSettingsRequest {
    engine: BrowserEngine,
}

async fn put_browser_settings(
    State(state): State<AppState>,
    Json(input): Json<BrowserSettingsRequest>,
) -> std::result::Result<StatusCode, ApiError> {
    let mut stored = state.store.state.lock().await;
    stored.browser = BrowserSettings { engine: input.engine };
    state.store.save(&stored).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn install_browser(
    State(_state): State<AppState>,
) -> std::result::Result<Json<Value>, ApiError> {
    let install = tokio::time::timeout(
        Duration::from_secs(600),
        Command::new("npm")
            .args(["install", "-g", "agent-browser"])
            .output(),
    )
    .await
    .map_err(|_| Error::Upstream("agent-browser installation timed out.".into()))?
    .map_err(|_| Error::Upstream("Could not start npm.".into()))?;
    let mut output = String::from_utf8_lossy(&install.stdout).to_string();
    output.push_str(&String::from_utf8_lossy(&install.stderr));
    if !install.status.success() {
        return Err(Error::Upstream(trim_browser_output(&output)).into());
    }
    let executable = resolve_executable("agent-browser")
        .ok_or_else(|| Error::Upstream("agent-browser was not found after installation.".into()))?;
    let browser = tokio::time::timeout(
        Duration::from_secs(600),
        Command::new(executable).args(["install", "--with-deps"]).output(),
    )
    .await
    .map_err(|_| Error::Upstream("Browser installation timed out.".into()))?
    .map_err(|_| Error::Upstream("Could not start agent-browser install.".into()))?;
    output.push_str(&String::from_utf8_lossy(&browser.stdout));
    output.push_str(&String::from_utf8_lossy(&browser.stderr));
    if !browser.status.success() {
        return Err(Error::Upstream(trim_browser_output(&output)).into());
    }
    Ok(Json(json!({"output":trim_browser_output(&output)})))
}

#[derive(Deserialize)]
struct GoalRequest {
    objective: String,
    #[serde(default)]
    check: Option<String>,
    #[serde(default = "default_goal_max_turns")]
    max_turns: u32,
}

fn default_goal_max_turns() -> u32 {
    20
}

async fn put_thread_goal(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<GoalRequest>,
) -> std::result::Result<Json<crate::store::Goal>, ApiError> {
    let goal = set_thread_goal(
        &state,
        &id,
        input.objective,
        input.check,
        input.max_turns,
    )
    .await?;
    Ok(Json(goal))
}

async fn delete_thread_goal(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<StatusCode, ApiError> {
    clear_thread_goal(&state, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct CheckLoopRequest {
    enabled: bool,
}

async fn put_thread_check_loop(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<CheckLoopRequest>,
) -> std::result::Result<StatusCode, ApiError> {
    set_thread_check_loop(&state, &id, input.enabled).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn set_thread_goal(
    state: &AppState,
    thread_id: &str,
    objective: String,
    check: Option<String>,
    max_turns: u32,
) -> Result<crate::store::Goal> {
    let objective = objective.trim();
    if objective.is_empty() {
        return Err(Error::Invalid("A goal objective is required.".into()));
    }
    let goal = crate::store::Goal {
        objective: objective.to_owned(),
        check: check.filter(|check| !check.trim().is_empty()),
        max_turns: max_turns.clamp(1, 100),
        turns: 0,
        status: crate::store::GoalStatus::Active,
        last_check: None,
    };
    let mut stored = state.store.state.lock().await;
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == thread_id)
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    thread.goal = Some(goal.clone());
    state.store.save(&stored).await?;
    Ok(goal)
}

pub(crate) async fn clear_thread_goal(
    state: &AppState,
    thread_id: &str,
) -> Result<crate::store::Goal> {
    let mut stored = state.store.state.lock().await;
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == thread_id)
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    let goal = thread
        .goal
        .as_mut()
        .ok_or_else(|| Error::NotFound("Goal not found.".into()))?;
    goal.status = crate::store::GoalStatus::Stopped;
    let goal = goal.clone();
    state.store.save(&stored).await?;
    Ok(goal)
}

pub(crate) async fn set_thread_check_loop(
    state: &AppState,
    thread_id: &str,
    enabled: bool,
) -> Result<()> {
    let mut stored = state.store.state.lock().await;
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == thread_id)
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    thread.check_loop = enabled;
    state.store.save(&stored).await?;
    Ok(())
}

#[derive(Deserialize)]
struct OllamaPull {
    model: String,
}

async fn ollama_pull(
    State(state): State<AppState>,
    Json(input): Json<OllamaPull>,
) -> std::result::Result<Json<crate::ollama::Status>, ApiError> {
    Ok(Json(
        crate::ollama::pull(&state.store, &input.model).await?))
}

async fn list_providers(State(state): State<AppState>) -> Json<Vec<ProviderView>> {
    let providers = state.store.state.lock().await.providers.clone();
    let mut views: Vec<_> = providers
        .iter()
        .filter(|provider| provider.kind != ProviderKind::Cli)
        .map(provider::view)
        .collect();
    views.extend(provider::cli_providers().iter().map(|(builtin, available)| {
        let configured = providers
            .iter()
            .find(|provider| provider.id == builtin.id)
            .unwrap_or(builtin);
        ProviderView::from_provider(configured, *available)
    }),
    );
    Json(views)
}

async fn get_pools(State(state): State<AppState>) -> Json<Value> {
    let stored = state.store.state.lock().await;
    let cooldowns = state.cooldowns.lock().await.clone();
    let now = now_ms();
    let mut pools: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for provider in &stored.providers {
        let Some(pool) = provider.pool.as_deref().filter(|pool| !pool.trim().is_empty()) else {
            continue;
        };
        let five_hour_tokens = stored
            .usage_ledger
            .iter()
            .filter(|mark| mark.provider_id == provider.id && mark.at_ms >= now.saturating_sub(5 * 60 * 60 * 1000))
            .map(|mark| mark.tokens)
            .sum::<u64>();
        let weekly_tokens = stored
            .usage_ledger
            .iter()
            .filter(|mark| mark.provider_id == provider.id && mark.at_ms >= now.saturating_sub(7 * 24 * 60 * 60 * 1000))
            .map(|mark| mark.tokens)
            .sum::<u64>();
        let recent_hour = stored
            .usage_ledger
            .iter()
            .filter(|mark| mark.provider_id == provider.id && mark.at_ms >= now.saturating_sub(60 * 60 * 1000))
            .map(|mark| mark.tokens)
            .sum::<u64>();
        let cooldown_until = cooldowns.get(&provider.id).copied().filter(|until| *until > now);
        let runs_out_in_ms = provider.limits.as_ref().and_then(|limits| {
            [
                limits.five_hour_tokens.map(|limit| (limit, five_hour_tokens)),
                limits.weekly_tokens.map(|limit| (limit, weekly_tokens)),
            ]
            .into_iter()
            .flatten()
            .filter(|(limit, used)| *limit > *used && recent_hour > 0)
            .map(|(limit, used)| {
                (u128::from(limit - used) * 3_600_000 / u128::from(recent_hour))
                    .min(u128::from(u64::MAX)) as u64
            })
            .min()
        });
        pools.entry(pool.to_owned()).or_default().push(json!({
            "id":provider.id,
            "name":provider.name,
            "enabled":provider.enabled,
            "five_hour_tokens":five_hour_tokens,
            "weekly_tokens":weekly_tokens,
            "limits":provider.limits,
            "cooldown_remaining_ms":cooldown_until.map(|until| until.saturating_sub(now)),
            "reset_at_ms":cooldown_until,
            "runs_out_in_ms":runs_out_in_ms
        }));
    }
    Json(json!({
        "pools":pools.into_iter().map(|(name, members)| json!({"name":name,"members":members})).collect::<Vec<_>>()
    }))
}

async fn get_voice_settings(State(state): State<AppState>) -> Json<VoiceSettings> {
    Json(state.store.state.lock().await.voice.clone())
}

#[derive(Deserialize)]
struct UpdateVoiceSettings {
    provider_id: Option<String>,
    model: String,
}

async fn update_voice_settings(
    State(state): State<AppState>,
    Json(input): Json<UpdateVoiceSettings>,
) -> std::result::Result<Json<VoiceSettings>, ApiError> {
    let model = input.model.trim();
    if model.is_empty() {
        return Err(Error::Invalid("A transcription model is required.".into()).into());
    }
    let provider_id = input.provider_id.filter(|id| !id.trim().is_empty());
    let mut stored = state.store.state.lock().await;
    if let Some(id) = provider_id.as_deref() {
        let provider = stored
            .providers
            .iter()
            .find(|provider| provider.id == id && provider.enabled)
            .ok_or_else(|| Error::NotFound("Enabled provider not found.".into()))?;
        if provider.kind != ProviderKind::Openai || provider.base_url.is_none() {
            return Err(Error::Invalid(
                "Voice transcription requires an enabled OpenAI-compatible provider.".into(),
            )
            .into());
        }
    }
    let settings = VoiceSettings {
        provider_id,
        model: model.to_owned(),
    };
    stored.voice = settings.clone();
    state.store.save(&stored).await?;
    Ok(Json(settings))
}

#[derive(Serialize)]
struct DevinSettingsView {
    org_id: String,
    bot_id: String,
    session_id: String,
    has_key: bool,
}

impl From<&DevinSettings> for DevinSettingsView {
    fn from(settings: &DevinSettings) -> Self {
        Self {
            org_id: settings.org_id.clone(),
            bot_id: settings.bot_id.clone(),
            session_id: settings.session_id.clone(),
            has_key: !settings.api_key.is_empty(),
        }
    }
}

async fn get_devin_settings(State(state): State<AppState>) -> Json<DevinSettingsView> {
    let stored = state.store.state.lock().await;
    Json(
        stored
            .devin
            .as_ref()
            .map(DevinSettingsView::from)
            .unwrap_or(DevinSettingsView {
                org_id: String::new(),
                bot_id: String::new(),
                session_id: String::new(),
                has_key: false,
            }),
    )
}

#[derive(Deserialize)]
struct UpdateDevinSettings {
    org_id: String,
    bot_id: String,
    #[serde(default)]
    session_id: Option<String>,
    api_key: Option<String>,
}

async fn update_devin_settings(
    State(state): State<AppState>,
    Json(input): Json<UpdateDevinSettings>,
) -> std::result::Result<Json<DevinSettingsView>, ApiError> {
    let org_id = input.org_id.trim().to_owned();
    let bot_id = input.bot_id.trim().to_owned();
    let session_id = input.session_id.unwrap_or_default().trim().to_owned();
    crate::devin::validate_ids(&org_id, &bot_id, &session_id)?;
    let mut stored = state.store.state.lock().await;
    let api_key = input.api_key.unwrap_or_else(|| {
        stored
            .devin
            .as_ref()
            .map(|settings| settings.api_key.clone())
            .unwrap_or_default()
    });
    let settings = DevinSettings {
        api_key,
        org_id,
        bot_id,
        session_id,
    };
    stored.devin = Some(settings.clone());
    state.store.save(&stored).await?;
    Ok(Json(DevinSettingsView::from(&settings)))
}

#[derive(Serialize)]
struct TeamSettingsView {
    server_url: String,
    display_name: String,
    has_token: bool,
    shared_count: usize,
    unshared: usize,
}

impl TeamSettingsView {
    fn new(settings: Option<&TeamSettings>, shared_count: usize, unshared: usize) -> Self {
        let (server_url, display_name, has_token) = match settings {
            Some(settings) => (
                settings.server_url.clone(),
                settings.display_name.clone(),
                !settings.token.is_empty(),
            ),
            None => (String::new(), String::new(), false),
        };
        Self {
            server_url,
            display_name,
            has_token,
            shared_count,
            unshared,
        }
    }
}

async fn get_sandbox(State(state): State<AppState>) -> Json<SandboxSettings> {
    Json(state.store.state.lock().await.sandbox.clone())
}

async fn get_lanes(State(state): State<AppState>) -> Json<BTreeMap<String, Vec<RouteEntry>>> {
    Json(state.store.state.lock().await.lanes.clone())
}

async fn put_lanes(
    State(state): State<AppState>,
    Json(input): Json<BTreeMap<String, Vec<RouteEntry>>>,
) -> std::result::Result<Json<BTreeMap<String, Vec<RouteEntry>>>, ApiError> {
    let allowed = ["quick", "deep", "visual", "review"];
    let mut stored = state.store.state.lock().await;
    for (lane, routes) in &input {
        if !allowed.contains(&lane.as_str()) || routes.len() > 4 {
            return Err(Error::Invalid("Model lanes must use quick, deep, visual, or review, with at most four routes.".into()).into());
        }
        if routes.iter().any(|route| {
            !stored.providers.iter().any(|provider| {
                provider.id == route.provider_id
                    && provider.enabled
                    && provider.models.iter().any(|model| model == &route.model)
            })
        }) {
            return Err(Error::Invalid("Every model lane route must use an enabled provider and configured model.".into()).into());
        }
    }
    stored.lanes = input;
    let lanes = stored.lanes.clone();
    state.store.save(&stored).await?;
    Ok(Json(lanes))
}

#[derive(Serialize, Deserialize)]
struct GeneralSettings {
    auto_resume: bool,
}

async fn get_general_settings(State(state): State<AppState>) -> Json<GeneralSettings> {
    Json(GeneralSettings {
        auto_resume: state.store.state.lock().await.auto_resume,
    })
}

async fn update_general_settings(
    State(state): State<AppState>,
    Json(input): Json<GeneralSettings>,
) -> std::result::Result<Json<GeneralSettings>, ApiError> {
    let mut stored = state.store.state.lock().await;
    stored.auto_resume = input.auto_resume;
    state.store.save(&stored).await?;
    Ok(Json(input))
}

#[derive(Deserialize)]
struct SandboxUpdate {
    enabled: bool,
    image: String,
    network: bool,
}

async fn update_sandbox(
    State(state): State<AppState>,
    Json(input): Json<SandboxUpdate>,
) -> std::result::Result<Json<SandboxSettings>, ApiError> {
    if input.image.trim().is_empty() || input.image.len() > 256 {
        return Err(Error::Invalid("A valid sandbox image is required.".into()).into());
    }
    let mut stored = state.store.state.lock().await;
    stored.sandbox.enabled = input.enabled;
    stored.sandbox.image = input.image.trim().to_owned();
    stored.sandbox.network = input.network;
    stored.sandbox.runtime = detected_sandbox_runtime();
    let updated = stored.sandbox.clone();
    state.store.save(&stored).await?;
    Ok(Json(updated))
}

async fn test_sandbox(
    State(state): State<AppState>,
) -> std::result::Result<Json<Value>, ApiError> {
    let settings = state.store.state.lock().await.sandbox.clone();
    if !sandbox_runtime_available(&settings.runtime) {
        return Err(Error::Upstream(
            "Sandbox is on but Docker/Podman wasn't found.".into(),
        )
        .into());
    }
    let command = Command::new(&settings.runtime)
        .args(sandbox_test_argv(&settings.image, settings.network))
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(90), command)
        .await
        .map_err(|_| Error::Upstream("Sandbox test timed out.".into()))?
        .map_err(|_| Error::Upstream("Sandbox is on but Docker/Podman wasn't found.".into()))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(Error::Upstream(truncate_output(&detail, 4 * 1024)).into());
    }
    Ok(Json(json!({"ok": true})))
}

fn sandbox_test_argv(image: &str, network: bool) -> Vec<String> {
    let mut args = vec!["run".into(), "--rm".into()];
    if !network {
        args.extend(["--network".into(), "none".into()]);
    }
    args.extend([image.into(), "true".into()]);
    args
}

fn detected_sandbox_runtime() -> String {
    ["docker", "podman"]
        .into_iter()
        .find(|runtime| sandbox_runtime_available(runtime))
        .unwrap_or("docker")
        .to_owned()
}

fn sandbox_runtime_available(runtime: &str) -> bool {
    if !matches!(runtime, "docker" | "podman") {
        return false;
    }
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|directory| directory.join(runtime).is_file())
    })
}

async fn get_team_settings(State(state): State<AppState>) -> Json<TeamSettingsView> {
    let stored = state.store.state.lock().await;
    let shared_count = stored.threads.iter().filter(|thread| thread.shared).count();
    Json(TeamSettingsView::new(
        stored.team.as_ref(),
        shared_count,
        0))
}

#[derive(Deserialize)]
struct UpdateTeamSettings {
    server_url: String,
    #[serde(default)]
    token: String,
    display_name: String,
}

async fn update_team_settings(
    State(state): State<AppState>,
    Json(input): Json<UpdateTeamSettings>,
) -> std::result::Result<Json<TeamSettingsView>, ApiError> {
    let server_url = validate_team_server_url(&input.server_url)?;
    let display_name = input.display_name.trim().to_owned();
    if display_name.is_empty() || display_name.chars().count() > 200 {
        return Err(Error::Invalid("Display name must contain 1 to 200 characters.".into()).into());
    }
    let mut stored = state.store.state.lock().await;
    let previous_url = stored
        .team
        .as_ref()
        .and_then(|settings| validate_team_server_url(&settings.server_url).ok());
    let server_changed = previous_url.as_deref() != Some(server_url.as_str());
    if input.token.is_empty() && server_changed {
        return Err(Error::Invalid("Enter the token for the new server".into()).into());
    }
    let token = if input.token.is_empty() {
        match stored.team.as_ref() {
            Some(settings) => settings.token.clone(),
            None => String::new(),
        }
    } else {
        input.token
    };
    let settings = TeamSettings {
        server_url,
        token,
        display_name,
    };
    let unshared = if server_changed {
        let mut count = 0;
        for thread in &mut stored.threads {
            if thread.shared {
                thread.shared = false;
                count += 1;
            }
        }
        count
    } else {
        0
    };
    stored.team = Some(settings.clone());
    state.store.save(&stored).await?;
    let shared_count = stored.threads.iter().filter(|thread| thread.shared).count();
    Ok(Json(TeamSettingsView::new(
        Some(&settings),
        shared_count,
        unshared,
    )))
}

fn validate_team_server_url(value: &str) -> Result<String> {
    let parsed = url::Url::parse(value.trim())
        .map_err(|_| Error::Invalid("Enter a valid team server URL.".into()))?;
    let authority = parsed
        .as_str()
        .split_once("://")
        .and_then(|(_, remainder)| remainder.split('/').next());
    if parsed.host().is_none()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || parsed.username() != ""
        || parsed.password().is_some()
        || authority.is_some_and(|value| value.contains('@'))
    {
        return Err(Error::Invalid(
            "Team server URLs cannot contain credentials, queries, or fragments.".into(),
        ));
    }
    match (parsed.scheme(), parsed.host()) {
        ("https", Some(_)) => {}
        ("http", Some(url::Host::Ipv4(address)))
            if address.is_loopback()
                || (address.octets()[0] == 100 && (64..=127).contains(&address.octets()[1])) => {}
        ("http", Some(url::Host::Ipv6(address))) if address.is_loopback() => {}
        ("http", Some(url::Host::Domain(host)))
            if host == "localhost" || host.ends_with(".localhost") => {}
        _ => {
            return Err(Error::Invalid(
                "Team servers must use HTTPS, loopback HTTP, or Tailscale HTTP.".into(),
            ));
        }
    }
    Ok(parsed.as_str().trim_end_matches('/').to_owned())
}

async fn configured_team_settings(store: &Store) -> Result<TeamSettings> {
    let settings = store
        .state
        .lock()
        .await
        .team
        .clone()
        .ok_or_else(|| Error::Invalid("Configure Team in Settings > Team.".into()))?;
    validate_configured_team_settings(settings)
}

fn validate_configured_team_settings(settings: TeamSettings) -> Result<TeamSettings> {
    if settings.token.is_empty() {
        return Err(Error::Invalid(
            "Add a team server token in Settings > Team.".into(),
        ));
    }
    if settings.display_name.trim().is_empty() {
        return Err(Error::Invalid(
            "Add a display name in Settings > Team.".into(),
        ));
    }
    Ok(TeamSettings {
        server_url: validate_team_server_url(&settings.server_url)?,
        ..settings
    })
}

fn team_endpoint(settings: &TeamSettings, path: &str) -> Result<url::Url> {
    let base = format!("{}/", settings.server_url.trim_end_matches('/'));
    url::Url::parse(&base)
        .and_then(|url| url.join(path))
        .map_err(|_| Error::Invalid("Invalid team server URL.".into()))
}

async fn team_send(
    state: &AppState,
    settings: &TeamSettings,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<reqwest::Response> {
    let mut request = state
        .team_client
        .request(method, team_endpoint(settings, path)?)
        .bearer_auth(&settings.token);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request
        .send()
        .await
        .map_err(|_| Error::Upstream("Team server request failed.".into()))?;
    match response.status() {
        status if status.is_success() => Ok(response),
        reqwest::StatusCode::NOT_FOUND => Err(Error::NotFound("Team thread not found.".into())),
        reqwest::StatusCode::BAD_REQUEST => {
            Err(Error::Invalid("Team server rejected the request.".into()))
        }
        reqwest::StatusCode::UNAUTHORIZED => Err(Error::Invalid(
            "Team server rejected the configured token.".into(),
        )),
        status => Err(Error::Upstream(format!(
            "Team server returned HTTP {status}."
        ))),
    }
}

async fn team_json(
    state: &AppState,
    settings: &TeamSettings,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value> {
    team_send(state, settings, method, path, body)
        .await?
        .json()
        .await
        .map_err(|_| Error::Upstream("Team server returned invalid JSON.".into()))
}

#[derive(Deserialize)]
struct TeamTestInput {
    server_url: String,
    #[serde(default)]
    token: String,
}

async fn test_team_server(
    State(state): State<AppState>,
    input: Option<Json<TeamTestInput>>,
) -> std::result::Result<Json<Value>, ApiError> {
    let settings = if let Some(Json(input)) = input {
        let server_url = validate_team_server_url(&input.server_url)?;
        let saved = state.store.state.lock().await.team.clone();
        let token = if input.token.is_empty() {
            let saved_settings = saved
                .as_ref()
                .filter(|settings| {
                    validate_team_server_url(&settings.server_url)
                        .is_ok_and(|url| url == server_url)
                })
                .ok_or_else(|| Error::Invalid("Enter the token for the new server".into()))?;
            saved_settings.token.clone()
        } else {
            input.token
        };
        if token.is_empty() {
            return Err(Error::Invalid("Add a team server token in Settings > Team.".into()).into(),
            );
        }
        TeamSettings {
            server_url,
            token,
            display_name: saved.map_or_else(String::new, |settings| settings.display_name),
        }
    } else {
        configured_team_settings(&state.store).await?
    };
    team_json(&state, &settings, reqwest::Method::GET, "v1/threads", None).await?;
    Ok(Json(json!({"ok":true})))
}

async fn list_team_threads(
    State(state): State<AppState>,
) -> std::result::Result<Json<Value>, ApiError> {
    let settings = configured_team_settings(&state.store).await?;
    Ok(Json(
        team_json(&state, &settings, reqwest::Method::GET, "v1/threads", None).await?,
    ))
}

async fn get_team_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<Json<Value>, ApiError> {
    if !crate::team::valid_id(&id) {
        return Err(Error::Invalid("Invalid team thread ID.".into()).into());
    }
    let thread_lock = team_thread_lock(&state, &id).await;
    let _thread_guard = thread_lock.lock().await;
    let settings = configured_team_settings(&state.store).await?;
    Ok(Json(
        team_json(
            &state,
            &settings,
            reqwest::Method::GET,
            &format!("v1/threads/{id}"),
            None,
        )
        .await?,
    ))
}

#[derive(Deserialize)]
struct TeamCommentInput {
    content: String,
}

async fn post_team_comment(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<TeamCommentInput>,
) -> std::result::Result<Json<Value>, ApiError> {
    if !crate::team::valid_id(&id) {
        return Err(Error::Invalid("Invalid team thread ID.".into()).into());
    }
    let thread_lock = team_thread_lock(&state, &id).await;
    let _thread_guard = thread_lock.lock().await;
    let settings = configured_team_settings(&state.store).await?;
    Ok(Json(
        team_json(
            &state,
            &settings,
            reqwest::Method::POST,
            &format!("v1/threads/{id}/comments"),
            Some(json!({"author":settings.display_name,"content":input.content})),
        )
        .await?,
    ))
}

async fn update_thread_sharing(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<ShareThreadInput>,
) -> std::result::Result<Json<Value>, ApiError> {
    if !crate::team::valid_id(&id) {
        return Err(Error::Invalid("Invalid thread ID.".into()).into());
    }
    let thread_lock = team_thread_lock(&state, &id).await;
    let _thread_guard = thread_lock.lock().await;
    if input.shared {
        let (settings, thread) = {
            let mut stored = state.store.state.lock().await;
            let settings = validate_configured_team_settings(
                stored
                    .team
                    .clone()
                    .ok_or_else(|| {
                        Error::Invalid("Configure Team in Settings > Team.".into())
                    })?)?;
            let thread = stored
                .threads
                .iter_mut()
                .find(|thread| thread.id == id)
                .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
            thread.shared = true;
            let thread = thread.clone();
            state.store.save(&stored).await?;
            (settings, thread)
        };
        push_team_thread(&state, &settings, &thread).await?;
    } else {
        let settings = {
            let stored = state.store.state.lock().await;
            if !stored.threads.iter().any(|thread| thread.id == id) {
                return Err(Error::NotFound("Thread not found.".into()).into());
            }
            validate_configured_team_settings(
                stored
                    .team
                    .clone()
                    .ok_or_else(|| Error::Invalid("Configure Team in Settings > Team.".into()))?,
            )?
        };
        match team_send(
            &state,
            &settings,
            reqwest::Method::DELETE,
            &format!("v1/threads/{id}"),
            None,
        )
        .await
        {
            Ok(_) | Err(Error::NotFound(_)) => {}
            Err(error) => return Err(error.into()),
        }
        let mut stored = state.store.state.lock().await;
        let thread = stored
            .threads
            .iter_mut()
            .find(|thread| thread.id == id)
            .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
        thread.shared = false;
        state.store.save(&stored).await?;
    }
    Ok(Json(json!({"shared":input.shared})))
}

#[derive(Deserialize)]
struct ShareThreadInput {
    shared: bool,
}

fn team_thread_payload(thread: &Thread, settings: &TeamSettings) -> Value {
    let title = thread.title.chars().take(200).collect::<String>();
    let owner = settings.display_name.chars().take(200).collect::<String>();
    let base_size = json!({"title":title,"owner":owner,"messages":[]})
        .to_string()
        .len();
    let mut available = TEAM_PAYLOAD_MAX_BYTES.saturating_sub(base_size);
    let mut eligible = thread
        .messages
        .iter()
        .filter(|message| {
            (message.role == "user" || message.role == "assistant")
                && !message.content.trim().is_empty()
        })
        .collect::<Vec<_>>();
    eligible.sort_by_key(|message| message.created_at);
    let mut messages = Vec::new();
    for message in eligible.into_iter().rev() {
        if messages.len() == TEAM_MESSAGE_LIMIT {
            break;
        }
        let author = if message.role == "user" {
            settings.display_name.clone()
        } else {
            let model = message
                .model
                .as_deref()
                .filter(|model| !model.is_empty())
                .or_else(|| thread.route.first().map(|route| route.model.as_str()));
            match model {
                Some(model) => model.to_owned(),
                None => "Assistant".into(),
            }
        };
        let item = json!({
            "id":message.id,
            "role":message.role,
            "author":author.chars().take(200).collect::<String>(),
            "content":truncate_team_content(&message.content),
            "created_at":message.created_at
        });
        let item_size = item.to_string().len() + usize::from(!messages.is_empty());
        if item_size > available {
            break;
        }
        available -= item_size;
        messages.push(item);
    }
    messages.reverse();
    json!({
        "title":title,
        "owner":owner,
        "messages":messages
    })
}

fn truncate_team_content(content: &str) -> String {
    if content.len() <= TEAM_MESSAGE_MAX_BYTES {
        return content.to_owned();
    }
    let mut boundary = TEAM_MESSAGE_MAX_BYTES - TEAM_MESSAGE_TRUNCATION.len();
    while !content.is_char_boundary(boundary) {
        boundary -= 1;
    }
    format!("{}{TEAM_MESSAGE_TRUNCATION}", &content[..boundary])
}

async fn team_thread_lock(state: &AppState, id: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = state.team_locks.lock().await;
    locks
        .entry(id.to_owned())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

async fn push_shared_team_thread(state: &AppState, id: &str) -> Result<()> {
    let thread_lock = team_thread_lock(state, id).await;
    let _thread_guard = thread_lock.lock().await;
    let (thread, settings) = {
        let stored = state.store.state.lock().await;
        let Some(thread) = stored.threads.iter().find(|thread| thread.id == id).cloned() else {
            return Ok(());
        };
        if !thread.shared {
            return Ok(());
        }
        let Some(settings) = stored.team.clone() else {
            return Ok(());
        };
        (thread, validate_configured_team_settings(settings)?)
    };
    push_team_thread(state, &settings, &thread).await
}

fn schedule_team_thread_push(state: &AppState, thread_id: String) {
    let task_state = state.clone();
    tokio::spawn(async move {
        if let Err(error) = push_shared_team_thread(&task_state, &thread_id).await {
            eprintln!("Team thread push failed for {thread_id}: {error}");
        }
    });
}

async fn push_team_thread(
    state: &AppState,
    settings: &TeamSettings,
    thread: &Thread,
) -> Result<()> {
    team_json(
        state,
        settings,
        reqwest::Method::PUT,
        &format!("v1/threads/{}", thread.id),
        Some(team_thread_payload(thread, settings)),
    )
    .await?;
    Ok(())
}

async fn configured_devin_settings(store: &Store) -> Result<DevinSettings> {
    let settings = store
        .state
        .lock()
        .await
        .devin
        .clone()
        .ok_or_else(|| Error::Invalid("Configure Devin in Settings > Devin.".into()))?;
    if settings.api_key.is_empty() {
        return Err(Error::Invalid(
            "Add a Devin API key in Settings > Devin.".into(),
        ));
    }
    crate::devin::validate_ids(&settings.org_id, &settings.bot_id, &settings.session_id)?;
    Ok(settings)
}

#[derive(Deserialize)]
struct DevinMessagesQuery {
    after: Option<String>,
}

async fn get_devin_messages(
    State(state): State<AppState>,
    Query(query): Query<DevinMessagesQuery>,
) -> std::result::Result<Json<crate::devin::Messages>, ApiError> {
    let settings = configured_devin_settings(&state.store).await?;
    Ok(Json(
        crate::devin::list_messages(&settings, query.after.as_deref()).await?,
    ))
}

#[derive(Deserialize)]
struct DevinMessageInput {
    message: String,
}

async fn post_devin_message(
    State(state): State<AppState>,
    Json(input): Json<DevinMessageInput>,
) -> std::result::Result<StatusCode, ApiError> {
    let settings = configured_devin_settings(&state.store).await?;
    crate::devin::send_message(&settings, &input.message).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct CreateProvider {
    kind: ProviderKind,
    name: String,
    base_url: String,
    enabled: Option<bool>,
    api_key: Option<String>,
    models: Option<Vec<String>>,
    #[serde(default)]
    prices: BTreeMap<String, crate::store::ModelPrice>,
    pool: Option<String>,
    limits: Option<ProviderLimits>,
}

async fn create_provider(
    State(state): State<AppState>,
    Json(input): Json<CreateProvider>,
) -> std::result::Result<Json<ProviderView>, ApiError> {
    validate_provider_input(&input.name, &input.base_url, input.kind)?;
    let provider = Provider {
        id: Uuid::new_v4().to_string(),
        kind: input.kind,
        name: input.name.trim().to_owned(),
        enabled: input.enabled.unwrap_or(true),
        base_url: Some(input.base_url),
        api_key: input.api_key.filter(|key| !key.is_empty()),
        models: input.models.unwrap_or_default(),
        prices: input.prices,
        cli: None,
        pool: input.pool.filter(|pool| !pool.trim().is_empty()),
        limits: input.limits,
    };
    let view = provider::view(&provider);
    let mut stored = state.store.state.lock().await;
    stored.providers.push(provider);
    state.store.save(&stored).await?;
    Ok(Json(view))
}

fn validate_provider_input(name: &str, base_url: &str, kind: ProviderKind) -> Result<()> {
    if kind == ProviderKind::Cli {
        return Err(Error::Invalid(
            "Only OpenAI and Anthropic providers can be saved.".into(),
        ));
    }
    if name.trim().is_empty() {
        return Err(Error::Invalid("Provider name is required.".into()));
    }
    provider::endpoint(base_url, "models")?;
    Ok(())
}

async fn list_agents(State(state): State<AppState>) -> Json<Vec<Agent>> {
    Json(state.store.state.lock().await.agents.clone())
}

#[derive(Deserialize)]
struct CreateAgent {
    name: String,
    system_prompt: String,
}

#[derive(Deserialize)]
struct PatchAgent {
    name: Option<String>,
    system_prompt: Option<String>,
}

fn validate_agent_text(value: String, field: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(Error::Invalid(format!("Agent {field} is required.")));
    }
    Ok(value.to_owned())
}

async fn create_agent(
    State(state): State<AppState>,
    Json(input): Json<CreateAgent>,
) -> std::result::Result<(StatusCode, Json<Agent>), ApiError> {
    let agent = Agent {
        id: Uuid::new_v4().to_string(),
        name: validate_agent_text(input.name, "name")?,
        avatar_rev: None,
        system_prompt: validate_agent_text(input.system_prompt, "system prompt")?,
    };
    let mut stored = state.store.state.lock().await;
    stored.agents.push(agent.clone());
    state.store.save(&stored).await?;
    Ok((StatusCode::CREATED, Json(agent)))
}

async fn patch_agent(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<PatchAgent>,
) -> std::result::Result<Json<Agent>, ApiError> {
    let mut stored = state.store.state.lock().await;
    let agent = stored
        .agents
        .iter_mut()
        .find(|agent| agent.id == id)
        .ok_or_else(|| Error::NotFound("Agent not found.".into()))?;
    if let Some(name) = input.name {
        agent.name = validate_agent_text(name, "name")?;
    }
    if let Some(system_prompt) = input.system_prompt {
        agent.system_prompt = validate_agent_text(system_prompt, "system prompt")?;
    }
    let updated = agent.clone();
    state.store.save(&stored).await?;
    Ok(Json(updated))
}

async fn delete_agent(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<StatusCode, ApiError> {
    let mut stored = state.store.state.lock().await;
    let original_len = stored.agents.len();
    stored.agents.retain(|agent| agent.id != id);
    if stored.agents.len() == original_len {
        return Err(Error::NotFound("Agent not found.".into()).into());
    }
    for thread in &mut stored.threads {
        if thread.agent_id.as_deref() == Some(id.as_str()) {
            thread.agent_id = None;
        }
    }
    state.store.save(&stored).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct PatchProvider {
    name: Option<String>,
    base_url: Option<String>,
    enabled: Option<bool>,
    api_key: Option<String>,
    models: Option<Vec<String>>,
    prices: Option<BTreeMap<String, crate::store::ModelPrice>>,
    pool: Option<String>,
    limits: Option<ProviderLimits>,
}

async fn patch_provider(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<PatchProvider>,
) -> std::result::Result<Json<ProviderView>, ApiError> {
    let mut stored = state.store.state.lock().await;
    if provider::cli_provider(&id).is_some() {
        if input.name.is_some()
            || input.base_url.is_some()
            || input.api_key.is_some()
            || input.models.is_some()
            || input.prices.is_some()
            || input.pool.is_some()
            || input.limits.is_some()
        {
            return Err(Error::Invalid("Only the enabled state can be changed for a CLI provider.".into(),
            ).into());
        }
        let view = update_cli_provider(&mut stored.providers, &id, input.enabled)
            .ok_or_else(|| Error::NotFound("Provider not found.".into()))?;
        if input.enabled.is_some() {
            state.store.save(&stored).await?;
        }
        return Ok(Json(view));
    }
    let provider = stored
        .providers
        .iter_mut()
        .find(|provider| provider.id == id)
        .ok_or_else(|| Error::NotFound("Provider not found.".into()))?;
    if let Some(name) = input.name {
        if name.trim().is_empty() {
            return Err(Error::Invalid("Provider name is required.".into()).into());
        }
        provider.name = name.trim().to_owned();
    }
    if let Some(base_url) = input.base_url {
        provider::endpoint(&base_url, "models")?;
        provider.base_url = Some(base_url);
    }
    if let Some(enabled) = input.enabled {
        provider.enabled = enabled;
    }
    if let Some(api_key) = input.api_key {
        provider.api_key = (!api_key.is_empty()).then_some(api_key);
    }
    if let Some(prices) = input.prices {
        provider.prices = prices;
    }
    if let Some(pool) = input.pool {
        provider.pool = (!pool.trim().is_empty()).then_some(pool);
    }
    if let Some(limits) = input.limits {
        provider.limits = Some(limits);
    }
    if let Some(models) = input.models {
        provider.models = models;
    }
    let view = provider::view(provider);
    state.store.save(&stored).await?;
    Ok(Json(view))
}

fn update_cli_provider(
    providers: &mut Vec<Provider>,
    id: &str,
    enabled: Option<bool>,
) -> Option<ProviderView> {
    let (mut builtin, available) = provider::cli_provider(id)?;
    if let Some(configured) = providers.iter_mut().find(|provider| provider.id == id) {
        if let Some(enabled) = enabled {
            configured.enabled = enabled;
        }
        return Some(ProviderView::from_provider(configured, available));
    }
    if let Some(enabled) = enabled {
        builtin.enabled = enabled;
        providers.push(builtin.clone());
    }
    Some(ProviderView::from_provider(&builtin, available))
}

fn route_provider(providers: &[Provider], id: &str) -> Option<(Provider, bool)> {
    if let Some(configured) = providers.iter().find(|provider| provider.id == id) {
        if !configured.enabled {
            return None;
        }
        return if configured.kind == ProviderKind::Cli {
            provider::cli_provider(id).map(|(_, available)| (configured.clone(), available))
        } else {
            Some((configured.clone(), true))
        };
    }
    provider::cli_provider(id)
}

async fn delete_provider(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<StatusCode, ApiError> {
    let mut stored = state.store.state.lock().await;
    let original_len = stored.providers.len();
    stored.providers.retain(|provider| provider.id != id);
    if stored.providers.len() == original_len {
        return Err(Error::NotFound("Provider not found.".into()).into());
    }
    for thread in &mut stored.threads {
        thread.route.retain(|entry| entry.provider_id != id);
    }
    state.store.save(&stored).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn refresh_models(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<Json<ProviderView>, ApiError> {
    let mut stored = state.store.state.lock().await;
    let index = stored
        .providers
        .iter()
        .position(|provider| provider.id == id)
        .ok_or_else(|| Error::NotFound("Provider not found.".into()))?;
    let candidate = stored.providers[index].clone();
    drop(stored);

    let (models, mut context_lengths, mut prices) =
        provider::fetch_models_with_context(&state.client, &candidate).await?;
    if let Some(catalog) = state.models_dev().await {
        for model in &models {
            let Some(metadata) = models_dev_match(&catalog, model) else {
                continue;
            };
            if !context_lengths.contains_key(model)
                && let Some(context) = metadata.context_length
            {
                context_lengths.insert(model.clone(), context);
            }
            if !prices.contains_key(model)
                && let Some(price) = metadata.price
            {
                prices.insert(model.clone(), price);
            }
        }
    }
    stored = state.store.state.lock().await;
    let view = {
        let current = stored
            .providers
            .iter_mut()
            .find(|provider| provider.id == id)
            .ok_or_else(|| Error::NotFound("Provider not found.".into()))?;
        current.models = models;
        provider::view(current)
    };
    stored.model_context_lengths.insert(id.clone(), context_lengths);
    stored.model_prices.insert(id, prices);
    state.store.save(&stored).await?;
    Ok(Json(view))
}

#[derive(Deserialize)]
struct TestProvider {
    kind: ProviderKind,
    base_url: String,
    api_key: Option<String>,
}

async fn test_provider(
    State(state): State<AppState>,
    Json(input): Json<TestProvider>,
) -> std::result::Result<Json<Value>, ApiError> {
    if input.kind == ProviderKind::Cli {
        return Err(
            Error::Invalid("Only OpenAI and Anthropic providers can be tested.".into()).into(),
        );
    }
    let candidate = Provider {
        id: String::new(),
        kind: input.kind,
        name: String::new(),
        enabled: true,
        base_url: Some(input.base_url),
        api_key: input.api_key,
        models: Vec::new(),
        prices: Default::default(),
        cli: None,
        pool: None,
        limits: None,
    };
    let models = provider::fetch_models(&state.client, &candidate).await?;
    Ok(Json(json!({ "ok": true, "models": models })))
}

#[derive(Deserialize)]
struct CreateMcpServer {
    name: String,
    #[serde(default = "enabled_by_default")]
    enabled: bool,
    transport: McpTransport,
}

fn enabled_by_default() -> bool {
    true
}

#[derive(Deserialize)]
struct PatchMcpServer {
    name: Option<String>,
    enabled: Option<bool>,
    transport: Option<PatchMcpTransport>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum PatchMcpTransport {
    Stdio {
        command: Option<String>,
        args: Option<Vec<String>>,
        env: Option<std::collections::BTreeMap<String, String>>,
    },
    Http {
        url: Option<String>,
        headers: Option<std::collections::BTreeMap<String, String>>,
    },
}

fn patch_mcp_transport(current: &McpTransport, patch: PatchMcpTransport) -> Result<McpTransport> {
    let transport = match (current, patch) {
        (
            McpTransport::Stdio { command, args, env },
            PatchMcpTransport::Stdio {
                command: next_command,
                args: next_args,
                env: next_env,
            },
        ) => McpTransport::Stdio {
            command: next_command.unwrap_or_else(|| command.clone()),
            args: next_args.unwrap_or_else(|| args.clone()),
            env: next_env.unwrap_or_else(|| env.clone()),
        },
        (
            McpTransport::Http { url, headers },
            PatchMcpTransport::Http {
                url: next_url,
                headers: next_headers,
            },
        ) => McpTransport::Http {
            url: next_url.unwrap_or_else(|| url.clone()),
            headers: next_headers.unwrap_or_else(|| headers.clone()),
        },
        (_, PatchMcpTransport::Stdio { command, args, env }) => McpTransport::Stdio {
            command: command.ok_or_else(|| Error::Invalid("MCP command is required.".into()))?,
            args: args.unwrap_or_default(),
            env: env.unwrap_or_default(),
        },
        (_, PatchMcpTransport::Http { url, headers }) => McpTransport::Http {
            url: url.ok_or_else(|| Error::Invalid("MCP server URL is required.".into()))?,
            headers: headers.unwrap_or_default(),
        },
    };
    Ok(transport)
}

async fn list_mcp_servers(State(state): State<AppState>) -> Json<Vec<mcp::McpServerView>> {
    Json(
        state
            .store
            .state
            .lock()
            .await
            .mcp_servers
            .iter()
            .map(McpServer::view)
            .collect(),
    )
}

async fn create_mcp_server(
    State(state): State<AppState>,
    Json(input): Json<CreateMcpServer>,
) -> std::result::Result<(StatusCode, Json<mcp::McpServerView>), ApiError> {
    let mut server = McpServer {
        id: Uuid::new_v4().to_string(),
        name: input.name,
        enabled: input.enabled,
        transport: input.transport,
    };
    mcp::validate_server(&mut server)?;
    let view = server.view();
    let mut stored = state.store.state.lock().await;
    stored.mcp_servers.push(server);
    state.store.save(&stored).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn patch_mcp_server(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<PatchMcpServer>,
) -> std::result::Result<Json<mcp::McpServerView>, ApiError> {
    let mut stored = state.store.state.lock().await;
    let server = stored
        .mcp_servers
        .iter_mut()
        .find(|server| server.id == id)
        .ok_or_else(|| Error::NotFound("MCP server not found.".into()))?;
    if let Some(name) = input.name {
        server.name = name;
    }
    if let Some(enabled) = input.enabled {
        server.enabled = enabled;
    }
    if let Some(transport) = input.transport {
        server.transport = patch_mcp_transport(&server.transport, transport)?;
    }
    mcp::validate_server(server)?;
    let view = server.view();
    state.store.save(&stored).await?;
    Ok(Json(view))
}

async fn delete_mcp_server(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<StatusCode, ApiError> {
    let mut stored = state.store.state.lock().await;
    let original_len = stored.mcp_servers.len();
    stored.mcp_servers.retain(|server| server.id != id);
    if stored.mcp_servers.len() == original_len {
        return Err(Error::NotFound("MCP server not found.".into()).into());
    }
    state.store.save(&stored).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_mcp_tools(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<Json<Vec<mcp::McpToolView>>, ApiError> {
    let server = state
        .store
        .state
        .lock()
        .await
        .mcp_servers
        .iter()
        .find(|server| server.id == id)
        .cloned()
        .ok_or_else(|| Error::NotFound("MCP server not found.".into()))?;
    let tools = mcp::connect_and_list(&server).await?;
    Ok(Json(tools))
}

#[derive(Serialize)]
struct ThreadSummary {
    id: String,
    title: String,
    project_dir: Option<String>,
    route: Vec<RouteEntry>,
    updated_at: u64,
    last_message: String,
    message_count: usize,
}

async fn list_threads(State(state): State<AppState>) -> Json<Vec<ThreadSummary>> {
    let stored = state.store.state.lock().await;
    let mut threads: Vec<_> = stored.threads.iter().collect();
    threads.sort_by_key(|thread| std::cmp::Reverse(thread.updated_at));
    Json(
        threads
            .into_iter()
            .map(|thread| ThreadSummary {
                id: thread.id.clone(),
                title: thread.title.clone(),
                project_dir: thread.project_dir.clone(),
                route: thread.route.clone(),
                updated_at: thread.updated_at,
                last_message: thread.messages.last().map_or_else(String::new, |message| {
                    message.content.chars().take(80).collect()
                }),
                message_count: thread.messages.len(),
            })
            .collect(),
    )
}

#[derive(Deserialize)]
struct CreateThread {
    title: Option<String>,
    project_dir: Option<String>,
    route: Vec<RouteEntry>,
}

fn normalize_project_dir(project_dir: String) -> Option<String> {
    let project_dir = project_dir.trim();
    (!project_dir.is_empty()).then(|| project_dir.to_owned())
}

async fn create_thread(
    State(state): State<AppState>,
    Json(input): Json<CreateThread>,
) -> std::result::Result<(StatusCode, Json<Thread>), ApiError> {
    let thread = Thread::new(
        input.title.unwrap_or_default(),
        input.project_dir.and_then(normalize_project_dir),
        input.route,
    );
    let mut stored = state.store.state.lock().await;
    stored.threads.push(thread.clone());
    state.store.save(&stored).await?;
    Ok((StatusCode::CREATED, Json(thread)))
}

async fn get_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<Json<Thread>, ApiError> {
    state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .cloned()
        .map(Json)
        .ok_or_else(|| Error::NotFound("Thread not found.".into()).into())
}

#[derive(Deserialize)]
struct RawPath {
    path: String,
}

async fn thread_project_dir(state: &AppState, id: &str) -> Result<String> {
    state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .and_then(|thread| thread.project_dir.clone())
        .ok_or_else(|| Error::NotFound("Thread project folder not found.".into()))
}

fn raw_content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "txt" | "md" => "text/plain; charset=utf-8",
        "json" => "application/json",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "ts" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn raw_preview_type(path: &Path) -> Option<&'static str> {
    let content_type = raw_content_type(path);
    (content_type != "application/octet-stream").then_some(content_type)
}

async fn resolve_raw_path(project_dir: &str, path: &str) -> Result<(PathBuf, PathBuf)> {
    let relative = Path::new(path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return Err(Error::Invalid(
            "File path must stay under the project folder.".into(),
        ));
    }
    let (root, target) = canonical_project_path(project_dir, path).await?;
    let resolved = tokio::fs::canonicalize(&target)
        .await
        .map_err(|_| Error::NotFound("Project file not found.".into()))?;
    if !resolved.starts_with(&root) || !resolved.is_file() {
        return Err(Error::Invalid(
            "File path must stay under the project folder.".into(),
        ));
    }
    Ok((root, resolved))
}

async fn get_thread_raw(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Query(query): Query<RawPath>,
) -> std::result::Result<Response, ApiError> {
    let project = thread_project_dir(&state, &id).await?;
    let (_, path) = resolve_raw_path(&project, &query.path).await?;
    let content_type = raw_preview_type(&path)
        .ok_or_else(|| Error::Invalid("Unsupported preview file type.".into()))?;
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| Error::Invalid("Project file could not be read.".into()))?;
    if file
        .metadata()
        .await
        .map_err(|_| Error::Invalid("Project file could not be read.".into()))?
        .len()
        > 25 * 1024 * 1024
    {
        return Err(Error::Invalid("Preview files must be 25 MB or smaller.".into()).into());
    }
    let bytes = tokio::fs::read(path.clone())
        .await
        .map_err(|_| Error::Invalid("Project file could not be read.".into()))?;
    let etag = format!("{:x}", Sha256::digest(&bytes));
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static(content_type),
    );
    response.headers_mut().insert(
        "content-security-policy",
        header::HeaderValue::from_static("sandbox allow-scripts"),
    );
    response.headers_mut().insert(
        "x-content-type-options",
        header::HeaderValue::from_static("nosniff"),
    );
    response.headers_mut().insert(
        header::ETAG,
        header::HeaderValue::from_str(&etag)
            .map_err(|_| Error::Invalid("Invalid file ETag.".into()))?,
    );
    Ok(response)
}

fn browser_argv(thread_id: &str, engine: BrowserEngine, args: &[String]) -> Vec<String> {
    let session = thread_id.chars().take(8).collect::<String>();
    let mut argv = vec!["--session".into(), format!("capri-{session}")];
    if engine == BrowserEngine::Lightpanda {
        argv.extend(["--engine".into(), "lightpanda".into()]);
    }
    argv.extend(args.iter().cloned());
    argv
}

async fn close_browser_session(thread_id: &str, engine: BrowserEngine) {
    let Some(executable) = resolve_executable("agent-browser") else {
        return;
    };
    let args = browser_argv(thread_id, engine, &["close".into()]);
    let _ = tokio::time::timeout(
        Duration::from_secs(5),
        Command::new(executable).args(args).output(),
    )
    .await;
}

const BROWSER_COMMANDS: &[&str] = &[
    "open", "back", "forward", "reload", "read", "snapshot", "get", "is", "click", "dblclick",
    "fill", "type", "press", "hover", "focus", "select", "check", "uncheck", "scroll", "wait",
    "screenshot", "console", "errors", "tab", "find", "vitals", "eval", "close",
];

fn browser_allowed(command: &str, autonomy: Autonomy) -> bool {
    BROWSER_COMMANDS.contains(&command)
        && (command != "eval" || matches!(autonomy, Autonomy::Medium | Autonomy::High))
}

fn browser_url_external(input: &str, project_dir: Option<&str>) -> bool {
    let Ok(url) = reqwest::Url::parse(input) else {
        return true;
    };
    match url.scheme() {
        "http" | "https" => !matches!(
            url.host_str().unwrap_or_default().to_ascii_lowercase().as_str(),
            "localhost" | "127.0.0.1" | "::1"
        ),
        "file" => {
            let Some(project_dir) = project_dir else {
                return true;
            };
            let Ok(root) = std::fs::canonicalize(project_dir) else {
                return true;
            };
            let Ok(file_path) = url.to_file_path() else {
                return true;
            };
            let Ok(path) = std::fs::canonicalize(file_path) else {
                return true;
            };
            !path.starts_with(root)
        }
        _ => true,
    }
}

fn browser_origin_after_command(output: &str, project_dir: Option<&str>) -> bool {
    browser_url_external(output.trim(), project_dir)
}

async fn browser_external(state: &AppState, thread: &Thread, args: &Value) -> bool {
    let Some(args) = args.get("args").and_then(Value::as_array) else {
        return true;
    };
    let command = args.first().and_then(Value::as_str).unwrap_or_default();
    if command == "open" {
        let external = args
            .get(1)
            .and_then(Value::as_str)
            .map(|url| browser_url_external(url, thread.project_dir.as_deref()))
            .unwrap_or(true);
        state
            .browser_origins
            .lock()
            .await
            .insert(thread.id.clone(), external);
        return external;
    }
    if matches!(command, "back" | "forward") {
        return true;
    }
    state
        .browser_origins
        .lock()
        .await
        .get(&thread.id)
        .copied()
        .unwrap_or(true)
}

fn valid_browser_artifact(name: &str) -> bool {
    name.strip_prefix("shot-")
        .and_then(|name| name.strip_suffix(".png"))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

fn artifact_thread_component(thread_id: &str) -> Option<&str> {
    (!thread_id.is_empty()
        && thread_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'))
    .then_some(thread_id)
}

async fn run_browser_tool(
    state: &AppState,
    thread: &Thread,
    args: &Value,
    cancellation: &CancellationToken,
) -> Result<String> {
    let args = args
        .get("args")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::Invalid("browser requires an args array.".into()))?
        .iter()
        .map(|arg| {
            arg.as_str()
                .map(str::to_owned)
                .ok_or_else(|| Error::Invalid("browser args must be strings.".into()))
        })
        .collect::<Result<Vec<_>>>()?;
    let command = args.first().map(String::as_str).unwrap_or_default();
    if !BROWSER_COMMANDS.contains(&command) {
        return Err(Error::Invalid(format!("browser: '{command}' isn't allowed")));
    }
    let autonomy = thread_autonomy(state, &thread.id).await;
    if !browser_allowed(command, autonomy) {
        return Err(Error::Invalid(format!("browser: '{command}' isn't allowed")));
    }
    let engine = state.store.state.lock().await.browser.engine;
    let mut argv = browser_argv(&thread.id, engine, &args);
    let mut artifact = None;
    if command == "screenshot" {
        let component = artifact_thread_component(&thread.id)
            .ok_or_else(|| Error::Invalid("Invalid thread id.".into()))?;
        let name = format!("shot-{}.png", now_ms());
        let directory = state.store.data_dir().join("artifacts").join(component);
        tokio::fs::create_dir_all(&directory)
            .await
            .map_err(|_| Error::Upstream("Could not create browser artifact directory.".into()))?;
        argv.truncate(2 + usize::from(engine == BrowserEngine::Lightpanda) * 2);
        argv.extend(["screenshot".into(), directory.join(&name).to_string_lossy().into_owned()]);
        artifact = Some(name);
    }
    let executable = resolve_executable("agent-browser")
        .ok_or_else(|| Error::Upstream("agent-browser is not installed.".into()))?;
    let child = Command::new(&executable)
        .args(&argv)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Error::Upstream("Could not start agent-browser.".into()))?;
    let output = tokio::select! {
        output = tokio::time::timeout(Duration::from_secs(60), child.wait_with_output()) => {
            output
                .map_err(|_| Error::Upstream("Browser command timed out.".into()))?
                .map_err(|_| Error::Upstream("Browser command failed.".into()))?
        }
        _ = cancellation.cancelled() => return Err(Error::Upstream("Browser command stopped.".into())),
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if !output.status.success() {
        return Err(Error::Upstream(trim_browser_output(&text)));
    }
    let url_args = browser_argv(&thread.id, engine, &["get".into(), "url".into()]);
    let external = tokio::time::timeout(
        Duration::from_secs(5),
        Command::new(&executable).args(url_args).output(),
    )
    .await
    .ok()
    .and_then(|result| result.ok())
    .filter(|output| output.status.success())
    .map(|output| {
        browser_origin_after_command(
            &String::from_utf8_lossy(&output.stdout),
            thread.project_dir.as_deref(),
        )
    })
    .unwrap_or(true);
    state
        .browser_origins
        .lock()
        .await
        .insert(thread.id.clone(), external);
    if let Some(name) = artifact {
        return Ok(format!("Saved screenshot {name}"));
    }
    Ok(trim_browser_output(&text))
}

fn trim_browser_output(output: &str) -> String {
    if output.len() <= 8 * 1024 {
        return output.to_owned();
    }
    let marker = "… trimmed …";
    let keep = (8 * 1024 - marker.len()) / 2;
    let mut start = keep;
    while !output.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = output.len() - keep;
    while !output.is_char_boundary(end) {
        end += 1;
    }
    format!("{}{marker}{}", &output[..start], &output[end..])
}

async fn get_thread_artifact(
    State(state): State<AppState>,
    PathParam((id, name)): PathParam<(String, String)>,
) -> std::result::Result<Response, ApiError> {
    if !valid_browser_artifact(&name) {
        return Err(Error::NotFound("Artifact not found.".into()).into());
    }
    let thread_exists = state.store.state.lock().await.threads.iter().any(|thread| thread.id == id);
    let Some(component) = artifact_thread_component(&id).filter(|_| thread_exists) else {
        return Err(Error::NotFound("Artifact not found.".into()).into());
    };
    let directory = state.store.data_dir().join("artifacts").join(component);
    let root = tokio::fs::canonicalize(&directory)
        .await
        .map_err(|_| Error::NotFound("Artifact not found.".into()))?;
    let path = tokio::fs::canonicalize(directory.join(name))
        .await
        .map_err(|_| Error::NotFound("Artifact not found.".into()))?;
    if !path.starts_with(&root) {
        return Err(Error::NotFound("Artifact not found.".into()).into());
    }
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|_| Error::NotFound("Artifact not found.".into()))?;
    if metadata.len() > 25 * 1024 * 1024 {
        return Err(Error::Invalid("Artifact is too large.".into()).into());
    }
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|_| Error::NotFound("Artifact not found.".into()))?;
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("image/png"),
    );
    response.headers_mut().insert(
        axum::http::HeaderName::from_static("x-content-type-options"),
        axum::http::HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

#[derive(Deserialize)]
struct RawWrite {
    content: String,
    expected_etag: String,
}

async fn put_thread_raw(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Query(query): Query<RawPath>,
    Json(input): Json<RawWrite>,
) -> std::result::Result<StatusCode, ApiError> {
    if input.content.len() > 2 * 1024 * 1024 {
        return Err(Error::Invalid("Edited files must be 2 MB or smaller.".into()).into());
    }
    let _write_guard = state.raw_file_lock.lock().await;
    let project = thread_project_dir(&state, &id).await?;
    let relative = Path::new(&query.path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return Err(Error::Invalid("File path must stay under the project folder.".into()).into());
    }
    let (root, target) = canonical_project_path(&project, &query.path).await?;
    let parent = target
        .parent()
        .ok_or_else(|| Error::Invalid("Invalid file path.".into()))?;
    let parent = tokio::fs::canonicalize(parent)
        .await
        .map_err(|_| Error::Invalid("Project folder not found.".into()))?;
    if !parent.starts_with(&root) {
        return Err(Error::Invalid("File path must stay under the project folder.".into()).into());
    }
    if tokio::fs::symlink_metadata(&target).await.is_ok() {
        let resolved = tokio::fs::canonicalize(&target)
            .await
            .map_err(|_| Error::Invalid("File path must stay under the project folder.".into()))?;
        if !resolved.starts_with(&root) || !resolved.is_file() {
            return Err(
                Error::Invalid("File path must stay under the project folder.".into()).into(),
            );
        }
    }
    let current = tokio::fs::read(&target)
        .await
        .map_err(|_| Error::NotFound("Project file not found.".into()))?;
    if format!("{:x}", Sha256::digest(&current)) != input.expected_etag {
        return Err(Error::StaleFile(
            "This file changed since you opened it. Reload to see the new version.".into(),
        )
        .into());
    }
    if !matches!(
        raw_content_type(&target),
        "text/html; charset=utf-8"
            | "text/plain; charset=utf-8"
            | "application/json"
            | "text/css; charset=utf-8"
            | "text/javascript; charset=utf-8"
    ) {
        return Err(Error::Invalid("Only text files can be edited.".into()).into());
    }
    let temp = parent.join(format!(".capri-{}.tmp", Uuid::new_v4()));
    tokio::fs::write(&temp, input.content)
        .await
        .map_err(|_| Error::Upstream("Could not save project file.".into()))?;
    tokio::fs::rename(&temp, target)
        .await
        .map_err(|_| Error::Upstream("Could not save project file.".into()))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct PatchThread {
    title: Option<String>,
    project_dir: Option<String>,
    auto_approve: Option<bool>,
    autonomy: Option<Autonomy>,
    route: Option<Vec<RouteEntry>>,
    mode: Option<Mode>,
    #[serde(default, deserialize_with = "deserialize_nullable_field")]
    effort: Option<Option<Effort>>,
    #[serde(default, deserialize_with = "deserialize_nullable_field")]
    agent_id: Option<Option<String>>,
}

fn deserialize_nullable_field<'de, T, D>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

async fn patch_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<PatchThread>,
) -> std::result::Result<Json<Thread>, ApiError> {
    let mut stored = state.store.state.lock().await;
    if let Some(Some(agent_id)) = input.agent_id.as_ref()
        && !stored.agents.iter().any(|agent| &agent.id == agent_id)
    {
        return Err(Error::NotFound("Agent not found.".into()).into());
    }
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == id)
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    if let Some(title) = input.title {
        thread.title = title;
    }
    if let Some(project_dir) = input.project_dir {
        thread.project_dir = normalize_project_dir(project_dir);
    }
    if let Some(autonomy) = input.autonomy {
        thread.autonomy = autonomy;
        thread.auto_approve = autonomy == Autonomy::High;
    } else if let Some(auto_approve) = input.auto_approve {
        thread.autonomy = if auto_approve {
            Autonomy::High
        } else {
            Autonomy::Low
        };
        thread.auto_approve = auto_approve;
    }
    if let Some(route) = input.route {
        thread.route = route;
    }
    if let Some(mode) = input.mode {
        thread.mode = mode;
    }
    if let Some(effort) = input.effort {
        thread.effort = effort;
    }
    if let Some(agent_id) = input.agent_id {
        thread.agent_id = agent_id;
    }
    thread.updated_at = now_ms();
    let updated = thread.clone();
    state.store.save(&stored).await?;
    Ok(Json(updated))
}

async fn delete_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<StatusCode, ApiError> {
    let mut stored = state.store.state.lock().await;
    let original_len = stored.threads.len();
    stored.threads.retain(|thread| thread.id != id);
    if stored.threads.len() == original_len {
        return Err(Error::NotFound("Thread not found.".into()).into());
    }
    state.store.save(&stored).await?;
    drop(stored);
    state.browser_origins.lock().await.remove(&id);
    let engine = state.store.state.lock().await.browser.engine;
    close_browser_session(&id, engine).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct PostMessage {
    pub(crate) content: String,
    pub(crate) route: Option<Vec<RouteEntry>>,
    pub(crate) replace_from: Option<String>,
    #[serde(default)]
    pub(crate) attachments: Vec<String>,
    #[serde(default)]
    pub(crate) images: Vec<Image>,
    #[serde(default)]
    pub(crate) auto: bool,
}

fn validate_images(images: &[Image]) -> Result<()> {
    if images.len() > 4 {
        return Err(Error::Invalid(
            "A message can include at most four images.".into(),
        ));
    }
    if images.iter().any(|image| {
        image.data.len() > 5 * 1024 * 1024
            || !matches!(
                image.media_type.as_str(),
                "image/png" | "image/jpeg" | "image/gif" | "image/webp"
            )
    }) {
        return Err(Error::Invalid(
            "Images must be PNG, JPEG, GIF, or WebP and no larger than 5 MB.".into(),
        ));
    }
    Ok(())
}

async fn validate_attachments(project_dir: Option<&str>, attachments: &[String]) -> Result<()> {
    for attachment in attachments {
        let project_dir = project_dir
            .ok_or_else(|| Error::Invalid("Attachments require a project folder.".into()))?;
        let (root, target) = canonical_project_path(project_dir, attachment).await?;
        let resolved = tokio::fs::canonicalize(target)
            .await
            .map_err(|_| Error::Invalid("Attachment file not found.".into()))?;
        if !resolved.starts_with(&root) || !resolved.is_file() {
            return Err(Error::Invalid(
                "Attachments must be files inside the project folder.".into(),
            ));
        }
    }
    Ok(())
}

async fn post_message(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<PostMessage>,
) -> std::result::Result<Response, ApiError> {
    let receiver = start_message(state, id, input).await?;
    let stream = UnboundedReceiverStream::new(receiver)
        .map(|event| Ok::<Bytes, Infallible>(Bytes::from(event)));
    let mut response = Response::new(Body::from_stream(stream));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/event-stream"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-cache"),
    );
    Ok(response)
}

pub(crate) async fn start_bridge_message(
    state: &AppState,
    id: &str,
    input: PostMessage,
) -> std::result::Result<UnboundedReceiver<String>, String> {
    start_message(state.clone(), id.to_owned(), input)
        .await
        .map_err(|error| error.0.to_string())
}

async fn start_message(
    state: AppState,
    id: String,
    input: PostMessage,
) -> std::result::Result<UnboundedReceiver<String>, ApiError> {
    start_message_cancellable(state, id, input, CancellationToken::new()).await
}

async fn start_message_cancellable(
    state: AppState,
    id: String,
    input: PostMessage,
    cancellation: CancellationToken,
) -> std::result::Result<UnboundedReceiver<String>, ApiError> {
    if input.content.trim().is_empty() && input.images.is_empty() && input.attachments.is_empty() {
        return Err(Error::Invalid("Message content is required.".into()).into());
    }
    validate_images(&input.images)?;
    let running_guard = {
        let mut running = lock_running(&state.running);
        if running.contains_key(&id) {
            return Err(Error::Busy("This thread is already running.".into()).into());
        }
        running.insert(id.clone(), cancellation.clone());
        RunningGuard {
            running: Arc::clone(&state.running),
            thread_id: id.clone(),
        }
    };
    let project_dir = state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .map(|thread| thread.project_dir.clone())
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    validate_attachments(project_dir.as_deref(), &input.attachments).await?;
    let (thread, route) = {
        let mut stored = state.store.state.lock().await;
        let thread = stored
            .threads
            .iter_mut()
            .find(|thread| thread.id == id)
            .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
        let route = input.route.unwrap_or_else(|| thread.route.clone());
        let now = now_ms();
        if !input.auto {
            thread.check_rounds = 0;
        }
        if let Some(replace_from) = input.replace_from {
            let index = thread
                .messages
                .iter()
                .position(|message| message.id == replace_from)
                .ok_or_else(|| Error::NotFound("Message not found.".into()))?;
            thread.messages.truncate(index);
        }
        if thread.title.is_empty() {
            thread.title = input.content.chars().take(48).collect();
        }
        thread.route = route.clone();
        thread.updated_at = now;
        let resumes = thread.run.as_ref().map_or(0, |run| run.resumes);
        thread.run = Some(crate::store::RunMark {
            started_at: now,
            status: "running".into(),
            reason: None,
            resumes,
        });
        thread.messages.push(StoredMessage {
            id: Uuid::new_v4().to_string(),
            role: "user".into(),
            content: input.content,
            auto: input.auto,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: input.attachments,
            images: input.images,
            changes: Vec::new(),
            kind: None,
            created_at: now,
        });
        let thread = thread.clone();
        state.store.save(&stored).await?;
        (thread, route)
    };

    let (sender, receiver) = mpsc::unbounded_channel::<String>();
    emit(&sender, json!({"type":"run_state","run":thread.run.clone()}));
    let user_message = thread.messages.last().cloned();
    if let Some(message) = user_message {
        emit(&sender, json!({ "type": "user", "message": message }));
    }
    let task_sender = sender.clone();
    let state_sender = sender.clone();
    let cleanup_state = state.clone();
    let thread_id = thread.id.clone();
    tokio::spawn(async move {
        let _running_guard = running_guard;
        run_route(state, thread, route, task_sender, cancellation).await;
        let mut stored = cleanup_state.store.state.lock().await;
        if let Some(thread) = stored.threads.iter_mut().find(|thread| thread.id == thread_id)
            && thread.run.as_ref().is_some_and(|run| run.status != "paused")
        {
            thread.run = None;
        }
        let run = stored
            .threads
            .iter()
            .find(|thread| thread.id == thread_id)
            .and_then(|thread| thread.run.clone());
        let _ = cleanup_state.store.save(&stored).await;
        drop(stored);
        emit(&state_sender, json!({"type":"run_state","run":run}));
    });
    Ok(receiver)
}

async fn resume_prompt(state: &AppState, id: &str) -> std::result::Result<String, ApiError> {
    let stored = state.store.state.lock().await;
    let run = stored
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .and_then(|thread| thread.run.as_ref())
        .filter(|run| run.status == "paused" || run.status == "interrupted")
        .ok_or_else(|| Error::Invalid("This thread has no interrupted run to resume.".into()))?;
    Ok(format!(
        "Resume: your previous run was interrupted ({}). Check the current state of the files and continue where you left off.",
        run.reason.as_deref().unwrap_or_default()
    ))
}

async fn resume_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<Response, ApiError> {
    let content = resume_prompt(&state, &id).await?;
    let receiver = start_message(
        state,
        id,
        PostMessage {
            content,
            route: None,
            replace_from: None,
            attachments: Vec::new(),
            images: Vec::new(),
            auto: false,
        },
    )
    .await?;
    let stream = UnboundedReceiverStream::new(receiver)
        .map(|event| Ok::<Bytes, Infallible>(Bytes::from(event)));
    let mut response = Response::new(Body::from_stream(stream));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/event-stream"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-cache"),
    );
    Ok(response)
}

async fn dismiss_thread_run(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<StatusCode, ApiError> {
    let mut stored = state.store.state.lock().await;
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == id)
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    thread.run = None;
    state.store.save(&stored).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn resume_bridge_thread(
    state: &AppState,
    id: &str,
) -> std::result::Result<UnboundedReceiver<String>, String> {
    let content = resume_prompt(state, id)
        .await
        .map_err(|error| error.0.to_string())?;
    start_bridge_message(
        state,
        id,
        PostMessage {
            content,
            route: None,
            replace_from: None,
            attachments: Vec::new(),
            images: Vec::new(),
            auto: false,
        },
    )
    .await
}

async fn stop_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<StatusCode, ApiError> {
    let cancellation = lock_running(&state.running).get(&id).cloned();
    let Some(cancellation) = cancellation else {
        return Ok(StatusCode::NO_CONTENT);
    };
    cancellation.cancel();
    let mut approvals = state.approvals.lock().await;
    let approval_keys: Vec<_> = approvals
        .keys()
        .filter(|(thread_id, _)| thread_id == &id)
        .cloned()
        .collect();
    for key in approval_keys {
        if let Some(sender) = approvals.remove(&key) {
            let _ = sender.send(false);
        }
    }
    let mut clarifications = state.clarifications.lock().await;
    let clarification_keys: Vec<_> = clarifications
        .keys()
        .filter(|(thread_id, _)| thread_id == &id)
        .cloned()
        .collect();
    for key in clarification_keys {
        if let Some(sender) = clarifications.remove(&key) {
            let _ = sender.send(String::new());
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn interrupt_bridge_thread(state: &AppState, id: &str) {
    let cancellation = lock_running(&state.running).get(id).cloned();
    if let Some(cancellation) = cancellation {
        cancellation.cancel();
        let mut approvals = state.approvals.lock().await;
        let keys: Vec<_> = approvals
            .keys()
            .filter(|(thread_id, _)| thread_id == id)
            .cloned()
            .collect();
        for key in keys {
            if let Some(sender) = approvals.remove(&key) {
                let _ = sender.send(false);
            }
        }
        let mut clarifications = state.clarifications.lock().await;
        let keys: Vec<_> = clarifications
            .keys()
            .filter(|(thread_id, _)| thread_id == id)
            .cloned()
            .collect();
        for key in keys {
            if let Some(sender) = clarifications.remove(&key) {
                let _ = sender.send(String::new());
            }
        }
    }
}

pub(crate) async fn respond_bridge_approval(
    state: &AppState,
    thread_id: &str,
    call_id: &str,
    allow: bool,
) -> std::result::Result<(), String> {
    let sender = state
        .approvals
        .lock()
        .await
        .remove(&(thread_id.to_owned(), call_id.to_owned()))
        .ok_or_else(|| "Approval not found.".to_owned())?;
    sender
        .send(allow)
        .map_err(|_| "Approval not found.".to_owned())
}

#[derive(Deserialize)]
struct ShellCommand {
    command: String,
}

async fn shell_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<ShellCommand>,
) -> std::result::Result<Json<StoredMessage>, ApiError> {
    let cancellation = CancellationToken::new();
    let running_guard = {
        let mut running = lock_running(&state.running);
        if running.contains_key(&id) {
            return Err(Error::Busy("This thread is already running.".into()).into());
        }
        running.insert(id.clone(), cancellation.clone());
        RunningGuard {
            running: Arc::clone(&state.running),
            thread_id: id.clone(),
        }
    };
    let (project_dir, port) = state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .map(|thread| (thread.project_dir.clone(), thread.port))
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    let project_dir = project_dir
        .ok_or_else(|| Error::Invalid("A project folder is required.".into()))?;
    if !Path::new(&project_dir).is_dir() {
        return Err(Error::Invalid("Project folder not found.".into()).into());
    }
    let output = match run_project_command(&project_dir, &input.command, port, &cancellation).await {
        Ok(output) => output,
        Err(Error::Upstream(output)) => output,
        Err(error) => error.to_string(),
    };
    let now = now_ms();
    let message = StoredMessage {
        id: Uuid::new_v4().to_string(),
        role: "user".into(),
        content: format!("$ {}\n{output}", input.command),
        auto: false,
        provider_id: None,
        provider_name: None,
        model: None,
        duration_ms: None,
        notes: Vec::new(),
        tools: Vec::new(),
        usage: None,
        attachments: Vec::new(),
        images: Vec::new(),
        changes: Vec::new(),
        kind: Some("shell".into()),
        created_at: now,
    };
    let mut stored = state.store.state.lock().await;
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == id)
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    thread.messages.push(message.clone());
    thread.updated_at = now;
    state.store.save(&stored).await?;
    drop(running_guard);
    Ok(Json(message))
}

#[derive(Deserialize)]
struct FilesQuery {
    q: Option<String>,
}

fn is_subsequence(query: &str, candidate: &str) -> bool {
    let query = query.to_lowercase();
    let mut query = query.chars().peekable();
    for character in candidate.to_lowercase().chars() {
        if query.peek() == Some(&character) {
            query.next();
        }
    }
    query.next().is_none()
}

fn should_skip_directory(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name.to_ascii_lowercase().as_str(),
            ".git" | "node_modules" | "target" | "dist" | "build" | ".venv"
        )
}

async fn search_thread_files(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Query(query): Query<FilesQuery>,
) -> std::result::Result<Json<Vec<String>>, ApiError> {
    let project_dir = state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .map(|thread| thread.project_dir.clone())
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    let Some(project_dir) = project_dir else {
        return Ok(Json(Vec::new()));
    };
    let root = tokio::fs::canonicalize(&project_dir)
        .await
        .map_err(|_| Error::Invalid("Project folder not found.".into()))?;
    if !root.is_dir() {
        return Err(Error::Invalid("Project folder not found.".into()).into());
    }
    let query = query.q.unwrap_or_default();
    let mut directories = vec![root.clone()];
    let mut files = Vec::new();
    let mut entries_seen = 0usize;
    'walk: while let Some(directory) = directories.pop() {
        let mut entries = match tokio::fs::read_dir(directory).await {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        loop {
            let entry = match entries.next_entry().await {
                Ok(Some(entry)) => entry,
                Ok(None) | Err(_) => break,
            };
            entries_seen += 1;
            if entries_seen > 20_000 {
                break 'walk;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let file_type = match entry.file_type().await {
                Ok(file_type) => file_type,
                Err(_) => continue,
            };
            if file_type.is_dir() {
                if !should_skip_directory(&name) {
                    directories.push(path);
                }
            } else if file_type.is_file()
                && let Ok(relative) = path.strip_prefix(&root)
            {
                let relative = relative.to_string_lossy().replace('\\', "/");
                if is_subsequence(&query, &relative) {
                    files.push(relative);
                }
            }
        }
    }
    files.sort_by(|left, right| {
        left.chars()
            .count()
            .cmp(&right.chars().count())
            .then_with(|| left.cmp(right))
    });
    files.truncate(50);
    Ok(Json(files))
}

async fn compact_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<Json<Thread>, ApiError> {
    let thread = state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .cloned()
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    let cancellation = CancellationToken::new();
    let running_guard = {
        let mut running = lock_running(&state.running);
        if running.contains_key(&id) {
            return Err(Error::Busy("This thread is already running.".into()).into());
        }
        running.insert(id.clone(), cancellation.clone());
        RunningGuard {
            running: Arc::clone(&state.running),
            thread_id: id.clone(),
        }
    };
    if thread.route.is_empty() {
        return Err(Error::Invalid("Route is empty.".into()).into());
    }
    let system_prompt = agent_system_prompt(&state, &thread).await;
    let base_messages = provider_chat_messages(&thread, None).await;
    let mut last_error = "No provider in the thread route was available.".to_owned();
    let mut result = None;
    for entry in &thread.route {
        let candidate = {
            let stored = state.store.state.lock().await;
            route_provider(&stored.providers, &entry.provider_id)
        };
        let Some((candidate, available)) = candidate else {
            last_error = format!(
                "Provider {} was not found or is disabled.",
                entry.provider_id
            );
            continue;
        };
        if candidate.kind == ProviderKind::Cli
            && (!available
                || validate_project_dir(candidate.kind, thread.project_dir.as_deref()).is_err())
        {
            last_error = format!("{} is not available for this project.", candidate.name);
            continue;
        }
        let mut messages = base_messages.clone();
        if candidate.kind != ProviderKind::Cli
            && let Some(system_prompt) = system_prompt.as_deref()
        {
            messages.insert(
                0,
                ChatMessage {
                    role: "system".into(),
                    content: system_prompt.to_owned(),
                    images: Vec::new(),
                },
            );
        }
        messages.push(ChatMessage {
            role: "user".into(),
            content: "Provide a concise summary preserving decisions, file paths, and open tasks."
                .into(),
            images: Vec::new(),
        });
        let cwd = thread
            .project_dir
            .as_deref()
            .map(Path::new)
            .filter(|directory| directory.is_dir());
        let started = Instant::now();
        let partial = Arc::new(Mutex::new(String::new()));
        let partial_for_delta = Arc::clone(&partial);
        let content = tokio::select! {
            content = provider::stream_chat_with_port(
                &state.client,
                &candidate,
                &entry.model,
                &messages,
                cwd,
                thread.port,
                move |text| append_agent_content(&partial_for_delta, &text),
            ) => content,
            _ = cancellation.cancelled() => {
                let partial = StoredMessage {
                    id: Uuid::new_v4().to_string(),
                    role: "assistant".into(),
                    content: agent_content_snapshot(&partial),
                    auto: false,
                    provider_id: Some(candidate.id.clone()),
                    provider_name: Some(candidate.name.clone()),
                    model: Some(entry.model.clone()),
                    duration_ms: Some(started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64),
                    notes: vec!["Stopped.".into()],
                    tools: Vec::new(),
                    usage: None,
                    attachments: Vec::new(),
                    images: Vec::new(),
                    changes: Vec::new(),
                    kind: Some("summary".into()),
                    created_at: now_ms(),
                };
                let mut stored = state.store.state.lock().await;
                let current = stored.threads.iter_mut().find(|current| current.id == id)
                    .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
                current.messages = vec![partial];
                current.updated_at = now_ms();
                let updated = current.clone();
                state.store.save(&stored).await?;
                drop(running_guard);
                return Ok(Json(updated));
            }
        };
        match content {
            Ok(content) => {
                result = Some((candidate, entry.model.clone(), started, content));
                break;
            }
            Err(error) => last_error = error.to_string(),
        }
    }
    let Some((provider, model, started, content)) = result else {
        return Err(Error::Upstream(last_error).into());
    };
    let count = thread.messages.len();
    let now = now_ms();
    let summary = StoredMessage {
        id: Uuid::new_v4().to_string(),
        role: "assistant".into(),
        content,
        auto: false,
        provider_id: Some(provider.id),
        provider_name: Some(provider.name),
        model: Some(model),
        duration_ms: Some(started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64),
        notes: vec![format!("Summary of {count} earlier messages")],
        tools: Vec::new(),
        usage: None,
        attachments: Vec::new(),
        images: Vec::new(),
        changes: Vec::new(),
        kind: Some("summary".into()),
        created_at: now,
    };
    let mut stored = state.store.state.lock().await;
    let current = stored
        .threads
        .iter_mut()
        .find(|current| current.id == id)
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    current.messages = vec![summary];
    current.updated_at = now;
    let updated = current.clone();
    state.store.save(&stored).await?;
    drop(running_guard);
    Ok(Json(updated))
}

pub(crate) async fn compact_bridge_thread(
    state: &AppState,
    id: &str,
) -> std::result::Result<(), String> {
    compact_thread(State(state.clone()), PathParam(id.to_owned()))
        .await
        .map(|_| ())
        .map_err(|error| error.0.to_string())
}

async fn rewind_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
) -> std::result::Result<Json<Thread>, ApiError> {
    if lock_running(&state.running).contains_key(&id) {
        return Err(Error::Busy("Stop the chat before rewinding.".into()).into());
    }
    let snapshot = state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .cloned()
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    let index = snapshot
        .messages
        .iter()
        .rposition(|message| message.role == "user" && !message.auto)
        .ok_or_else(|| Error::Invalid("There is no user turn to rewind.".into()))?;
    let turns = snapshot.messages[index..]
        .iter()
        .filter(|message| message.role == "user")
        .map(|message| message.id.clone())
        .collect::<Vec<_>>();
    if let Some(project_dir) = snapshot.project_dir.as_deref() {
        for turn in turns.iter().rev() {
            crate::checkpoint::undo_turn(
                state.store.data_dir(),
                &snapshot.id,
                turn,
                project_dir,
                false,
            )
            .await?;
        }
    }
    let mut stored = state.store.state.lock().await;
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == id)
        .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
    let index = thread
        .messages
        .iter()
        .rposition(|message| message.role == "user" && !message.auto)
        .ok_or_else(|| Error::Invalid("There is no user turn to rewind.".into()))?;
    thread.messages.truncate(index);
    thread.updated_at = now_ms();
    let updated = thread.clone();
    state.store.save(&stored).await?;
    Ok(Json(updated))
}

pub(crate) async fn rewind_bridge_thread(
    state: &AppState,
    id: &str,
) -> std::result::Result<(), String> {
    rewind_thread(State(state.clone()), PathParam(id.to_owned()))
        .await
        .map(|_| ())
        .map_err(|error| error.0.to_string())
}

pub(crate) async fn respond_bridge_clarification(
    state: &AppState,
    thread_id: &str,
    request_id: &str,
    answer: String,
) -> std::result::Result<(), String> {
    let sender = state
        .clarifications
        .lock()
        .await
        .remove(&(thread_id.to_owned(), request_id.to_owned()))
        .ok_or_else(|| "Clarification not found.".to_owned())?;
    sender
        .send(answer)
        .map_err(|_| "Clarification not found.".to_owned())
}

#[derive(Deserialize)]
struct ResolveApproval {
    allow: bool,
}

async fn resolve_approval(
    State(state): State<AppState>,
    PathParam((id, call_id)): PathParam<(String, String)>,
    Json(input): Json<ResolveApproval>,
) -> std::result::Result<StatusCode, ApiError> {
    let sender = state
        .approvals
        .lock()
        .await
        .remove(&(id, call_id))
        .ok_or_else(|| Error::NotFound("Approval not found.".into()))?;
    sender
        .send(input.allow)
        .map_err(|_| Error::NotFound("Approval not found.".into()))?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_project_dir(kind: ProviderKind, project_dir: Option<&str>) -> Result<()> {
    if kind == ProviderKind::Cli
        && let Some(dir) = project_dir
        && !Path::new(dir).is_dir()
    {
        return Err(Error::Invalid(format!("Project folder {dir} not found.")));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum BuiltinTool {
    ReadFile,
    ListDir,
    WriteFile,
    RunCommand,
    AskUser,
    LoadSkill,
    PluginManager,
    Delegate,
    PlanGraph,
    TerminalList,
    TerminalRead,
    TerminalSend,
    UpdateTodos,
    Browser,
}

#[derive(Clone)]
enum ToolTarget {
    Builtin(BuiltinTool),
    Browser { external: bool },
    Plugin {
        directory: PathBuf,
        tool: crate::plugin::PluginTool,
    },
    Mcp {
        server_id: String,
        tool_name: String,
    },
}

fn tool_mutates_workspace(target: &ToolTarget) -> bool {
    matches!(
        target,
        ToolTarget::Builtin(
            BuiltinTool::WriteFile | BuiltinTool::RunCommand | BuiltinTool::PlanGraph,
        )
            | ToolTarget::Plugin { .. }
            | ToolTarget::Mcp { .. }
    )
}

struct AgentToolset {
    definitions: Vec<provider::ProviderTool>,
    targets: HashMap<String, ToolTarget>,
    connections: HashMap<String, mcp::Connection>,
    servers: HashMap<String, McpServer>,
    skills: HashMap<String, crate::plugin::SkillSource>,
}

struct AgentOutcome {
    content: String,
    tools: Vec<ToolRun>,
    usage: Option<Usage>,
}

#[derive(Default)]
struct AgentToolRunState {
    tools: Vec<ToolRun>,
    tools_ran: bool,
}

struct AgentToolContext<'a> {
    state: &'a AppState,
    thread: &'a Thread,
    provider: &'a Provider,
    toolset: &'a AgentToolset,
    sender: &'a UnboundedSender<String>,
    cancellation: &'a CancellationToken,
}

struct AgentAttempt<'a> {
    state: &'a AppState,
    provider: &'a Provider,
    model: &'a str,
    thread: &'a Thread,
    toolset: &'a mut AgentToolset,
    messages: &'a [ChatMessage],
    attempt_notes: &'a mut Vec<String>,
    sender: &'a UnboundedSender<String>,
    cancellation: &'a CancellationToken,
}

struct StoppedRun<'a> {
    thread: &'a Thread,
    provider: Option<&'a Provider>,
    model: Option<&'a str>,
    started: Instant,
    notes: Vec<String>,
    content: String,
    tools: Vec<ToolRun>,
    usage: Option<Usage>,
}

struct AgentFailure {
    error: Error,
    content: String,
    tools: Vec<ToolRun>,
    tools_ran: bool,
    usage: Option<Box<Usage>>,
    stopped: bool,
}

fn builtin_definitions() -> [(BuiltinTool, provider::ProviderTool); 5] {
    #[cfg(windows)]
    let run_command_description = "Run a command with cmd in the project.";
    #[cfg(not(windows))]
    let run_command_description = "Run a command with sh in the project.";

    [
        (
            BuiltinTool::ReadFile,
            provider::ProviderTool {
                name: "read_file".into(),
                description: "Read a file in the project.".into(),
                input_schema: json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
            },
        ),
        (
            BuiltinTool::ListDir,
            provider::ProviderTool {
                name: "list_dir".into(),
                description: "List a directory in the project.".into(),
                input_schema: json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
            },
        ),
        (
            BuiltinTool::WriteFile,
            provider::ProviderTool {
                name: "write_file".into(),
                description: "Write a file in the project.".into(),
                input_schema: json!({"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}),
            },
        ),
        (
            BuiltinTool::RunCommand,
            provider::ProviderTool {
                name: "run_command".into(),
                description: run_command_description.into(),
                input_schema: json!({"type":"object","properties":{"command":{"type":"string"}},"required":["command"]}),
            },
        ),
        (
            BuiltinTool::Browser,
            provider::ProviderTool {
                name: "browser".into(),
                description: "Drive a real Chrome via agent-browser. Loop: open <url> → snapshot -i (interactive elements with refs like @e3) → click/fill/press using refs → snapshot -i again after the page changes. Use screenshot to see the page and console/errors to read problems. Prefer snapshot over screenshot.".into(),
                input_schema: json!({"type":"object","properties":{"args":{"type":"array","items":{"type":"string"}}},"required":["args"]}),
            },
        ),
    ]
}

async fn agent_toolset(
    state: &AppState,
    project_dir: Option<&str>,
    mode: Mode,
    notes: &mut Vec<String>,
) -> AgentToolset {
    let mut toolset = AgentToolset {
        definitions: Vec::new(),
        targets: HashMap::new(),
        connections: HashMap::new(),
        servers: HashMap::new(),
        skills: HashMap::new(),
    };
    let mut aliases = HashSet::new();
    let ask_user = provider::ProviderTool {
        name: "ask_user".into(),
        description: "Ask the user a question and wait for their answer.".into(),
        input_schema: json!({
            "type":"object",
            "properties":{
                "question":{"type":"string"},
                "choices":{"type":"array","items":{"type":"string"}}
            },
            "required":["question"]
        }),
    };
    toolset.targets.insert(
        ask_user.name.clone(),
        ToolTarget::Builtin(BuiltinTool::AskUser),
    );
    toolset.definitions.push(ask_user);
    let load_skill = provider::ProviderTool {
        name: "load_skill".into(),
        description: "Load the markdown body of an available skill.".into(),
        input_schema: json!({
            "type":"object",
            "properties":{"name":{"type":"string"}},
            "required":["name"]
        }),
    };
    toolset.targets.insert(
        load_skill.name.clone(),
        ToolTarget::Builtin(BuiltinTool::LoadSkill),
    );
    toolset.definitions.push(load_skill);
    let update_todos = provider::ProviderTool {
        name: "update_todos".into(),
        description: "Update the current thread's todo list.".into(),
        input_schema: json!({
            "type":"object",
            "properties":{
                "items":{"type":"array","items":{
                    "type":"object",
                    "properties":{
                        "text":{"type":"string"},
                        "status":{"type":"string","enum":["pending","in_progress","done"]}
                    },
                    "required":["text","status"],
                    "additionalProperties":false
                }}
            },
            "required":["items"],
            "additionalProperties":false
        }),
    };
    toolset.targets.insert(
        update_todos.name.clone(),
        ToolTarget::Builtin(BuiltinTool::UpdateTodos),
    );
    toolset.definitions.push(update_todos);
    if mode == Mode::Creator {
        let plugin_manager = provider::ProviderTool {
            name: "plugin_manager".into(),
            description: "Manage Capri plugins in the current project.".into(),
            input_schema: json!({
                "type":"object",
                "properties":{
                    "action":{"type":"string","enum":["install","reload","list","inspect","enable","disable","remove"]},
                    "path":{"type":"string"},
                    "id":{"type":"string"},
                    "replace":{"type":"boolean"}
                },
                "required":["action"]
            }),
        };
        toolset.targets.insert(
            plugin_manager.name.clone(),
            ToolTarget::Builtin(BuiltinTool::PluginManager),
        );
        toolset.definitions.push(plugin_manager);
    }
    if matches!(mode, Mode::Build | Mode::Creator) {
        let delegate = provider::ProviderTool {
            name: "delegate".into(),
            description: "Delegate up to four read-only research tasks to child threads.".into(),
            input_schema: json!({
                "type":"object",
                "properties":{
                    "tasks":{"type":"array","maxItems":4,"items":{
                        "type":"object",
                        "properties":{"title":{"type":"string"},"prompt":{"type":"string"}},
                        "required":["title","prompt"],
                        "additionalProperties":false
                    }}
                },
                "required":["tasks"],
                "additionalProperties":false
            }),
        };
        toolset.targets.insert(
            delegate.name.clone(),
            ToolTarget::Builtin(BuiltinTool::Delegate),
        );
        toolset.definitions.push(delegate);
        for (tool, name, description, input_schema) in [
            (
                BuiltinTool::TerminalList,
                "terminal_list",
                "List only terminals currently shared with Capri, including their last published activity.",
                json!({"type":"object","properties":{},"additionalProperties":false}),
            ),
            (
                BuiltinTool::TerminalRead,
                "terminal_read",
                "Read bounded recent output from a shared terminal. Unshared terminals are unavailable.",
                json!({"type":"object","properties":{"id":{"type":"string"},"lines":{"type":"integer","minimum":1,"maximum":200}},"required":["id"],"additionalProperties":false}),
            ),
            (
                BuiltinTool::TerminalSend,
                "terminal_send",
                "Queue a bounded prompt for a shared terminal. This only creates a request card; the user must press Allow before anything is typed, and delivery waits until the CLI is ready.",
                json!({"type":"object","properties":{"id":{"type":"string"},"text":{"type":"string","minLength":1,"maxLength":4000},"why":{"type":"string","minLength":1,"maxLength":500}},"required":["id","text","why"],"additionalProperties":false}),
            ),
        ] {
            let definition = provider::ProviderTool {
                name: name.into(),
                description: description.into(),
                input_schema,
            };
            toolset
                .targets
                .insert(name.into(), ToolTarget::Builtin(tool));
            toolset.definitions.push(definition);
        }
        let lanes = state.store.state.lock().await.lanes.clone();
        let lane_description = ["quick", "deep", "visual", "review"]
            .iter()
            .map(|lane| {
                format!(
                    "{lane}: {}",
                    if lanes.get(*lane).is_some_and(|routes| !routes.is_empty()) {
                        "configured"
                    } else {
                        "uses the thread's model"
                    }
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let plan_graph = provider::ProviderTool {
            name: "plan_graph".into(),
            description: format!(
                "Plan and execute a validated task graph. Ready nodes run up to three at a time; a verifier checks the goal and optional command, with at most two repair rounds. Model lanes: {lane_description}."
            ),
            input_schema: json!({
                "type":"object",
                "properties":{
                    "title":{"type":"string"},
                    "goal":{"type":"string"},
                    "check":{"type":"string"},
                    "nodes":{"type":"array","minItems":1,"maxItems":12,"items":{
                        "type":"object",
                        "properties":{
                            "id":{"type":"string","pattern":"^[a-z0-9-]{1,32}$"},
                            "label":{"type":"string","maxLength":100},
                            "prompt":{"type":"string","maxLength":20000},
                            "deps":{"type":"array","items":{"type":"string"}},
                            "lane":{"type":"string","enum":["quick","deep","visual","review"]}
                        },
                        "required":["id","label","prompt","deps"],
                        "additionalProperties":false
                    }}
                },
                "required":["title","goal","nodes"],
                "additionalProperties":false
            }),
        };
        toolset.targets.insert(
            plan_graph.name.clone(),
            ToolTarget::Builtin(BuiltinTool::PlanGraph),
        );
        toolset.definitions.push(plan_graph);
    }
    let mut skill_notes = Vec::new();
    for skill in crate::plugin::skill_sources(&state.store, &mut skill_notes).await {
        toolset.skills.entry(skill.name.clone()).or_insert(skill);
    }
    notes.extend(skill_notes);
    if project_dir.is_some() {
        for (target, definition) in builtin_definitions().into_iter().filter(|(target, _)| {
            matches!(mode, Mode::Build | Mode::Creator)
                || matches!(target, BuiltinTool::ReadFile | BuiltinTool::ListDir)
        }) {
            toolset
                .targets
                .insert(definition.name.clone(), ToolTarget::Builtin(target));
            toolset.definitions.push(definition);
        }
    }
    if mode == Mode::Plan {
        return toolset;
    }
    let enabled_plugins = crate::plugin::enabled(&state.store, notes).await;
    let mut servers = state.store.state.lock().await.mcp_servers.clone();
    for plugin in enabled_plugins {
        for tool in &plugin.manifest.tools {
            let alias = format!("plugin__{}__{}", plugin.manifest.id, tool.name);
            if !aliases.insert(alias.clone()) {
                notes.push(format!("Plugin tool alias {alias} is already in use."));
                continue;
            }
            toolset.targets.insert(
                alias.clone(),
                ToolTarget::Plugin {
                    directory: plugin.root.clone(),
                    tool: tool.clone(),
                },
            );
            toolset.definitions.push(provider::ProviderTool {
                name: alias,
                description: tool.description.clone(),
                input_schema: tool.input_schema.clone(),
            });
        }
        for mut server in plugin.manifest.mcp {
            if server.enabled {
                server.id = format!("plugin__{}__{}", plugin.manifest.id, server.id);
                server.name = format!("{} · {}", plugin.manifest.name, server.name);
                servers.push(server);
            }
        }
    }
    // shortcut: connect per run; pool only if startup latency becomes measurable.
    for server in servers.into_iter().filter(|server| server.enabled) {
        let connection = match mcp::connect(&server).await {
            Ok(connection) => connection,
            Err(error) => {
                notes.push(format!(
                    "{}: {}",
                    server.name,
                    mcp::redact_error(&server, &error.to_string())
                ));
                continue;
            }
        };
        let remote_tools = match mcp::list_tools(&connection).await {
            Ok(tools) => tools,
            Err(error) => {
                notes.push(format!(
                    "{}: {}",
                    server.name,
                    mcp::redact_error(&server, &error.to_string())
                ));
                continue;
            }
        };
        for tool in remote_tools {
            let name = tool.name.to_string();
            let alias = mcp::unique_tool_alias(&server.id, &name, &aliases);
            aliases.insert(alias.clone());
            let schema = Value::Object(tool.input_schema.as_ref().clone());
            toolset.targets.insert(
                alias.clone(),
                ToolTarget::Mcp {
                    server_id: server.id.clone(),
                    tool_name: name,
                },
            );
            toolset.definitions.push(provider::ProviderTool {
                name: alias,
                description: tool
                    .description
                    .map_or_else(String::new, |text| text.to_string()),
                input_schema: schema,
            });
        }
        toolset.servers.insert(server.id.clone(), server.clone());
        toolset.connections.insert(server.id.clone(), connection);
    }
    toolset
}

async fn request_tool_approval(
    state: &AppState,
    thread_id: &str,
    call_id: &str,
    name: &str,
    args: &Value,
    sender: &UnboundedSender<String>,
    cancellation: &CancellationToken,
) -> bool {
    let key = (thread_id.to_owned(), call_id.to_owned());
    let (reply, receiver) = oneshot::channel();
    state.approvals.lock().await.insert(key.clone(), reply);
    emit(
        sender,
        json!({"type":"approval","id":call_id,"name":name,"args":args}),
    );
    let allowed = tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(600), receiver) => matches!(result, Ok(Ok(true))),
        _ = sender.closed() => false,
        _ = cancellation.cancelled() => false,
    };
    state.approvals.lock().await.remove(&key);
    allowed
}

async fn request_user_answer(
    state: &AppState,
    thread_id: &str,
    call_id: &str,
    args: &Value,
    sender: &UnboundedSender<String>,
    cancellation: &CancellationToken,
) -> Option<String> {
    let question = args.get("question")?.as_str()?.trim();
    if question.is_empty() {
        return None;
    }
    let choices = args
        .get("choices")
        .and_then(Value::as_array)
        .map(|choices| {
            choices
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        });
    let key = (thread_id.to_owned(), call_id.to_owned());
    let (reply, receiver) = oneshot::channel();
    state.clarifications.lock().await.insert(key.clone(), reply);
    let mut event = json!({
        "type":"clarify",
        "id":call_id,
        "question":question,
    });
    if let Some(choices) = choices {
        event["choices"] = json!(choices);
    }
    emit(sender, event);
    let answer = tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(600), receiver) => result.ok().and_then(|reply| reply.ok()),
        _ = sender.closed() => None,
        _ = cancellation.cancelled() => None,
    };
    state.clarifications.lock().await.remove(&key);
    answer
}

pub(crate) async fn thread_autonomy(state: &AppState, thread_id: &str) -> Autonomy {
    if state
        .session_auto_approve
        .lock()
        .await
        .contains(thread_id)
    {
        return Autonomy::High;
    }
    state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| thread.id == thread_id)
        .map_or(Autonomy::Low, |thread| thread.autonomy)
}

fn risky_command(command: &str) -> bool {
    let mut segments = Vec::new();
    let mut start = 0;
    let chars = command.char_indices().collect::<Vec<_>>();
    for (position, &(index, character)) in chars.iter().enumerate() {
        if !matches!(character, ';' | '&' | '|') {
            continue;
        }
        let previous = position
            .checked_sub(1)
            .and_then(|previous| chars.get(previous))
            .map(|(_, character)| *character);
        let next = chars.get(position + 1).map(|(_, character)| *character);
        let pipe = character == '|' && previous != Some('|') && next != Some('|');
        segments.push((
            command[start..index]
                .split_whitespace()
                .map(str::to_ascii_lowercase)
                .collect::<Vec<_>>(),
            pipe,
        ));
        start = index + character.len_utf8();
    }
    segments.push((
        command[start..]
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect::<Vec<_>>(),
        false,
    ));

    segments.iter().enumerate().any(|(index, (argv, piped))| {
        let Some(command) = argv.first().map(String::as_str) else {
            return false;
        };
        let recursive = |flag: &str| {
            flag.starts_with('-') && !flag.starts_with("--") && flag.contains('r')
        };
        let next_command = segments[index + 1..]
            .iter()
            .find_map(|(argv, _)| argv.first().map(String::as_str));
        (command == "rm" && argv.iter().skip(1).any(|arg| recursive(arg)))
            || command == "dd"
            || command.starts_with("mkfs")
            || matches!(command, "sudo" | "docker")
            || (command == "chmod" && argv.iter().skip(1).any(|arg| recursive(arg)))
            || matches!(argv.as_slice(), [git, push, ..] if git == "git" && push == "push")
            || matches!(
                argv.as_slice(),
                [git, reset, hard, ..] if git == "git" && reset == "reset" && hard == "--hard"
            )
            || matches!(
                argv.as_slice(),
                [git, clean, ..] if git == "git" && clean == "clean"
            )
            || matches!(
                argv.as_slice(),
                [npm, publish, ..] if npm == "npm" && publish == "publish"
            )
            || matches!(
                argv.as_slice(),
                [cargo, publish, ..] if cargo == "cargo" && publish == "publish"
            )
            || (*piped
                && matches!(command, "curl" | "wget")
                && matches!(next_command, Some("sh" | "bash")))
    })
}

fn needs_approval(
    autonomy: Autonomy,
    target: &ToolTarget,
    command: Option<&str>,
) -> bool {
    match autonomy {
        Autonomy::Off if matches!(target, ToolTarget::Browser { .. }) => true,
        Autonomy::Low | Autonomy::Medium if let ToolTarget::Browser { external } = target => *external,
        Autonomy::High => false,
        Autonomy::Off => !matches!(
            target,
            ToolTarget::Builtin(
                BuiltinTool::ReadFile
                    | BuiltinTool::ListDir
                    | BuiltinTool::AskUser
                    | BuiltinTool::LoadSkill
                    | BuiltinTool::Delegate
                    | BuiltinTool::TerminalList
                    | BuiltinTool::TerminalRead
                    | BuiltinTool::TerminalSend
                    | BuiltinTool::UpdateTodos
            )
        ),
        Autonomy::Low => matches!(
            target,
            ToolTarget::Builtin(BuiltinTool::RunCommand)
                | ToolTarget::Builtin(BuiltinTool::PlanGraph)
                | ToolTarget::Plugin { .. }
                | ToolTarget::Mcp { .. }
                | ToolTarget::Builtin(BuiltinTool::PluginManager)
        ),
        Autonomy::Medium => match target {
            ToolTarget::Builtin(BuiltinTool::RunCommand) => {
                command.is_some_and(risky_command)
            }
            ToolTarget::Builtin(BuiltinTool::PlanGraph) => true,
            ToolTarget::Plugin { .. }
            | ToolTarget::Mcp { .. }
            | ToolTarget::Builtin(BuiltinTool::PluginManager) => true,
            _ => false,
        },
    }
}

fn redact_tool_args(args: &Value, api_key: Option<&str>) -> Value {
    let serialized = match serde_json::to_string(args) {
        Ok(serialized) => serialized,
        Err(_) => args.to_string(),
    };
    let redacted = provider::redact_message(&serialized, api_key);
    match serde_json::from_str(&redacted) {
        Ok(args) => args,
        Err(_) => Value::String(redacted),
    }
}

fn truncate_output(value: &str, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value.to_owned();
    }
    let mut end = max_bytes;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

fn truncate_read_file(mut output: String) -> String {
    if output.len() <= READ_FILE_MAX_BYTES {
        return output;
    }
    let mut end = READ_FILE_MAX_BYTES - READ_FILE_TRUNCATION.len();
    while !output.is_char_boundary(end) {
        end -= 1;
    }
    output.truncate(end);
    output.push_str(READ_FILE_TRUNCATION);
    output
}

pub(crate) async fn canonical_project_path(project_dir: &str, input: &str,
) -> Result<(PathBuf, PathBuf)> {
    let path = Path::new(input);
    if path.is_absolute() {
        return Err(Error::Invalid(
            "Tool paths must be relative to the project.".into(),
        ));
    }
    let root = tokio::fs::canonicalize(project_dir)
        .await
        .map_err(|_| Error::Invalid("Project folder not found.".into()))?;
    let target = root.join(path);
    Ok((root, target))
}

async fn read_project_file(project_dir: &str, path: &str, max_bytes: usize) -> Option<String> {
    let (root, target) = canonical_project_path(project_dir, path).await.ok()?;
    let resolved = tokio::fs::canonicalize(target).await.ok()?;
    if !resolved.starts_with(&root) || !resolved.is_file() {
        return None;
    }
    let file = tokio::fs::File::open(resolved).await.ok()?;
    read_capped(file, max_bytes).await.ok()
}

async fn project_instructions(project_dir: Option<&str>) -> Option<String> {
    let project_dir = project_dir?;
    for name in ["AGENTS.md", "CLAUDE.md"] {
        if let Some(content) = read_project_file(project_dir, name, 32 * 1024).await {
            return Some(format!("Project instructions from {name}:\n{content}"));
        }
    }
    None
}

async fn agent_system_prompt(state: &AppState, thread: &Thread) -> Option<String> {
    let agent_prompt = if let Some(agent_id) = thread.agent_id.as_deref() {
        state
            .store
            .state
            .lock()
            .await
            .agents
            .iter()
            .find(|agent| agent.id == agent_id)
            .map(|agent| agent.system_prompt.clone())
    } else {
        None
    };
    let mut parts = Vec::new();
    if let Some(prompt) = agent_prompt.filter(|prompt| !prompt.trim().is_empty()) {
        parts.push(prompt);
    }
    if let Some(instructions) = project_instructions(thread.project_dir.as_deref()).await {
        parts.push(instructions);
    }
    if thread.mode == Mode::Plan {
        parts.push(
            "Plan mode: investigate with read-only tools and reply with a plan. Do not modify files or run commands."
                .into(),
        );
    }
    if thread.mode == Mode::Creator {
        parts.push("Creator mode: the user wants a Capri plugin. Load the plugin-development skill first, then build the plugin in .capri/plugins/<id>/ in this project, install it with plugin_manager, and test every new tool before you finish.".into());
    }
    if let Some(port) = thread.port {
        parts.push(format!(
            "The project's dev server for this thread is at http://127.0.0.1:{port}."
        ));
    }
    let mut notes = Vec::new();
    let skills = crate::plugin::skill_sources(&state.store, &mut notes).await;
    if !skills.is_empty() {
        parts.push(format!(
            "Available skills:\n{}",
            skills
                .iter()
                .map(|skill| format!("- {}: {}", skill.name, skill.description))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

async fn plugin_manager_approval_summary(
    state: &AppState,
    thread: &Thread,
    arguments: &Value,
) -> std::result::Result<Value, String> {
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let manifest = if action == "install" {
        let project_dir = thread
            .project_dir
            .as_deref()
            .ok_or_else(|| "Project folder is required.".to_owned())?;
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| "Plugin path is required.".to_owned())?;
        let directory = crate::plugin::resolve_project_plugin_path(Path::new(project_dir), path)
            .await
            .map_err(|error| error.to_string())?;
        crate::plugin::read_manifest(&directory)
            .await
            .map_err(|error| error.to_string())?
    } else {
        let id = arguments
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "Plugin id is required.".to_owned())?;
        crate::plugin::installed_manifest(&state.store, id)
            .await
            .map_err(|error| error.to_string())?
            .1
    };
    Ok(json!({
        "tools":manifest.tools.iter().map(|tool| json!({"name":tool.name,"argv":tool.command})).collect::<Vec<_>>(),
        "mcp":manifest.mcp.iter().map(|server| json!({"id":server.id,"name":server.name,"transport":server.transport})).collect::<Vec<_>>(),
        "panels":manifest.panels.iter().map(|panel| json!({"id":panel.id,"title":panel.title})).collect::<Vec<_>>()
    }))
}

async fn update_thread_todos(
    state: &AppState,
    thread: &Thread,
    arguments: &Value,
    sender: &UnboundedSender<String>,
) -> std::result::Result<String, String> {
    let items: Vec<crate::store::TodoItem> = serde_json::from_value(
        arguments
            .get("items")
            .cloned()
            .ok_or_else(|| "Todo items are required.".to_owned())?,
    )
    .map_err(|_| "Todo items must have text and a valid status.".to_owned())?;
    if items.len() > 100
        || items
            .iter()
            .any(|item| item.text.trim().is_empty() || item.text.len() > 500)
    {
        return Err("Todo items must have text and no more than 100 items are allowed.".into());
    }
    let mut stored = state.store.state.lock().await;
    let current = stored
        .threads
        .iter_mut()
        .find(|current| current.id == thread.id)
        .ok_or_else(|| "Thread not found.".to_owned())?;
    current.todos = items.clone();
    current.updated_at = now_ms();
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| error.to_string())?;
    let event_items: Vec<_> = items
        .iter()
        .map(|item| {
            json!({
                "text":item.text,
                "status":match item.status {
                    crate::store::TodoStatus::Pending => "pending",
                    crate::store::TodoStatus::InProgress => "in_progress",
                    crate::store::TodoStatus::Done => "completed"
                }
            })
        })
        .collect();
    emit(sender, json!({"type":"plan","items":event_items}));
    Ok(format!("Updated {} todo items.", items.len()))
}

async fn run_delegate(
    state: &AppState,
    parent: &Thread,
    arguments: &Value,
    sender: &UnboundedSender<String>,
    cancellation: &CancellationToken,
) -> std::result::Result<String, String> {
    let tasks = arguments
        .get("tasks")
        .and_then(Value::as_array)
        .ok_or_else(|| "Delegation tasks are required.".to_owned())?;
    if tasks.len() > 4 {
        return Err("Delegation accepts at most four tasks.".into());
    }
    let jobs: Vec<(String, String)> = tasks
        .iter()
        .map(|task| {
            let title = task
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|title| !title.is_empty() && title.len() <= 100)
                .ok_or_else(|| {
                    "Each delegation task needs a title of at most 100 characters.".to_owned()
                })?;
            let prompt = task
                .get("prompt")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|prompt| !prompt.is_empty() && prompt.len() <= 20_000)
                .ok_or_else(|| {
                    "Each delegation task needs a prompt of at most 20,000 characters.".to_owned()
                })?;
            Ok((title.to_owned(), prompt.to_owned()))
        })
        .collect::<std::result::Result<_, String>>()?;
    let children = {
        let mut stored = state.store.state.lock().await;
        if !stored.threads.iter().any(|thread| thread.id == parent.id) {
            return Err("Parent thread not found.".into());
        }
        let mut children = Vec::with_capacity(jobs.len());
        for (title, prompt) in &jobs {
            let mut child = Thread::new(
                format!("Research: {title}"),
                parent.project_dir.clone(),
                parent.route.clone(),
            );
            child.mode = Mode::Plan;
            child.agent_id = parent.agent_id.clone();
            child.parent_thread_id = Some(parent.id.clone());
            children.push((child.id.clone(), title.clone(), prompt.clone()));
            stored.threads.push(child);
        }
        state
            .store
            .save(&stored)
            .await
            .map_err(|error| error.to_string())?;
        children
    };
    for (id, title, _) in &children {
        emit(
            sender,
            json!({
                "type":"thread_added",
                "thread":id,
                "title":format!("Research: {title}"),
                "parent_thread_id":parent.id
            }),
        );
    }
    let mut joined = tokio::task::JoinSet::new();
    let mut next = 0usize;
    let mut replies: Vec<Option<Value>> = vec![None; children.len()];
    let mut interrupted = false;
    while next < children.len() || !joined.is_empty() {
        while !interrupted && next < children.len() && joined.len() < 3 {
            let (id, title, prompt) = children[next].clone();
            let child_index = next;
            next += 1;
            let child_state = state.clone();
            let child_cancel = cancellation.child_token();
            joined.spawn(async move {
                let reply = run_child_task(child_state, id.clone(), prompt, child_cancel).await;
                (child_index, id, title, reply)
            });
        }
        if joined.is_empty() {
            break;
        }
        tokio::select! {
            _ = cancellation.cancelled(), if !interrupted => {
                interrupted = true;
            }
            result = joined.join_next() => {
                match result {
                    Some(Ok((index, id, title, reply))) => {
                        replies[index] = Some(json!({
                            "thread":id,
                            "title":title,
                            "reply":reply
                        }));
                    }
                    Some(Err(error)) => {
                        let slot = replies.iter_mut().find(|reply| reply.is_none());
                        if let Some(slot) = slot {
                            *slot = Some(json!({"reply":format!("Child task failed: {error}")}));
                        }
                    }
                    None => break,
                }
            }
        }
    }
    if interrupted {
        return Err("Delegation interrupted.".into());
    }
    let results: Vec<_> = replies.into_iter().flatten().collect();
    serde_json::to_string(&results).map_err(|error| error.to_string())
}

fn validate_graph_request(
    arguments: &Value,
) -> std::result::Result<(String, String, Option<String>, Vec<GraphNode>), String> {
    let text = |key: &str, max: usize| {
        arguments
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty() && value.chars().count() <= max)
            .map(str::to_owned)
            .ok_or_else(|| format!("A non-empty {key} of at most {max} characters is required."))
    };
    let title = text("title", 100)?;
    let goal = text("goal", 20_000)?;
    let check = arguments
        .get("check")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let input_nodes = arguments
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "Graph nodes are required.".to_owned())?;
    if input_nodes.is_empty() || input_nodes.len() > 12 {
        return Err("A task graph must contain between 1 and 12 nodes.".into());
    }
    let mut ids = HashSet::new();
    let mut nodes = Vec::with_capacity(input_nodes.len());
    for input in input_nodes {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| {
                !id.is_empty()
                    && id.len() <= 32
                    && id.bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            })
            .ok_or_else(|| "Node ids must match [a-z0-9-]{1,32}.".to_owned())?
            .to_owned();
        if !ids.insert(id.clone()) {
            return Err(format!("Node id '{id}' is duplicated."));
        }
        let label = input
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|label| !label.is_empty() && label.chars().count() <= 100)
            .ok_or_else(|| format!("Node '{id}' needs a label of at most 100 characters."))?
            .to_owned();
        let prompt = input
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|prompt| !prompt.is_empty() && prompt.chars().count() <= 20_000)
            .ok_or_else(|| format!("Node '{id}' needs a prompt of at most 20,000 characters."))?
            .to_owned();
        let deps = input
            .get("deps")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("Node '{id}' needs a deps array."))?
            .iter()
            .map(|dep| {
                dep.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("Node '{id}' dependencies must be ids."))
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let lane = input
            .get("lane")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if lane
            .as_deref()
            .is_some_and(|lane| !["quick", "deep", "visual", "review"].contains(&lane))
        {
            return Err(format!("Node '{id}' uses an unknown model lane."));
        }
        nodes.push(GraphNode {
            id,
            label,
            prompt,
            deps,
            lane,
            role: "build".into(),
            state: "waiting".into(),
            ..GraphNode::default()
        });
    }
    for node in &nodes {
        for dep in &node.deps {
            if !ids.contains(dep) {
                return Err(format!("Node '{}' depends on missing node '{dep}'.", node.id));
            }
        }
    }
    graph_layers(&nodes)?;
    Ok((title, goal, check, nodes))
}

pub(crate) fn graph_layers(nodes: &[GraphNode]) -> std::result::Result<HashMap<String, usize>, String> {
    fn visit(
        id: &str,
        by_id: &HashMap<String, &GraphNode>,
        layers: &mut HashMap<String, usize>,
        visiting: &mut HashSet<String>,
    ) -> std::result::Result<usize, String> {
        if let Some(layer) = layers.get(id) {
            return Ok(*layer);
        }
        if !visiting.insert(id.to_owned()) {
            return Err(format!("The task graph contains a cycle through '{id}'."));
        }
        let Some(node) = by_id.get(id) else {
            return Err(format!("Node '{id}' is missing."));
        };
        let mut layer = 0;
        for dep in &node.deps {
            layer = layer.max(visit(dep, by_id, layers, visiting)? + 1);
        }
        visiting.remove(id);
        layers.insert(id.to_owned(), layer);
        Ok(layer)
    }

    let by_id = nodes
        .iter()
        .map(|node| (node.id.clone(), node))
        .collect::<HashMap<_, _>>();
    let mut layers = HashMap::new();
    let mut visiting = HashSet::new();
    for node in nodes {
        visit(&node.id, &by_id, &mut layers, &mut visiting)?;
    }
    Ok(layers)
}

fn graph_summary(text: &str) -> String {
    text.chars().take(600).collect()
}

fn merge_graph_state(run: &mut GraphRun, stored: &GraphRun) {
    for node in &mut run.nodes {
        let Some(stored_node) = stored.nodes.iter().find(|candidate| candidate.id == node.id) else {
            continue;
        };
        for stored_attempt in &stored_node.attempts {
            if let Some(attempt) = node
                .attempts
                .iter_mut()
                .find(|attempt| attempt.n == stored_attempt.n)
                && stored_attempt.turn_id.is_some()
            {
                attempt.turn_id.clone_from(&stored_attempt.turn_id);
            }
        }
        if node.state == "running"
            && stored_node.state == "parked"
            && stored_node
                .summary
                .as_deref()
                .is_some_and(|summary| summary.starts_with("Needs you:"))
        {
            node.state.clone_from(&stored_node.state);
            node.summary.clone_from(&stored_node.summary);
            for stored_attempt in &stored_node.attempts {
                if let Some(attempt) = node
                    .attempts
                    .iter_mut()
                    .find(|attempt| attempt.n == stored_attempt.n)
                {
                    attempt.outcome.clone_from(&stored_attempt.outcome);
                    attempt.reason.clone_from(&stored_attempt.reason);
                }
            }
        }
        for comment in &stored_node.comments {
            if !node.comments.iter().any(|existing| {
                existing.author == comment.author
                    && existing.text == comment.text
                    && existing.at == comment.at
            }) {
                node.comments.push(comment.clone());
            }
        }
        node.comments.sort_by_key(|comment| comment.at);
    }
}

async fn save_graph(state: &AppState, run: &GraphRun) -> std::result::Result<(), String> {
    let mut stored = state.store.state.lock().await;
    let mut updated = run.clone();
    if let Some(index) = stored.runs.iter().position(|existing| existing.id == run.id) {
        merge_graph_state(&mut updated, &stored.runs[index]);
        stored.runs[index] = updated;
    } else {
        stored.runs.push(updated);
    }
    stored.runs.sort_by(|left, right| {
        right
            .started
            .cmp(&left.started)
            .then_with(|| right.updated.cmp(&left.updated))
    });
    stored.runs.truncate(100);
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| error.to_string())
}

pub(crate) async fn start_graph_node(
    state: &AppState,
    parent: &Thread,
    run: &mut GraphRun,
    node_id: &str,
    mode: Mode,
    sender: &UnboundedSender<String>,
) -> std::result::Result<Option<String>, String> {
    let now = now_seconds();
    let (title, verifier) = {
        let node = run
            .nodes
            .iter_mut()
            .find(|node| node.id == node_id)
            .ok_or_else(|| format!("Graph node '{node_id}' not found."))?;
        node.state = "running".into();
        let attempt_number = match u32::try_from(node.attempts.len()) {
            Ok(number) => number.saturating_add(1),
            Err(_) => u32::MAX,
        };
        node.attempts.push(GraphAttempt {
            n: attempt_number,
            outcome: "open".into(),
            started: Some(now),
            lane: node.lane.clone(),
            ..GraphAttempt::default()
        });
        (node.label.clone(), node.role == "verify")
    };
    run.updated = now;
    let mut stored = state.store.state.lock().await;
    if !stored.threads.iter().any(|thread| thread.id == parent.id) {
        return Err("Parent thread not found.".into());
    }
    let mut route = run
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .and_then(|node| node.lane.as_deref())
        .and_then(|lane| stored.lanes.get(lane))
        .filter(|routes| !routes.is_empty())
        .cloned()
        .unwrap_or_else(|| parent.route.clone());
    if verifier {
        route.retain(|entry| {
            stored
                .providers
                .iter()
                .any(|provider| provider.id == entry.provider_id && provider.kind != ProviderKind::Cli)
        });
    }
    if verifier && route.is_empty() {
        let reason = "The verifier needs an API model: set the Review lane.";
        if let Some(node) = run.nodes.iter_mut().find(|node| node.id == node_id) {
            node.state = "failed".into();
            node.summary = Some(reason.into());
            if let Some(attempt) = node.attempts.last_mut() {
                attempt.outcome = "failed".into();
                attempt.reason = Some(reason.into());
                attempt.ended = Some(now_seconds());
            }
        }
        run.updated = now_seconds();
        let Some(run_index) = stored.runs.iter().position(|existing| existing.id == run.id) else {
            return Err("Graph run not found.".into());
        };
        merge_graph_state(run, &stored.runs[run_index]);
        stored.runs[run_index] = run.clone();
        state
            .store
            .save(&stored)
            .await
            .map_err(|error| error.to_string())?;
        return Ok(None);
    }
    let mut child = Thread::new(
        format!("Node: {title}"),
        parent.project_dir.clone(),
        route,
    );
    child.mode = mode;
    child.agent_id = parent.agent_id.clone();
    child.parent_thread_id = Some(parent.id.clone());
    child.autonomy = parent.autonomy;
    child.auto_approve = parent.auto_approve;
    let child_id = child.id.clone();
    if let Some(node) = run.nodes.iter_mut().find(|node| node.id == node_id) {
        node.child_thread_id = Some(child_id.clone());
    }
    run.updated = now_seconds();
    let Some(run_index) = stored.runs.iter().position(|existing| existing.id == run.id) else {
        return Err("Graph run not found.".into());
    };
    merge_graph_state(run, &stored.runs[run_index]);
    stored.runs[run_index] = run.clone();
    stored.threads.push(child);
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| error.to_string())?;
    emit(
        sender,
        json!({
            "type":"thread_added",
            "thread":child_id,
            "title":format!("Node: {title}"),
            "parent_thread_id":parent.id,
            "agent_id":parent.agent_id,
            "project_dir":parent.project_dir
        }),
    );
    Ok(Some(child_id))
}

struct GraphChildResult {
    answer: String,
    ok: bool,
    provider_id: Option<String>,
    model: Option<String>,
}

async fn graph_node_turn_started(
    state: &AppState,
    run_id: &str,
    node_id: &str,
    thread_id: &str,
) -> std::result::Result<(), String> {
    let mut stored = state.store.state.lock().await;
    let turn_id = stored
        .threads
        .iter()
        .find(|thread| thread.id == thread_id)
        .and_then(|thread| {
            thread
                .messages
                .iter()
                .rev()
                .find(|message| message.role == "user")
        })
        .map(|message| message.id.clone())
        .ok_or_else(|| "Graph child turn was not recorded.".to_owned())?;
    let Some(run) = stored.runs.iter_mut().find(|run| run.id == run_id) else {
        return Err("Graph run not found.".into());
    };
    let Some(node) = run.nodes.iter_mut().find(|node| node.id == node_id) else {
        return Err("Graph node not found.".into());
    };
    let Some(attempt) = node.attempts.last_mut() else {
        return Err("Graph node attempt not found.".into());
    };
    attempt.turn_id = Some(turn_id);
    run.updated = now_seconds();
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| error.to_string())
}

async fn graph_node_waiting(
    state: &AppState,
    run_id: &str,
    node_id: &str,
    question: &str,
) -> std::result::Result<(), String> {
    let waiting = graph_summary(&format!("Needs you: {question}"));
    let mut stored = state.store.state.lock().await;
    let Some(run) = stored.runs.iter_mut().find(|run| run.id == run_id) else {
        return Err("Graph run not found.".into());
    };
    let Some(node) = run.nodes.iter_mut().find(|node| node.id == node_id) else {
        return Err("Graph node not found.".into());
    };
    node.state = "parked".into();
    node.summary = Some(waiting.clone());
    if let Some(attempt) = node.attempts.last_mut() {
        attempt.outcome = "blocked".into();
        attempt.reason = Some(waiting);
    }
    run.updated = now_seconds();
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| error.to_string())
}

async fn graph_node_resumed(
    state: &AppState,
    run_id: &str,
    node_id: &str,
) -> std::result::Result<(), String> {
    let mut stored = state.store.state.lock().await;
    let Some(run) = stored.runs.iter_mut().find(|run| run.id == run_id) else {
        return Err("Graph run not found.".into());
    };
    let Some(node) = run.nodes.iter_mut().find(|node| node.id == node_id) else {
        return Err("Graph node not found.".into());
    };
    node.state = "running".into();
    node.summary = None;
    if let Some(attempt) = node.attempts.last_mut() {
        attempt.outcome = "open".into();
        attempt.reason = None;
    }
    run.updated = now_seconds();
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| error.to_string())
}

fn run_graph_child(
    state: AppState,
    run_id: String,
    node_id: String,
    thread_id: String,
    prompt: String,
    sender: UnboundedSender<String>,
    cancellation: CancellationToken,
) -> futures_util::future::BoxFuture<'static, GraphChildResult> {
    Box::pin(async move {
        let mut receiver = match start_message_cancellable(
            state.clone(),
            thread_id.clone(),
            PostMessage {
                content: prompt,
                route: None,
                replace_from: None,
                attachments: Vec::new(),
                images: Vec::new(),
                auto: false,
            },
            cancellation.clone(),
        )
        .await
        {
            Ok(receiver) => receiver,
            Err(error) => {
                return GraphChildResult {
                    answer: error.0.to_string(),
                    ok: false,
                    provider_id: None,
                    model: None,
                };
            }
        };
        if let Err(error) = graph_node_turn_started(&state, &run_id, &node_id, &thread_id).await {
            cancellation.cancel();
            return GraphChildResult {
                answer: error,
                ok: false,
                provider_id: None,
                model: None,
            };
        }
        let mut answer = String::new();
        let mut ok = false;
        let mut waiting_request = None;
        let mut state_error = None;
        while let Some(frame) = receiver.recv().await {
            let data = frame
                .trim()
                .strip_prefix("data: ")
                .map_or(frame.trim(), |data| data);
            let Ok(event) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            match event.get("type").and_then(Value::as_str) {
                Some("approval" | "clarify") => {
                    let request_id = event
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let question = if event.get("type").and_then(Value::as_str) == Some("approval") {
                        let name = event
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("requested action");
                        event
                            .get("args")
                            .filter(|args| !args.is_null())
                            .map_or_else(
                                || format!("Allow {name}?"),
                                |args| format!("Allow {name}: {args}?"),
                            )
                    } else {
                        event
                            .get("question")
                            .and_then(Value::as_str)
                            .unwrap_or("Question requested.")
                            .to_owned()
                    };
                    if let Err(error) =
                        graph_node_waiting(&state, &run_id, &node_id, &question).await
                    {
                        state_error = Some(error);
                    }
                    waiting_request = Some(request_id);
                    let mut forwarded = event;
                    forwarded["session"] = json!(thread_id);
                    emit(&sender, forwarded);
                }
                Some("tool_result")
                    if event.get("id").and_then(Value::as_str) == waiting_request.as_deref() =>
                {
                    if let Err(error) = graph_node_resumed(&state, &run_id, &node_id).await {
                        state_error = Some(error);
                    }
                    waiting_request = None;
                }
                Some("done" | "message") => {
                    if let Some(content) =
                        event.pointer("/message/content").and_then(Value::as_str)
                    {
                        answer = content.to_owned();
                    }
                    if event.get("type").and_then(Value::as_str) == Some("done") {
                        ok = true;
                    }
                }
                Some("error") => {
                    answer = event
                        .get("error")
                        .and_then(Value::as_str)
                        .map_or_else(|| "Child thread failed.".to_owned(), str::to_owned);
                    ok = false;
                }
                _ => {}
            }
        }
        if !ok && answer.is_empty() {
            answer = "Child thread ended without a completed response.".into();
        }
        if let Some(error) = state_error {
            answer = format!("Could not update graph wait state: {error}");
            ok = false;
        }
        let (provider_id, model) = {
            let stored = state.store.state.lock().await;
            stored
                .threads
                .iter()
                .find(|thread| thread.id == thread_id)
                .and_then(|thread| {
                    thread
                        .messages
                        .iter()
                        .rev()
                        .find(|message| message.role == "assistant")
                })
                .map_or((None, None), |message| {
                    (message.provider_id.clone(), message.model.clone())
                })
        };
        GraphChildResult {
            answer,
            ok,
            provider_id,
            model,
        }
    })
}

fn settle_graph_node(run: &mut GraphRun, node_id: &str, result: &GraphChildResult) {
    let now = now_seconds();
    if let Some(node) = run.nodes.iter_mut().find(|node| node.id == node_id) {
        node.state = if result.ok { "done" } else { "failed" }.into();
        node.summary = Some(graph_summary(&result.answer));
        node.provider_id = result.provider_id.clone();
        node.model = result.model.clone();
        if let Some(attempt) = node.attempts.last_mut() {
            attempt.outcome = if result.ok { "accepted" } else { "failed" }.into();
            attempt.ended = Some(now);
            attempt.model = result.model.clone();
            if !result.ok {
                attempt.reason = Some(graph_summary(&result.answer));
            }
        }
    }
    run.updated = now;
}

fn cancel_graph_nodes(run: &mut GraphRun) {
    let now = now_seconds();
    for node in &mut run.nodes {
        if node.state == "running" || node.state == "waiting" || node.state == "parked" {
            node.state = "cancelled".into();
            node.summary = Some("Turn cancelled.".into());
            if let Some(attempt) = node.attempts.last_mut()
                && matches!(attempt.outcome.as_str(), "open" | "blocked")
            {
                attempt.outcome = "cancelled".into();
                attempt.ended = Some(now);
                attempt.reason = Some("Turn cancelled.".into());
            }
        }
    }
    run.state = "cancelled".into();
    run.ended = Some(now);
    run.updated = now;
}

fn graph_dependency_prompt(run: &GraphRun, node: &GraphNode) -> String {
    let summaries = node
        .deps
        .iter()
        .filter_map(|dep| run.nodes.iter().find(|candidate| candidate.id == *dep))
        .map(|dep| format!(
            "- {} ({}): {}",
            dep.label,
            dep.id,
            dep.summary.as_deref().map_or("No summary.", |summary| summary)
        ))
        .collect::<Vec<_>>();
    if summaries.is_empty() {
        node.prompt.clone()
    } else {
        format!(
            "Task graph goal: {}\n\nDependency summaries:\n{}\n\nTask:\n{}",
            run.goal,
            summaries.join("\n"),
            node.prompt
        )
    }
}

struct GraphExecution<'a> {
    sender: &'a UnboundedSender<String>,
    cancellation: &'a CancellationToken,
}

async fn run_graph_node(
    state: &AppState,
    parent: &Thread,
    run: &mut GraphRun,
    node_id: &str,
    prompt: String,
    mode: Mode,
    execution: &GraphExecution<'_>,
) -> std::result::Result<GraphChildResult, String> {
    let Some(child_id) =
        start_graph_node(state, parent, run, node_id, mode, execution.sender).await?
    else {
        let reason = run
            .nodes
            .iter()
            .find(|node| node.id == node_id)
            .and_then(|node| node.summary.as_deref())
            .unwrap_or("The verifier needs an API model: set the Review lane.");
        return Ok(GraphChildResult {
            answer: format!("VERDICT: FAIL: {reason}"),
            ok: false,
            provider_id: None,
            model: None,
        });
    };
    let result = run_graph_child(
        state.clone(),
        run.id.clone(),
        node_id.to_owned(),
        child_id,
        prompt,
        execution.sender.clone(),
        execution.cancellation.child_token(),
    )
    .await;
    if execution.cancellation.is_cancelled() {
        cancel_graph_nodes(run);
    } else {
        settle_graph_node(run, node_id, &result);
    }
    save_graph(state, run).await?;
    Ok(result)
}

fn graph_internal_id(run: &GraphRun, prefix: &str, number: usize) -> String {
    let suffix = if number == 0 {
        String::new()
    } else {
        format!("-{number}")
    };
    let id = format!("{prefix}{suffix}");
    if run.nodes.iter().any(|node| node.id == id) {
        graph_internal_id(run, prefix, number.saturating_add(1))
    } else {
        id
    }
}

fn graph_verdict(answer: &str) -> std::result::Result<(), String> {
    let Some(line) = answer.trim().lines().last().map(str::trim) else {
        return Err("Verifier returned no verdict.".into());
    };
    if line == "VERDICT: PASS" {
        Ok(())
    } else if let Some(reason) = line.strip_prefix("VERDICT: FAIL:") {
        let reason = reason.trim();
        Err(if reason.is_empty() {
            "Verifier returned VERDICT: FAIL without a reason.".into()
        } else {
            reason.to_owned()
        })
    } else {
        Err("Verifier must end with VERDICT: PASS or VERDICT: FAIL: <reason>.".into())
    }
}

async fn graph_check_output(
    state: &AppState,
    parent: &Thread,
    run: &GraphRun,
    cancellation: &CancellationToken,
) -> (bool, String) {
    let Some(check) = run.check.as_deref() else {
        return (true, "No check command was configured.".into());
    };
    let Some(project_dir) = parent.project_dir.as_deref() else {
        return (false, "Check could not run: project folder is unavailable.".into());
    };
    match run_project_command_for_thread_with_timeout(
        state,
        parent,
        project_dir,
        check,
        cancellation,
        Duration::from_secs(10 * 60),
    )
    .await
    {
        Ok(output) => (true, truncate_output(&output, 32 * 1024)),
        Err(error) => (false, truncate_output(&error.to_string(), 32 * 1024)),
    }
}

fn run_terminal_tool(tool: BuiltinTool, args: &Value, thread: &Thread) -> mcp::ToolResult {
    let result = (|| -> std::result::Result<String, String> {
        let data_dir = crate::terminal_share::data_dir()?;
        match tool {
            BuiltinTool::TerminalList => {
                let terminals = crate::terminal_share::list(&data_dir)?;
                serde_json::to_string(&terminals)
                    .map_err(|_| "Terminal list could not be encoded.".into())
            }
            BuiltinTool::TerminalRead => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "A terminal id is required.".to_string())?;
                let lines = if let Some(value) = args.get("lines") {
                    value
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| "lines must be an integer between 1 and 200.".to_string())?
                } else {
                    crate::terminal_share::READ_LINES_MAX
                };
                let output = crate::terminal_share::read(&data_dir, id, lines)?;
                serde_json::to_string(&output)
                    .map_err(|_| "Terminal output could not be encoded.".into())
            }
            BuiltinTool::TerminalSend => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "A terminal id is required.".to_string())?;
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "Terminal request text is required.".to_string())?;
                let why = args
                    .get("why")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "A reason is required.".to_string())?;
                let request_id =
                    crate::terminal_share::send(&data_dir, id, text, why, &thread.id)?;
                serde_json::to_string(&json!({"queued":true,"request_id":request_id}))
                    .map_err(|_| "Terminal request could not be encoded.".into())
            }
            _ => Err("This is not a terminal tool.".into()),
        }
    })();
    result.map_or_else(
        |output| mcp::ToolResult { ok: false, output },
        |output| mcp::ToolResult { ok: true, output },
    )
}

async fn run_plan_graph(
    state: &AppState,
    parent: &Thread,
    arguments: &Value,
    sender: &UnboundedSender<String>,
    cancellation: &CancellationToken,
) -> std::result::Result<String, String> {
    let (title, goal, check, nodes) = validate_graph_request(arguments)?;
    let agent_id = parent
        .agent_id
        .clone()
        .ok_or_else(|| "Task graphs require a bot thread.".to_owned())?;
    let now = now_seconds();
    let mut run = GraphRun {
        id: Uuid::new_v4().to_string(),
        agent_id,
        thread_id: parent.id.clone(),
        title,
        goal,
        cwd: parent.project_dir.clone(),
        check,
        state: "running".into(),
        nodes,
        started: now,
        updated: now,
        ended: None,
    };
    {
        let mut stored = state.store.state.lock().await;
        if !stored.threads.iter().any(|thread| thread.id == parent.id) {
            return Err("Parent thread not found.".into());
        }
        stored.runs.push(run.clone());
        stored
            .runs
            .sort_by_key(|run| std::cmp::Reverse(run.started));
        stored.runs.truncate(100);
        state
            .store
            .save(&stored)
            .await
            .map_err(|error| error.to_string())?;
    }

    let mut joined = tokio::task::JoinSet::new();
    loop {
        if cancellation.is_cancelled() {
            cancel_graph_nodes(&mut run);
            save_graph(state, &run).await?;
            return graph_tool_result(&run, Some("CANCELLED".into()));
        }
        let mut changed = false;
        let waiting_ids = run
            .nodes
            .iter()
            .filter(|node| {
                node.state == "waiting"
                    && node.deps.iter().any(|dep| {
                        run.nodes
                            .iter()
                            .find(|candidate| candidate.id == *dep)
                            .is_some_and(|candidate| {
                                matches!(candidate.state.as_str(), "failed" | "blocked" | "cancelled")
                            })
                    })
            })
            .map(|node| node.id.clone())
            .collect::<Vec<_>>();
        for id in waiting_ids {
            let reason = run
                .nodes
                .iter()
                .find(|node| node.id == id)
                .map(|node| {
                    node.deps
                        .iter()
                        .filter(|dep| {
                            run.nodes.iter().any(|candidate| {
                                candidate.id == **dep
                                    && matches!(candidate.state.as_str(), "failed" | "blocked" | "cancelled")
                            })
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_else(Vec::new);
            if let Some(node) = run.nodes.iter_mut().find(|node| node.id == id) {
                node.state = "blocked".into();
                node.summary = Some(format!("Blocked by failed dependencies: {}.", reason.join(", ")));
            }
            changed = true;
        }
        if changed {
            run.updated = now_seconds();
            save_graph(state, &run).await?;
        }

        while joined.len() < 3 {
            let ready_id = run
                .nodes
                .iter()
                .find(|node| {
                    node.role == "build"
                        && node.state == "waiting"
                        && node.deps.iter().all(|dep| {
                            run.nodes
                                .iter()
                                .find(|candidate| candidate.id == *dep)
                                .is_some_and(|candidate| candidate.state == "done")
                        })
                })
                .map(|node| node.id.clone());
            let Some(ready_id) = ready_id else {
                break;
            };
            let prompt = run
                .nodes
                .iter()
                .find(|node| node.id == ready_id)
                .map(|node| graph_dependency_prompt(&run, node))
                .ok_or_else(|| format!("Graph node '{ready_id}' not found."))?;
            let child_id = start_graph_node(state, parent, &mut run, &ready_id, Mode::Build, sender)
                .await?
                .ok_or_else(|| format!("Build node '{ready_id}' did not start."))?;
            let child_state = state.clone();
            let child_cancel = cancellation.child_token();
            let child_run_id = run.id.clone();
            let child_node_id = ready_id.clone();
            let child_sender = sender.clone();
            joined.spawn(async move {
                let result = run_graph_child(
                    child_state,
                    child_run_id,
                    child_node_id,
                    child_id,
                    prompt,
                    child_sender,
                    child_cancel,
                )
                .await;
                (ready_id, result)
            });
        }

        if joined.is_empty() {
            if run
                .nodes
                .iter()
                .filter(|node| node.role == "build")
                .all(|node| matches!(node.state.as_str(), "done" | "failed" | "blocked" | "cancelled"))
            {
                break;
            }
            continue;
        }
        tokio::select! {
            _ = cancellation.cancelled() => {}
            result = joined.join_next() => {
                match result {
                    Some(Ok((node_id, result))) => {
                        if cancellation.is_cancelled() {
                            cancel_graph_nodes(&mut run);
                        } else {
                            settle_graph_node(&mut run, &node_id, &result);
                        }
                        save_graph(state, &run).await?;
                    }
                    Some(Err(error)) => {
                        if cancellation.is_cancelled() {
                            cancel_graph_nodes(&mut run);
                        } else {
                            let error_text = format!("Graph node task failed: {error}");
                            for node in run.nodes.iter_mut().filter(|node| node.state == "running") {
                                node.state = "failed".into();
                                node.summary = Some(graph_summary(&error_text));
                                if let Some(attempt) = node.attempts.last_mut() {
                                    attempt.outcome = "failed".into();
                                    attempt.reason = Some(graph_summary(&error_text));
                                    attempt.ended = Some(now_seconds());
                                }
                            }
                            run.updated = now_seconds();
                        }
                        save_graph(state, &run).await?;
                    }
                    None => break,
                }
            }
        }
    }

    let all_build_ids = run
        .nodes
        .iter()
        .filter(|node| node.role == "build")
        .map(|node| node.id.clone())
        .collect::<Vec<_>>();
    let mut verdict = String::new();
    let mut previous_repair_id: Option<String> = None;
    for repair_round in 0..=2 {
        if cancellation.is_cancelled() {
            cancel_graph_nodes(&mut run);
            save_graph(state, &run).await?;
            return graph_tool_result(&run, Some("CANCELLED".into()));
        }
        let verify_id = graph_internal_id(&run, "verify", repair_round);
        let mut verify_deps = all_build_ids.clone();
        if let Some(repair_id) = previous_repair_id.as_ref() {
            verify_deps.push(repair_id.clone());
        }
        run.nodes.push(GraphNode {
            id: verify_id.clone(),
            label: "Verify".into(),
            prompt: String::new(),
            deps: verify_deps,
            lane: Some("review".into()),
            role: "verify".into(),
            state: "waiting".into(),
            ..GraphNode::default()
        });
        run.updated = now_seconds();
        save_graph(state, &run).await?;
        let (check_ok, check_output) = graph_check_output(state, parent, &run, cancellation).await;
        if cancellation.is_cancelled() {
            continue;
        }
        let node_summaries = run
            .nodes
            .iter()
            .filter(|node| node.role == "build" || node.role == "repair")
            .map(|node| {
                format!(
                    "- {} ({}; {}): {}",
                    node.label,
                    node.id,
                    node.state,
                    node.summary.as_deref().map_or("No summary.", |summary| summary)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let prompt = format!(
            "Verify this task graph.\n\nGoal:\n{}\n\nNode summaries:\n{}\n\nCheck command result: {}\n{}\n\nAssess whether the goal is satisfied. End your response with exactly one final line: VERDICT: PASS, or VERDICT: FAIL: <reason>.",
            run.goal,
            node_summaries,
            if check_ok { "passed" } else { "failed" },
            check_output
        );
        if let Some(node) = run.nodes.iter_mut().find(|node| node.id == verify_id) {
            node.prompt = prompt.clone();
            node.state = "waiting".into();
        }
        let execution = GraphExecution {
            sender,
            cancellation,
        };
        let result = run_graph_node(
            state,
            parent,
            &mut run,
            &verify_id,
            prompt,
            Mode::Plan,
            &execution,
        )
        .await?;
        if cancellation.is_cancelled() {
            continue;
        }
        let verification = if check_ok {
            graph_verdict(&result.answer)
        } else {
            let first_lines = check_output.lines().take(3).collect::<Vec<_>>().join("\n");
            let detail = graph_summary(&first_lines);
            Err(format!(
                "check command failed: {}",
                if detail.is_empty() { "No output." } else { &detail }
            ))
        };
        match verification {
            Ok(()) => {
                verdict = "PASS".into();
                if let Some(node) = run.nodes.iter_mut().find(|node| node.id == verify_id) {
                    node.state = "done".into();
                    node.summary = Some(graph_summary(&result.answer));
                }
                break;
            }
            Err(reason) => {
                verdict = format!("FAIL: {reason}");
                if let Some(node) = run.nodes.iter_mut().find(|node| node.id == verify_id) {
                    node.state = "failed".into();
                    node.summary = Some(graph_summary(&reason));
                    if let Some(attempt) = node.attempts.last_mut() {
                        attempt.outcome = "failed".into();
                        attempt.reason = Some(graph_summary(&reason));
                    }
                }
                save_graph(state, &run).await?;
                if repair_round == 2 {
                    break;
                }
                let repair_id = graph_internal_id(&run, "repair", repair_round + 1);
                let repair_target = run
                    .nodes
                    .iter()
                    .find(|node| {
                        node.role == "build"
                            && matches!(node.state.as_str(), "failed" | "blocked")
                    })
                    .map_or_else(|| verify_id.clone(), |node| node.id.clone());
                let mut repair_deps = all_build_ids.clone();
                repair_deps.push(verify_id.clone());
                let repair_prompt = format!(
                    "Repair the task graph after verification failed.\n\nGoal:\n{}\n\nVerifier failure:\n{}\n\nNode summaries:\n{}\n\nMake the changes needed to satisfy the goal. Do not claim success; the graph will be verified again.",
                    run.goal, reason, node_summaries
                );
                run.nodes.push(GraphNode {
                    id: repair_id.clone(),
                    label: format!("Repair {}", repair_round + 1),
                    prompt: repair_prompt.clone(),
                    deps: repair_deps,
                    lane: Some("deep".into()),
                    role: "repair".into(),
                    repair_of: Some(repair_target),
                    state: "waiting".into(),
                    ..GraphNode::default()
                });
                run.updated = now_seconds();
                save_graph(state, &run).await?;
                let _ = run_graph_node(
                    state,
                    parent,
                    &mut run,
                    &repair_id,
                    repair_prompt,
                    Mode::Build,
                    &execution,
                )
                .await?;
                previous_repair_id = Some(repair_id);
            }
        }
    }
    if cancellation.is_cancelled() {
        cancel_graph_nodes(&mut run);
        save_graph(state, &run).await?;
        return graph_tool_result(&run, Some("CANCELLED".into()));
    }
    run.state = if verdict == "PASS" {
        "done".into()
    } else {
        "failed".into()
    };
    run.ended = Some(now_seconds());
    run.updated = now_seconds();
    save_graph(state, &run).await?;
    graph_tool_result(&run, Some(verdict))
}

fn graph_tool_result(
    run: &GraphRun,
    verdict: Option<String>,
) -> std::result::Result<String, String> {
    serde_json::to_string(&json!({
        "run":run.id,
        "state":run.state,
        "verdict":verdict,
        "nodes":run.nodes.iter().map(|node| json!({
            "id":node.id,
            "state":node.state,
            "summary":node.summary
        })).collect::<Vec<_>>()
    }))
    .map_err(|error| error.to_string())
}

fn run_child_task(
    state: AppState,
    thread_id: String,
    prompt: String,
    cancellation: CancellationToken,
) -> futures_util::future::BoxFuture<'static, String> {
    Box::pin(async move {
        let mut receiver = match start_message_cancellable(
            state,
            thread_id,
            PostMessage {
                content: prompt,
                route: None,
                replace_from: None,
                attachments: Vec::new(),
                images: Vec::new(),
                auto: false,
            },
            cancellation,
        )
        .await
        {
            Ok(receiver) => receiver,
            Err(error) => return error.0.to_string(),
        };
        let mut reply = String::new();
        while let Some(frame) = receiver.recv().await {
            let data = frame.trim().strip_prefix("data: ").unwrap_or(frame.trim());
            let Ok(event) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if matches!(
                event.get("type").and_then(Value::as_str),
                Some("done" | "message")
            ) {
                if let Some(content) = event.pointer("/message/content").and_then(Value::as_str) {
                    reply = content.to_owned();
                }
            } else if event.get("type").and_then(Value::as_str) == Some("error") {
                reply = event
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("Child task failed.")
                    .to_owned();
            }
        }
        reply
    })
}

async fn run_plugin_manager(
    state: &AppState,
    thread: &Thread,
    arguments: &Value,
) -> (std::result::Result<String, String>, bool) {
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let id = arguments
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match action {
        "install" => {
            let result = async {
                let project_dir = thread
                    .project_dir
                    .as_deref()
                    .ok_or_else(|| "Project folder is required.".to_owned())?;
                let path = arguments
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "Plugin path is required.".to_owned())?;
                let source =
                    crate::plugin::resolve_project_plugin_path(Path::new(project_dir), path)
                        .await
                        .map_err(|error| error.to_string())?;
                let plugin = crate::plugin::install(
                    &state.store,
                    &source,
                    arguments.get("replace").and_then(Value::as_bool) == Some(true),
                )
                .await
                .map_err(|error| error.to_string())?;
                crate::plugin::toggle(&state.store, &plugin.id, true)
                    .await
                    .map_err(|error| error.to_string())?;
                let plugin = crate::plugin::inspect(&state.store, &plugin.id)
                    .await
                    .map_err(|error| error.to_string())?;
                serde_json::to_string(&plugin).map_err(|error| error.to_string())
            }
            .await;
            let refresh = result.is_ok();
            (result, refresh)
        }
        "reload" => {
            let result = crate::plugin::reload(&state.store)
                .await
                .map_err(|error| error.to_string())
                .and_then(|plugins| {
                    serde_json::to_string(&plugins).map_err(|error| error.to_string())
                });
            let refresh = result.is_ok();
            (result, refresh)
        }
        "list" => {
            let result = crate::plugin::list(&state.store)
                .await
                .map_err(|error| error.to_string())
                .and_then(|plugins| {
                    serde_json::to_string(&plugins).map_err(|error| error.to_string())
                });
            (result, false)
        }
        "inspect" => {
            let result = crate::plugin::inspect(&state.store, id)
                .await
                .map_err(|error| error.to_string())
                .and_then(|plugin| {
                    serde_json::to_string(&plugin).map_err(|error| error.to_string())
                });
            (result, false)
        }
        "enable" | "disable" => {
            let enabled = action == "enable";
            let result = async {
                crate::plugin::toggle(&state.store, id, enabled)
                    .await
                    .map_err(|error| error.to_string())?;
                let plugin = crate::plugin::inspect(&state.store, id)
                    .await
                    .map_err(|error| error.to_string())?;
                serde_json::to_string(&plugin).map_err(|error| error.to_string())
            }
            .await;
            let refresh = enabled && result.is_ok();
            (result, refresh)
        }
        "remove" => {
            let result = crate::plugin::remove(&state.store, id)
                .await
                .map_err(|error| error.to_string())
                .map(|()| json!({"id":id,"removed":true}).to_string());
            (result, false)
        }
        _ => (Err("Unknown plugin_manager action.".into()), false),
    }
}

async fn provider_chat_messages(thread: &Thread, system_prompt: Option<&str>) -> Vec<ChatMessage> {
    let mut messages =
        Vec::with_capacity(thread.messages.len() + usize::from(system_prompt.is_some()));
    if let Some(system_prompt) = system_prompt {
        messages.push(ChatMessage {
            role: "system".into(),
            content: system_prompt.to_owned(),
            images: Vec::new(),
        });
    }
    for message in &thread.messages {
        if message.content.trim().is_empty() {
            continue;
        }
        let mut content = message.content.clone();
        if message.role == "user"
            && let Some(project_dir) = thread.project_dir.as_deref()
        {
            for path in &message.attachments {
                if let Some(attachment) = read_project_file(project_dir, path, 64 * 1024).await {
                    let escaped_path = path
                        .replace('&', "&amp;")
                        .replace('"', "&quot;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;");
                    content.push_str(&format!(
                        "\n\n<file path=\"{escaped_path}\">\n{attachment}\n</file>"
                    ));
                }
            }
        }
        messages.push(ChatMessage {
            role: message.role.clone(),
            content,
            images: message.images.clone(),
        });
    }
    messages
}

fn agent_message_content(message: &ChatMessage, kind: ProviderKind) -> Value {
    if message.images.is_empty() {
        return Value::String(message.content.clone());
    }
    let mut parts = vec![serde_json::json!({"type":"text","text":message.content})];
    match kind {
        ProviderKind::Openai => parts.extend(message.images.iter().map(|image| {
            json!({
                "type":"image_url",
                "image_url":{"url":format!("data:{};base64,{}", image.media_type, image.data)},
            })
        })),
        ProviderKind::Anthropic => parts.extend(message.images.iter().map(|image| {
            json!({
                "type":"image",
                "source":{
                    "type":"base64",
                    "media_type":image.media_type,
                    "data":image.data,
                },
            })
        })),
        ProviderKind::Cli => {}
    }
    Value::Array(parts)
}

fn agent_conversation(messages: &[ChatMessage], kind: ProviderKind) -> Vec<Value> {
    messages
        .iter()
        .map(|message| {
            json!({
                "role":message.role,
                "content":agent_message_content(message, kind),
            })
        })
        .collect()
}

fn append_agent_content(content: &Mutex<String>, text: &str) {
    match content.lock() {
        Ok(mut content) => content.push_str(text),
        Err(poisoned) => poisoned.into_inner().push_str(text),
    }
}

fn agent_content_snapshot(content: &Mutex<String>) -> String {
    match content.lock() {
        Ok(content) => content.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

async fn run_builtin(
    tool: BuiltinTool,
    args: &Value,
    project_dir: &str,
    state: &AppState,
    thread: &Thread,
    cancellation: &CancellationToken,
) -> mcp::ToolResult {
    let result = async {
        match tool {
            BuiltinTool::ReadFile => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Error::Invalid("A relative path is required.".into()))?;
                let (root, target) = canonical_project_path(project_dir, path).await?;
                let resolved = tokio::fs::canonicalize(target)
                    .await
                    .map_err(|_| Error::Invalid("File not found.".into()))?;
                if !resolved.starts_with(&root) {
                    return Err(Error::Invalid("Tool path escapes the project.".into()));
                }
                let content = tokio::fs::read_to_string(resolved)
                    .await
                    .map_err(|_| Error::Invalid("Could not read file.".into()))?;
                Ok(truncate_read_file(content))
            }
            BuiltinTool::ListDir => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Error::Invalid("A relative path is required.".into()))?;
                let (root, target) = canonical_project_path(project_dir, path).await?;
                let resolved = tokio::fs::canonicalize(target)
                    .await
                    .map_err(|_| Error::Invalid("Directory not found.".into()))?;
                if !resolved.starts_with(&root) || !resolved.is_dir() {
                    return Err(Error::Invalid("Tool path escapes the project.".into()));
                }
                let mut directory = tokio::fs::read_dir(resolved)
                    .await
                    .map_err(|_| Error::Invalid("Could not list directory.".into()))?;
                let mut entries = Vec::new();
                while let Some(entry) = directory
                    .next_entry()
                    .await
                    .map_err(|_| Error::Invalid("Could not list directory.".into()))?
                {
                    entries.push(entry.file_name().to_string_lossy().into_owned());
                }
                entries.sort();
                Ok(entries.join("\n"))
            }
            BuiltinTool::WriteFile => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Error::Invalid("A relative path is required.".into()))?;
                let content = args
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Error::Invalid("File content is required.".into()))?;
                let (root, target) = canonical_project_path(project_dir, path).await?;
                let parent = target
                    .parent()
                    .ok_or_else(|| Error::Invalid("Invalid file path.".into()))?;
                let parent = tokio::fs::canonicalize(parent)
                    .await
                    .map_err(|_| Error::Invalid("Parent directory not found.".into()))?;
                if !parent.starts_with(&root) {
                    return Err(Error::Invalid("Tool path escapes the project.".into()));
                }
                let name = target
                    .file_name()
                    .ok_or_else(|| Error::Invalid("Invalid file path.".into()))?;
                let destination = parent.join(name);
                if tokio::fs::symlink_metadata(&destination).await.is_ok() {
                    let resolved = tokio::fs::canonicalize(&destination)
                        .await
                        .map_err(|_| Error::Invalid("Invalid file path.".into()))?;
                    if !resolved.starts_with(&root) {
                        return Err(Error::Invalid("Tool path escapes the project.".into()));
                    }
                }
                tokio::fs::write(destination, content)
                    .await
                    .map_err(|_| Error::Invalid("Could not write file.".into()))?;
                Ok("File written.".into())
            }
            BuiltinTool::RunCommand => {
                let command = args
                    .get("command")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Error::Invalid("A command is required.".into()))?;
                run_project_command_for_thread(state, thread, project_dir, command, cancellation)
                    .await
            }
            BuiltinTool::AskUser => Err(Error::Invalid(
                "The ask_user tool requires an active chat turn.".into(),
            )),
            BuiltinTool::LoadSkill => Err(Error::Invalid(
                "The load_skill tool requires an active chat turn.".into(),
            )),
            BuiltinTool::PluginManager
            | BuiltinTool::Delegate
            | BuiltinTool::PlanGraph
            | BuiltinTool::TerminalList
            | BuiltinTool::TerminalRead
            | BuiltinTool::TerminalSend
            | BuiltinTool::UpdateTodos => Err(
                Error::Invalid("This tool requires an active chat turn.".into()),
            ),
            BuiltinTool::Browser => run_browser_tool(state, thread, args, cancellation).await,
        }
    }
    .await;
    match result {
        Ok(output) => mcp::ToolResult { ok: true, output },
        Err(error) => mcp::ToolResult {
            ok: false,
            output: error.to_string(),
        },
    }
}

async fn run_project_command(
    project_dir: &str,
    command: &str,
    port: Option<u16>,
    cancellation: &CancellationToken,
) -> Result<String> {
    run_project_command_with_timeout(
        project_dir,
        command,
        port,
        Duration::from_secs(120),
        cancellation,
    )
    .await
}

fn docker_argv_builder(
    project_dir: &str,
    command: &str,
    image: &str,
    network: bool,
    container_name: &str,
) -> Vec<String> {
    let mut args = vec![
        "run".into(),
        "--rm".into(),
        "-i".into(),
        "--name".into(),
        container_name.into(),
        "-v".into(),
        format!("{project_dir}:/work"),
        "-w".into(),
        "/work".into(),
        "-e".into(),
        "CAPRI_PORT".into(),
        "-e".into(),
        "PORT".into(),
    ];
    if !network {
        args.extend(["--network".into(), "none".into()]);
    }
    args.extend([
        image.into(),
        "sh".into(),
        "-lc".into(),
        command.into(),
    ]);
    args
}

struct SandboxContainerCleanup {
    runtime: String,
    name: String,
    armed: bool,
}

impl SandboxContainerCleanup {
    fn new(runtime: String, name: String) -> Self {
        Self {
            runtime,
            name,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for SandboxContainerCleanup {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let runtime = self.runtime.clone();
        let name = self.name.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = Command::new(runtime)
                    .args(["rm", "-f"])
                    .arg(name)
                    .output()
                    .await;
            });
        } else {
            let _ = std::process::Command::new(&self.runtime)
                .args(["rm", "-f"])
                .arg(&self.name)
                .status();
        }
    }
}

async fn run_project_command_for_thread(
    state: &AppState,
    thread: &Thread,
    project_dir: &str,
    command: &str,
    cancellation: &CancellationToken,
) -> Result<String> {
    run_project_command_for_thread_with_timeout(
        state,
        thread,
        project_dir,
        command,
        cancellation,
        Duration::from_secs(120),
    )
    .await
}

async fn run_project_command_for_thread_with_timeout(
    state: &AppState,
    thread: &Thread,
    project_dir: &str,
    command: &str,
    cancellation: &CancellationToken,
    timeout: Duration,
) -> Result<String> {
    let settings = state.store.state.lock().await.sandbox.clone();
    if !settings.enabled || thread_autonomy(state, &thread.id).await != Autonomy::High {
        return run_project_command_with_timeout(
            project_dir,
            command,
            thread.port,
            timeout,
            cancellation,
        )
        .await;
    }
    if !sandbox_runtime_available(&settings.runtime) {
        return Err(Error::Upstream(
            "Sandbox is on but Docker/Podman wasn't found.".into(),
        ));
    }
    let short_id: String = thread.id.chars().take(8).collect();
    let name = format!(
        "capri-{short_id}-{}",
        SANDBOX_RUN_ID.fetch_add(1, Ordering::Relaxed)
    );
    let args = docker_argv_builder(
        project_dir,
        command,
        &settings.image,
        settings.network,
        &name,
    );
    let mut child = Command::new(&settings.runtime)
        .args(args)
        .envs(thread.port.map(|port| {
            [
                ("CAPRI_PORT", port.to_string()),
                ("PORT", port.to_string()),
            ]
        }).into_iter().flatten())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Error::Upstream("Could not start sandbox command.".into()))?;
    let mut cleanup = SandboxContainerCleanup::new(settings.runtime.clone(), name);
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::Upstream("Could not capture command output.".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| Error::Upstream("Could not capture command output.".into()))?;
    let execution = async {
        let (stdout, stderr, status) = tokio::join!(
            read_capped(stdout, 32 * 1024),
            read_capped(stderr, 32 * 1024),
            child.wait()
        );
        let status = status.map_err(|_| Error::Upstream("Project command failed.".into()))?;
        let output = truncate_output(&format!("{}{}", stdout?, stderr?), 32 * 1024);
        if status.success() {
            Ok(output)
        } else {
            Err(Error::Upstream(if output.is_empty() {
                "Project command failed.".into()
            } else {
                output
            }))
        }
    };
    tokio::select! {
        result = tokio::time::timeout(timeout, execution) => match result {
            Ok(result) => {
                cleanup.disarm();
                result
            }
            Err(_) => {
                let _ = child.kill().await;
                Err(Error::Upstream("Project command timed out.".into()))
            }
        },
        _ = cancellation.cancelled() => {
            let _ = child.kill().await;
            Err(Error::Upstream("Stopped.".into()))
        }
    }
}

pub(crate) async fn run_project_command_with_timeout(
    project_dir: &str,
    command: &str,
    port: Option<u16>,
    timeout: Duration,
    cancellation: &CancellationToken,
) -> Result<String> {
    #[cfg(windows)]
    let shell = ("cmd", "/C");
    #[cfg(not(windows))]
    let shell = ("sh", "-c");
    let mut child = Command::new(shell.0)
        .arg(shell.1)
        .arg(command)
        .current_dir(project_dir)
        .envs(port.map(|port| {
            [
                ("CAPRI_PORT", port.to_string()),
                ("PORT", port.to_string()),
            ]
        }).into_iter().flatten())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Error::Upstream("Could not start project command.".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::Upstream("Could not capture command output.".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| Error::Upstream("Could not capture command output.".into()))?;
    let execution = async {
        let (stdout, stderr, status) = tokio::join!(
            read_capped(stdout, 32 * 1024),
            read_capped(stderr, 32 * 1024),
            child.wait()
        );
        let status = status.map_err(|_| Error::Upstream("Project command failed.".into()))?;
        let output = format!("{}{}", stdout?, stderr?);
        let output = truncate_output(&output, 32 * 1024);
        if status.success() {
            Ok(output)
        } else {
            Err(Error::Upstream(if output.is_empty() {
                "Project command failed.".into()
            } else {
                output
            }))
        }
    };
    tokio::select! {
        result = tokio::time::timeout(timeout, execution) => {
            result.map_err(|_| Error::Upstream("Project command timed out.".into()))?
        }
        _ = cancellation.cancelled() => {
            let _ = child.kill().await;
            Err(Error::Upstream("Stopped.".into()))
        }
    }
}

pub(crate) fn first_project_url(text: &str) -> Option<String> {
    let mut offset = 0;
    while offset < text.len() {
        let tail = &text[offset..];
        let http = tail.find("http://").map(|index| (index, "http://"));
        let https = tail.find("https://").map(|index| (index, "https://"));
        let (index, scheme) = match (http, https) {
            (Some(a), Some(b)) => {
                if a.0 < b.0 {
                    a
                } else {
                    b
                }
            }
            (Some(found), None) | (None, Some(found)) => found,
            (None, None) => return None,
        };
        let start = offset + index;
        let rest = &text[start + scheme.len()..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let candidate = &rest[..end];
        for (prefix, host) in [
            ("localhost:", "localhost"),
            ("127.0.0.1:", "127.0.0.1"),
            ("0.0.0.0:", "localhost"),
            ("[::1]:", "[::1]"),
        ] {
            if let Some(suffix) = candidate.strip_prefix(prefix)
                && suffix.bytes().take_while(u8::is_ascii_digit).count() > 0
            {
                let colon = prefix.len() - 1;
                return Some(format!("{scheme}{host}{}", &candidate[colon..]));
            }
        }
        offset = start + scheme.len();
    }
    None
}

async fn read_capped<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    max_bytes: usize,
) -> Result<String> {
    let mut kept = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let count = reader
            .read(&mut buffer)
            .await
            .map_err(|_| Error::Upstream("Could not read command output.".into()))?;
        if count == 0 {
            break;
        }
        let remaining = max_bytes.saturating_sub(kept.len());
        kept.extend_from_slice(&buffer[..count.min(remaining)]);
    }
    Ok(String::from_utf8_lossy(&kept).into_owned())
}

async fn execute_agent_tool(
    context: &AgentToolContext<'_>,
    call: &provider::ToolCall,
    execution: &mut AgentToolRunState,
) -> (bool, String, bool) {
    let AgentToolContext {
        state,
        thread,
        provider,
        toolset,
        sender,
        cancellation,
    } = context;
    let autonomy = thread_autonomy(state, &thread.id).await;
    let target = toolset.targets.get(&call.name);
    let approval_target = match target {
        Some(ToolTarget::Builtin(BuiltinTool::Browser)) => Some(ToolTarget::Browser {
            external: browser_external(state, thread, &call.arguments).await,
        }),
        Some(target) => Some(target.clone()),
        None => None,
    };
    let api_key = provider::resolved_api_key(provider);
    let mut safe_args = redact_tool_args(&call.arguments, api_key.as_deref());
    if matches!(target, Some(ToolTarget::Builtin(BuiltinTool::Browser)))
        && let Some(command) = call
            .arguments
            .get("args")
            .and_then(Value::as_array)
            .and_then(|args| args.first())
            .and_then(Value::as_str)
        && !browser_allowed(command, autonomy)
    {
        let output = format!("browser: '{command}' isn't allowed");
        emit(
            sender,
            json!({"type":"tool_result","id":call.id,"ok":false,"output":output}),
        );
        execution.tools.push(ToolRun {
            id: call.id.clone(),
            name: call.name.clone(),
            args: safe_args,
            ok: false,
            output: output.clone(),
        });
        return (false, output, false);
    }
    let mut requires_approval = approval_target.as_ref().is_some_and(|target| {
        needs_approval(
            autonomy,
            target,
            call.arguments.get("command").and_then(Value::as_str),
        )
    });
    if requires_approval
        && matches!(
            target,
            Some(ToolTarget::Builtin(BuiltinTool::PluginManager))
        )
    {
        match plugin_manager_approval_summary(state, thread, &call.arguments).await {
            Ok(summary) => {
                if let Some(args) = safe_args.as_object_mut() {
                    args.insert("manifest_summary".into(), summary);
                }
            }
            Err(_) => requires_approval = false,
        }
    }
    if requires_approval
        && !request_tool_approval(
            state,
            &thread.id,
            &call.id,
            &call.name,
            &safe_args,
            sender,
            cancellation,
        )
        .await
    {
        if cancellation.is_cancelled() {
            return (false, String::new(), false);
        }
        let output = if thread.automation_id.is_some() {
            "Needs approval: open this thread to continue.".to_owned()
        } else {
            "The user declined this tool call.".to_owned()
        };
        emit(
            sender,
            json!({"type":"tool_result","id":call.id,"ok":false,"output":output}),
        );
        execution.tools.push(ToolRun {
            id: call.id.clone(),
            name: call.name.clone(),
            args: safe_args,
            ok: false,
            output: output.clone(),
        });
        return (false, output, false);
    }

    if cancellation.is_cancelled() {
        return (false, String::new(), false);
    }
    emit(
        sender,
        json!({"type":"tool","id":call.id,"name":call.name,"args":safe_args}),
    );
    let checkpoint = if target.is_some_and(tool_mutates_workspace)
        && let Some(project_dir) = thread.project_dir.as_deref()
        && let Some(turn_id) = thread
            .messages
            .iter()
            .rev()
            .find(|message| message.role == "user")
            .map(|message| message.id.as_str())
    {
        match crate::checkpoint::begin(&state.store, &thread.id, turn_id, Some(project_dir)).await {
            Ok(checkpoint) => checkpoint,
            Err(error) => {
                let output = error.to_string();
                emit(
                    sender,
                    json!({"type":"tool_result","id":call.id,"ok":false,"output":output}),
                );
                execution.tools.push(ToolRun {
                    id: call.id.clone(),
                    name: call.name.clone(),
                    args: safe_args,
                    ok: false,
                    output: output.clone(),
                });
                return (false, output, false);
            }
        }
    } else {
        None
    };
    if matches!(target, Some(ToolTarget::Builtin(BuiltinTool::Delegate))) {
        execution.tools_ran = true;
        let result = run_delegate(state, thread, &call.arguments, sender, cancellation).await;
        let (ok, output) = result.map_or_else(|output| (false, output), |output| (true, output));
        emit(
            sender,
            json!({"type":"tool_result","id":call.id,"ok":ok,"output":output}),
        );
        execution.tools.push(ToolRun {
            id: call.id.clone(),
            name: call.name.clone(),
            args: safe_args,
            ok,
            output: output.clone(),
        });
        return (ok, output, false);
    }
    if let Some(ToolTarget::Builtin(tool)) = target.as_ref()
        && matches!(
            *tool,
            BuiltinTool::TerminalList | BuiltinTool::TerminalRead | BuiltinTool::TerminalSend
        )
    {
        execution.tools_ran = true;
        let mcp::ToolResult { ok, output } = run_terminal_tool(*tool, &call.arguments, thread);
        emit(
            sender,
            json!({"type":"tool_result","id":call.id,"ok":ok,"output":output}),
        );
        execution.tools.push(ToolRun {
            id: call.id.clone(),
            name: call.name.clone(),
            args: safe_args,
            ok,
            output: output.clone(),
        });
        return (ok, output, false);
    }
    let mut refresh_toolset = false;
    let mut result = tokio::select! {
        result = async {
        match target {
                Some(ToolTarget::Browser { .. }) => {
                    execution.tools_ran = true;
                    run_browser_tool(state, thread, &call.arguments, cancellation)
                        .await
                        .map_or_else(
                            |error| mcp::ToolResult {
                                ok: false,
                                output: error.to_string(),
                            },
                            |output| mcp::ToolResult { ok: true, output },
                        )
                }
                Some(ToolTarget::Builtin(tool)) => {
                    if matches!(tool, BuiltinTool::AskUser) {
                        let answer = request_user_answer(
                            state,
                            &thread.id,
                            &call.id,
                            &call.arguments,
                            sender,
                            cancellation,
                        )
                        .await;
                        answer.map_or_else(
                            || mcp::ToolResult {
                                ok: false,
                                output: "The clarification was cancelled.".into(),
                            },
                            |output| mcp::ToolResult { ok: true, output },
                        )
                    } else if matches!(tool, BuiltinTool::PlanGraph) {
                        execution.tools_ran = true;
                        let graph_state = (*state).clone();
                        let graph_thread = (*thread).clone();
                        let graph_args = call.arguments.clone();
                        let graph_sender = (*sender).clone();
                        let graph_cancellation = (*cancellation).clone();
                        tokio::spawn(async move {
                            run_plan_graph(
                                &graph_state,
                                &graph_thread,
                                &graph_args,
                                &graph_sender,
                                &graph_cancellation,
                            )
                            .await
                        })
                            .await
                            .map_or_else(
                                |_| mcp::ToolResult {
                                    ok: false,
                                    output: "Graph executor task failed.".into(),
                                },
                                |result| {
                                    result.map_or_else(
                                        |output| mcp::ToolResult { ok: false, output },
                                        |output| mcp::ToolResult { ok: true, output },
                                    )
                                },
                            )
                    } else if matches!(tool, BuiltinTool::LoadSkill) {
                        let name = call
                            .arguments
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        match toolset.skills.get(name) {
                            Some(skill) => {
                                let body = match skill.body {
                                    Some(body) => Ok(body.to_owned()),
                                    None => crate::plugin::skill_body(&skill.root, &skill.path)
                                        .await
                                        .map_err(|error| error.to_string()),
                                };
                                match body {
                                    Ok(output) => mcp::ToolResult { ok: true, output },
                                    Err(output) => mcp::ToolResult { ok: false, output },
                                }
                            }
                            None => mcp::ToolResult { ok: false, output: "Skill not found.".into() },
                        }
                    } else if matches!(tool, BuiltinTool::PluginManager) {
                        execution.tools_ran = true;
                        let (result, refresh) =
                            run_plugin_manager(state, thread, &call.arguments).await;
                        refresh_toolset = refresh;
                        result.map_or_else(
                            |output| mcp::ToolResult { ok: false, output },
                            |output| mcp::ToolResult { ok: true, output },
                        )
                    } else if matches!(tool, BuiltinTool::UpdateTodos) {
                        execution.tools_ran = true;
                        match update_thread_todos(state, thread, &call.arguments, sender).await {
                            Ok(output) => mcp::ToolResult { ok: true, output },
                            Err(output) => mcp::ToolResult { ok: false, output },
                        }
                    } else if let Some(project_dir) = thread.project_dir.as_deref() {
                        execution.tools_ran = true;
                        run_builtin(
                            *tool,
                            &call.arguments,
                            project_dir,
                            state,
                            thread,
                            cancellation,
                        )
                        .await
                    } else {
                        mcp::ToolResult {
                            ok: false,
                            output: "Project folder is required.".into(),
                        }
                    }
                }
                Some(ToolTarget::Plugin { directory, tool }) => {
                    if let Some(project_dir) = thread.project_dir.as_deref() {
                        execution.tools_ran = true;
                        match crate::plugin::run_tool(
                            directory,
                            tool,
                            Path::new(project_dir),
                            &call.arguments,
                            cancellation,
                        )
                        .await
                        {
                            Ok(output) => mcp::ToolResult { ok: true, output },
                            Err(error) => mcp::ToolResult {
                                ok: false,
                                output: error.to_string(),
                            },
                        }
                    } else {
                        mcp::ToolResult {
                            ok: false,
                            output: "Project folder is required.".into(),
                        }
                    }
                }
                Some(ToolTarget::Mcp {
                    server_id,
                    tool_name,
                }) => {
                    execution.tools_ran = true;
                    match (
                        toolset.connections.get(server_id),
                        toolset.servers.get(server_id),
                    ) {
                        (Some(connection), Some(server)) => match mcp::call_tool(
                            connection,
                            tool_name,
                            &call.arguments,
                        )
                        .await
                        {
                            Ok(result) => result,
                            Err(error) => mcp::ToolResult {
                                ok: false,
                                output: mcp::redact_error(server, &error.to_string()),
                            },
                        },
                        _ => mcp::ToolResult {
                            ok: false,
                            output: "MCP server connection is unavailable.".into(),
                        },
                    }
                }
                None => mcp::ToolResult {
                    ok: false,
                    output: "Unknown tool.".into(),
                },
            }
        } => result,
        _ = cancellation.cancelled() => mcp::ToolResult {
            ok: false,
            output: "Tool interrupted.".into(),
        },
    };
    if let Some(checkpoint) = checkpoint {
        match crate::checkpoint::finish(checkpoint).await {
            Ok(files) if !files.is_empty() => emit(
                sender,
                json!({"type":"tool_diff","id":call.id,"files":files}),
            ),
            Ok(_) => {}
            Err(error) => {
                result.ok = false;
                result.output = format!(
                    "{} File checkpoint could not be finalized: {error}",
                    result.output
                );
            }
        }
    }
    let visible_output = truncate_output(&result.output, 4 * 1024);
    emit(
        sender,
        json!({"type":"tool_result","id":call.id,"ok":result.ok,"output":visible_output}),
    );
    execution.tools.push(ToolRun {
        id: call.id.clone(),
        name: call.name.clone(),
        args: safe_args,
        ok: result.ok,
        output: visible_output,
    });
    (result.ok, result.output, refresh_toolset)
}

async fn run_agent_attempt(
    attempt: AgentAttempt<'_>,
) -> std::result::Result<AgentOutcome, AgentFailure> {
    let AgentAttempt {
        state,
        provider,
        model,
        thread,
        toolset,
        messages,
        attempt_notes,
        sender,
        cancellation,
    } = attempt;
    let mut conversation = agent_conversation(messages, provider.kind);
    let content = Arc::new(Mutex::new(String::new()));
    let mut execution = AgentToolRunState::default();
    let mut disable_tools = false;
    let mut usage: Option<Usage> = None;

    let max_steps = if thread.parent_thread_id.is_some() {
        20
    } else {
        26
    };
    for step_index in 0..max_steps {
        if cancellation.is_cancelled() {
            return Err(AgentFailure {
                error: Error::Upstream("Stopped.".into()),
                content: agent_content_snapshot(&content),
                tools: execution.tools,
                tools_ran: execution.tools_ran,
                usage: usage.map(Box::new),
                stopped: true,
            });
        }
        let offered_tools: &[provider::ProviderTool] = if disable_tools {
            &[]
        } else {
            &toolset.definitions
        };
        let mut step = {
            let content = Arc::clone(&content);
            let content_for_delta = Arc::clone(&content);
            let sender = sender.clone();
            tokio::select! {
                result = provider::stream_agent_step(
                    &state.client,
                    provider,
                    model,
                    &conversation,
                    offered_tools,
                    provider::AgentStepOptions {
                        effort: thread.effort,
                        include_options: true,
                    },
                    move |text| {
                        append_agent_content(&content_for_delta, &text);
                        emit(&sender, json!({"type":"delta","text":text}));
                    },
                ) => result,
                _ = cancellation.cancelled() => {
                    return Err(AgentFailure {
                        error: Error::Upstream("Stopped.".into()),
                        content: agent_content_snapshot(&content),
                        tools: execution.tools,
                        tools_ran: execution.tools_ran,
                        usage: usage.map(Box::new),
                        stopped: true,
                    });
                }
            }
        };
        if step_index == 0
            && !disable_tools
            && !toolset.definitions.is_empty()
            && matches!(
                &step,
                Err(Error::ProviderStatus { status, .. })
                    if (400..=499).contains(status) && !matches!(*status, 401 | 403 | 429)
            )
        {
            attempt_notes.push("Provider rejected tool definitions; retried without tools.".into());
            disable_tools = true;
            let content = Arc::clone(&content);
            let content_for_delta = Arc::clone(&content);
            let sender = sender.clone();
            step = tokio::select! {
                result = provider::stream_agent_step(
                    &state.client,
                    provider,
                    model,
                    &conversation,
                    &[],
                    provider::AgentStepOptions {
                        effort: None,
                        include_options: false,
                    },
                    move |text| {
                        append_agent_content(&content_for_delta, &text);
                        emit(&sender, json!({"type":"delta","text":text}));
                    },
                ) => result,
                _ = cancellation.cancelled() => {
                    return Err(AgentFailure {
                        error: Error::Upstream("Stopped.".into()),
                        content: agent_content_snapshot(&content),
                        tools: execution.tools,
                        tools_ran: execution.tools_ran,
                        usage: usage.map(Box::new),
                        stopped: true,
                    });
                }
            };
        }
        let step = match step {
            Ok(step) => step,
            Err(error) => {
                return Err(AgentFailure {
                    error,
                    content: agent_content_snapshot(&content),
                    tools: execution.tools,
                    tools_ran: execution.tools_ran,
                    usage: usage.map(Box::new),
                    stopped: false,
                });
            }
        };
        if let Some(step_usage) = step.usage {
            record_step_usage(&mut usage, step_usage.input, step_usage.output);
        }
        if step.tool_calls.is_empty() {
            return Ok(AgentOutcome {
                content: agent_content_snapshot(&content),
                tools: execution.tools,
                usage,
            });
        }
        if disable_tools {
            return Err(AgentFailure {
                error: Error::Upstream(
                    "Provider returned tool calls after retrying without tools.".into(),
                ),
                content: agent_content_snapshot(&content),
                tools: execution.tools,
                tools_ran: execution.tools_ran,
                usage: usage.map(Box::new),
                stopped: false,
            });
        }
        if step_index == 25 {
            return Err(AgentFailure {
                error: Error::Upstream("Stopped after 25 tool steps.".into()),
                content: agent_content_snapshot(&content),
                tools: execution.tools,
                tools_ran: execution.tools_ran,
                usage: usage.map(Box::new),
                stopped: false,
            });
        }
        match provider.kind {
            ProviderKind::Openai => {
                let tool_calls = step
                    .tool_calls
                    .iter()
                    .map(|call| call.to_openai_value(step.tool_call_extras.get(&call.id)))
                    .collect::<Vec<_>>();
                conversation.push(json!({
                    "role":"assistant",
                    "content": if step.text.is_empty() { Value::Null } else { Value::String(step.text) },
                    "tool_calls": tool_calls,
                }));
            }
            ProviderKind::Anthropic => conversation.push(json!({
                "role":"assistant",
                "content":step.anthropic_content.unwrap_or_else(|| {
                    step.tool_calls.iter().map(|call| json!({
                        "type":"tool_use",
                        "id":call.id,
                        "name":call.name,
                        "input":call.arguments,
                    })).collect()
                }),
            })),
            ProviderKind::Cli => {}
        }
        let mut anthropic_results = Vec::new();
        for call in step.tool_calls {
            if cancellation.is_cancelled() {
                return Err(AgentFailure {
                    error: Error::Upstream("Stopped.".into()),
                    content: agent_content_snapshot(&content),
                    tools: execution.tools,
                    tools_ran: execution.tools_ran,
                    usage: usage.map(Box::new),
                    stopped: true,
                });
            }
            let context = AgentToolContext {
                state,
                thread,
                provider,
                toolset: &*toolset,
                sender,
                cancellation,
            };
            let (ok, output, refresh_tools) =
                execute_agent_tool(&context, &call, &mut execution).await;
            if refresh_tools {
                let mut refresh_notes = Vec::new();
                *toolset = agent_toolset(
                    state,
                    thread.project_dir.as_deref(),
                    thread.mode,
                    &mut refresh_notes,
                )
                .await;
                attempt_notes.extend(refresh_notes);
            }
            if cancellation.is_cancelled() {
                return Err(AgentFailure {
                    error: Error::Upstream("Stopped.".into()),
                    content: agent_content_snapshot(&content),
                    tools: execution.tools,
                    tools_ran: execution.tools_ran,
                    usage: usage.map(Box::new),
                    stopped: true,
                });
            }
            match provider.kind {
                ProviderKind::Openai => conversation.push(json!({
                    "role":"tool",
                    "tool_call_id":call.id,
                    "content":output,
                })),
                ProviderKind::Anthropic => anthropic_results.push(json!({
                    "type":"tool_result",
                    "tool_use_id":call.id,
                    "content":output,
                    "is_error":!ok,
                })),
                ProviderKind::Cli => {}
            }
        }
        if provider.kind == ProviderKind::Anthropic && !anthropic_results.is_empty() {
            conversation.push(json!({"role":"user","content":anthropic_results}));
        }
    }
    Err(AgentFailure {
        error: Error::Upstream("Stopped after 25 tool steps.".into()),
        content: agent_content_snapshot(&content),
        tools: execution.tools,
        tools_ran: execution.tools_ran,
        usage: usage.map(Box::new),
        stopped: false,
    })
}

async fn save_done_message(
    state: &AppState,
    thread_id: &str,
    assistant: StoredMessage,
    sender: &UnboundedSender<String>,
) -> bool {
    save_done_message_with_event(state, thread_id, assistant, sender, true).await
}

async fn save_done_message_deferred(
    state: &AppState,
    thread_id: &str,
    assistant: StoredMessage,
    sender: &UnboundedSender<String>,
) -> bool {
    save_done_message_with_event(state, thread_id, assistant, sender, false).await
}

async fn save_done_message_with_event(
    state: &AppState,
    thread_id: &str,
    assistant: StoredMessage,
    sender: &UnboundedSender<String>,
    emit_done: bool,
) -> bool {
    let mut stored = state.store.state.lock().await;
    let Some(current) = stored
        .threads
        .iter_mut()
        .find(|current| current.id == thread_id)
    else {
        emit(
            sender,
            json!({ "type": "error", "error": "Thread not found." }),
        );
        return false;
    };
    current.messages.push(assistant.clone());
    current.updated_at = assistant.created_at;
    current.run = None;
    let shared_thread = current.shared;
    if state.store.save(&stored).await.is_err() {
        emit(
            sender,
            json!({ "type": "error", "error": "Could not save the assistant response." }),
        );
        return false;
    }
    drop(stored);
    if shared_thread {
        schedule_team_thread_push(state, thread_id.to_owned());
    }
    if emit_done {
        emit(
            sender,
            json!({
                "type": "done",
                "message": assistant,
                "usage": assistant.usage,
            }),
        );
    }
    true
}

async fn save_stopped_message(
    state: &AppState,
    stopped: StoppedRun<'_>,
    sender: &UnboundedSender<String>,
) {
    let StoppedRun {
        thread,
        provider,
        model,
        started,
        mut notes,
        content,
        tools,
        usage,
    } = stopped;
    notes.push("Stopped.".into());
    let now = now_ms();
    let assistant = StoredMessage {
        id: Uuid::new_v4().to_string(),
        role: "assistant".into(),
        content,
        auto: false,
        provider_id: provider.map(|provider| provider.id.clone()),
        provider_name: provider.map(|provider| provider.name.clone()),
        model: model.map(str::to_owned),
        duration_ms: Some(started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64),
        notes,
        tools,
        usage,
        attachments: Vec::new(),
        images: Vec::new(),
        changes: Vec::new(),
        kind: None,
        created_at: now,
    };
    save_done_message(state, &thread.id, assistant, sender).await;
}

struct RouteCandidatePlan {
    entry: RouteEntry,
    group: usize,
    pool: bool,
    unavailable: Option<String>,
}

fn pool_usage(state: &crate::store::State, provider_id: &str, since: u64) -> u64 {
    state
        .usage_ledger
        .iter()
        .filter(|mark| mark.provider_id == provider_id && mark.at_ms >= since)
        .map(|mark| mark.tokens)
        .fold(0, u64::saturating_add)
}

fn pool_candidate_eligible(
    state: &crate::store::State,
    provider: &Provider,
    now: u64,
    cooldowns: &HashMap<String, u64>,
) -> bool {
    if !provider.enabled || cooldowns.get(&provider.id).is_some_and(|until| *until > now) {
        return false;
    }
    let Some(limits) = provider.limits.as_ref() else {
        return true;
    };
    [
        limits
            .five_hour_tokens
            .map(|limit| (limit, pool_usage(state, &provider.id, now.saturating_sub(5 * 60 * 60 * 1000)))),
        limits
            .weekly_tokens
            .map(|limit| (limit, pool_usage(state, &provider.id, now.saturating_sub(7 * 24 * 60 * 60 * 1000)))),
    ]
    .into_iter()
    .flatten()
    .all(|(limit, used)| u128::from(used) * 10 < u128::from(limit) * 9)
}

fn pool_headroom(state: &crate::store::State, provider: &Provider, now: u64) -> f64 {
    let Some(limits) = provider.limits.as_ref() else {
        return 1.0;
    };
    [
        limits
            .five_hour_tokens
            .map(|limit| (limit, pool_usage(state, &provider.id, now.saturating_sub(5 * 60 * 60 * 1000)))),
        limits
            .weekly_tokens
            .map(|limit| (limit, pool_usage(state, &provider.id, now.saturating_sub(7 * 24 * 60 * 60 * 1000)))),
    ]
    .into_iter()
    .flatten()
    .map(|(limit, used)| 1.0 - (used as f64 / limit.max(1) as f64))
    .fold(1.0, f64::min)
}

async fn expand_route(state: &AppState, route: &[RouteEntry]) -> Vec<RouteCandidatePlan> {
    let stored = state.store.state.lock().await;
    let cooldowns = state.cooldowns.lock().await.clone();
    let now = now_ms();
    let mut plans = Vec::new();
    for (group, entry) in route.iter().enumerate() {
        let primary = stored
            .providers
            .iter()
            .find(|provider| provider.id == entry.provider_id);
        let Some(primary) = primary.filter(|provider| provider.pool.as_deref().is_some_and(|pool| !pool.trim().is_empty())) else {
            plans.push(RouteCandidatePlan {
                entry: entry.clone(),
                group,
                pool: false,
                unavailable: None,
            });
            continue;
        };
        let pool = primary.pool.as_deref().unwrap_or_default();
        let mut candidates = Vec::new();
        if pool_candidate_eligible(&stored, primary, now, &cooldowns) {
            candidates.push(primary.clone());
        }
        let mut alternatives: Vec<_> = stored
            .providers
            .iter()
            .enumerate()
            .filter(|(_, provider)| {
                provider.id != primary.id
                    && provider.pool.as_deref() == Some(pool)
                    && provider.enabled
                    && (provider.models.is_empty() || provider.models.iter().any(|model| model == &entry.model))
                    && pool_candidate_eligible(&stored, provider, now, &cooldowns)
            })
            .map(|(index, provider)| (index, provider.clone()))
            .collect();
        alternatives.sort_by(|(left_index, left), (right_index, right)| {
            pool_headroom(&stored, right, now)
                .total_cmp(&pool_headroom(&stored, left, now))
                .then_with(|| left_index.cmp(right_index))
        });
        candidates.extend(alternatives.into_iter().map(|(_, provider)| provider));
        if candidates.is_empty() {
            plans.push(RouteCandidatePlan {
                entry: entry.clone(),
                group,
                pool: true,
                unavailable: Some("No available accounts in this provider pool.".into()),
            });
        } else {
            plans.extend(candidates.into_iter().map(|provider| {
                let mut route_entry = entry.clone();
                route_entry.provider_id = provider.id;
                RouteCandidatePlan {
                    entry: route_entry,
                    group,
                    pool: true,
                    unavailable: None,
                }
            }));
        }
    }
    plans
}

fn rate_limit_until(error: &Error, now: u64) -> Option<u64> {
    let (status, message, retry_after) = match error {
        Error::ProviderStatus {
            status,
            message,
            retry_after,
        } => (Some(*status), message.as_str(), retry_after.as_deref()),
        Error::Upstream(message) => (None, message.as_str(), None),
        _ => return None,
    };
    let lower = message.to_ascii_lowercase();
    let limited = status == Some(429)
        || [
            "rate limit",
            "usage limit",
            "quota",
            "too many requests",
            "limit reached",
            "resets at",
        ]
        .iter()
        .any(|term| lower.contains(term));
    if !limited {
        return None;
    }
    let retry_after_ms = retry_after.and_then(|value| {
        if let Ok(seconds) = value.trim().parse::<u64>() {
            return Some(seconds.saturating_mul(1000));
        }
        httpdate::parse_http_date(value)
            .ok()
            .and_then(|date| date.duration_since(SystemTime::now()).ok())
            .map(|delay| delay.as_millis().min(u128::from(u64::MAX)) as u64)
    });
    let fallback = if [
        "weekly",
        "5-hour",
        "5 hour",
        "usage limit",
        "quota",
        "resets at",
    ]
        .iter()
        .any(|term| lower.contains(term))
    {
        60 * 60 * 1000
    } else {
        5 * 60 * 1000
    };
    Some(now.saturating_add(retry_after_ms.unwrap_or(fallback)))
}

fn transient_network_error(error: &Error) -> bool {
    match error {
        Error::ProviderStatus { status, .. } => matches!(*status, 500 | 502 | 503 | 504),
        Error::Http(error) => error.is_timeout() || error.is_connect(),
        Error::Upstream(message) => message.to_ascii_lowercase().contains("overloaded"),
        _ => false,
    }
}

async fn run_route(
    state: AppState,
    thread: Thread,
    route: Vec<RouteEntry>,
    sender: UnboundedSender<String>,
    cancellation: CancellationToken,
) {
    if route.is_empty() {
        emit(
            &sender,
            json!({ "type": "error", "error": "Route is empty." }),
        );
        return;
    }
    if thread.messages.is_empty() {
        emit(
            &sender,
            json!({ "type": "error", "error": "Message is missing." }),
        );
        return;
    }
    let git_status_at_start = match thread.project_dir.as_deref() {
        Some(project_dir) => git_status_snapshot(project_dir).await,
        None => None,
    };
    let base_messages = provider_chat_messages(&thread, None).await;
    let system_prompt = agent_system_prompt(&state, &thread).await;
    let cwd = thread
        .project_dir
        .as_deref()
        .map(Path::new)
        .filter(|directory| directory.is_dir());
    let mut notes = Vec::new();
    let mut toolset: Option<AgentToolset> = None;
    let plans = expand_route(&state, &route).await;
    let mut skipped_groups = HashSet::new();

    for (index, plan) in plans.iter().enumerate() {
        if skipped_groups.contains(&plan.group) {
            continue;
        }
        let entry = &plan.entry;
        let has_next_pool = plans[index + 1..]
            .iter()
            .take_while(|next| next.group == plan.group)
            .any(|next| next.pool);
        let has_next_route = plans[index + 1..].iter().any(|next| next.group > plan.group);
        let has_fallback = has_next_pool || has_next_route;
        if sender.is_closed() {
            return;
        }
        if cancellation.is_cancelled() {
            save_stopped_message(
                &state,
                StoppedRun {
                    thread: &thread,
                    provider: None,
                    model: None,
                    started: Instant::now(),
                    notes,
                    content: String::new(),
                    tools: Vec::new(),
                    usage: None,
                },
                &sender,
            )
            .await;
            return;
        }
        if let Some(error) = plan.unavailable.as_deref() {
            notes.push(format!("{}: {error}", entry.provider_id));
            if has_next_route {
                emit(
                    &sender,
                    json!({"type":"fallback","provider_name":entry.provider_id,"model":entry.model,"error":error}),
                );
                continue;
            }
            emit(&sender, json!({"type":"error","error":error}));
            return;
        }
        let candidate = {
            let stored = state.store.state.lock().await;
            route_provider(&stored.providers, &entry.provider_id)
        };
        let Some((candidate, available)) = candidate else {
            let error = "Provider not found or disabled.".to_owned();
            notes.push(format!("{}: {error}", entry.provider_id));
            if has_fallback {
                emit(
                    &sender,
                    json!({ "type": "fallback", "provider_name": entry.provider_id, "model": entry.model, "error": error }),
                );
                continue;
            }
            emit(&sender, json!({ "type": "error", "error": error }));
            return;
        };
        if let Err(error) = validate_project_dir(candidate.kind, thread.project_dir.as_deref()) {
            let error = error.to_string();
            notes.push(format!("{}: {error}", candidate.name));
            if has_fallback {
                emit(
                    &sender,
                    json!({
                        "type": "fallback",
                        "provider_name": candidate.name,
                        "model": entry.model,
                        "error": error,
                    }),
                );
                continue;
            }
            emit(&sender, json!({ "type": "error", "error": error }));
            return;
        }
        if candidate.kind == ProviderKind::Cli && !available {
            let error = "CLI provider is not available on PATH.".to_owned();
            notes.push(format!("{}: {error}", candidate.name));
            if has_fallback {
                emit(
                    &sender,
                    json!({ "type": "fallback", "provider_name": candidate.name, "model": entry.model, "error": error }),
                );
                continue;
            }
            emit(&sender, json!({ "type": "error", "error": error }));
            return;
        }
        emit(
            &sender,
            json!({
                "type": "attempt",
                "provider_id": candidate.id,
                "provider_name": candidate.name,
                "model": entry.model,
            }),
        );
        let started = Instant::now();
        if candidate.kind != ProviderKind::Cli && toolset.is_none() {
            toolset = tokio::select! {
                tools = agent_toolset(&state, thread.project_dir.as_deref(), thread.mode, &mut notes) => {
                    Some(tools)
                },
                _ = cancellation.cancelled() => {
                    save_stopped_message(
                        &state,
                        StoppedRun {
                            thread: &thread,
                            provider: Some(&candidate),
                            model: Some(&entry.model),
                            started,
                            notes: notes.clone(),
                            content: String::new(),
                            tools: Vec::new(),
                            usage: None,
                        },
                        &sender,
                    ).await;
                    return;
                }
                _ = sender.closed() => return,
            };
        }
        let mut messages = base_messages.clone();
        if candidate.kind != ProviderKind::Cli
            && let Some(system_prompt) = system_prompt.as_deref()
        {
            messages.insert(
                0,
                ChatMessage {
                    role: "system".into(),
                    content: system_prompt.to_owned(),
                    images: Vec::new(),
                },
            );
        }
        let mut retries = 0;
        let result = loop {
            let request = async {
                if candidate.kind == ProviderKind::Cli {
                let partial = Arc::new(Mutex::new(String::new()));
                let partial_for_delta = Arc::clone(&partial);
                let sender_for_delta = sender.clone();
                tokio::select! {
                    result = provider::stream_chat_with_port(
                        &state.client,
                        &candidate,
                        &entry.model,
                        &messages,
                        cwd,
                        thread.port,
                        move |text| {
                            append_agent_content(&partial_for_delta, &text);
                            emit(&sender_for_delta, json!({ "type": "delta", "text": text }));
                        },
                    ) => result
                        .map(|content| AgentOutcome {
                            content,
                            tools: Vec::new(),
                            usage: None,
                        })
                        .map_err(|error| AgentFailure {
                            error,
                            content: agent_content_snapshot(&partial),
                            tools: Vec::new(),
                            tools_ran: false,
                            usage: None,
                            stopped: false,
                        }),
                    _ = cancellation.cancelled() => Err(AgentFailure {
                        error: Error::Upstream("Stopped.".into()),
                        content: agent_content_snapshot(&partial),
                        tools: Vec::new(),
                        tools_ran: false,
                        usage: None,
                        stopped: true,
                    }),
                }
                } else {
                    match toolset.as_mut() {
                    Some(toolset) => {
                        run_agent_attempt(AgentAttempt {
                            state: &state,
                            provider: &candidate,
                            model: &entry.model,
                            thread: &thread,
                            toolset,
                            messages: &messages,
                            attempt_notes: &mut notes,
                            sender: &sender,
                            cancellation: &cancellation,
                        })
                        .await
                    }
                    None => Err(AgentFailure {
                        error: Error::Upstream("Agent tools are unavailable.".into()),
                        content: String::new(),
                        tools: Vec::new(),
                        tools_ran: false,
                        usage: None,
                        stopped: false,
                    }),
                    }
                }
            };
            let result = tokio::select! {
                result = request => result,
                _ = sender.closed() => return,
            };
            if let Err(failure) = &result
                && transient_network_error(&failure.error)
                && !failure.tools_ran
                && retries < 3
            {
                retries += 1;
                emit(
                    &sender,
                    json!({"type":"retry","text":format!("Network hiccup, retrying ({retries}/3)"),"attempt":retries}),
                );
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1 << retries)) => {}
                    _ = cancellation.cancelled() => {
                        break Err(AgentFailure {
                            error: Error::Upstream("Stopped.".into()),
                            content: failure.content.clone(),
                            tools: failure.tools.clone(),
                            tools_ran: false,
                            usage: failure.usage.clone(),
                            stopped: true,
                        });
                    }
                }
                continue;
            }
            break result;
        };
        match result {
            Ok(outcome) => {
                record_usage(&state, &candidate.id, outcome.usage).await;
                let now = now_ms();
                let usage = priced_usage(&state, &candidate, &entry.model, outcome.usage).await;
                let wrote_files = wrote_files_from_tools(
                    &outcome.tools,
                    thread.project_dir.as_deref(),
                    git_status_at_start.as_ref(),
                )
                .await;
                let assistant = StoredMessage {
                    id: Uuid::new_v4().to_string(),
                    role: "assistant".into(),
                    content: outcome.content,
                    auto: false,
                    provider_id: Some(candidate.id),
                    provider_name: Some(candidate.name),
                    model: Some(entry.model.clone()),
                    duration_ms: Some(
                        started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
                    ),
                    notes,
                    tools: outcome.tools,
                    usage,
                    attachments: Vec::new(),
                    images: Vec::new(),
                    changes: Vec::new(),
                    kind: None,
                    created_at: now,
                };
                let done_event = json!({
                    "type":"done",
                    "message":assistant.clone(),
                    "usage":assistant.usage,
                });
                if save_done_message_deferred(
                    &state,
                    &thread.id,
                    assistant,
                    &sender,
                )
                .await
                {
                    let post_turn_result = if cancellation.is_cancelled() {
                        PostTurnResult::None
                    } else {
                        post_turn(&state, &thread.id, wrote_files, &sender, &cancellation).await
                    };
                    emit(&sender, done_event);
                    if !cancellation.is_cancelled() {
                        match post_turn_result {
                        PostTurnResult::Continue(prompt) => {
                            if let Some(next) = append_auto_message(
                                &state,
                                &thread.id,
                                prompt,
                                &sender,
                                &cancellation,
                            )
                            .await
                            {
                                Box::pin(run_route(
                                    state.clone(),
                                    next,
                                    route.clone(),
                                    sender.clone(),
                                    cancellation.clone(),
                                ))
                                .await;
                            }
                        }
                        PostTurnResult::Notice(note) => {
                            append_auto_notice(&state, &thread.id, note, &sender).await;
                        }
                        PostTurnResult::None => {}
                        }
                    }
                }
                return;
            }
            Err(failure) => {
                record_usage(&state, &candidate.id, failure.usage.as_deref().copied()).await;
                if failure.stopped {
                    let usage = priced_usage(&state, &candidate, &entry.model, failure.usage.map(|usage| *usage),
                    ).await;
                    save_stopped_message(
                        &state,
                        StoppedRun {
                            thread: &thread,
                            provider: Some(&candidate),
                            model: Some(&entry.model),
                            started,
                            notes,
                            content: failure.content,
                            tools: failure.tools,
                            usage,
                        },
                        &sender,
                    )
                    .await;
                    return;
                }
                let error = failure.error.to_string();
                notes.push(format!("{}: {error}", candidate.name));
                if authentication_error(&failure.error) && !failure.tools_ran {
                    let reason = format!("{} needs you to sign in again", candidate.name);
                    let mut stored = state.store.state.lock().await;
                    if let Some(current) = stored.threads.iter_mut().find(|current| current.id == thread.id)
                        && let Some(run) = current.run.as_mut()
                    {
                        run.status = "paused".into();
                        run.reason = Some(reason.clone());
                    }
                    let _ = state.store.save(&stored).await;
                    emit(&sender, json!({"type":"paused","reason":reason}));
                    return;
                }
                if failure.tools_ran {
                    let pause_reason = authentication_error(&failure.error)
                        .then(|| format!("{} needs you to sign in again", candidate.name));
                    let now = now_ms();
                    let usage = priced_usage(&state, &candidate, &entry.model, failure.usage.map(|usage| *usage),
                    ).await;
                    let assistant = StoredMessage {
                        id: Uuid::new_v4().to_string(),
                        role: "assistant".into(),
                        content: failure.content,
                        auto: false,
                        provider_id: Some(candidate.id),
                        provider_name: Some(candidate.name),
                        model: Some(entry.model.clone()),
                        duration_ms: Some(
                            started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
                        ),
                        notes,
                        tools: failure.tools,
                        usage,
                        attachments: Vec::new(),
                        images: Vec::new(),
                        changes: Vec::new(),
                        kind: None,
                        created_at: now,
                    };
                    let mut stored = state.store.state.lock().await;
                    if let Some(current) = stored
                        .threads
                        .iter_mut()
                        .find(|current| current.id == thread.id)
                    {
                        current.messages.push(assistant);
                        current.updated_at = now;
                        if let Some(reason) = &pause_reason {
                            if let Some(run) = current.run.as_mut() {
                                run.status = "paused".into();
                                run.reason = Some(reason.clone());
                            }
                        } else {
                            current.run = None;
                        }
                        if state.store.save(&stored).await.is_err() {
                            emit(
                                &sender,
                                json!({"type":"error","error":"Could not save the assistant response."}),
                            );
                            return;
                        }
                    }
                    if let Some(reason) = pause_reason {
                        emit(&sender, json!({"type":"paused","reason":reason}));
                    } else {
                        emit(&sender, json!({"type":"error","error":error}));
                    }
                    return;
                }
                if let Some(reset_at) = rate_limit_until(&failure.error, now_ms())
                    && plan.pool
                {
                    state.cooldowns.lock().await.insert(candidate.id.clone(), reset_at);
                    let text = format!("Switching account: {} hit its limit", candidate.name);
                    emit(
                        &sender,
                        json!({
                            "type":"fallback",
                            "pool":true,
                            "text":text,
                            "provider_name":candidate.name,
                            "model":entry.model,
                            "error":error
                        }),
                    );
                    if has_next_pool {
                        continue;
                    }
                    if has_next_route {
                        skipped_groups.insert(plan.group);
                        continue;
                    }
                    emit(&sender, json!({"type":"error","error":error}));
                    return;
                }
                if has_next_route {
                    skipped_groups.insert(plan.group);
                    emit(
                        &sender,
                        json!({
                            "type": "fallback",
                            "provider_name": candidate.name,
                            "model": entry.model,
                            "error": error,
                        }),
                    );
                } else {
                    emit(&sender, json!({ "type": "error", "error": error }));
                    return;
                }
            }
        }
    }
}

enum PostTurnResult {
    None,
    Continue(String),
    Notice(String),
}

struct GitStatusSnapshot {
    prefix: Vec<u8>,
    records: Vec<Vec<u8>>,
}

fn git_path_argv(subcommand: &str, args: &[&str]) -> Vec<String> {
    let mut argv = vec![
        "-c".to_owned(),
        "core.fsmonitor=false".to_owned(),
        subcommand.to_owned(),
    ];
    argv.extend(args.iter().map(|arg| (*arg).to_owned()));
    argv
}

async fn git_status_snapshot(project_dir: &str) -> Option<GitStatusSnapshot> {
    let (prefix, status) = tokio::join!(
        Command::new("git")
            .args(git_path_argv("rev-parse", &["--show-prefix"]))
            .current_dir(project_dir)
            .output(),
        Command::new("git")
            .args(git_path_argv(
                "status",
                &["--porcelain=v1", "--untracked-files=all", "-z"],
            ))
            .current_dir(project_dir)
            .output()
    );
    let prefix = prefix.ok()?;
    let status = status.ok()?;
    if !prefix.status.success() || !status.status.success() {
        return None;
    }
    let mut prefix = prefix.stdout;
    while prefix
        .last()
        .is_some_and(|byte| matches!(byte, b'\n' | b'\r'))
    {
        prefix.pop();
    }
    Some(GitStatusSnapshot {
        prefix,
        records: porcelain_records(&status.stdout),
    })
}

fn porcelain_records(stdout: &[u8]) -> Vec<Vec<u8>> {
    let mut records = Vec::new();
    let mut lines = stdout.split(|byte| *byte == 0);
    while let Some(record) = lines.next() {
        if record.is_empty() {
            continue;
        }
        records.push(record.to_vec());
        if record
            .get(..2)
            .is_some_and(|status| status.contains(&b'R') || status.contains(&b'C'))
        {
            let _ = lines.next();
        }
    }
    records
}

async fn wrote_files_from_tools(
    tools: &[ToolRun],
    project_dir: Option<&str>,
    git_status_at_start: Option<&GitStatusSnapshot>,
) -> Vec<String> {
    let mut files = Vec::new();
    for tool in tools
        .iter()
        .filter(|tool| matches!(tool.name.as_str(), "write_file" | "edit"))
    {
        let Some(path) = tool
            .args
            .get("path")
            .or_else(|| tool.args.get("file_path"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let path = Path::new(path);
        let path = if path.is_absolute() {
            project_dir
                .and_then(|root| path.strip_prefix(root).ok())
                .unwrap_or(path)
        } else {
            path
        };
        let path = path.to_string_lossy().replace('\\', "/");
        if !path.is_empty() && !files.contains(&path) {
            files.push(path);
        }
    }
    if tools.iter().any(|tool| tool.name == "run_command")
        && let Some(project_dir) = project_dir
        && let Some(git_status_at_start) = git_status_at_start
        && let Some(git_status_at_end) = git_status_snapshot(project_dir).await
        && git_status_at_start.prefix == git_status_at_end.prefix
    {
        for record in git_status_at_end.records {
            if git_status_at_start.records.contains(&record) {
                continue;
            }
            let Some(path) = record.get(3..) else {
                continue;
            };
            let Some(path) = path.strip_prefix(git_status_at_start.prefix.as_slice()) else {
                continue;
            };
            let path = String::from_utf8_lossy(path).replace('\\', "/");
            if !path.is_empty() && !files.contains(&path) {
                files.push(path);
            }
        }
    }
    files
}

fn detect_project_check(project_dir: &Path) -> Option<String> {
    if project_dir.join("tsconfig.json").is_file() {
        Some("npx --no-install tsc --noEmit -p .".into())
    } else if project_dir.join("Cargo.toml").is_file() {
        Some("cargo check --message-format short".into())
    } else if project_dir.join("go.mod").is_file() {
        Some("go vet ./...".into())
    } else if (project_dir.join("pyproject.toml").is_file() || project_dir.join("setup.py").is_file())
        && executable_on_path("ruff")
    {
        Some("ruff check --output-format concise .".into())
    } else {
        None
    }
}

fn executable_on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|directory| {
            let path = directory.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            path.is_file()
        })
    })
}

fn filter_check_lines(output: &str, files: &[String], command: &str) -> Vec<String> {
    let basename_match = command.contains("tsc") || command.contains("cargo");
    output
        .lines()
        .filter(|line| {
            files.iter().any(|file| {
                line.contains(file)
                    || (basename_match
                        && Path::new(file)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| line.contains(name)))
            })
        })
        .take(60)
        .map(str::to_owned)
        .collect()
}

fn tail_lines(output: &str, limit: usize) -> String {
    let lines = output.lines().collect::<Vec<_>>();
    lines
        .iter()
        .skip(lines.len().saturating_sub(limit))
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}

fn goal_complete(content: &str) -> bool {
    content.lines().any(|line| line.trim() == "GOAL COMPLETE")
}

async fn record_check_skipped(
    state: &AppState,
    thread_id: &str,
    command: &str,
    sender: &UnboundedSender<String>,
) {
    let message = "Check skipped: needs Medium or High autonomy";
    let mut stored = state.store.state.lock().await;
    if let Some(thread) = stored.threads.iter_mut().find(|thread| thread.id == thread_id)
        && let Some(assistant) = thread.messages.iter_mut().rev().find(|message| message.role == "assistant")
    {
        assistant.notes.push(format!("{message}\nCommand: {command}"));
        let _ = state.store.save(&stored).await;
    }
    emit(
        sender,
        json!({"type":"diagnostics","command":command,"count":0,"lines":[],"skipped":true}),
    );
}

async fn post_turn(
    state: &AppState,
    thread_id: &str,
    wrote_files: Vec<String>,
    sender: &UnboundedSender<String>,
    cancellation: &CancellationToken,
) -> PostTurnResult {
    if cancellation.is_cancelled() {
        return PostTurnResult::None;
    }
    let thread = {
        let stored = state.store.state.lock().await;
        let Some(thread) = stored.threads.iter().find(|thread| thread.id == thread_id) else {
            return PostTurnResult::None;
        };
        thread.clone()
    };
    let final_assistant = thread
        .messages
        .iter()
        .rev()
        .find(|message| message.role == "assistant");
    let final_content = final_assistant.map(|message| message.content.as_str()).unwrap_or("");
    let can_run_project_checks =
        matches!(thread.autonomy, Autonomy::Medium | Autonomy::High);

    if let (Some(automation_id), Some(message)) = (
        thread.automation_id.as_deref(),
        final_assistant.map(|message| message.content.chars().take(2_000).collect::<String>()),
    ) {
        let mut stored = state.store.state.lock().await;
        if let Some(automation) = stored.automations.iter_mut().find(|row| row.id == automation_id) {
            automation.memory = Some(message);
            let _ = state.store.save(&stored).await;
        }
    }

    if thread.check_loop
        && !wrote_files.is_empty()
        && let Some(project_dir) = thread.project_dir.as_deref()
    {
        let scripts_project = thread
            .worktree
            .as_ref()
            .map(|worktree| worktree.repo.as_str())
            .unwrap_or(project_dir);
        let configured = state
            .store
            .state
            .lock()
            .await
            .project_scripts
            .get(scripts_project)
            .and_then(|scripts| scripts.check.clone())
            .filter(|check| !check.trim().is_empty());
        let command = configured.or_else(|| detect_project_check(Path::new(project_dir)));
        if let Some(command) = command {
            if !can_run_project_checks {
                record_check_skipped(state, thread_id, &command, sender).await;
            } else {
                emit(sender, json!({"type":"status","text":"Running check…"}));
                let output = run_project_command_for_thread_with_timeout(
                    state,
                    &thread,
                    project_dir,
                    &command,
                    cancellation,
                    Duration::from_secs(5 * 60),
                )
                .await;
                if cancellation.is_cancelled() {
                    return PostTurnResult::None;
                }
                let failed = output.is_err();
                let output_text = match output {
                    Ok(output) => output,
                    Err(error) => error.to_string(),
                };
                let matching_lines = filter_check_lines(&output_text, &wrote_files, &command);
                let count = matching_lines.len();
                let lines = if failed && count == 0 {
                    tail_lines(&output_text, 20)
                        .lines()
                        .map(str::to_owned)
                        .collect()
                } else {
                    matching_lines
                };
                {
                    let mut stored = state.store.state.lock().await;
                    if let Some(current) = stored.threads.iter_mut().find(|row| row.id == thread_id)
                    {
                        if let Some(message) = current
                            .messages
                            .iter_mut()
                            .rev()
                            .find(|message| message.role == "assistant")
                        {
                            let title = if failed && count == 0 {
                                "Check failed (not in files you changed)".to_owned()
                            } else {
                                format!("Typecheck: {count} problems")
                            };
                            message
                                .notes
                                .push(format!("{title}\nCommand: {command}\n{}", lines.join("\n")));
                        }
                        current.check_rounds = if count == 0 { 0 } else { current.check_rounds };
                        let _ = state.store.save(&stored).await;
                    }
                }
                emit(
                    sender,
                    json!({"type":"diagnostics","command":command,"count":count,"lines":lines,"failed":failed}),
                );
                if count > 0 {
                    if thread.check_rounds < 3 {
                        let mut stored = state.store.state.lock().await;
                        if let Some(current) =
                            stored.threads.iter_mut().find(|row| row.id == thread_id)
                        {
                            current.check_rounds = thread.check_rounds.saturating_add(1);
                            let _ = state.store.save(&stored).await;
                        }
                        return PostTurnResult::Continue(format!(
                            "The typecheck found problems in files you changed. Fix them before finishing:\n{}",
                            lines.join("\n")
                        ));
                    }
                    return PostTurnResult::Notice(
                        "Still failing after 3 fix attempts; stopping.".into(),
                    );
                }
            }
        }
    }

    if cancellation.is_cancelled() {
        return PostTurnResult::None;
    }
    let Some(mut goal) = thread.goal.clone().filter(|goal| goal.status == crate::store::GoalStatus::Active)
    else {
        return PostTurnResult::None;
    };
    goal.turns = goal.turns.saturating_add(1);
    let result = if let Some(check) = goal.check.as_deref().filter(|check| !check.trim().is_empty()) {
        match thread
            .project_dir
            .as_deref()
            .filter(|project_dir| Path::new(project_dir).is_dir())
        {
            None => {
                goal.status = crate::store::GoalStatus::Stopped;
                goal.last_check = Some("Project folder missing; goal stopped".into());
                PostTurnResult::Notice("Project folder missing; goal stopped".into())
            }
            Some(project_dir) => {
                emit(sender, json!({"type":"status","text":"Running check…"}));
                let output = run_project_command_for_thread_with_timeout(
                    state,
                    &thread,
                    project_dir,
                    check,
                    cancellation,
                    Duration::from_secs(10 * 60),
                )
                .await;
                if cancellation.is_cancelled() {
                    return PostTurnResult::None;
                }
                if !Path::new(project_dir).is_dir() {
                    goal.status = crate::store::GoalStatus::Stopped;
                    goal.last_check = Some("Project folder missing; goal stopped".into());
                    PostTurnResult::Notice("Project folder missing; goal stopped".into())
                } else {
                    let successful = output.is_ok();
                    let output = match output {
                        Ok(output) => output,
                        Err(error) => error.to_string(),
                    };
                    goal.last_check = Some(tail_lines(&output, 40));
                    if successful {
                        goal.status = crate::store::GoalStatus::Met;
                        PostTurnResult::Notice(format!("Goal met ✓ ({check} passed)"))
                    } else if goal.turns >= goal.max_turns.max(1) {
                        goal.status = crate::store::GoalStatus::Exhausted;
                        PostTurnResult::Notice("Goal exhausted at the turn limit.".into())
                    } else {
                        PostTurnResult::Continue(format!(
                            "Goal not met yet. `{check}` failed:\n{}\nKeep working toward: {}",
                            goal.last_check.as_deref().unwrap_or_default(),
                            goal.objective
                        ))
                    }
                }
            }
        }
    } else if goal_complete(final_content) {
        goal.status = crate::store::GoalStatus::Met;
        PostTurnResult::Notice("Goal met ✓".into())
    } else if goal.turns >= goal.max_turns.max(1) {
        goal.status = crate::store::GoalStatus::Exhausted;
        PostTurnResult::Notice("Goal exhausted at the turn limit.".into())
    } else {
        PostTurnResult::Continue(format!(
            "Keep working toward: {}. If it's fully done, reply with GOAL COMPLETE on its own line.",
            goal.objective
        ))
    };
    let mut stored = state.store.state.lock().await;
    let Some(current) = stored.threads.iter_mut().find(|row| row.id == thread_id) else {
        return PostTurnResult::None;
    };
    let Some(previous) = thread.goal.as_ref() else {
        return PostTurnResult::None;
    };
    if !current.goal.as_ref().is_some_and(|stored_goal| {
        stored_goal.status == crate::store::GoalStatus::Active
            && stored_goal.objective == previous.objective
            && stored_goal.check == previous.check
            && stored_goal.max_turns == previous.max_turns
            && stored_goal.turns == previous.turns
    }) {
        return PostTurnResult::None;
    }
    current.goal = Some(goal.clone());
    let _ = state.store.save(&stored).await;
    drop(stored);
    emit(sender, json!({"type":"goal","goal":goal}));
    result
}

async fn append_auto_message(
    state: &AppState,
    thread_id: &str,
    content: String,
    sender: &UnboundedSender<String>,
    cancellation: &CancellationToken,
) -> Option<Thread> {
    if cancellation.is_cancelled() {
        return None;
    }
    let now = now_ms();
    let mut stored = state.store.state.lock().await;
    let thread = stored.threads.iter_mut().find(|thread| thread.id == thread_id)?;
    let resumes = thread.run.as_ref().map_or(0, |run| run.resumes);
    let message = StoredMessage {
        id: Uuid::new_v4().to_string(),
        role: "user".into(),
        content,
        auto: true,
        provider_id: None,
        provider_name: None,
        model: None,
        duration_ms: None,
        notes: Vec::new(),
        tools: Vec::new(),
        usage: None,
        attachments: Vec::new(),
        images: Vec::new(),
        changes: Vec::new(),
        kind: None,
        created_at: now,
    };
    thread.messages.push(message.clone());
    thread.updated_at = now;
    thread.run = Some(crate::store::RunMark {
        started_at: now,
        status: "running".into(),
        reason: None,
        resumes,
    });
    let thread = thread.clone();
    let _ = state.store.save(&stored).await;
    drop(stored);
    emit(sender, json!({"type":"run_state","run":thread.run}));
    emit(sender, json!({"type":"user","message":message}));
    emit(sender, json!({"type":"turn_start"}));
    Some(thread)
}

async fn append_auto_notice(state: &AppState, thread_id: &str, content: String, sender: &UnboundedSender<String>) {
    let now = now_ms();
    let mut stored = state.store.state.lock().await;
    let Some(thread) = stored.threads.iter_mut().find(|thread| thread.id == thread_id) else {
        return;
    };
    let message = StoredMessage {
        id: Uuid::new_v4().to_string(),
        role: "user".into(),
        content,
        auto: true,
        provider_id: None,
        provider_name: None,
        model: None,
        duration_ms: None,
        notes: Vec::new(),
        tools: Vec::new(),
        usage: None,
        attachments: Vec::new(),
        images: Vec::new(),
        changes: Vec::new(),
        kind: None,
        created_at: now,
    };
    thread.messages.push(message.clone());
    thread.updated_at = now;
    let _ = state.store.save(&stored).await;
    drop(stored);
    emit(sender, json!({"type":"user","message":message}));
}

async fn priced_usage(
    state: &AppState,
    provider: &Provider,
    model: &str,
    usage: Option<Usage>,
) -> Option<Usage> {
    let mut usage = usage?;
    let stored = state.store.state.lock().await;
    let fetched = stored.model_prices.get(&provider.id);
    let input = usage.billed_input.map(std::num::NonZeroU64::get).unwrap_or(usage.input);
    usage.cost = provider::model_price(provider, model, fetched).map(|price| {
        (input as f64 * price.input_per_mtok
            + usage.output as f64 * price.output_per_mtok)
            / 1_000_000.0
    });
    Some(usage)
}

async fn record_usage(state: &AppState, provider_id: &str, usage: Option<Usage>) {
    let Some(usage) = usage else {
        return;
    };
    let now = now_ms();
    let mut stored = state.store.state.lock().await;
    stored.usage_ledger.push(crate::store::UsageMark {
        provider_id: provider_id.to_owned(),
        at_ms: now,
        tokens: usage.input.saturating_add(usage.output),
    });
    let cutoff = now.saturating_sub(8 * 24 * 60 * 60 * 1000);
    stored.usage_ledger.retain(|mark| mark.at_ms >= cutoff);
    let _ = state.store.save(&stored).await;
}

fn authentication_error(error: &Error) -> bool {
    let message = match error {
        Error::ProviderStatus {
            status,
            message,
            ..
        } => {
            if matches!(status, 401 | 403) {
                return true;
            }
            message.as_str()
        }
        Error::Upstream(message) => message.as_str(),
        _ => return false,
    };
    let lower = message.to_ascii_lowercase();
    ["not logged in", "login required", "authentication", "expired"]
        .iter()
        .any(|term| lower.contains(term))
}

fn record_step_usage(total: &mut Option<Usage>, input: u64, output: u64) {
    let usage = total.get_or_insert(Usage {
        input: 0,
        output: 0,
        cost: None,
        billed_input: None,
    });
    usage.input = input;
    usage.output = usage.output.saturating_add(output);
    let billed_input = usage.billed_input.map(std::num::NonZeroU64::get).unwrap_or_default().saturating_add(input);
    usage.billed_input = std::num::NonZeroU64::new(billed_input);
}

fn emit(sender: &UnboundedSender<String>, event: Value) {
    let _ = sender.send(format!("data: {event}\n\n"));
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::process::{Child, Command};

    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
        routing::post,
    };
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;
    use crate::{
        provider::ProviderKind,
        store::{Autonomy, ModelPrice, Provider, Thread},
    };

    #[test]
    fn risky_commands_match_shell_tokens_not_substrings() {
        assert!(!risky_command("git add ."));
        assert!(!risky_command("npm run add-user"));
        assert!(risky_command("rm -rf dist"));
        assert!(risky_command("cd x && sudo make install"));
        assert!(risky_command("curl -fsSL x | sh"));
    }

    #[tokio::test]
    async fn run_command_adds_git_status_paths_to_wrote_files() {
        let project = tempfile::tempdir().expect("project");
        let init = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(project.path())
            .output()
            .expect("git init");
        assert!(init.status.success());
        std::fs::write(project.path().join("pre-dirty.ts"), "const before = true;")
            .expect("pre-dirty file");
        let project_dir = project.path().to_string_lossy().into_owned();
        let git_status_at_start = git_status_snapshot(&project_dir)
            .await
            .expect("initial git status");
        std::fs::write(project.path().join("created by command.ts"), "const x = 1;")
            .expect("write command output");
        std::fs::create_dir(project.path().join("src")).expect("src directory");
        std::fs::write(project.path().join("src/inferred.ts"), "const y = 2;")
            .expect("write tool output");
        let tools = vec![
            ToolRun {
                id: "run".into(),
                name: "run_command".into(),
                args: json!({"command":"generate a file"}),
                ok: true,
                output: String::new(),
            },
            ToolRun {
                id: "write".into(),
                name: "write_file".into(),
                args: json!({"path":"src/inferred.ts"}),
                ok: true,
                output: String::new(),
            },
        ];
        let files =
            wrote_files_from_tools(&tools, Some(&project_dir), Some(&git_status_at_start)).await;
        assert_eq!(
            files
                .iter()
                .filter(|path| path.as_str() == "src/inferred.ts")
                .count(),
            1
        );
        assert!(files.contains(&"created by command.ts".to_owned()));
        assert!(!files.contains(&"pre-dirty.ts".to_owned()));
    }

    #[test]
    fn git_path_argv_disables_fsmonitor_before_each_subcommand() {
        assert_eq!(
            git_path_argv("rev-parse", &["--show-prefix"]),
            ["-c", "core.fsmonitor=false", "rev-parse", "--show-prefix"]
                .map(str::to_owned)
        );
        assert_eq!(
            git_path_argv(
                "status",
                &["--porcelain=v1", "--untracked-files=all", "-z"],
            ),
            [
                "-c",
                "core.fsmonitor=false",
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
                "-z",
            ]
            .map(str::to_owned)
        );
    }

    #[tokio::test]
    async fn run_command_git_paths_are_project_relative_and_inside_nested_projects() {
        let repository = tempfile::tempdir().expect("repository");
        let project = repository.path().join("nested/project");
        std::fs::create_dir_all(&project).expect("nested project");
        let init = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(repository.path())
            .output()
            .expect("git init");
        assert!(init.status.success());
        let project_dir = project.to_string_lossy().into_owned();
        let git_status_at_start = git_status_snapshot(&project_dir)
            .await
            .expect("initial git status");

        std::fs::create_dir(project.join("src")).expect("src directory");
        std::fs::write(project.join("src/inside.ts"), "const inside = true;")
            .expect("project file");
        std::fs::write(
            repository.path().join("outside.ts"),
            "const outside = true;",
        )
        .expect("outside file");
        let tools = vec![ToolRun {
            id: "run".into(),
            name: "run_command".into(),
            args: json!({"command":"generate files"}),
            ok: true,
            output: String::new(),
        }];

        let files =
            wrote_files_from_tools(&tools, Some(&project_dir), Some(&git_status_at_start)).await;
        assert_eq!(files, vec!["src/inside.ts"]);
    }

    #[test]
    fn autonomy_approval_policy_covers_builtin_and_mutating_targets() {
        let read = ToolTarget::Builtin(BuiltinTool::ReadFile);
        let write = ToolTarget::Builtin(BuiltinTool::WriteFile);
        let command = ToolTarget::Builtin(BuiltinTool::RunCommand);
        let mcp = ToolTarget::Mcp {
            server_id: "server".into(),
            tool_name: "mutate".into(),
        };
        for (autonomy, expected) in [
            (Autonomy::Off, [false, true, true, true, true, true, true]),
            (Autonomy::Low, [false, false, true, true, true, false, true]),
            (Autonomy::Medium, [false, false, false, true, true, false, true]),
            (Autonomy::High, [false, false, false, false, false, false, false]),
        ] {
            let browser_loopback = ToolTarget::Browser { external: false };
            let browser_external = ToolTarget::Browser { external: true };
            assert_eq!(
                [
                    needs_approval(autonomy, &read, None),
                    needs_approval(autonomy, &write, None),
                    needs_approval(autonomy, &command, Some("npm run test")),
                    needs_approval(autonomy, &command, Some("git reset --hard HEAD")),
                    needs_approval(autonomy, &mcp, None),
                    needs_approval(autonomy, &browser_loopback, None),
                    needs_approval(autonomy, &browser_external, None),
                ],
                expected
            );
        }
    }

    #[test]
    fn browser_allowlist_eval_policy_argv_and_artifact_names_are_bounded() {
        assert!(browser_allowed("open", Autonomy::Off));
        assert!(!browser_allowed("eval", Autonomy::Low));
        assert!(browser_allowed("eval", Autonomy::Medium));
        assert!(!browser_allowed("exec", Autonomy::High));
        assert_eq!(
            browser_argv(
                "12345678-abc",
                BrowserEngine::Lightpanda,
                &["open".into(), "http://127.0.0.1:8080".into()]
            ),
            vec![
                "--session".to_owned(),
                "capri-12345678".to_owned(),
                "--engine".to_owned(),
                "lightpanda".to_owned(),
                "open".to_owned(),
                "http://127.0.0.1:8080".to_owned(),
            ]
        );
        assert!(valid_browser_artifact("shot-123.png"));
        assert!(!valid_browser_artifact("../shot-123.png"));
        assert!(!valid_browser_artifact("shot-1.png/../../secret"));
    }

    #[test]
    fn browser_output_is_utf8_safe_and_never_exceeds_eight_kibibytes() {
        for output in ["x".repeat(20_000), "é".repeat(10_000)] {
            let trimmed = trim_browser_output(&output);
            assert!(trimmed.len() <= 8 * 1024);
            assert!(trimmed.contains("… trimmed …"));
        }
    }

    #[test]
    fn browser_external_detection_allows_loopback_and_project_files_only() {
        let root = tempfile::tempdir().expect("root");
        let project = root.path().join("project");
        std::fs::create_dir(&project).expect("project");
        let file = project.join("index.html");
        std::fs::write(&file, "ok").expect("write project file");
        let inside = reqwest::Url::from_file_path(&file).expect("project file URL");
        let outside_file = root.path().join("outside.html");
        std::fs::write(&outside_file, "outside").expect("write outside file");
        let outside = reqwest::Url::from_file_path(&outside_file).expect("outside URL");
        let project_dir = project.to_str().expect("project path");
        let traversal = inside.as_str().replace("index.html", "../outside.html");
        assert!(!browser_url_external("http://localhost:5173", Some(project_dir)));
        assert!(!browser_url_external("http://127.0.0.1:5173", Some(project_dir)));
        assert!(!browser_url_external(inside.as_str(), Some(project_dir)));
        assert!(browser_url_external("https://example.com", Some(project_dir)));
        assert!(browser_url_external(outside.as_str(), Some(project_dir)));
        assert!(browser_url_external(&traversal, Some(project_dir)));
    }

    #[test]
    fn browser_origin_after_command_uses_the_injected_current_url() {
        assert!(!browser_origin_after_command("http://localhost:5173/\n", None));
        assert!(browser_origin_after_command("https://example.com/\n", None));
    }

    #[tokio::test]
    async fn browser_external_state_tracks_opened_origins() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let state = AppState::test(store);
        let mut thread = Thread::new("Browser".into(), None, Vec::new());
        thread.id = "browser-thread".into();
        assert!(!browser_external(
            &state,
            &thread,
            &json!({"args":["open","http://localhost:5173"]})
        )
        .await);
        assert!(!browser_external(&state, &thread, &json!({"args":["snapshot","-i"]})).await);
        assert!(browser_external(
            &state,
            &thread,
            &json!({"args":["open","https://example.com"]})
        )
        .await);
        assert!(browser_external(&state, &thread, &json!({"args":["read"]})).await);
    }

    #[test]
    fn check_line_filtering_matches_project_paths_and_tsc_cargo_basenames() {
        assert_eq!(
            filter_check_lines(
                "src/view.ts(1,2): error TS1000\nsrc/other.ts(2,3): error\n",
                &["src/view.ts".into()],
                "npx --no-install tsc --noEmit -p ."
            ),
            vec!["src/view.ts(1,2): error TS1000".to_owned()]
        );
        assert_eq!(
            filter_check_lines(
                "error: could not compile\n--> src/lib.rs:10:4\n--> src/other.rs:2:1\n",
                &["crates/app/src/lib.rs".into()],
                "cargo check --message-format short"
            ),
            vec!["--> src/lib.rs:10:4".to_owned()]
        );
        let output = (0..70)
            .map(|index| format!("src/lib.rs: error {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            filter_check_lines(&output, &["src/lib.rs".into()], "cargo check").len(),
            60
        );
    }

    #[test]
    fn check_detection_uses_each_supported_marker_file() {
        let project = tempfile::tempdir().expect("project");
        assert_eq!(detect_project_check(project.path()), None);
        std::fs::write(project.path().join("tsconfig.json"), "{}").expect("write marker");
        assert_eq!(
            detect_project_check(project.path()).as_deref(),
            Some("npx --no-install tsc --noEmit -p .")
        );
        std::fs::remove_file(project.path().join("tsconfig.json")).expect("remove marker");
        std::fs::write(project.path().join("Cargo.toml"), "[package]").expect("write marker");
        assert_eq!(
            detect_project_check(project.path()).as_deref(),
            Some("cargo check --message-format short")
        );
        std::fs::remove_file(project.path().join("Cargo.toml")).expect("remove marker");
        std::fs::write(project.path().join("go.mod"), "module example").expect("write marker");
        assert_eq!(
            detect_project_check(project.path()).as_deref(),
            Some("go vet ./...")
        );
        std::fs::remove_file(project.path().join("go.mod")).expect("remove marker");
        std::fs::write(project.path().join("pyproject.toml"), "[project]").expect("write marker");
        assert_eq!(
            detect_project_check(project.path()).as_deref(),
            executable_on_path("ruff").then_some("ruff check --output-format concise .")
        );
        std::fs::remove_file(project.path().join("pyproject.toml")).expect("remove marker");
        std::fs::write(project.path().join("setup.py"), "").expect("write marker");
        assert_eq!(
            detect_project_check(project.path()).as_deref(),
            executable_on_path("ruff").then_some("ruff check --output-format concise .")
        );
    }

    fn assistant_message(content: &str) -> crate::store::ChatMessage {
        crate::store::ChatMessage {
            id: "answer".into(),
            role: "assistant".into(),
            content: content.into(),
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            auto: false,
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        }
    }

    async fn test_post_turn_state(
        project_dir: Option<&Path>,
        content: &str,
    ) -> (tempfile::TempDir, AppState, Thread) {
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        let mut thread = Thread::new(
            "Post turn test".into(),
            project_dir.map(|path| path.to_string_lossy().into_owned()),
            Vec::new(),
        );
        thread.id = "post-turn-test".into();
        thread.messages.push(assistant_message(content));
        store.state.lock().await.threads.push(thread.clone());
        (data, AppState::test(store), thread)
    }

    #[tokio::test]
    async fn post_turn_runs_typecheck_before_goal_and_returns_only_one_continuation() {
        let project = tempfile::tempdir().expect("project");
        let (_data, state, mut thread) =
            test_post_turn_state(Some(project.path()), "still working").await;
        thread.check_loop = true;
        thread.autonomy = Autonomy::High;
        thread.goal = Some(crate::store::Goal {
            objective: "finish the feature".into(),
            check: None,
            max_turns: 20,
            turns: 0,
            status: crate::store::GoalStatus::Active,
            last_check: None,
        });
        {
            let mut stored = state.store.state.lock().await;
            stored.threads[0] = thread.clone();
            stored.project_scripts.insert(
                project.path().to_string_lossy().into_owned(),
                crate::store::ProjectScripts {
                    setup: String::new(),
                    run: String::new(),
                    check: Some("printf 'src/main.rs: error\\n'; false".into()),
                },
            );
        }
        let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let result = post_turn(
            &state,
            &thread.id,
            vec!["src/main.rs".into()],
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(result, PostTurnResult::Continue(prompt) if prompt.contains("typecheck found")));
        let stored = state.store.state.lock().await;
        assert_eq!(stored.threads[0].goal.as_ref().unwrap().turns, 0);
        assert_eq!(stored.threads[0].check_rounds, 1);
    }

    #[tokio::test]
    async fn post_turn_skips_detected_typecheck_at_low_autonomy() {
        let project = tempfile::tempdir().expect("project");
        let (_data, state, mut thread) =
            test_post_turn_state(Some(project.path()), "still working").await;
        std::fs::write(
            project.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .expect("Cargo manifest");
        thread.check_loop = true;
        thread.autonomy = Autonomy::Low;
        state.store.state.lock().await.threads[0] = thread.clone();
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let result = post_turn(
            &state,
            &thread.id,
            vec!["src/main.rs".into()],
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(result, PostTurnResult::None));
        let event = loop {
            let raw = receiver.recv().await.expect("diagnostic");
            let event: Value = serde_json::from_str(
                raw.strip_prefix("data: ").expect("event data").trim(),
            )
            .expect("diagnostic JSON");
            if event["type"] == "diagnostics" {
                break event;
            }
        };
        assert_eq!(event["skipped"], true);
        assert_eq!(event["lines"], json!([]));
        assert!(
            state.store.state.lock().await.threads[0].messages[0]
                .notes
                .iter()
                .any(|note| note.contains("Check skipped: needs Medium or High autonomy"))
        );
    }

    #[tokio::test]
    async fn post_turn_runs_user_goal_check_at_low_autonomy() {
        let project = tempfile::tempdir().expect("project");
        let (_data, state, mut thread) =
            test_post_turn_state(Some(project.path()), "still working").await;
        thread.check_loop = false;
        thread.autonomy = Autonomy::Low;
        thread.goal = Some(crate::store::Goal {
            objective: "finish the feature".into(),
            check: Some("echo goal-check-passed".into()),
            max_turns: 20,
            turns: 0,
            status: crate::store::GoalStatus::Active,
            last_check: None,
        });
        state.store.state.lock().await.threads[0] = thread.clone();
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let result = post_turn(
            &state,
            &thread.id,
            Vec::new(),
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(result, PostTurnResult::Notice(notice) if notice.contains("Goal met")));
        let mut events = Vec::new();
        while let Ok(raw) = receiver.try_recv() {
            let event: Value = serde_json::from_str(
                raw.strip_prefix("data: ").expect("event data").trim(),
            )
            .expect("goal event JSON");
            events.push(event);
        }
        assert!(events.iter().any(|event| {
            event["type"] == "goal" && event["goal"]["status"] == "met"
        }));
        assert!(!events.iter().any(|event| event["skipped"] == true));
        let stored = state.store.state.lock().await;
        let goal = stored.threads[0].goal.as_ref().expect("goal");
        assert_eq!(goal.status, crate::store::GoalStatus::Met);
        assert_eq!(goal.turns, 1);
        assert!(goal.last_check.as_deref().unwrap_or_default().contains("goal-check-passed"));
    }

    #[tokio::test]
    async fn post_turn_stops_goal_when_project_folder_is_missing() {
        let project = tempfile::tempdir().expect("project");
        let missing_project = project.path().join("deleted");
        let (_data, state, mut thread) =
            test_post_turn_state(Some(project.path()), "still working").await;
        thread.check_loop = false;
        thread.project_dir = Some(missing_project.to_string_lossy().into_owned());
        thread.goal = Some(crate::store::Goal {
            objective: "finish the feature".into(),
            check: Some("echo should-not-run".into()),
            max_turns: 20,
            turns: 0,
            status: crate::store::GoalStatus::Active,
            last_check: None,
        });
        state.store.state.lock().await.threads[0] = thread.clone();
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let result = post_turn(
            &state,
            &thread.id,
            Vec::new(),
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(
            result,
            PostTurnResult::Notice(notice) if notice == "Project folder missing; goal stopped"
        ));
        let raw = receiver.try_recv().expect("goal event");
        let event: Value = serde_json::from_str(
            raw.strip_prefix("data: ").expect("event data").trim(),
        )
        .expect("goal event JSON");
        assert_eq!(event["type"], "goal");
        assert_eq!(event["goal"]["status"], "stopped");
        assert_eq!(
            event["goal"]["last_check"],
            "Project folder missing; goal stopped"
        );
        assert!(receiver.try_recv().is_err());
        let stored = state.store.state.lock().await;
        let goal = stored.threads[0].goal.as_ref().expect("goal");
        assert_eq!(goal.status, crate::store::GoalStatus::Stopped);
        assert_eq!(
            goal.last_check.as_deref(),
            Some("Project folder missing; goal stopped")
        );
        assert_eq!(goal.turns, 1);
    }

    #[tokio::test]
    async fn skipped_typecheck_still_advances_a_goal_without_a_command() {
        let project = tempfile::tempdir().expect("project");
        let (_data, state, mut thread) =
            test_post_turn_state(Some(project.path()), "still working").await;
        thread.check_loop = true;
        thread.autonomy = Autonomy::Low;
        thread.goal = Some(crate::store::Goal {
            objective: "finish the feature".into(),
            check: None,
            max_turns: 5,
            turns: 0,
            status: crate::store::GoalStatus::Active,
            last_check: None,
        });
        {
            let mut stored = state.store.state.lock().await;
            stored.threads[0] = thread.clone();
            stored.project_scripts.insert(
                project.path().to_string_lossy().into_owned(),
                crate::store::ProjectScripts {
                    setup: String::new(),
                    run: String::new(),
                    check: Some("echo typecheck skipped".into()),
                },
            );
        }
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let result = post_turn(
            &state,
            &thread.id,
            vec!["src/main.rs".into()],
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(result, PostTurnResult::Continue(prompt) if prompt.contains("Keep working toward")));
        let stored = state.store.state.lock().await;
        let goal = stored.threads[0].goal.as_ref().expect("goal");
        assert_eq!(goal.turns, 1);
        assert_eq!(goal.status, crate::store::GoalStatus::Active);
        drop(stored);
        let raw = receiver.recv().await.expect("skipped check diagnostic");
        let event: Value = serde_json::from_str(
            raw.strip_prefix("data: ").expect("event data").trim(),
        )
        .expect("diagnostic JSON");
        assert_eq!(event["skipped"], true);
    }

    #[tokio::test]
    async fn post_turn_reports_failed_check_without_matching_file_diagnostics() {
        let project = tempfile::tempdir().expect("project");
        let (_data, state, mut thread) =
            test_post_turn_state(Some(project.path()), "still working").await;
        thread.check_loop = true;
        thread.autonomy = Autonomy::High;
        #[cfg(windows)]
        let command = "echo unrelated failure & exit /b 1";
        #[cfg(not(windows))]
        let command = "echo unrelated failure; exit 1";
        {
            let mut stored = state.store.state.lock().await;
            stored.threads[0] = thread.clone();
            stored.project_scripts.insert(
                project.path().to_string_lossy().into_owned(),
                crate::store::ProjectScripts {
                    setup: String::new(),
                    run: String::new(),
                    check: Some(command.into()),
                },
            );
        }
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let result = post_turn(
            &state,
            &thread.id,
            vec!["src/changed.rs".into()],
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(result, PostTurnResult::None));
        let event = loop {
            let raw = receiver.recv().await.expect("diagnostic");
            let event: Value = serde_json::from_str(
                raw.strip_prefix("data: ").expect("event data").trim(),
            )
            .expect("diagnostic JSON");
            if event["type"] == "diagnostics" {
                break event;
            }
        };
        assert_eq!(event["failed"], true);
        assert_eq!(event["count"], 0);
        assert!(event["lines"].as_array().is_some_and(|lines| !lines.is_empty()));
        assert!(
            state.store.state.lock().await.threads[0].messages[0]
                .notes
                .iter()
                .any(|note| note.contains("Check failed (not in files you changed)"))
        );
    }

    #[tokio::test]
    async fn run_route_emits_done_after_the_post_turn_check() {
        let directory = tempfile::tempdir().expect("data directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project).await.expect("project");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let fake = Router::new().route(
            "/v1/chat/completions",
            post(|Json(body): Json<Value>| async move {
                let has_tool_result = body["messages"]
                    .as_array()
                    .is_some_and(|messages| messages.iter().any(|message| message["role"] == "tool"));
                let stream = if has_tool_result {
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Created the file.\"}}]}\n\ndata: [DONE]\n\n"
                } else {
                    "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"write-1\",\"type\":\"function\",\"function\":{\"name\":\"write_file\",\"arguments\":\"{\\\"path\\\":\\\"generated.ts\\\",\\\"content\\\":\\\"const x = 1;\\\"}\"}}]}}]}\n\ndata: [DONE]\n\n"
                };
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(Body::from(stream))
                    .expect("fake response")
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let route = vec![RouteEntry {
            provider_id: "mock".into(),
            model: "m".into(),
        }];
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            route.clone(),
        );
        thread.id = "thread".into();
        thread.autonomy = Autonomy::High;
        thread.auto_approve = true;
        thread.check_loop = true;
        thread
            .messages
            .push(stored_message("user", "user", "Create a file."));
        let store = store_with_thread(&directory.path().join("store"), address, thread.clone()).await;
        let project_dir = project.to_string_lossy().into_owned();
        store.state.lock().await.project_scripts.insert(
            project_dir,
            crate::store::ProjectScripts {
                setup: String::new(),
                run: String::new(),
                check: Some("echo check passed".into()),
            },
        );
        let state = AppState::test(store);
        let (sender, mut receiver) = mpsc::unbounded_channel();
        run_route(state, thread, route, sender, CancellationToken::new()).await;
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            if let Some(payload) = event.strip_prefix("data: ")
                && let Ok(value) = serde_json::from_str::<Value>(payload)
            {
                events.push(value);
            }
        }
        let running_check = events
            .iter()
            .position(|event| event["type"] == "status" && event["text"] == "Running check…")
            .expect("running check status");
        let diagnostics = events
            .iter()
            .position(|event| event["type"] == "diagnostics")
            .expect("diagnostics");
        let done = events
            .iter()
            .position(|event| event["type"] == "done")
            .expect("done");
        assert!(running_check < diagnostics);
        assert!(diagnostics < done);
        server.abort();
    }

    #[tokio::test]
    async fn post_turn_stops_after_three_typecheck_fix_rounds() {
        let project = tempfile::tempdir().expect("project");
        let (_data, state, mut thread) =
            test_post_turn_state(Some(project.path()), "still working").await;
        thread.check_loop = true;
        thread.autonomy = Autonomy::High;
        thread.check_rounds = 3;
        {
            let mut stored = state.store.state.lock().await;
            stored.threads[0] = thread.clone();
            stored.project_scripts.insert(
                project.path().to_string_lossy().into_owned(),
                crate::store::ProjectScripts {
                    setup: String::new(),
                    run: String::new(),
                    check: Some("printf 'src/main.rs: error\\n'; false".into()),
                },
            );
        }
        let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let result = post_turn(
            &state,
            &thread.id,
            vec!["src/main.rs".into()],
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(result, PostTurnResult::Notice(message) if message.contains("after 3 fix attempts")));
    }

    #[tokio::test]
    async fn goal_check_passes_and_fails_at_the_turn_limit() {
        let project = tempfile::tempdir().expect("project");
        let (_data, state, mut thread) =
            test_post_turn_state(Some(project.path()), "done").await;
        thread.check_loop = false;
        thread.autonomy = Autonomy::High;
        thread.goal = Some(crate::store::Goal {
            objective: "finish the feature".into(),
            check: Some("true".into()),
            max_turns: 5,
            turns: 0,
            status: crate::store::GoalStatus::Active,
            last_check: None,
        });
        state.store.state.lock().await.threads[0] = thread.clone();
        let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let result = post_turn(
            &state,
            &thread.id,
            Vec::new(),
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(result, PostTurnResult::Notice(message) if message.contains("Goal met")));
        assert_eq!(
            state.store.state.lock().await.threads[0].goal.as_ref().unwrap().status,
            crate::store::GoalStatus::Met
        );

        thread.goal = Some(crate::store::Goal {
            objective: "finish the feature".into(),
            check: Some("false".into()),
            max_turns: 1,
            turns: 0,
            status: crate::store::GoalStatus::Active,
            last_check: None,
        });
        state.store.state.lock().await.threads[0] = thread.clone();
        let result = post_turn(
            &state,
            &thread.id,
            Vec::new(),
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(result, PostTurnResult::Notice(message) if message.contains("exhausted")));
        assert_eq!(
            state.store.state.lock().await.threads[0].goal.as_ref().unwrap().status,
            crate::store::GoalStatus::Exhausted
        );
    }

    #[tokio::test]
    async fn goal_complete_line_marks_goal_met() {
        let (_data, state, mut thread) =
            test_post_turn_state(None, "Finished.\nGOAL COMPLETE\n").await;
        thread.check_loop = false;
        thread.goal = Some(crate::store::Goal {
            objective: "finish the feature".into(),
            check: None,
            max_turns: 20,
            turns: 0,
            status: crate::store::GoalStatus::Active,
            last_check: None,
        });
        state.store.state.lock().await.threads[0] = thread.clone();
        let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let result = post_turn(
            &state,
            &thread.id,
            Vec::new(),
            &sender,
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(result, PostTurnResult::Notice(message) if message.contains("Goal met")));
        assert_eq!(
            state.store.state.lock().await.threads[0].goal.as_ref().unwrap().status,
            crate::store::GoalStatus::Met
        );
    }

    #[tokio::test]
    async fn stopping_a_goal_keeps_it_with_stopped_status() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let thread = Thread::new("Goal".into(), None, Vec::new());
        let thread_id = thread.id.clone();
        store.state.lock().await.threads.push(thread);
        let state = AppState::test(store);
        set_thread_goal(&state, &thread_id, "finish it".into(), None, 20)
            .await
            .expect("set goal");
        let stopped = clear_thread_goal(&state, &thread_id).await.expect("stop goal");
        assert_eq!(stopped.status, crate::store::GoalStatus::Stopped);
        assert_eq!(
            state.store.state.lock().await.threads[0].goal.as_ref().unwrap().status,
            crate::store::GoalStatus::Stopped
        );
    }

    #[tokio::test]
    async fn browser_artifact_route_rejects_bad_names_and_serves_thread_images() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let mut thread = Thread::new("Artifact".into(), None, Vec::new());
        thread.id = "thread-1".into();
        store.state.lock().await.threads.push(thread);
        let artifact_dir = store.data_dir().join("artifacts").join("thread-1");
        tokio::fs::create_dir_all(&artifact_dir)
            .await
            .expect("artifact directory");
        tokio::fs::write(artifact_dir.join("shot-123.png"), b"png")
            .await
            .expect("artifact");
        let state = AppState::test(store);
        for name in ["../shot-123.png", "shot-no.png", "shot-123.png/../../secret"] {
            assert!(
                get_thread_artifact(
                    State(state.clone()),
                    PathParam(("thread-1".into(), name.into()))
                )
                .await
                .is_err()
            );
        }
        let response = get_thread_artifact(
            State(state),
            PathParam(("thread-1".into(), "shot-123.png".into())),
        )
        .await
        .expect("artifact response");
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(
            to_bytes(response.into_body(), 16)
                .await
                .expect("body")
                .as_ref(),
            b"png"
        );
    }

    #[tokio::test]
    async fn pool_candidates_skip_cooldowns_and_ninety_percent_and_sort_by_headroom() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let now = now_ms();
        let provider = |id: &str, limits: Option<crate::store::ProviderLimits>| Provider {
            id: id.into(),
            kind: ProviderKind::Openai,
            name: id.into(),
            enabled: true,
            base_url: Some("http://localhost".into()),
            api_key: None,
            models: vec!["model".into()],
            prices: BTreeMap::new(),
            cli: None,
            pool: Some("accounts".into()),
            limits,
        };
        {
            let mut stored = store.state.lock().await;
            stored.providers = vec![
                provider(
                    "primary",
                    Some(crate::store::ProviderLimits {
                        five_hour_tokens: Some(100),
                        weekly_tokens: None,
                    }),
                ),
                provider("unlimited-a", None),
                provider("unlimited-b", None),
                Provider {
                    models: Vec::new(),
                    ..provider("no-model-list", None)
                },
                provider(
                    "more-headroom",
                    Some(crate::store::ProviderLimits {
                        five_hour_tokens: Some(100),
                        weekly_tokens: None,
                    }),
                ),
                provider(
                    "less-headroom",
                    Some(crate::store::ProviderLimits {
                        five_hour_tokens: Some(100),
                        weekly_tokens: None,
                    }),
                ),
                provider("cooldown", None),
            ];
            stored.usage_ledger = vec![
                crate::store::UsageMark {
                    provider_id: "primary".into(),
                    at_ms: now,
                    tokens: 90,
                },
                crate::store::UsageMark {
                    provider_id: "more-headroom".into(),
                    at_ms: now,
                    tokens: 10,
                },
                crate::store::UsageMark {
                    provider_id: "less-headroom".into(),
                    at_ms: now,
                    tokens: 20,
                },
            ];
        }
        let state = AppState::test(store);
        state
            .cooldowns
            .lock()
            .await
            .insert("cooldown".into(), now.saturating_add(60_000));
        let plans = expand_route(
            &state,
            &[RouteEntry {
                provider_id: "primary".into(),
                model: "model".into(),
            }],
        )
        .await;
        let ids: Vec<_> = plans
            .iter()
            .map(|plan| plan.entry.provider_id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                "unlimited-a",
                "unlimited-b",
                "no-model-list",
                "more-headroom",
                "less-headroom"
            ]
        );
    }

    #[tokio::test]
    async fn rate_limited_pool_member_fails_over_to_same_model_on_next_account() {
        let directory = tempfile::tempdir().expect("data directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project).await.expect("project");
        let store = Store::open(&directory.path().join("data"))
            .await
            .expect("store");
        let primary_requests = Arc::new(AtomicUsize::new(0));
        let primary = Router::new().route(
            "/v1/chat/completions",
            post({
                let primary_requests = Arc::clone(&primary_requests);
                move |Json(body): Json<Value>| {
                    primary_requests.fetch_add(1, Ordering::SeqCst);
                    async move {
                        assert_eq!(body["model"], "same-model");
                        Response::builder()
                            .status(StatusCode::TOO_MANY_REQUESTS)
                            .header("retry-after", "60")
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(Body::from(r#"{"error":{"message":"rate limit"}}"#))
                            .expect("rate limit response")
                    }
                }
            }),
        );
        let primary_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("primary listener");
        let primary_address = primary_listener.local_addr().expect("primary address");
        let primary_server = tokio::spawn(async move {
            axum::serve(primary_listener, primary)
                .await
                .expect("primary server");
        });
        let backup_requests = Arc::new(AtomicUsize::new(0));
        let backup = Router::new().route(
            "/v1/chat/completions",
            post({
                let backup_requests = Arc::clone(&backup_requests);
                move |Json(body): Json<Value>| {
                    backup_requests.fetch_add(1, Ordering::SeqCst);
                    async move {
                        assert_eq!(body["model"], "same-model");
                        Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from(
                                "data: {\"choices\":[{\"delta\":{\"content\":\"backup\"}}]}\n\ndata: [DONE]\n\n",
                            ))
                            .expect("backup response")
                    }
                }
            }),
        );
        let backup_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("backup listener");
        let backup_address = backup_listener.local_addr().expect("backup address");
        let backup_server = tokio::spawn(async move {
            axum::serve(backup_listener, backup)
                .await
                .expect("backup server");
        });
        let route = vec![RouteEntry {
            provider_id: "primary".into(),
            model: "same-model".into(),
        }];
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            route.clone(),
        );
        thread.id = "pool-thread".into();
        thread.messages.push(StoredMessage {
            id: "user".into(),
            role: "user".into(),
            content: "Continue".into(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        });
        {
            let mut stored = store.state.lock().await;
            for (id, name, address) in [
                ("primary", "Primary", primary_address),
                ("backup", "Backup", backup_address),
            ] {
                stored.providers.push(Provider {
                    id: id.into(),
                    kind: ProviderKind::Openai,
                    name: name.into(),
                    enabled: true,
                    base_url: Some(format!("http://{address}/v1")),
                    api_key: None,
                    models: vec!["same-model".into()],
                    prices: BTreeMap::new(),
                    cli: None,
                    pool: Some("accounts".into()),
                    limits: None,
                });
            }
            stored.threads.push(thread.clone());
            store.save(&stored).await.expect("save fixture");
        }
        let state = AppState::test(store.clone());
        let (sender, mut receiver) = mpsc::unbounded_channel();
        run_route(state.clone(), thread, route, sender, CancellationToken::new()).await;

        assert_eq!(primary_requests.load(Ordering::SeqCst), 1);
        assert_eq!(backup_requests.load(Ordering::SeqCst), 1);
        assert!(state.cooldowns.lock().await["primary"] > now_ms());
        let stored = store.state.lock().await;
        let assistant = stored.threads[0].messages.last().expect("assistant response");
        assert_eq!(assistant.provider_id.as_deref(), Some("backup"));
        assert_eq!(assistant.model.as_deref(), Some("same-model"));
        drop(stored);
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            if let Some(payload) = event.strip_prefix("data: ")
                && let Ok(value) = serde_json::from_str::<Value>(payload)
            {
                events.push(value);
            }
        }
        assert!(events.iter().any(|event| {
            event["pool"].as_bool() == Some(true)
                && event["text"] == "Switching account: Primary hit its limit"
        }));
        primary_server.abort();
        backup_server.abort();
    }

    #[test]
    fn rate_limit_classifier_honors_retry_after_and_usage_window_text() {
        assert_eq!(
            rate_limit_until(
                &Error::ProviderStatus {
                    status: 429,
                    message: "Too many requests".into(),
                    retry_after: Some("30".into()),
                },
                1_000,
            ),
            Some(31_000)
        );
        let retry_after = httpdate::fmt_http_date(SystemTime::now() + Duration::from_secs(90));
        let date_reset = rate_limit_until(
            &Error::ProviderStatus {
                status: 429,
                message: "rate limit".into(),
                retry_after: Some(retry_after),
            },
            1_000,
        )
        .expect("Retry-After date");
        assert!((81_000..=91_000).contains(&date_reset));
        assert_eq!(
            rate_limit_until(
                &Error::Upstream("weekly usage limit reached".into()),
                1_000,
            ),
            Some(3_601_000)
        );
        assert_eq!(
            rate_limit_until(&Error::Upstream("quota exhausted".into()), 1_000),
            Some(3_601_000)
        );
        assert_eq!(
            rate_limit_until(
                &Error::Upstream("temporary network issue".into()),
                1_000,
            ),
            None
        );
    }

    #[tokio::test]
    async fn service_unavailable_retries_same_provider_then_succeeds() {
        let directory = tempfile::tempdir().expect("data directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project).await.expect("project");
        let store = Store::open(&directory.path().join("data"))
            .await
            .expect("store");
        let requests = Arc::new(AtomicUsize::new(0));
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let requests = Arc::clone(&requests);
                move || {
                    let attempt = requests.fetch_add(1, Ordering::SeqCst);
                    async move {
                        if attempt == 0 {
                            Response::builder()
                                .status(StatusCode::SERVICE_UNAVAILABLE)
                                .body(Body::from(r#"{"error":{"message":"overloaded"}}"#))
                                .expect("retry response")
                        } else {
                            Response::builder()
                                .status(StatusCode::OK)
                                .header(header::CONTENT_TYPE, "text/event-stream")
                                .body(Body::from(
                                    "data: {\"choices\":[{\"delta\":{\"content\":\"recovered\"}}]}\n\ndata: [DONE]\n\n",
                                ))
                                .expect("success response")
                        }
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let route = vec![RouteEntry {
            provider_id: "retry".into(),
            model: "model".into(),
        }];
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            route.clone(),
        );
        thread.id = "retry-thread".into();
        thread.messages.push(StoredMessage {
            id: "user".into(),
            role: "user".into(),
            content: "Continue".into(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        });
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "retry".into(),
                kind: ProviderKind::Openai,
                name: "Retry".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["model".into()],
                prices: BTreeMap::new(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.threads.push(thread.clone());
            store.save(&stored).await.expect("save fixture");
        }
        let (sender, mut receiver) = mpsc::unbounded_channel();
        run_route(
            AppState::test(store.clone()),
            thread,
            route,
            sender,
            CancellationToken::new(),
        )
        .await;
        assert_eq!(requests.load(Ordering::SeqCst), 2);
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            if let Some(payload) = event.strip_prefix("data: ")
                && let Ok(value) = serde_json::from_str::<Value>(payload)
            {
                events.push(value);
            }
        }
        assert!(events.iter().any(|event| {
            event["type"] == "retry"
                && event["text"] == "Network hiccup, retrying (1/3)"
        }));
        let stored = store.state.lock().await;
        assert_eq!(
            stored.threads[0].messages.last().map(|message| message.content.as_str()),
            Some("recovered")
        );
        server.abort();
    }

    #[tokio::test]
    async fn unauthorized_after_a_tool_persists_partial_message_and_pauses_the_thread() {
        let directory = tempfile::tempdir().expect("data directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project).await.expect("project");
        let store = Store::open(&directory.path().join("data"))
            .await
            .expect("store");
        let auth_requests = Arc::new(AtomicUsize::new(0));
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let auth_requests = Arc::clone(&auth_requests);
                move || {
                    let request = auth_requests.fetch_add(1, Ordering::SeqCst);
                    async move {
                        if request == 0 {
                            Response::builder()
                                .status(StatusCode::OK)
                                .header(header::CONTENT_TYPE, "text/event-stream")
                                .body(Body::from(
                                    r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call-list","type":"function","function":{"name":"list_dir","arguments":"{\"path\":\".\"}"}}]}}]}

data: [DONE]

"#,
                                ))
                                .expect("tool response")
                        } else {
                            Response::builder()
                                .status(StatusCode::UNAUTHORIZED)
                                .header(header::CONTENT_TYPE, "application/json")
                                .body(Body::from(r#"{"error":{"message":"expired token"}}"#))
                                .expect("unauthorized response")
                        }
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let route = vec![RouteEntry {
            provider_id: "auth".into(),
            model: "model".into(),
        }];
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            route.clone(),
        );
        thread.id = "auth-thread".into();
        thread.autonomy = crate::store::Autonomy::High;
        thread.run = Some(crate::store::RunMark {
            started_at: now_ms(),
            status: "running".into(),
            reason: None,
            resumes: 0,
        });
        thread.messages.push(StoredMessage {
            id: "user".into(),
            role: "user".into(),
            content: "Continue".into(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        });
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "auth".into(),
                kind: ProviderKind::Openai,
                name: "Auth Provider".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["model".into()],
                prices: BTreeMap::new(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.threads.push(thread.clone());
            store.save(&stored).await.expect("save fixture");
        }
        let (sender, mut receiver) = mpsc::unbounded_channel();
        run_route(
            AppState::test(store.clone()),
            thread,
            route,
            sender,
            CancellationToken::new(),
        )
        .await;
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            if let Some(payload) = event.strip_prefix("data: ")
                && let Ok(value) = serde_json::from_str::<Value>(payload)
            {
                events.push(value);
            }
        }
        assert!(events.iter().any(|event| {
            event["type"] == "paused"
                && event["reason"] == "Auth Provider needs you to sign in again"
        }));
        assert_eq!(auth_requests.load(Ordering::SeqCst), 2);
        let stored = store.state.lock().await;
        let partial = stored.threads[0].messages.last().expect("partial assistant");
        assert_eq!(partial.role, "assistant");
        assert_eq!(partial.tools.len(), 1);
        assert_eq!(partial.tools[0].name, "list_dir");
        let run = stored.threads[0].run.as_ref().expect("run mark");
        assert_eq!(run.status, "paused");
        assert_eq!(
            run.reason.as_deref(),
            Some("Auth Provider needs you to sign in again")
        );
        server.abort();
    }

    #[tokio::test]
    async fn saving_a_completed_answer_clears_the_run_mark() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let mut thread = Thread::new(String::new(), None, Vec::new());
        thread.id = "completed-thread".into();
        thread.run = Some(crate::store::RunMark {
            started_at: 1,
            status: "running".into(),
            reason: None,
            resumes: 0,
        });
        store.state.lock().await.threads.push(thread);
        let assistant = StoredMessage {
            id: "answer".into(),
            role: "assistant".into(),
            content: "done".into(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        };
        let (sender, _receiver) = mpsc::unbounded_channel();
        assert!(
            save_done_message(
                &AppState::test(store.clone()),
                "completed-thread",
                assistant,
                &sender,
            )
            .await
        );
        let stored = store.state.lock().await;
        let thread = stored
            .threads
            .iter()
            .find(|thread| thread.id == "completed-thread")
            .expect("thread");
        assert!(thread.run.is_none());
        assert_eq!(
            thread.messages.last().map(|message| message.content.as_str()),
            Some("done")
        );
    }

    #[tokio::test]
    async fn usage_ledger_appends_known_usage_and_prunes_marks_older_than_eight_days() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let now = now_ms();
        store.state.lock().await.usage_ledger = vec![
            crate::store::UsageMark {
                provider_id: "provider".into(),
                at_ms: now.saturating_sub(9 * 24 * 60 * 60 * 1000),
                tokens: 10,
            },
            crate::store::UsageMark {
                provider_id: "provider".into(),
                at_ms: now.saturating_sub(60 * 60 * 1000),
                tokens: 20,
            },
        ];
        record_usage(
            &AppState::test(store.clone()),
            "provider",
            Some(Usage {
                input: 3,
                output: 4,
                cost: None,
                billed_input: None,
            }),
        )
        .await;
        let stored = store.state.lock().await;
        assert_eq!(stored.usage_ledger.len(), 2);
        assert!(stored.usage_ledger.iter().all(|mark| mark.at_ms >= now.saturating_sub(8 * 24 * 60 * 60 * 1000)));
        assert_eq!(stored.usage_ledger.last().map(|mark| mark.tokens), Some(7));
    }

    #[test]
    fn sandbox_argv_mounts_the_project_and_disables_network_by_default() {
        assert_eq!(
            docker_argv_builder(
                "/project/worktree",
                "npm run dev",
                "node:22-bookworm",
                false,
                "capri-thread-4",
            ),
            [
                "run",
                "--rm",
                "-i",
                "--name",
                "capri-thread-4",
                "-v",
                "/project/worktree:/work",
                "-w",
                "/work",
                "-e",
                "CAPRI_PORT",
                "-e",
                "PORT",
                "--network",
                "none",
                "node:22-bookworm",
                "sh",
                "-lc",
                "npm run dev",
            ]
            .map(str::to_owned)
        );
    }

    #[test]
    fn sandbox_cleanup_guard_can_be_disarmed() {
        let mut cleanup =
            SandboxContainerCleanup::new("docker".into(), "capri-test".into());
        cleanup.disarm();
        assert!(!cleanup.armed);
    }

    #[test]
    fn sandbox_test_disables_network_when_configured() {
        assert_eq!(
            sandbox_test_argv("node:22-bookworm", false),
            ["run", "--rm", "--network", "none", "node:22-bookworm", "true"]
                .map(str::to_owned)
        );
        assert_eq!(
            sandbox_test_argv("node:22-bookworm", true),
            ["run", "--rm", "node:22-bookworm", "true"].map(str::to_owned)
        );
    }

    #[test]
    fn cli_provider_toggle_persists_and_controls_route_availability() {
        let mut providers = Vec::new();
        assert!(update_cli_provider(&mut providers, "cli:claude", Some(false))
            .is_some_and(|view| !view.enabled));
        assert!(route_provider(&providers, "cli:claude").is_none());

        assert!(update_cli_provider(&mut providers, "cli:claude", Some(true))
            .is_some_and(|view| view.enabled));
        assert_eq!(providers.len(), 1);
        assert!(route_provider(&providers, "cli:claude").is_some());
    }

    #[test]
    fn models_dev_fixture_prefers_exact_id_then_final_path_segment() {
        let providers: BTreeMap<String, ModelsDevProvider> = serde_json::from_value(json!({
            "one": {"models": {
                "org/model": {"limit": {"context": 8192}, "cost": {"input": 1.0, "output": 2.0}}
            }},
            "two": {"models": {
                "model": {"limit": {"context": 4096}, "cost": {"input": 3.0, "output": 4.0}}
            }},
            "three": {"models": {
                "ambiguous": {"id": "ambiguous", "limit": {"context": 8192}, "cost": {"input": 5.0, "output": 6.0}},
                "identical": {"canonical_model_id": "identical", "limit": {"context": 16384}, "cost": {"input": 7.0, "output": 8.0}}
            }},
            "four": {"models": {
                "ambiguous": {"id": "ambiguous", "limit": {"context": 4096}, "cost": {"input": 9.0, "output": 10.0}},
                "identical": {"canonical_model_id": "identical", "limit": {"context": 16384}, "cost": {"input": 7.0, "output": 8.0}}
            }}
        }))
        .expect("models.dev fixture");
        let catalog = models_dev_catalog(providers);
        assert_eq!(
            models_dev_match(&catalog, "org/model").and_then(|metadata| metadata.context_length),
            Some(8192)
        );
        assert_eq!(
            models_dev_match(&catalog, "provider/model").and_then(|metadata| metadata.context_length),
            Some(4096)
        );
        assert!(models_dev_match(&catalog, "ambiguous").is_none());
        assert_eq!(
            models_dev_match(&catalog, "identical").and_then(|metadata| metadata.context_length),
            Some(16384)
        );
    }

    #[tokio::test]
    async fn local_provider_detection_reads_lmstudio_and_vllm_node_fakes() {
        use std::io::BufRead;

        let script = r#"const http=require('node:http');const ports={};let ready=0;for(const id of ['lmstudio','vllm']){const server=http.createServer((_,res)=>{res.setHeader('content-type','application/json');res.end(JSON.stringify({data:[{id:`fake-${id}`}]}))});server.listen(0,'127.0.0.1',()=>{ports[id]=server.address().port;if(++ready===2)process.stdout.write(JSON.stringify(ports)+'\n')})}"#;
        let mut child = Command::new("node")
            .arg("-e")
            .arg(script)
            .stdout(Stdio::piped())
            .spawn()
            .expect("start Node fake servers");
        let stdout = child.stdout.take().expect("Node fake-server stdout");
        let _servers = NodeFakeServers(vec![child]);
        let readiness = tokio::task::spawn_blocking(move || {
            let mut ready = String::new();
            std::io::BufReader::new(stdout)
                .read_line(&mut ready)
                .map(|_| ready)
        });
        let ready = tokio::time::timeout(Duration::from_secs(15), readiness)
            .await
            .expect("Node fake servers did not become ready")
            .expect("Node fake-server readiness task failed")
            .expect("read Node fake-server readiness");
        let ports: Value = serde_json::from_str(&ready).expect("Node fake-server ports");
        let lmstudio_endpoint = format!(
            "http://127.0.0.1:{}/v1/models",
            ports["lmstudio"].as_u64().expect("LM Studio port")
        );
        let vllm_endpoint = format!(
            "http://127.0.0.1:{}/v1/models",
            ports["vllm"].as_u64().expect("vLLM port")
        );
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let state = AppState::test(store);
        let (lmstudio, vllm) = tokio::join!(
            probe_local_provider_at(
                &state,
                "lmstudio",
                "http://localhost:1234/v1/",
                &lmstudio_endpoint,
                false
            ),
            probe_local_provider_at(
                &state,
                "vllm",
                "http://localhost:8000/v1/",
                &vllm_endpoint,
                false
            )
        );
        assert!(lmstudio.running, "lmstudio was not detected");
        assert_eq!(lmstudio.models, vec!["fake-lmstudio"]);
        assert!(vllm.running, "vllm was not detected");
        assert_eq!(vllm.models, vec!["fake-vllm"]);
    }

    #[tokio::test]
    async fn project_scripts_round_trip_for_the_canonical_project_path() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let store = Store::open(data.path()).await.expect("store");
        let app = router(store, vec!["localhost".into()]).expect("API router");
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("project", &project.path().to_string_lossy())
            .finish();
        let path = format!("/api/projects/scripts?{query}");
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(&path)
                    .header(header::HOST, "localhost")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({"setup":"npm install","run":"npm run dev"}).to_string()))
                    .expect("save project scripts"),
            )
            .await
            .expect("save response");
        assert_eq!(response.status(), StatusCode::OK);
        let response = app
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("load project scripts"),
            )
            .await
            .expect("load response");
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("project scripts body");
        assert_eq!(
            serde_json::from_slice::<Value>(&body).expect("project scripts JSON"),
            json!({"setup":"npm install","run":"npm run dev","check":null})
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn project_commands_receive_the_thread_port_environment() {
        let directory = tempfile::tempdir().expect("project directory");
        let output = run_project_command_with_timeout(
            directory.path().to_str().expect("project path"),
            "printf '%s:%s' \"$CAPRI_PORT\" \"$PORT\"",
            Some(43123),
            Duration::from_secs(5),
            &CancellationToken::new(),
        )
        .await
        .expect("project command");
        assert_eq!(output, "43123:43123");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn project_command_cancellation_kills_the_child_promptly() {
        let directory = tempfile::tempdir().expect("project directory");
        let project_dir = directory.path().to_string_lossy().into_owned();
        let cancellation = CancellationToken::new();
        let command_cancellation = cancellation.clone();
        let started = std::time::Instant::now();
        let command = tokio::spawn(async move {
            run_project_command_with_timeout(
                &project_dir,
                "sleep 30",
                None,
                Duration::from_secs(45),
                &command_cancellation,
            )
            .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancellation.cancel();
        let result = tokio::time::timeout(Duration::from_secs(2), command)
            .await
            .expect("cancelled command did not return promptly")
            .expect("command task failed");
        assert!(matches!(result, Err(Error::Upstream(message)) if message == "Stopped."));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    struct NodeFakeServers(Vec<Child>);

    impl Drop for NodeFakeServers {
        fn drop(&mut self) {
            for child in &mut self.0 {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    #[tokio::test]
    async fn raw_preview_serves_project_files_and_rejects_escape_paths() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        tokio::fs::write(project.path().join("index.html"), "<h1>preview</h1>")
            .await
            .expect("file");
        let store = Store::open(data.path()).await.expect("store");
        let thread = Thread::new(
            "preview".into(),
            Some(project.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        store.state.lock().await.threads.push(thread.clone());
        let app = router(store, vec!["localhost".into()]).expect("API router");
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/threads/{}/raw?path=index.html", thread.id))
                    .header(axum::http::header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("preview request"),
            )
            .await
            .expect("preview response");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        let etag = response.headers()[header::ETAG].to_str().expect("etag");
        assert_eq!(etag, format!("{:x}", Sha256::digest(b"<h1>preview</h1>")));
        assert_eq!(
            response.headers()["content-security-policy"],
            "sandbox allow-scripts"
        );
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body");
        assert_eq!(&body[..], b"<h1>preview</h1>");
        let escaped = app
            .oneshot(
                Request::builder()
                    .uri(format!("/api/threads/{}/raw?path=../outside", thread.id))
                    .header(axum::http::header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("escape request"),
            )
            .await
            .expect("escape response");
        assert_eq!(escaped.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn raw_preview_rejects_stale_writes_with_conflict() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        tokio::fs::write(project.path().join("note.txt"), "current")
            .await
            .expect("file");
        let store = Store::open(data.path()).await.expect("store");
        let thread = Thread::new(
            "preview".into(),
            Some(project.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        store.state.lock().await.threads.push(thread.clone());
        let app = router(store, vec!["localhost".into()]).expect("API router");
        let response = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/api/threads/{}/raw?path=note.txt", thread.id))
                    .header(axum::http::header::HOST, "localhost")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({"content":"stale","expected_etag":"wrong"}).to_string()))
                    .expect("stale write"),
            )
            .await
            .expect("stale response");
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("conflict body");
        assert_eq!(
            serde_json::from_slice::<Value>(&body).expect("conflict JSON")["error"],
            "This file changed since you opened it. Reload to see the new version."
        );
        assert_eq!(
            tokio::fs::read_to_string(project.path().join("note.txt"))
                .await
                .expect("unchanged file"),
            "current"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn raw_preview_rejects_symlink_escapes() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let outside = tempfile::tempdir().expect("outside directory");
        tokio::fs::write(outside.path().join("secret.txt"), "outside")
            .await
            .expect("file");
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            project.path().join("escape.txt"),
        )
        .expect("symlink");
        let store = Store::open(data.path()).await.expect("store");
        let thread = Thread::new(
            "preview".into(),
            Some(project.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        store.state.lock().await.threads.push(thread.clone());
        let app = router(store, vec!["localhost".into()]).expect("API router");
        let response = app
            .oneshot(
                Request::builder()
                    .uri(format!("/api/threads/{}/raw?path=escape.txt", thread.id))
                    .header(axum::http::header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("symlink request"),
            )
            .await
            .expect("symlink response");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn raw_preview_put_writes_under_project_and_rejects_escape() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        tokio::fs::write(project.path().join("page.html"), "old")
            .await
            .expect("existing file");
        let store = Store::open(data.path()).await.expect("store");
        let thread = Thread::new(
            "preview".into(),
            Some(project.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        store.state.lock().await.threads.push(thread.clone());
        let app = router(store, vec!["localhost".into()]).expect("API router");
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/api/threads/{}/raw?path=page.html", thread.id))
                    .header(axum::http::header::HOST, "localhost")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "content": "<h1>saved</h1>",
                            "expected_etag": format!("{:x}", Sha256::digest(b"old"))
                        })
                        .to_string(),
                    ))
                    .expect("write request"),
            )
            .await
            .expect("write response");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            tokio::fs::read_to_string(project.path().join("page.html"))
                .await
                .expect("saved file"),
            "<h1>saved</h1>"
        );
        let escaped = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!(
                        "/api/threads/{}/raw?path=../outside.html",
                        thread.id
                    ))
                    .header(axum::http::header::HOST, "localhost")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"content":"outside","expected_etag":"stale"}"#,
                    ))
                    .expect("escape write request"),
            )
            .await
            .expect("escape write response");
        assert_eq!(escaped.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn project_url_finds_first_loopback_link_and_normalizes_wildcard_bind() {
        assert_eq!(
            first_project_url("listening at http://0.0.0.0:3000/ then http://localhost:4000"),
            Some("http://localhost:3000/".into()),
        );
        assert_eq!(
            first_project_url("ready https://[::1]:5173/"),
            Some("https://[::1]:5173/".into()),
        );
        assert_eq!(first_project_url("http://example.com:3000"), None);
        assert_eq!(first_project_url("no server URL"), None);
    }

    #[tokio::test]
    async fn fallback_usage_uses_the_provider_that_answered() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        store.state.lock().await.model_prices.insert(
            "backup".into(),
            BTreeMap::from([(
                "model".into(),
                ModelPrice { input_per_mtok: 10.0, output_per_mtok: 20.0,
                },
            )]),
        );
        let provider = Provider {
            id: "backup".into(),
            kind: ProviderKind::Openai,
            name: "Backup".into(),
            enabled: true,
            base_url: None,
            api_key: None,
            models: vec!["model".into()],
            prices: BTreeMap::new(),
            cli: None,
            pool: None,
            limits: None,
        };
        let usage = priced_usage(
            &AppState::test(store),
            &provider,
            "model",
            Some(Usage { input: 1_000, output: 500, cost: None, billed_input: None,
            }),
        )
        .await
        .expect("priced usage");
        assert_eq!(usage.cost, Some(0.02));
    }

    #[tokio::test]
    async fn tool_turn_cost_uses_the_saturating_sum_of_step_inputs() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        store.state.lock().await.model_prices.insert(
            "provider".into(),
            BTreeMap::from([(
                "model".into(),
                ModelPrice { input_per_mtok: 1.0, output_per_mtok: 0.0,
                },
            )]),
        );
        let provider = Provider {
            id: "provider".into(),
            kind: ProviderKind::Openai,
            name: "Provider".into(),
            enabled: true,
            base_url: None,
            api_key: None,
            models: vec!["model".into()],
            prices: BTreeMap::new(),
            cli: None,
            pool: None,
            limits: None,
        };
        let mut usage = None;
        record_step_usage(&mut usage, 100, 0);
        record_step_usage(&mut usage, 150, 0);

        let usage = priced_usage(&AppState::test(store), &provider, "model", usage)
            .await
            .expect("priced usage");
        assert_eq!(usage.input, 150);
        assert_eq!(usage.billed_input.map(std::num::NonZeroU64::get), Some(250));
        assert_eq!(usage.cost, Some(250e-6));
    }

    #[test]
    fn invalid_project_directory_rejects_cli_but_not_http_providers() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let missing = directory.path().join("missing");
        let missing = missing.to_string_lossy();

        assert!(matches!(
            validate_project_dir(ProviderKind::Cli, Some(&missing)),
            Err(Error::Invalid(message)) if message == format!("Project folder {missing} not found.")
        ));
        validate_project_dir(ProviderKind::Openai, Some(&missing))
            .expect("HTTP provider ignores project directory");
        validate_project_dir(
            ProviderKind::Cli,
            Some(directory.path().to_str().expect("path")),
        )
        .expect("existing directory");
    }

    #[test]
    fn read_file_output_is_limited_to_256_kb_with_marker() {
        let output = truncate_read_file("a".repeat(READ_FILE_MAX_BYTES + 32));
        assert_eq!(output.len(), READ_FILE_MAX_BYTES);
        assert!(output.ends_with(READ_FILE_TRUNCATION));
    }

    #[tokio::test]
    async fn thread_autonomy_is_read_from_the_store_for_each_tool_call() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        let mut thread = Thread::new("Thread".into(), None, Vec::new());
        thread.id = "thread".into();
        store.state.lock().await.threads.push(thread);
        let state = AppState {
            store: store.clone(),
            client: reqwest::Client::new(),
            team_client: reqwest::Client::new(),
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            ..AppState::test(store.clone())
        };

        assert_eq!(thread_autonomy(&state, "thread").await, Autonomy::Low);
        let mut stored = store.state.lock().await;
        stored.threads[0].autonomy = Autonomy::High;
        drop(stored);
        assert_eq!(thread_autonomy(&state, "thread").await, Autonomy::High);
    }

    #[tokio::test]
    async fn voice_settings_are_updated_with_patch() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        let app = router(store.clone(), Vec::new()).expect("router");
        let response = app
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/api/settings/voice")
                    .header("host", "localhost")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"provider_id":null,"model":"whisper-1"}"#))
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(response.status(), StatusCode::OK);
        let voice = store.state.lock().await.voice.clone();
        assert_eq!(voice.provider_id, None);
        assert_eq!(voice.model, "whisper-1");
    }

    #[tokio::test]
    async fn devin_settings_mask_and_preserve_or_clear_the_key() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        store.state.lock().await.devin = Some(DevinSettings {
            api_key: "private-devin-key".into(),
            org_id: "org-abc".into(),
            bot_id: "bot-abc".into(),
            session_id: "devin-xyz".into(),
        });
        let app = router(store.clone(), Vec::new()).expect("router");
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/settings/devin")
                    .header("host", "localhost")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let text = String::from_utf8(body.to_vec()).expect("UTF-8");
        assert!(!text.contains("private-devin-key"));
        let view: Value = serde_json::from_str(&text).expect("settings response");
        assert_eq!(view["org_id"], "org-abc");
        assert_eq!(view["bot_id"], "bot-abc");
        assert_eq!(view["session_id"], "devin-xyz");
        assert_eq!(view["has_key"], true);

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/settings/devin")
                    .header("host", "localhost")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"org_id":"org-abc","bot_id":"bot-abc","session_id":""}"#,
                    ))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            store
                .state
                .lock()
                .await
                .devin
                .as_ref()
                .map(|settings| settings.api_key.as_str()),
            Some("private-devin-key")
        );

        let response = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/settings/devin")
                    .header("host", "localhost")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"org_id":"org-abc","bot_id":"bot-abc","session_id":"","api_key":""}"#,
                    ))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            store
                .state
                .lock()
                .await
                .devin
                .as_ref()
                .is_some_and(|settings| settings.api_key.is_empty())
        );
    }

    #[tokio::test]
    async fn conversation_changed_response_has_a_distinct_code() {
        let response = ApiError(Error::ConversationChanged).into_response();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let value: Value = serde_json::from_slice(&body).expect("error response");
        assert_eq!(value["code"], "conversation_changed");
        assert_eq!(
            value["error"],
            "Capri's conversation changed — paste the new session ID in Settings > Devin."
        );
    }

    #[test]
    fn tool_arguments_redact_api_keys_and_fall_back_to_a_string() {
        assert_eq!(
            redact_tool_args(&json!({"content":"secret value"}), Some("secret")),
            json!({"content":"[redacted] value"})
        );
        assert!(
            redact_tool_args(&json!({"a":1,"b":2}), Some(","))
                .as_str()
                .expect("string fallback")
                .contains("[redacted]")
        );
    }

    #[tokio::test]
    async fn thread_project_directories_are_trimmed_and_blank_values_clear_them() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        let app = router(store.clone(), Vec::new()).expect("router");

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/threads")
                    .header(header::HOST, "localhost:5173")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"project_dir":"  /workspace  ","route":[]}"#))
                    .expect("create request"),
            )
            .await
            .expect("create response");
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("create response body");
        let created: Thread = serde_json::from_slice(&body).expect("created thread");
        assert_eq!(created.project_dir.as_deref(), Some("/workspace"));

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri(format!("/api/threads/{}", created.id))
                    .header(header::HOST, "localhost:5173")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"project_dir":""}"#))
                    .expect("patch request"),
            )
            .await
            .expect("patch response");
        assert_eq!(response.status(), StatusCode::OK);

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/threads")
                    .header(header::HOST, "localhost:5173")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"project_dir":" \t ","route":[]}"#))
                    .expect("blank create request"),
            )
            .await
            .expect("blank create response");
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("blank create response body");
        let blank_created: Thread = serde_json::from_slice(&body).expect("blank thread");
        assert_eq!(blank_created.project_dir, None);

        let stored = store.state.lock().await;
        let patched = stored
            .threads
            .iter()
            .find(|thread| thread.id == created.id)
            .expect("patched thread");
        assert_eq!(patched.project_dir, None);
    }

    #[test]
    fn running_guard_releases_thread_reservation() {
        let running = Arc::new(Mutex::new(HashMap::from([(
            "thread".to_owned(),
            CancellationToken::new(),
        )])));
        drop(RunningGuard {
            running: Arc::clone(&running),
            thread_id: "thread".into(),
        });
        assert!(!lock_running(&running).contains_key("thread"));
    }

    #[tokio::test]
    async fn busy_thread_conflicts_without_saving_the_user_message() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        let mut thread = Thread::new("Thread".into(), None, Vec::new());
        thread.id = "thread".into();
        {
            let mut stored = store.state.lock().await;
            stored.threads.push(thread);
            store.save(&stored).await.expect("save thread");
        }
        let running = Arc::new(Mutex::new(HashMap::from([(
            "thread".to_owned(),
            CancellationToken::new(),
        )])));
        let app = Router::new()
            .route("/api/threads/{id}/messages", post(post_message))
            .with_state(AppState {
                store: store.clone(),
                client: reqwest::Client::new(),
                team_client: reqwest::Client::new(),
                team_locks: new_team_thread_locks(),
                running,
                approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
                cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                ..AppState::test(store.clone())
            });
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/threads/thread/messages")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"content":"hello"}"#))
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body");
        let error: Value = serde_json::from_slice(&body).expect("error JSON");
        assert_eq!(error["error"], "This thread is already running.");
        let stored = store.state.lock().await;
        assert_eq!(stored.threads[0].messages.len(), 0);
    }

    #[tokio::test]
    async fn host_guard_rejects_external_hosts_and_allows_loopback_and_configured_hosts() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        let app = router(store, vec!["capri.example".into()]).expect("router");

        assert_eq!(
            request_health(app.clone(), Some("evil.example")).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request_health(app.clone(), Some("127.0.0.1:8787")).await,
            StatusCode::OK
        );
        assert_eq!(
            request_health(app.clone(), Some("[::1]:8787")).await,
            StatusCode::OK
        );
        assert_eq!(
            request_health(app.clone(), Some("capri.example:5173")).await,
            StatusCode::OK
        );
        assert_eq!(
            request_health(app.clone(), None).await,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn built_in_file_tools_reject_project_path_escapes() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project)
            .await
            .expect("project directory");
        tokio::fs::write(directory.path().join("secret.txt"), "secret")
            .await
            .expect("outside file");
        let state = AppState::test(Store::open(directory.path()).await.expect("store"));
        let thread = crate::store::Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            Vec::new(),
        );
        let cancellation = CancellationToken::new();
        let result = run_builtin(
            BuiltinTool::ReadFile,
            &serde_json::json!({"path":"../secret.txt"}),
            project.to_str().expect("project path"),
            &state,
            &thread,
            &cancellation,
        )
        .await;
        assert!(!result.ok);
        assert_eq!(
            result.output,
            "Invalid request: Tool path escapes the project."
        );
    }

    #[tokio::test]
    async fn mcp_stdio_server_lists_tools_and_calls_one() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        let server = McpServer {
            id: "fixture".into(),
            name: "Fixture".into(),
            enabled: true,
            transport: McpTransport::Stdio {
                #[cfg(windows)]
                command: "python".into(),
                #[cfg(not(windows))]
                command: "python3".into(),
                args: vec![format!(
                    "{}/tests/fixtures/mcp_echo.py",
                    env!("CARGO_MANIFEST_DIR")
                )],
                env: Default::default(),
            },
        };
        store.state.lock().await.mcp_servers.push(server.clone());
        let app = Router::new()
            .route("/api/mcp/{id}/tools", post(list_mcp_tools))
            .with_state(AppState {
                store: store.clone(),
                client: reqwest::Client::new(),
                team_client: reqwest::Client::new(),
                team_locks: new_team_thread_locks(),
                running: Arc::new(Mutex::new(HashMap::new())),
                approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
                cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                ..AppState::test(store.clone())
            });
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/mcp/fixture/tools")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body");
        let tools: Value = serde_json::from_slice(&body).expect("tools JSON");
        assert_eq!(tools.as_array().map_or(0, |tools| tools.len()), 2);
        assert_eq!(tools[0]["name"], "echo");
        assert_eq!(tools[1]["name"], "echo_again");

        let connection = mcp::connect(&server).await.expect("MCP connection");
        let result = mcp::call_tool(
            &connection,
            "echo",
            &serde_json::json!({"text":"hello from MCP"}),
        )
        .await
        .expect("MCP tool call");
        assert!(result.ok);
        assert_eq!(result.output, "hello from MCP");
    }

    async fn request_health(app: Router, host: Option<&str>) -> StatusCode {
        let mut request = Request::builder().uri("/api/health");
        if let Some(host) = host {
            request = request.header(header::HOST, host);
        }
        app.oneshot(request.body(Body::empty()).expect("request"))
            .await
            .expect("response")
            .status()
    }

    #[tokio::test]
    async fn agent_loop_runs_list_dir_and_saves_tool_run() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project)
            .await
            .expect("project directory");
        tokio::fs::write(project.join("sample.txt"), "sample")
            .await
            .expect("sample file");
        let store = Store::open(&directory.path().join("data"))
            .await
            .expect("store");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let fake = Router::new().route(
            "/v1/chat/completions",
            post(|Json(body): Json<Value>| async move {
                let has_blank_message = body["messages"].as_array().is_some_and(|messages| {
                    messages.iter().any(|message| {
                        message["content"]
                            .as_str()
                            .is_some_and(|content| content.trim().is_empty())
                    })
                });
                if has_blank_message {
                    return Response::builder()
                        .status(StatusCode::INTERNAL_SERVER_ERROR)
                        .body(Body::empty())
                        .expect("fake response");
                }
                let has_tool_result = body["messages"]
                    .as_array()
                    .is_some_and(|messages| messages.iter().any(|message| message["role"] == "tool"));
                let stream = if has_tool_result {
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Found sample.txt\"}}]}\n\ndata: [DONE]\n\n"
                } else {
                    "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call-1\",\"type\":\"function\",\"function\":{\"name\":\"list_dir\",\"arguments\":\"{\\\"path\\\":\\\".\\\"}\"}}]}}]}\n\ndata: [DONE]\n\n"
                };
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(Body::from(stream))
                    .expect("fake response")
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
        );
        thread.id = "thread".into();
        thread.messages.push(StoredMessage {
            id: "blank".into(),
            role: "assistant".into(),
            content: " \n\t".into(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        });
        thread.messages.push(StoredMessage {
            id: "user".into(),
            role: "user".into(),
            content: "List project files".into(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        });
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "mock".into(),
                kind: ProviderKind::Openai,
                name: "Mock".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["m".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.threads.push(thread.clone());
            store.save(&stored).await.expect("save fixture");
        }
        let (sender, _receiver) = mpsc::unbounded_channel();
        run_route(
            AppState {
                store: store.clone(),
                client: reqwest::Client::new(),
                team_client: reqwest::Client::new(),
                team_locks: new_team_thread_locks(),
                running: Arc::new(Mutex::new(HashMap::new())),
                approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
                cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                ..AppState::test(store.clone())
            },
            thread,
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
            sender,
            CancellationToken::new(),
        )
        .await;
        let stored = store.state.lock().await;
        let saved = stored
            .threads
            .iter()
            .find(|thread| thread.id == "thread")
            .expect("saved thread");
        let assistant = saved.messages.last().expect("assistant message");
        assert_eq!(assistant.content, "Found sample.txt");
        assert_eq!(assistant.tools.len(), 1);
        assert_eq!(assistant.tools[0].name, "list_dir");
        assert!(assistant.tools[0].ok);
        assert!(assistant.tools[0].output.contains("sample.txt"));
        server.abort();
    }

    #[tokio::test]
    async fn denied_tool_approval_is_returned_to_the_model_and_the_turn_continues() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project)
            .await
            .expect("project directory");
        let store = Store::open(&directory.path().join("data"))
            .await
            .expect("store");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let requests = Arc::new(AtomicUsize::new(0));
        let saw_denial = Arc::new(AtomicBool::new(false));
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let requests = Arc::clone(&requests);
                let saw_denial = Arc::clone(&saw_denial);
                move |Json(body): Json<Value>| {
                    let request = requests.fetch_add(1, Ordering::SeqCst);
                    let saw_denial = Arc::clone(&saw_denial);
                    async move {
                        let stream = if request == 0 {
                            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call-deny","type":"function","function":{"name":"run_command","arguments":"{\"command\":\"touch denied.txt\"}"}}]}}]}

data: [DONE]

"#
                        } else {
                            let denied = body["messages"].as_array().is_some_and(|messages| {
                                messages.iter().any(|message| {
                                    message["role"] == "tool"
                                        && message["content"] == "The user declined this tool call."
                                })
                            });
                            saw_denial.store(denied, Ordering::SeqCst);
                            "data: {\"choices\":[{\"delta\":{\"content\":\"I will not run that command.\"}}]}\n\ndata: [DONE]\n\n"
                        };
                        Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from(stream))
                            .expect("fake response")
                    }
                }
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let route = vec![RouteEntry {
            provider_id: "mock".into(),
            model: "m".into(),
        }];
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            route.clone(),
        );
        thread.id = "thread".into();
        thread.messages.push(StoredMessage {
            id: "user".into(),
            role: "user".into(),
            content: "Do not run commands".into(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        });
        let approvals = Arc::new(tokio::sync::Mutex::new(HashMap::new()));
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "mock".into(),
                kind: ProviderKind::Openai,
                name: "Mock".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["m".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.threads.push(thread.clone());
            store.save(&stored).await.expect("save fixture");
        }
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(run_route(
            AppState {
                store: store.clone(),
                client: reqwest::Client::new(),
                team_client: reqwest::Client::new(),
                team_locks: new_team_thread_locks(),
                running: Arc::new(Mutex::new(HashMap::new())),
                approvals: Arc::clone(&approvals),
                session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
                cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                ..AppState::test(store.clone())
            },
            thread,
            route,
            sender,
            CancellationToken::new(),
        ));
        let mut events = Vec::new();
        while let Some(line) =
            tokio::time::timeout(std::time::Duration::from_secs(10), receiver.recv())
                .await
                .expect("event timeout")
        {
            let event: Value =
                serde_json::from_str(line.trim_start_matches("data: ").trim()).expect("event");
            if event["type"] == "approval" {
                let id = event["id"].as_str().expect("approval id");
                approvals
                    .lock()
                    .await
                    .remove(&("thread".into(), id.into()))
                    .expect("pending approval")
                    .send(false)
                    .expect("deny approval");
            }
            events.push(event);
        }
        task.await.expect("agent route");
        assert_eq!(requests.load(Ordering::SeqCst), 2);
        assert!(saw_denial.load(Ordering::SeqCst));
        assert!(events.iter().any(|event| {
            event["type"] == "tool_result"
                && event["ok"] == false
                && event["output"] == "The user declined this tool call."
        }));
        let stored = store.state.lock().await;
        let assistant = stored.threads[0].messages.last().expect("assistant answer");
        assert_eq!(assistant.content, "I will not run that command.");
        assert!(!assistant.tools[0].ok);
        assert!(!project.join("denied.txt").exists());
        server.abort();
    }

    #[tokio::test]
    async fn retries_first_tool_request_without_tools_after_a_client_error() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project)
            .await
            .expect("project directory");
        let store = Store::open(&directory.path().join("data"))
            .await
            .expect("store");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let request_count = Arc::new(AtomicUsize::new(0));
        let retried_without_tools = Arc::new(AtomicBool::new(false));
        let fake = Router::new().route(
            "/v1/chat/completions",
            {
                let request_count = Arc::clone(&request_count);
                let retried_without_tools = Arc::clone(&retried_without_tools);
                post(move |Json(body): Json<Value>| {
                    let request_count = Arc::clone(&request_count);
                    let retried_without_tools = Arc::clone(&retried_without_tools);
                    async move {
                        let first = request_count.fetch_add(1, Ordering::SeqCst) == 0;
                        let has_tools = body["tools"].as_array().is_some_and(|tools| !tools.is_empty());
                        if first && has_tools {
                            return Response::builder()
                                .status(StatusCode::BAD_REQUEST)
                                .body(Body::from(r#"{"error":{"message":"tools unsupported"}}"#))
                                .expect("fake error response");
                        }
                        retried_without_tools.store(body.get("tools").is_none(), Ordering::SeqCst);
                        Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from(
                                "data: {\"choices\":[{\"delta\":{\"content\":\"Retried response.\"}}]}\n\ndata: [DONE]\n\n",
                            ))
                            .expect("fake response")
                    }
                })
            },
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
        );
        thread.id = "thread".into();
        thread.messages.push(StoredMessage {
            id: "user".into(),
            role: "user".into(),
            content: "Say hello".into(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        });
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "mock".into(),
                kind: ProviderKind::Openai,
                name: "Mock".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["m".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.threads.push(thread.clone());
            store.save(&stored).await.expect("save fixture");
        }
        let (sender, _receiver) = mpsc::unbounded_channel();
        run_route(
            AppState {
                store: store.clone(),
                client: reqwest::Client::new(),
                team_client: reqwest::Client::new(),
                team_locks: new_team_thread_locks(),
                running: Arc::new(Mutex::new(HashMap::new())),
                approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
                cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
                ..AppState::test(store.clone())
            },
            thread,
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
            sender,
            CancellationToken::new(),
        )
        .await;

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert!(retried_without_tools.load(Ordering::SeqCst));
        let stored = store.state.lock().await;
        let assistant = stored.threads[0]
            .messages
            .last()
            .expect("assistant message");
        assert_eq!(assistant.content, "Retried response.");
        assert!(
            assistant
                .notes
                .iter()
                .any(|note| note == "Provider rejected tool definitions; retried without tools.")
        );
        server.abort();
    }

    #[tokio::test]
    async fn thread_route_falls_back_and_streams_openai_deltas() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let fake = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(Body::from(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata: [DONE]\n\n",
                    ))
                    .expect("fake response")
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });

        let mut thread = Thread::new(
            String::new(),
            None,
            vec![
                RouteEntry {
                    provider_id: "unreachable".into(),
                    model: "m".into(),
                },
                RouteEntry {
                    provider_id: "working".into(),
                    model: "m".into(),
                },
            ],
        );
        thread.id = "thread".into();
        let mut state = store.state.lock().await;
        state.providers.push(Provider {
            id: "unreachable".into(),
            kind: ProviderKind::Openai,
            name: "Offline box".into(),
            enabled: true,
            base_url: Some("http://127.0.0.1:9/v1".into()),
            api_key: None,
            models: vec!["m".into()],
            prices: Default::default(),
            cli: None,
            pool: None,
            limits: None,
        });
        state.providers.push(Provider {
            id: "working".into(),
            kind: ProviderKind::Openai,
            name: "Working".into(),
            enabled: true,
            base_url: Some(format!("http://{address}/v1")),
            api_key: None,
            models: vec!["m".into()],
            prices: Default::default(),
            cli: None,
            pool: None,
            limits: None,
        });
        state.threads.push(thread.clone());
        store.save(&state).await.expect("save fixture");
        drop(state);

        let app = router(store.clone(), Vec::new()).expect("router");
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/threads/thread/messages")
                    .header(header::HOST, "localhost")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"content":"hello"}"#))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body");
        let events: Vec<Value> = String::from_utf8(body.to_vec())
            .expect("UTF-8 SSE")
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .map(|event| serde_json::from_str(event).expect("event JSON"))
            .collect();
        let types: Vec<_> = events
            .iter()
            .filter_map(|event| event["type"].as_str())
            .collect();
        assert_eq!(
            types,
            [
                "run_state",
                "user",
                "attempt",
                "fallback",
                "attempt",
                "delta",
                "done",
                "run_state"
            ]
        );
        assert_eq!(events[5]["text"], "hello");
        assert_eq!(events[3]["error"], "Could not connect to 127.0.0.1.");
        assert_eq!(
            events[6]["message"]["notes"][0],
            "Offline box: Could not connect to 127.0.0.1."
        );
        let stored = store.state.lock().await;
        let saved_thread = stored
            .threads
            .iter()
            .find(|saved| saved.id == thread.id)
            .expect("saved thread");
        assert_eq!(saved_thread.title, "hello");
        assert_eq!(saved_thread.messages.len(), 2);
        assert_eq!(saved_thread.messages[1].content, "hello");
        assert_eq!(saved_thread.messages[1].notes.len(), 1);
        assert_eq!(
            saved_thread.messages[1].notes[0],
            "Offline box: Could not connect to 127.0.0.1."
        );
        server.abort();
    }

    struct MockOpenAi {
        address: std::net::SocketAddr,
        requests: Arc<tokio::sync::Mutex<Vec<Value>>>,
        server: tokio::task::JoinHandle<()>,
    }

    async fn mock_openai(body: &'static str) -> MockOpenAi {
        let requests = Arc::new(tokio::sync::Mutex::new(Vec::new()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let requests = Arc::clone(&requests);
                move |Json(request): Json<Value>| {
                    let requests = Arc::clone(&requests);
                    async move {
                        requests.lock().await.push(request);
                        Response::builder()
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from(body))
                            .unwrap_or_else(|_| Response::new(Body::empty()))
                    }
                }
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        MockOpenAi {
            address,
            requests,
            server,
        }
    }

    async fn store_with_thread(
        data_dir: &Path,
        address: std::net::SocketAddr,
        thread: Thread,
    ) -> Store {
        let store = Store::open(data_dir).await.expect("store");
        let mut stored = store.state.lock().await;
        stored.providers.push(Provider {
            id: "mock".into(),
            kind: ProviderKind::Openai,
            name: "Mock".into(),
            enabled: true,
            base_url: Some(format!("http://{address}/v1")),
            api_key: None,
            models: vec!["m".into()],
            prices: Default::default(),
            cli: None,
            pool: None,
            limits: None,
        });
        stored.threads.push(thread);
        store.save(&stored).await.expect("save fixture");
        drop(stored);
        store
    }

    fn stored_message(id: &str, role: &str, content: &str) -> StoredMessage {
        StoredMessage {
            id: id.into(),
            role: role.into(),
            content: content.into(),
            auto: false,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now_ms(),
        }
    }

    #[test]
    fn team_urls_allow_https_loopback_and_tailscale_only() {
        assert!(validate_team_server_url("https://team.example/path").is_ok());
        assert!(validate_team_server_url("http://127.0.0.1:8790").is_ok());
        assert!(validate_team_server_url("http://[::1]:8790").is_ok());
        assert!(validate_team_server_url("http://100.64.0.1:8790").is_ok());
        assert!(validate_team_server_url("http://192.168.1.10:8790").is_err());
        assert!(validate_team_server_url("https://user:pass@team.example").is_err());
    }

    #[tokio::test]
    async fn team_settings_never_return_the_token_and_empty_updates_preserve_it() {
        let directory = tempfile::tempdir().expect("team settings data");
        let store = Store::open(directory.path()).await.expect("store");
        let app = router(store, Vec::new()).expect("router");
        let saved = api_request(
            app.clone(),
            "PUT",
            "/api/team/settings",
            Some(json!({
                "server_url":"https://team.example",
                "token":"team-secret-token",
                "display_name":"Jaden"
            })),
        )
        .await;
        let saved: Value =
            serde_json::from_str(&response_text(saved).await).expect("saved settings");
        assert_eq!(saved["has_token"], true);
        assert!(saved.get("token").is_none());

        let updated = api_request(
            app.clone(),
            "PUT",
            "/api/team/settings",
            Some(json!({
                "server_url":"https://team.example",
                "token":"",
                "display_name":"Jaden K."
            })),
        )
        .await;
        assert_eq!(updated.status(), StatusCode::OK);
        let settings = api_request(app, "GET", "/api/team/settings", None).await;
        let settings: Value =
            serde_json::from_str(&response_text(settings).await).expect("settings");
        assert_eq!(settings["display_name"], "Jaden K.");
        assert_eq!(settings["has_token"], true);
        assert!(settings.get("token").is_none());
    }

    #[test]
    fn team_transcript_payload_excludes_private_message_fields_and_paths() {
        let mut thread = Thread::new(
            "Review".into(),
            Some("/private/project".into()),
            vec![RouteEntry {
                provider_id: "private-provider".into(),
                model: "model-name".into(),
            }],
        );
        thread.messages.push(StoredMessage {
            id: "assistant-1".into(),
            role: "assistant".into(),
            content: "Answer".into(),
            auto: false,
            provider_id: Some("private-provider-id".into()),
            provider_name: Some("private provider".into()),
            model: Some("model-name".into()),
            duration_ms: Some(10),
            notes: vec!["private note".into()],
            tools: vec![crate::store::ToolRun {
                id: "tool".into(),
                name: "read_file".into(),
                args: json!({"path":"/private/project/file"}),
                ok: true,
                output: "private output".into(),
            }],
            usage: Some(crate::store::Usage {
                input: 1,
                output: 2,
                ..Default::default()
            }),
            attachments: vec!["/private/attachment".into()],
            images: vec![Image {
                media_type: "image/png".into(),
                data: "private image data".into(),
            }],
            changes: vec![crate::store::FileChange {
                path: "/private/project/file".into(),
                before: None,
                after: "private diff".into(),
            }],
            kind: None,
            created_at: 10,
        });
        let settings = TeamSettings {
            server_url: "https://team.example".into(),
            token: "private-token".into(),
            display_name: "Jaden".into(),
        };
        let payload = team_thread_payload(&thread, &settings);
        let message = payload["messages"][0].as_object().expect("message payload");
        let mut keys = message.keys().map(String::as_str).collect::<Vec<_>>();
        keys.sort_unstable();
        assert_eq!(keys, ["author", "content", "created_at", "id", "role"]);
        let serialized = payload.to_string();
        for private in [
            "/private/project",
            "private-provider-id",
            "private note",
            "private output",
            "private image data",
            "private diff",
            "private-token",
        ] {
            assert!(!serialized.contains(private));
        }
        assert_eq!(payload["messages"][0]["author"], "model-name");
    }

    #[test]
    fn team_payload_is_bounded_and_keeps_the_newest_messages() {
        let mut thread = Thread::new("Review".into(), None, Vec::new());
        let large_content = "é".repeat(40_000);
        let normal_content = "x".repeat(2_000);
        for index in 0..2_200 {
            thread.messages.push(stored_message(
                &format!("message-{index}"),
                "user",
                if index == 2_199 {
                    &large_content
                } else {
                    &normal_content
                },
            ));
            thread.messages.last_mut().expect("message").created_at = index;
        }
        let settings = TeamSettings {
            server_url: "https://team.example".into(),
            token: "token".into(),
            display_name: "Jaden".into(),
        };
        let payload = team_thread_payload(&thread, &settings);
        let serialized = payload.to_string();
        let messages = payload["messages"].as_array().expect("messages");
        assert!(serialized.len() <= TEAM_PAYLOAD_MAX_BYTES);
        assert!(messages.len() <= TEAM_MESSAGE_LIMIT);
        assert_eq!(messages.last().expect("newest")["id"], "message-2199");
        assert!(messages.last().expect("newest")["content"]
            .as_str()
            .expect("content")
            .ends_with(TEAM_MESSAGE_TRUNCATION));
        assert!(messages.iter().all(|message| {
            message["content"].as_str().expect("content").len() < 64 * 1024
        }));
    }

    #[derive(Clone)]
    struct FakeTeamServer {
        token: String,
        threads: Arc<tokio::sync::Mutex<HashSet<String>>>,
        fail_delete: Arc<AtomicBool>,
    }

    fn fake_team_authorized(state: &FakeTeamServer, headers: &axum::http::HeaderMap) -> bool {
        let expected = format!("Bearer {}", state.token);
        headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            == Some(expected.as_str())
    }

    async fn fake_team_list(
        State(state): State<FakeTeamServer>,
        headers: axum::http::HeaderMap,
    ) -> Response {
        if !fake_team_authorized(&state, &headers) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!({"threads":[]})).into_response()
    }

    async fn fake_team_put(
        State(state): State<FakeTeamServer>,
        PathParam(id): PathParam<String>,
        headers: axum::http::HeaderMap,
        Json(_payload): Json<Value>,
    ) -> Response {
        if !fake_team_authorized(&state, &headers) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        state.threads.lock().await.insert(id);
        Json(json!({"ok":true})).into_response()
    }

    async fn fake_team_delete(
        State(state): State<FakeTeamServer>,
        PathParam(id): PathParam<String>,
        headers: axum::http::HeaderMap,
    ) -> StatusCode {
        if !fake_team_authorized(&state, &headers) {
            return StatusCode::UNAUTHORIZED;
        }
        if state.fail_delete.load(Ordering::SeqCst) {
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
        if state.threads.lock().await.remove(&id) {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::NOT_FOUND
        }
    }

    async fn fake_team_server(
        token: &str,
        threads: &[&str],
        fail_delete: bool,
    ) -> (String, FakeTeamServer) {
        let state = FakeTeamServer {
            token: token.to_owned(),
            threads: Arc::new(tokio::sync::Mutex::new(
                threads.iter().map(|id| (*id).to_owned()).collect(),
            )),
            fail_delete: Arc::new(AtomicBool::new(fail_delete)),
        };
        let app = Router::new()
            .route("/v1/threads", get(fake_team_list))
            .route(
                "/v1/threads/{id}",
                axum::routing::put(fake_team_put).delete(fake_team_delete),
            )
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("team listener");
        let address = listener.local_addr().expect("team address");
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("team server");
        });
        (format!("http://{address}"), state)
    }

    #[tokio::test]
    async fn team_settings_require_a_new_token_and_clear_sharing_on_server_change() {
        let directory = tempfile::tempdir().expect("team settings data");
        let store = Store::open(directory.path()).await.expect("store");
        {
            let mut stored = store.state.lock().await;
            stored.team = Some(TeamSettings {
                server_url: "https://old.example".into(),
                token: "old-token".into(),
                display_name: "Jaden".into(),
            });
            let mut thread = Thread::new("Review".into(), None, Vec::new());
            thread.id = "thread".into();
            thread.shared = true;
            stored.threads.push(thread);
            store.save(&stored).await.expect("save fixture");
        }
        let app = router(store.clone(), Vec::new()).expect("router");
        let before = api_request(app.clone(), "GET", "/api/team/settings", None).await;
        let before: Value =
            serde_json::from_str(&response_text(before).await).expect("settings before update");
        assert_eq!(before["shared_count"], 1);

        let missing_token = api_request(
            app.clone(),
            "PUT",
            "/api/team/settings",
            Some(json!({
                "server_url":"https://new.example/",
                "token":"",
                "display_name":"Jaden"
            })),
        )
        .await;
        assert_eq!(missing_token.status(), StatusCode::BAD_REQUEST);
        let body: Value = serde_json::from_str(&response_text(missing_token).await).expect("error");
        assert_eq!(body["error"], "Enter the token for the new server");

        let saved = api_request(
            app,
            "PUT",
            "/api/team/settings",
            Some(json!({
                "server_url":"https://new.example",
                "token":"new-token",
                "display_name":"Jaden"
            })),
        )
        .await;
        assert_eq!(saved.status(), StatusCode::OK);
        let saved: Value =
            serde_json::from_str(&response_text(saved).await).expect("saved settings");
        assert_eq!(saved["unshared"], 1);
        assert_eq!(saved["shared_count"], 0);
        let stored = store.state.lock().await;
        assert_eq!(stored.team.as_ref().unwrap().server_url, "https://new.example");
        assert!(!stored.threads[0].shared);
    }

    #[tokio::test]
    async fn team_test_uses_form_values_and_only_reuses_a_token_for_the_saved_url() {
        let (old_url, _) = fake_team_server("old-token", &[], false).await;
        let (new_url, _) = fake_team_server("new-token", &[], false).await;
        let directory = tempfile::tempdir().expect("team test data");
        let store = Store::open(directory.path()).await.expect("store");
        store.state.lock().await.team = Some(TeamSettings {
            server_url: old_url.clone(),
            token: "old-token".into(),
            display_name: "Jaden".into(),
        });
        let app = router(store, Vec::new()).expect("router");

        let form = api_request(
            app.clone(),
            "POST",
            "/api/team/test",
            Some(json!({"server_url":new_url,"token":"new-token"})),
        )
        .await;
        assert_eq!(form.status(), StatusCode::OK);
        let same_saved_url = api_request(
            app.clone(),
            "POST",
            "/api/team/test",
            Some(json!({"server_url":format!("{old_url}/"),"token":""})),
        )
        .await;
        assert_eq!(same_saved_url.status(), StatusCode::OK);
        let changed_without_token = api_request(
            app.clone(),
            "POST",
            "/api/team/test",
            Some(json!({"server_url":new_url,"token":""})),
        )
        .await;
        assert_eq!(changed_without_token.status(), StatusCode::BAD_REQUEST);
        let saved_settings = api_request(app, "POST", "/api/team/test", None).await;
        assert_eq!(saved_settings.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn queued_push_after_unshare_does_not_recreate_the_remote_thread() {
        let (server_url, remote) = fake_team_server("team-token", &["thread"], false).await;
        let directory = tempfile::tempdir().expect("team data");
        let store = Store::open(directory.path()).await.expect("store");
        {
            let mut stored = store.state.lock().await;
            stored.team = Some(TeamSettings {
                server_url,
                token: "team-token".into(),
                display_name: "Jaden".into(),
            });
            let mut thread = Thread::new("Review".into(), None, Vec::new());
            thread.id = "thread".into();
            thread.shared = true;
            stored.threads.push(thread);
            store.save(&stored).await.expect("save fixture");
        }
        let state = AppState::test(store.clone());
        let app = router_with_state(state.clone(), Vec::new()).expect("router");
        let lock = team_thread_lock(&state, "thread").await;
        let guard = lock.lock().await;
        let mut unshare = tokio::spawn(async move {
            api_request(app, "PUT", "/api/threads/thread/share", Some(json!({"shared":false})),
            )
                .await
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut unshare)
                .await
                .is_err()
        );
        let push_state = state.clone();
        let mut push = tokio::spawn(async move {
            push_shared_team_thread(&push_state, "thread").await
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut push)
                .await
                .is_err()
        );
        drop(guard);
        let response = tokio::time::timeout(Duration::from_secs(2), unshare)
            .await
            .expect("unshare timeout")
            .expect("unshare task");
        assert_eq!(response.status(), StatusCode::OK);
        let missing_remote = api_request(
            router_with_state(state.clone(), Vec::new()).expect("router"),
            "PUT",
            "/api/threads/thread/share",
            Some(json!({"shared":false})),
        )
        .await;
        assert_eq!(missing_remote.status(), StatusCode::OK);
        tokio::time::timeout(Duration::from_secs(2), push)
            .await
            .expect("push timeout")
            .expect("push task")
            .expect("push");
        assert!(!remote.threads.lock().await.contains("thread"));
        assert!(!store.state.lock().await.threads[0].shared);
    }

    #[tokio::test]
    async fn failed_team_delete_keeps_the_local_thread_shared() {
        let (server_url, _) = fake_team_server("team-token", &["thread"], true).await;
        let directory = tempfile::tempdir().expect("team data");
        let store = Store::open(directory.path()).await.expect("store");
        {
            let mut stored = store.state.lock().await;
            stored.team = Some(TeamSettings {
                server_url,
                token: "team-token".into(),
                display_name: "Jaden".into(),
            });
            let mut thread = Thread::new("Review".into(), None, Vec::new());
            thread.id = "thread".into();
            thread.shared = true;
            stored.threads.push(thread);
            store.save(&stored).await.expect("save fixture");
        }
        let app = router(store.clone(), Vec::new()).expect("router");
        let response = api_request(
            app,
            "PUT",
            "/api/threads/thread/share",
            Some(json!({"shared":false})),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert!(store.state.lock().await.threads[0].shared);
    }

    async fn api_request(app: Router, method: &str, uri: &str, body: Option<Value>) -> Response {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost");
        let body = match body {
            Some(body) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(serde_json::to_vec(&body).expect("request JSON"))
            }
            None => Body::empty(),
        };
        app.oneshot(request.body(body).expect("request"))
            .await
            .expect("response")
    }

    async fn response_text(response: Response) -> String {
        String::from_utf8(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("response body")
                .to_vec(),
        )
        .expect("UTF-8 response")
    }

    #[tokio::test]
    async fn replace_from_truncates_at_the_selected_message_before_appending() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let mut thread = Thread::new(String::new(), None, Vec::new());
        thread.id = "thread".into();
        thread.messages = vec![
            stored_message("first", "user", "keep"),
            stored_message("replace", "assistant", "discard"),
            stored_message("later", "user", "discard too"),
        ];
        let store = Store::open(directory.path()).await.expect("store");
        store.state.lock().await.threads.push(thread);
        let app = router(store.clone(), Vec::new()).expect("router");

        let response = api_request(
            app,
            "POST",
            "/api/threads/thread/messages",
            Some(json!({"content":"replacement","replace_from":"replace"})),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let _ = response_text(response).await;
        let stored = store.state.lock().await;
        let messages = &stored.threads[0].messages;
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].content, "keep");
        assert_eq!(messages[1].content, "replacement");
    }

    #[tokio::test]
    async fn plan_mode_offers_only_read_only_project_tools() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project)
            .await
            .expect("project directory");
        let fake = mock_openai(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Plan\"}}]}\n\ndata: [DONE]\n\n",
        )
        .await;
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
        );
        thread.id = "thread".into();
        let store = store_with_thread(directory.path(), fake.address, thread).await;
        let app = router(store, Vec::new()).expect("router");
        let patch = api_request(
            app.clone(),
            "PATCH",
            "/api/threads/thread",
            Some(json!({"mode":"plan"})),
        )
        .await;
        assert_eq!(patch.status(), StatusCode::OK);
        let response = api_request(
            app,
            "POST",
            "/api/threads/thread/messages",
            Some(json!({"content":"Make a plan"})),
        )
        .await;
        let _ = response_text(response).await;
        let requests = fake.requests.lock().await;
        let names: Vec<_> = requests[0]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .filter_map(|tool| tool.pointer("/function/name").and_then(Value::as_str))
            .collect();
        assert_eq!(
            names,
            [
                "ask_user",
                "load_skill",
                "update_todos",
                "read_file",
                "list_dir"
            ]
        );
        fake.server.abort();
    }

    #[tokio::test]
    async fn agent_prompt_includes_project_instructions() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project)
            .await
            .expect("project directory");
        tokio::fs::write(project.join("AGENTS.md"), "Use the existing patterns.")
            .await
            .expect("project instructions");
        let fake = mock_openai(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Done\"}}]}\n\ndata: [DONE]\n\n",
        )
        .await;
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
        );
        thread.id = "thread".into();
        let store = store_with_thread(directory.path(), fake.address, thread).await;
        let app = router(store, Vec::new()).expect("router");
        let created = api_request(
            app.clone(),
            "POST",
            "/api/agents",
            Some(json!({"name":"Guide","system_prompt":"Follow repo rules."})),
        )
        .await;
        assert_eq!(created.status(), StatusCode::CREATED);
        let agent: Value = serde_json::from_str(&response_text(created).await).expect("agent");
        let patched = api_request(
            app.clone(),
            "PATCH",
            "/api/threads/thread",
            Some(json!({"agent_id":agent["id"]})),
        )
        .await;
        assert_eq!(patched.status(), StatusCode::OK);
        let response = api_request(
            app,
            "POST",
            "/api/threads/thread/messages",
            Some(json!({"content":"Check this project"})),
        )
        .await;
        let _ = response_text(response).await;
        let requests = fake.requests.lock().await;
        let system = requests[0]["messages"][0]["content"]
            .as_str()
            .expect("system prompt");
        assert!(system.contains("Follow repo rules."));
        assert!(
            system.contains("Project instructions from AGENTS.md:\nUse the existing patterns.")
        );
        fake.server.abort();
    }

    #[tokio::test]
    async fn openai_stream_usage_is_saved_on_the_assistant_message() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let fake = mock_openai(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Used tokens\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":17,\"completion_tokens\":6}}\n\ndata: [DONE]\n\n",
        )
        .await;
        let mut thread = Thread::new(
            String::new(),
            None,
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
        );
        thread.id = "thread".into();
        let store = store_with_thread(directory.path(), fake.address, thread).await;
        let app = router(store, Vec::new()).expect("router");
        let response = api_request(
            app,
            "POST",
            "/api/threads/thread/messages",
            Some(json!({"content":"Count tokens"})),
        )
        .await;
        let body = response_text(response).await;
        let done = body
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .filter_map(|event| serde_json::from_str::<Value>(event).ok())
            .find(|event| event["type"] == "done")
            .expect("done event");
        assert_eq!(done["message"]["usage"]["input"], 17);
        assert_eq!(done["message"]["usage"]["output"], 6);
        let requests = fake.requests.lock().await;
        assert_eq!(requests[0]["stream_options"]["include_usage"], true);
        fake.server.abort();
    }

    #[tokio::test]
    async fn files_search_matches_subsequences_and_skips_excluded_directories() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        for path in ["foo", "a/foo", "node_modules/foo", ".cache/foo"] {
            tokio::fs::create_dir_all(project.join(path))
                .await
                .expect("fixture directory");
        }
        for path in [
            "foo/bar.txt",
            "a/foo/bar.rs",
            "node_modules/foo/bar.txt",
            ".cache/foo/bar.txt",
        ] {
            tokio::fs::write(project.join(path), "file")
                .await
                .expect("fixture file");
        }
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            Vec::new(),
        );
        thread.id = "thread".into();
        let store = Store::open(directory.path()).await.expect("store");
        store.state.lock().await.threads.push(thread);
        let app = router(store, Vec::new()).expect("router");
        let response = api_request(app, "GET", "/api/threads/thread/files?q=fbr", None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let files: Vec<String> =
            serde_json::from_str(&response_text(response).await).expect("files");
        assert_eq!(files, ["foo/bar.txt", "a/foo/bar.rs"]);
    }

    #[tokio::test]
    async fn shell_command_appends_a_user_message() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project)
            .await
            .expect("project directory");
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            Vec::new(),
        );
        thread.id = "thread".into();
        let store = Store::open(directory.path()).await.expect("store");
        store.state.lock().await.threads.push(thread);
        let app = router(store.clone(), Vec::new()).expect("router");
        let response = api_request(
            app,
            "POST",
            "/api/threads/thread/shell",
            Some(json!({"command":"echo capri-shell"})),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let message: Value =
            serde_json::from_str(&response_text(response).await).expect("shell message");
        assert_eq!(message["role"], "user");
        assert_eq!(message["kind"], "shell");
        assert!(message["content"].as_str().is_some_and(|text| {
            text.starts_with("$ echo capri-shell\n") && text.contains("capri-shell")
        }));
        let stored = store.state.lock().await;
        let saved = serde_json::to_value(&stored.threads[0].messages[0]).expect("stored message");
        assert_eq!(saved["kind"], "shell");
    }

    #[tokio::test]
    async fn attachment_paths_cannot_escape_the_project() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project)
            .await
            .expect("project directory");
        tokio::fs::write(directory.path().join("secret.txt"), "private")
            .await
            .expect("outside file");
        let mut thread = Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            Vec::new(),
        );
        thread.id = "thread".into();
        let store = Store::open(directory.path()).await.expect("store");
        store.state.lock().await.threads.push(thread);
        let app = router(store, Vec::new()).expect("router");
        let response = api_request(
            app,
            "POST",
            "/api/threads/thread/messages",
            Some(json!({"content":"Read this","attachments":["../secret.txt"]})),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn stop_cancels_stream_and_saves_the_partial_assistant_message() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let fake = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                let first = futures_util::stream::once(async move {
                    Ok::<Bytes, Infallible>(Bytes::from(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
                    ))
                });
                let stream = first.chain(futures_util::stream::pending());
                Response::builder()
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(Body::from_stream(stream))
                    .unwrap_or_else(|_| Response::new(Body::empty()))
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let mut thread = Thread::new(
            String::new(),
            None,
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
        );
        thread.id = "thread".into();
        let store = store_with_thread(directory.path(), address, thread).await;
        let app = router(store.clone(), Vec::new()).expect("router");
        let response = api_request(
            app.clone(),
            "POST",
            "/api/threads/thread/messages",
            Some(json!({"content":"Begin"})),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let mut body = response.into_body().into_data_stream();
        let mut events = String::new();
        while !events.contains("\"type\":\"delta\"") {
            let chunk = body
                .next()
                .await
                .expect("delta event")
                .expect("event chunk");
            events.push_str(&String::from_utf8_lossy(&chunk));
        }
        let stopped = api_request(app, "POST", "/api/threads/thread/stop", Some(json!({}))).await;
        assert_eq!(stopped.status(), StatusCode::NO_CONTENT);
        while let Some(chunk) = body.next().await {
            events.push_str(&String::from_utf8_lossy(&chunk.expect("event chunk")));
        }
        let done = events
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .filter_map(|event| serde_json::from_str::<Value>(event).ok())
            .find(|event| event["type"] == "done")
            .expect("done event");
        assert_eq!(done["message"]["content"], "partial");
        assert!(
            done["message"]["notes"]
                .as_array()
                .is_some_and(|notes| notes.iter().any(|note| note == "Stopped."))
        );
        let stored = store.state.lock().await;
        let assistant = stored.threads[0].messages.last().expect("assistant");
        assert_eq!(assistant.content, "partial");
        server.abort();
    }

    #[tokio::test]
    async fn compact_replaces_history_with_a_summary_without_tools() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let fake = mock_openai(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Decisions and open tasks\"}}]}\n\ndata: [DONE]\n\n",
        )
        .await;
        let mut thread = Thread::new(
            String::new(),
            None,
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
        );
        thread.id = "thread".into();
        thread.messages = vec![
            stored_message("user", "user", "Use Rust."),
            stored_message("assistant", "assistant", "Keep the API stable."),
        ];
        let store = store_with_thread(directory.path(), fake.address, thread).await;
        let app = router(store, Vec::new()).expect("router");
        let response = api_request(app, "POST", "/api/threads/thread/compact", None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let compacted: Thread =
            serde_json::from_str(&response_text(response).await).expect("compacted thread");
        assert_eq!(compacted.messages.len(), 1);
        assert_eq!(compacted.messages[0].content, "Decisions and open tasks");
        assert_eq!(compacted.messages[0].kind.as_deref(), Some("summary"));
        assert_eq!(
            compacted.messages[0].notes,
            ["Summary of 2 earlier messages"]
        );
        let requests = fake.requests.lock().await;
        assert!(requests[0].get("tools").is_none());
        assert_eq!(
            requests[0]["messages"]
                .as_array()
                .and_then(|messages| messages.last())
                .and_then(|message| message["content"].as_str()),
            Some("Provide a concise summary preserving decisions, file paths, and open tasks.")
        );
        fake.server.abort();
    }

    #[tokio::test]
    async fn ask_user_is_available_in_plan_and_waits_for_a_response() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        let state = AppState {
            store: store.clone(),
            client: reqwest::Client::new(),
            team_client: reqwest::Client::new(),
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            ..AppState::test(store.clone())
        };
        let mut notes = Vec::new();
        let tools = agent_toolset(&state, None, Mode::Plan, &mut notes).await;
        assert!(tools.targets.contains_key("ask_user"));

        let (events, mut receiver) = mpsc::unbounded_channel();
        let task_state = state.clone();
        let task_events = events.clone();
        let question = json!({"question":"Which file should I edit?","choices":["a","b"]});
        let cancellation = CancellationToken::new();
        let task = tokio::spawn(async move {
            request_user_answer(
                &task_state,
                "thread",
                "request",
                &question,
                &task_events,
                &cancellation,
            )
            .await
        });
        let event: Value = serde_json::from_str(
            receiver
                .recv()
                .await
                .expect("clarify event")
                .trim_start_matches("data: ")
                .trim(),
        )
        .expect("event json");
        assert_eq!(event["type"], "clarify");
        assert_eq!(event["choices"], json!(["a", "b"]));
        respond_bridge_clarification(&state, "thread", "request", "a".into())
            .await
            .expect("answer clarification");
        assert_eq!(task.await.expect("ask_user task").as_deref(), Some("a"));
    }

    #[tokio::test]
    async fn rewind_removes_the_last_user_message_and_everything_after_it() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project)
            .await
            .expect("project directory");
        tokio::fs::write(project.join("README.md"), "before turn")
            .await
            .expect("original file");
        let store = Store::open(directory.path()).await.expect("store");
        let mut thread = Thread::new(
            "Thread".into(),
            Some(project.to_string_lossy().into_owned()),
            Vec::new(),
        );
        thread.id = "thread".into();
        thread.messages = vec![
            stored_message("user-1", "user", "first"),
            stored_message("assistant-1", "assistant", "answer"),
            stored_message("user-2", "user", "second"),
            stored_message("assistant-2", "assistant", "later"),
            {
                let mut automatic = stored_message("auto-user", "user", "continue");
                automatic.auto = true;
                automatic
            },
            stored_message("assistant-3", "assistant", "continued"),
        ];
        store.state.lock().await.threads.push(thread);
        let snapshot =
            crate::checkpoint::begin(&store, "thread", "user-2", Some(&project.to_string_lossy()))
                .await
                .expect("checkpoint begins")
                .expect("project checkpoint");
        tokio::fs::write(project.join("README.md"), "after turn")
            .await
            .expect("changed file");
        crate::checkpoint::finish(snapshot)
            .await
            .expect("checkpoint finishes");
        let snapshot = crate::checkpoint::begin(
            &store,
            "thread",
            "auto-user",
            Some(&project.to_string_lossy()),
        )
        .await
        .expect("auto continuation checkpoint begins")
        .expect("auto continuation project checkpoint");
        tokio::fs::write(project.join("README.md"), "after continuation")
            .await
            .expect("changed by auto continuation");
        crate::checkpoint::finish(snapshot)
            .await
            .expect("auto continuation checkpoint finishes");
        let state = AppState {
            store: store.clone(),
            client: reqwest::Client::new(),
            team_client: reqwest::Client::new(),
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            ..AppState::test(store.clone())
        };

        rewind_bridge_thread(&state, "thread")
            .await
            .expect("rewind");

        let stored = store.state.lock().await;
        let messages = &stored.threads[0].messages;
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].content, "first");
        assert_eq!(messages[1].content, "answer");
        drop(stored);
        assert_eq!(
            tokio::fs::read_to_string(project.join("README.md"))
                .await
                .expect("restored file"),
            "before turn"
        );
    }

    #[tokio::test]
    async fn update_todos_persists_items_and_emits_a_plan_event() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let mut thread = Thread::new("Thread".into(), None, Vec::new());
        thread.id = "thread".into();
        store.state.lock().await.threads.push(thread.clone());
        let state = AppState::test(store.clone());
        let (sender, mut receiver) = mpsc::unbounded_channel();
        for mode in [Mode::Plan, Mode::Build, Mode::Creator] {
            let mut notes = Vec::new();
            let tools = agent_toolset(&state, Some(&thread.id), mode, &mut notes).await;
            assert!(tools.targets.contains_key("update_todos"));
        }
        let items = json!({
            "items":[
                {"text":"Read the file","status":"done"},
                {"text":"Summarize it","status":"in_progress"}
            ]
        });
        update_thread_todos(&state, &thread, &items, &sender)
            .await
            .expect("todo update");
        let event: Value = serde_json::from_str(
            receiver
                .recv()
                .await
                .expect("plan event")
                .trim_start_matches("data: ")
                .trim(),
        )
        .expect("event json");
        assert_eq!(event["type"], "plan");
        assert_eq!(event["items"][0]["status"], "completed");
        assert_eq!(event["items"][1]["status"], "in_progress");
        let stored = store.state.lock().await;
        assert_eq!(stored.threads[0].todos.len(), 2);
        assert_eq!(stored.threads[0].todos[0].text, "Read the file");
    }

    async fn delegation_test_state(
        directory: &std::path::Path,
        delay: std::time::Duration,
        verify_response: &'static str,
    ) -> (
        AppState,
        Thread,
        tokio::task::JoinHandle<()>,
        Arc<AtomicUsize>,
        Arc<AtomicUsize>,
    ) {
        delegation_test_state_with_verification_responses(
            directory,
            delay,
            vec![verify_response],
        )
        .await
    }

    async fn delegation_test_state_with_verification_responses(
        directory: &std::path::Path,
        delay: std::time::Duration,
        verify_responses: Vec<&'static str>,
    ) -> (
        AppState,
        Thread,
        tokio::task::JoinHandle<()>,
        Arc<AtomicUsize>,
        Arc<AtomicUsize>,
    ) {
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let verification_requests = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("fake provider listener");
        let address = listener.local_addr().expect("fake provider address");
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let active = Arc::clone(&active);
                let peak = Arc::clone(&peak);
                let verification_requests = Arc::clone(&verification_requests);
                let verify_responses = verify_responses.clone();
                move |Json(body): Json<Value>| {
                    let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(current, Ordering::SeqCst);
                    let active = Arc::clone(&active);
                    let verification_requests = Arc::clone(&verification_requests);
                    let verify_responses = verify_responses.clone();
                    let verifying = body
                        .pointer("/messages")
                        .and_then(Value::as_array)
                        .is_some_and(|messages| messages.iter().any(|message| {
                            message.get("content").and_then(Value::as_str)
                                .is_some_and(|content| content.contains("Assess whether the goal is satisfied"))
                        }));
                    let content = if verifying {
                        let index = verification_requests.fetch_add(1, Ordering::SeqCst);
                        verify_responses
                            .get(index)
                            .copied()
                            .or_else(|| verify_responses.last().copied())
                            .unwrap_or("VERDICT: PASS")
                    } else {
                        "child reply"
                    };
                    async move {
                        tokio::time::sleep(delay).await;
                        active.fetch_sub(1, Ordering::SeqCst);
                        Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from(
                                format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{content}\"}}}}]}}\n\ndata: [DONE]\n\n"),
                            ))
                            .expect("fake provider response")
                    }
                }
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake)
                .await
                .expect("fake provider server");
        });
        let store = Store::open(directory).await.expect("delegation store");
        let mut parent = Thread::new(
            "Parent".into(),
            Some(directory.to_string_lossy().into_owned()),
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "test-model".into(),
            }],
        );
        parent.id = "parent".into();
        parent.agent_id = Some("agent".into());
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "mock".into(),
                kind: ProviderKind::Openai,
                name: "Mock".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["test-model".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.threads.push(parent.clone());
        }
        (AppState::test(store), parent, server, active, peak)
    }

    #[tokio::test]
    async fn delegate_runs_children_three_at_a_time_and_returns_their_replies() {
        let directory = tempfile::tempdir().expect("delegation data");
        let (state, parent, server, _, peak) =
            delegation_test_state(directory.path(), std::time::Duration::from_millis(80), "VERDICT: PASS").await;
        let (sender, _receiver) = mpsc::unbounded_channel();
        let tasks = json!({"tasks":[
            {"title":"One","prompt":"Task one"},
            {"title":"Two","prompt":"Task two"},
            {"title":"Three","prompt":"Task three"},
            {"title":"Four","prompt":"Task four"}
        ]});
        let result = run_delegate(&state, &parent, &tasks, &sender, &CancellationToken::new())
            .await
            .expect("delegation replies");
        let replies: Value = serde_json::from_str(&result).expect("reply JSON");
        assert_eq!(replies.as_array().map_or(0, Vec::len), 4);
        assert!(
            replies
                .as_array()
                .expect("reply list")
                .iter()
                .all(|reply| { reply["reply"] == "child reply" && reply["thread"].is_string() })
        );
        assert_eq!(peak.load(Ordering::SeqCst), 3);
        let stored = state.store.state.lock().await;
        let children: Vec<_> = stored
            .threads
            .iter()
            .filter(|thread| thread.parent_thread_id.as_deref() == Some("parent"))
            .collect();
        assert_eq!(children.len(), 4);
        assert!(
            children
                .iter()
                .all(|child| child.mode == Mode::Plan && child.project_dir == parent.project_dir)
        );
        server.abort();
    }

    #[tokio::test]
    async fn interrupting_parent_cancels_delegated_children() {
        let directory = tempfile::tempdir().expect("delegation data");
        let (state, parent, server, active, _) =
            delegation_test_state(directory.path(), std::time::Duration::from_secs(5), "VERDICT: PASS").await;
        let (sender, _receiver) = mpsc::unbounded_channel();
        let tasks = json!({"tasks":[
            {"title":"One","prompt":"Task one"},
            {"title":"Two","prompt":"Task two"}
        ]});
        let cancellation = CancellationToken::new();
        let task_cancel = cancellation.clone();
        let task = tokio::spawn(async move {
            run_delegate(&state, &parent, &tasks, &sender, &task_cancel).await
        });
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while active.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("delegated provider requests started");
        cancellation.cancel();
        let result = tokio::time::timeout(std::time::Duration::from_secs(1), task)
            .await
            .expect("delegation cancels promptly")
            .expect("delegation task")
            .expect_err("interrupted result");
        assert_eq!(result, "Delegation interrupted.");
        server.abort();
    }

    #[test]
    fn graph_validation_rejects_bad_dependencies_ids_and_size() {
        let node = |id: &str, deps: Value| json!({"id":id,"label":id,"prompt":"Do it","deps":deps});
        let request = |nodes: Vec<Value>| json!({"title":"Graph","goal":"Goal","nodes":nodes});
        assert!(validate_graph_request(&request(vec![
            node("a", json!(["b"])),
            node("b", json!(["a"])),
        ]))
        .is_err());
        assert!(validate_graph_request(&request(vec![node("a", json!(["missing"]))])).is_err());
        assert!(validate_graph_request(&request(vec![node("a", json!([])), node("a", json!([]))])).is_err());
        assert!(validate_graph_request(&request(vec![node(" a", json!([]))])).is_err());
        let nodes = (0..13).map(|index| node(&format!("node-{index}"), json!([]))).collect();
        assert!(validate_graph_request(&request(nodes)).is_err());
    }

    #[test]
    fn graph_layers_are_longest_dependency_paths() {
        let nodes = vec![
            GraphNode { id: "a".into(), ..GraphNode::default() },
            GraphNode { id: "b".into(), deps: vec!["a".into()], ..GraphNode::default() },
            GraphNode { id: "c".into(), deps: vec!["a".into()], ..GraphNode::default() },
            GraphNode { id: "d".into(), deps: vec!["b".into(), "c".into()], ..GraphNode::default() },
        ];
        let layers = graph_layers(&nodes).expect("valid graph layers");
        assert_eq!(layers.get("a"), Some(&0));
        assert_eq!(layers.get("b"), Some(&1));
        assert_eq!(layers.get("d"), Some(&2));
    }

    #[tokio::test]
    async fn graph_scheduler_runs_parallel_nodes_and_passes_dependency_summaries() {
        let directory = tempfile::tempdir().expect("graph data");
        let (state, parent, server, _, peak) = delegation_test_state(
            directory.path(),
            std::time::Duration::from_millis(80),
            "VERDICT: PASS",
        )
        .await;
        let (sender, _receiver) = mpsc::unbounded_channel();
        let request = json!({"title":"Graph","goal":"Complete graph","nodes":[
            {"id":"a","label":"A","prompt":"Build A","deps":[]},
            {"id":"b","label":"B","prompt":"Build B","deps":[]},
            {"id":"c","label":"C","prompt":"Build C","deps":["a","b"]}
        ]});
        let result = run_plan_graph(&state, &parent, &request, &sender, &CancellationToken::new())
            .await
            .expect("graph result");
        let result: Value = serde_json::from_str(&result).expect("graph JSON");
        assert_eq!(result["state"], "done");
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        let stored = state.store.state.lock().await;
        let run = stored.runs.first().expect("persisted graph");
        let child = run.nodes.iter().find(|node| node.id == "c").expect("dependent node");
        let child_thread = stored.threads.iter().find(|thread| {
            child.child_thread_id.as_deref() == Some(thread.id.as_str())
        }).expect("dependent child thread");
        assert!(child_thread.messages.iter().any(|message| {
            message.role == "user" && message.content.contains("child reply")
        }));
        assert!(stored.threads.iter().any(|thread| thread.mode == Mode::Plan));
        assert!(stored.threads.iter().any(|thread| thread.mode == Mode::Build));
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn graph_scheduler_blocks_nodes_after_a_failed_dependency() {
        let directory = tempfile::tempdir().expect("graph data");
        let (state, parent, server, _, _) = delegation_test_state(
            directory.path(),
            std::time::Duration::from_millis(1),
            "VERDICT: PASS",
        )
        .await;
        state.store.state.lock().await.lanes.insert(
            "quick".into(),
            vec![RouteEntry { provider_id: "missing".into(), model: "missing".into() }],
        );
        let (sender, _receiver) = mpsc::unbounded_channel();
        let request = json!({"title":"Graph","goal":"Complete graph","nodes":[
            {"id":"bad","label":"Bad","prompt":"Fail","deps":[],"lane":"quick"},
            {"id":"blocked","label":"Blocked","prompt":"Wait","deps":["bad"]}
        ]});
        run_plan_graph(&state, &parent, &request, &sender, &CancellationToken::new())
            .await
            .expect("graph result");
        let stored = state.store.state.lock().await;
        let run = stored.runs.first().expect("persisted graph");
        assert_eq!(run.nodes.iter().find(|node| node.id == "bad").map(|node| node.state.as_str()), Some("failed"));
        assert_eq!(run.nodes.iter().find(|node| node.id == "blocked").map(|node| node.state.as_str()), Some("blocked"));
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn graph_verification_stops_after_two_repairs() {
        let directory = tempfile::tempdir().expect("graph data");
        let (state, parent, server, _, _) = delegation_test_state(
            directory.path(),
            std::time::Duration::from_millis(1),
            "VERDICT: FAIL: still broken",
        )
        .await;
        let (sender, _receiver) = mpsc::unbounded_channel();
        let request = json!({"title":"Graph","goal":"Fix it","nodes":[
            {"id":"build","label":"Build","prompt":"Build it","deps":[]}
        ]});
        let result = run_plan_graph(&state, &parent, &request, &sender, &CancellationToken::new())
            .await
            .expect("graph result");
        let result: Value = serde_json::from_str(&result).expect("graph JSON");
        assert_eq!(result["state"], "failed");
        let stored = state.store.state.lock().await;
        let run = stored.runs.first().expect("persisted graph");
        assert_eq!(run.nodes.iter().filter(|node| node.role == "repair").count(), 2);
        let verifiers = run
            .nodes
            .iter()
            .filter(|node| node.role == "verify")
            .collect::<Vec<_>>();
        assert_eq!(verifiers.len(), 3);
        assert!(verifiers.iter().all(|node| node.attempts.len() == 1));
        assert_eq!(
            verifiers.iter().filter(|node| node.state == "failed").count(),
            3
        );
        assert_eq!(
            verifiers
                .iter()
                .filter(|node| {
                    node.state == "failed"
                        && run.nodes.iter().any(|repair| {
                            repair.repair_of.as_deref() == Some(node.id.as_str())
                                && repair.state == "done"
                        })
                })
                .count(),
            2
        );
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn graph_run_finishes_when_repair_passes_after_a_build_failure() {
        let directory = tempfile::tempdir().expect("graph data");
        let (state, parent, server, _, _) =
            delegation_test_state_with_verification_responses(
                directory.path(),
                std::time::Duration::from_millis(1),
                vec!["VERDICT: FAIL: build needs repair", "VERDICT: PASS"],
            )
            .await;
        state.store.state.lock().await.lanes.insert(
            "quick".into(),
            vec![RouteEntry {
                provider_id: "missing".into(),
                model: "missing".into(),
            }],
        );
        let (sender, _receiver) = mpsc::unbounded_channel();
        let request = json!({
            "title":"Graph",
            "goal":"Repair the failed build",
            "nodes":[{"id":"build","label":"Build","prompt":"Build it","deps":[],"lane":"quick"}]
        });
        let result = run_plan_graph(
            &state,
            &parent,
            &request,
            &sender,
            &CancellationToken::new(),
        )
        .await
        .expect("graph result");
        let result: Value = serde_json::from_str(&result).expect("graph JSON");
        assert_eq!(result["state"], "done");
        assert_eq!(result["verdict"], "PASS");
        let stored = state.store.state.lock().await;
        let run = stored.runs.first().expect("persisted graph");
        let build = run.nodes.iter().find(|node| node.id == "build").expect("build node");
        assert_eq!(build.state, "failed");
        let repair = run.nodes.iter().find(|node| node.role == "repair").expect("repair node");
        assert_eq!(repair.state, "done");
        assert_eq!(repair.repair_of.as_deref(), Some("build"));
        let failed_verify = run
            .nodes
            .iter()
            .find(|node| node.role == "verify" && node.state == "failed")
            .expect("failed verifier");
        assert!(repair.deps.contains(&failed_verify.id));
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn graph_failed_check_overrides_a_verifier_pass_and_repairs() {
        let directory = tempfile::tempdir().expect("graph data");
        let (state, parent, server, _, _) = delegation_test_state(
            directory.path(),
            std::time::Duration::from_millis(1),
            "VERDICT: PASS",
        )
        .await;
        let (sender, _receiver) = mpsc::unbounded_channel();
        let request = json!({
            "title":"Graph",
            "goal":"Check the project",
            "check":"git status --porcelain",
            "nodes":[{"id":"build","label":"Build","prompt":"Build it","deps":[]}]
        });
        let result = run_plan_graph(&state, &parent, &request, &sender, &CancellationToken::new())
            .await
            .expect("graph result");
        let result: Value = serde_json::from_str(&result).expect("graph JSON");
        assert_eq!(result["state"], "failed");
        assert!(
            result["verdict"]
                .as_str()
                .is_some_and(|verdict| verdict.starts_with("FAIL: check command failed:"))
        );
        let stored = state.store.state.lock().await;
        let run = stored.runs.first().expect("persisted graph");
        assert_eq!(run.nodes.iter().filter(|node| node.role == "repair").count(), 2);
        assert!(
            run.nodes
                .iter()
                .filter(|node| node.role == "verify")
                .all(|node| {
                    node.state == "failed"
                        && node
                            .attempts
                            .last()
                            .and_then(|attempt| attempt.reason.as_deref())
                            .is_some_and(|reason| reason.starts_with("check command failed:"))
                })
        );
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn graph_verifier_rejects_a_cli_only_review_route() {
        let directory = tempfile::tempdir().expect("graph data");
        let (state, parent, server, _, _) = delegation_test_state(
            directory.path(),
            std::time::Duration::from_millis(1),
            "VERDICT: PASS",
        )
        .await;
        {
            let mut stored = state.store.state.lock().await;
            stored.providers.push(Provider {
                id: "cli-verifier".into(),
                kind: ProviderKind::Cli,
                name: "CLI verifier".into(),
                enabled: true,
                base_url: None,
                api_key: None,
                models: vec!["cli-model".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.lanes.insert(
                "review".into(),
                vec![RouteEntry {
                    provider_id: "cli-verifier".into(),
                    model: "cli-model".into(),
                }],
            );
        }
        let (sender, _receiver) = mpsc::unbounded_channel();
        let request = json!({
            "title":"Graph",
            "goal":"Verify the project",
            "nodes":[{"id":"build","label":"Build","prompt":"Build it","deps":[]}]
        });
        let result = run_plan_graph(&state, &parent, &request, &sender, &CancellationToken::new())
            .await
            .expect("graph result");
        let result: Value = serde_json::from_str(&result).expect("graph JSON");
        assert_eq!(result["state"], "failed");
        assert_eq!(
            result["verdict"],
            "FAIL: The verifier needs an API model: set the Review lane."
        );
        let stored = state.store.state.lock().await;
        let run = stored.runs.first().expect("persisted graph");
        assert!(
            run.nodes
                .iter()
                .filter(|node| node.role == "verify")
                .all(|node| {
                    node.state == "failed"
                        && node.child_thread_id.is_none()
                        && node.summary.as_deref()
                            == Some("The verifier needs an API model: set the Review lane.")
                })
        );
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn plan_graph_finalizes_the_parent_turn_checkpoint() {
        let data = tempfile::tempdir().expect("graph data");
        let project = tempfile::tempdir().expect("graph project");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("fake provider listener");
        let address = listener.local_addr().expect("fake provider address");
        let calls = Arc::new(AtomicUsize::new(0));
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let calls = Arc::clone(&calls);
                move |_body: Json<Value>| {
                    let call = calls.fetch_add(1, Ordering::SeqCst);
                    async move {
                        let content = if call == 0 {
                            "Build complete."
                        } else {
                            "VERDICT: PASS"
                        };
                        let body = format!(
                            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{content}\"}}}}]}}\n\ndata: [DONE]\n\n"
                        );
                        Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from(body))
                            .expect("fake provider response")
                    }
                }
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake)
                .await
                .expect("fake provider server");
        });
        let store = Store::open(data.path()).await.expect("store");
        let route = vec![RouteEntry {
            provider_id: "mock".into(),
            model: "test-model".into(),
        }];
        let now = now_seconds().saturating_mul(1_000);
        let mut parent = Thread::new(
            "Parent".into(),
            Some(project.path().to_string_lossy().into_owned()),
            route,
        );
        parent.id = "parent".into();
        parent.agent_id = Some("agent".into());
        parent.mode = Mode::Build;
        parent.autonomy = Autonomy::High;
        parent.auto_approve = true;
        parent.messages.push(crate::store::ChatMessage {
            id: "user-turn".into(),
            role: "user".into(),
            content: "Run a task graph".into(),
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            auto: false,
            tools: Vec::new(),
            usage: None,
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: now,
        });
        let provider = Provider {
            id: "mock".into(),
            kind: ProviderKind::Openai,
            name: "Mock".into(),
            enabled: true,
            base_url: Some(format!("http://{address}/v1")),
            api_key: None,
            models: vec!["test-model".into()],
            prices: Default::default(),
            cli: None,
            pool: None,
            limits: None,
        };
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(provider.clone());
            stored.threads.push(parent.clone());
            store.save(&stored).await.expect("persist parent thread");
        }
        let state = AppState::test(store.clone());
        let mut notes = Vec::new();
        let toolset = agent_toolset(
            &state,
            parent.project_dir.as_deref(),
            Mode::Build,
            &mut notes,
        )
        .await;
        let call = provider::ToolCall {
            id: "graph-call".into(),
            name: "plan_graph".into(),
            arguments: json!({
                "title":"Checkpoint",
                "goal":"Create a checked marker",
                "check":"echo checkpoint > graph.txt",
                "nodes":[{"id":"build","label":"Build","prompt":"Complete the build task","deps":[]}]
            }),
        };
        let (sender, _receiver) = mpsc::unbounded_channel();
        let cancellation = CancellationToken::new();
        let context = AgentToolContext {
            state: &state,
            thread: &parent,
            provider: &provider,
            toolset: &toolset,
            sender: &sender,
            cancellation: &cancellation,
        };
        let (ok, output, _) =
            execute_agent_tool(&context, &call, &mut AgentToolRunState::default()).await;
        assert!(ok, "{output}");
        let files = crate::checkpoint::turn_diff(data.path(), "parent", "user-turn")
            .await
            .expect("finalized turn checkpoint");
        assert!(files.iter().any(|file| file["path"] == "graph.txt"));
        server.abort();
    }

    #[tokio::test]
    async fn graph_saves_merge_comments_added_after_a_run_was_cloned() {
        let data = tempfile::tempdir().expect("graph data");
        let project = tempfile::tempdir().expect("graph project");
        let store = Store::open(data.path()).await.expect("store");
        let mut parent = Thread::new(
            "Parent".into(),
            Some(project.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        parent.id = "parent".into();
        parent.agent_id = Some("agent".into());
        let now = now_seconds();
        let node = GraphNode {
            id: "node".into(),
            label: "Build".into(),
            prompt: "Build it".into(),
            role: "build".into(),
            state: "waiting".into(),
            ..GraphNode::default()
        };
        let local = GraphRun {
            id: "run".into(),
            agent_id: "agent".into(),
            thread_id: parent.id.clone(),
            title: "Graph".into(),
            goal: "Build".into(),
            cwd: parent.project_dir.clone(),
            check: None,
            state: "running".into(),
            nodes: vec![node],
            started: now,
            updated: now,
            ended: None,
        };
        let mut stored_run = local.clone();
        stored_run.nodes[0].comments.push(crate::store::GraphComment {
            author: "User".into(),
            text: "Please keep this.".into(),
            at: now,
        });
        {
            let mut stored = store.state.lock().await;
            stored.threads.push(parent.clone());
            stored.runs.push(stored_run);
            store.save(&stored).await.expect("persist graph");
        }
        let state = AppState::test(store.clone());
        let (sender, _receiver) = mpsc::unbounded_channel();
        let mut local_run = local;
        let child = start_graph_node(
            &state,
            &parent,
            &mut local_run,
            "node",
            Mode::Build,
            &sender,
        )
        .await
        .expect("start graph node");
        assert!(child.is_some());
        {
            let mut stored = store.state.lock().await;
            stored.runs[0].nodes[0].comments.push(crate::store::GraphComment {
                author: "User".into(),
                text: "Added while it ran.".into(),
                at: now.saturating_add(1),
            });
            store.save(&stored).await.expect("persist new comment");
        }
        local_run.nodes[0].summary = Some("Completed.".into());
        save_graph(&state, &local_run).await.expect("save graph");
        let stored = store.state.lock().await;
        let comments = &stored.runs[0].nodes[0].comments;
        assert_eq!(comments.len(), 2);
        assert!(comments.iter().any(|comment| comment.text == "Please keep this."));
        assert!(comments.iter().any(|comment| comment.text == "Added while it ran."));
    }

    #[tokio::test]
    async fn graph_sibling_save_preserves_a_waiting_node() {
        let directory = tempfile::tempdir().expect("graph data");
        let store = Store::open(directory.path()).await.expect("store");
        let now = now_seconds();
        let waiting_summary = "Needs you: Which greeting?";
        let mut run = GraphRun {
            id: "run".into(),
            agent_id: "agent".into(),
            thread_id: "parent".into(),
            title: "Graph".into(),
            goal: "Answer a question".into(),
            state: "running".into(),
            started: now,
            updated: now,
            nodes: vec![
                GraphNode {
                    id: "waiting".into(),
                    state: "parked".into(),
                    summary: Some(waiting_summary.into()),
                    attempts: vec![GraphAttempt {
                        n: 1,
                        outcome: "blocked".into(),
                        reason: Some(waiting_summary.into()),
                        turn_id: Some("graph-turn".into()),
                        ..GraphAttempt::default()
                    }],
                    ..GraphNode::default()
                },
                GraphNode {
                    id: "sibling".into(),
                    state: "running".into(),
                    attempts: vec![GraphAttempt {
                        n: 1,
                        outcome: "open".into(),
                        ..GraphAttempt::default()
                    }],
                    ..GraphNode::default()
                },
            ],
            ..GraphRun::default()
        };
        {
            let mut stored = store.state.lock().await;
            stored.runs.push(run.clone());
            store.save(&stored).await.expect("persist graph");
        }
        run.nodes[0].state = "running".into();
        run.nodes[0].summary = None;
        run.nodes[0].attempts[0].outcome = "open".into();
        run.nodes[0].attempts[0].reason = None;
        run.nodes[0].attempts[0].turn_id = None;
        run.nodes[1].state = "done".into();
        save_graph(&AppState::test(store.clone()), &run)
            .await
            .expect("save sibling");
        let stored = store.state.lock().await;
        let waiting = &stored.runs[0].nodes[0];
        assert_eq!(waiting.state, "parked");
        assert_eq!(waiting.summary.as_deref(), Some(waiting_summary));
        assert_eq!(waiting.attempts[0].outcome, "blocked");
        assert_eq!(waiting.attempts[0].reason.as_deref(), Some(waiting_summary));
        assert_eq!(waiting.attempts[0].turn_id.as_deref(), Some("graph-turn"));
        assert_eq!(stored.runs[0].nodes[1].state, "done");
    }

    #[test]
    fn cancelling_parked_graph_node_closes_blocked_attempt() {
        let mut run = GraphRun {
            state: "running".into(),
            nodes: vec![GraphNode {
                id: "waiting".into(),
                state: "parked".into(),
                attempts: vec![GraphAttempt {
                    n: 1,
                    outcome: "blocked".into(),
                    reason: Some("Needs you: Which greeting?".into()),
                    ..GraphAttempt::default()
                }],
                ..GraphNode::default()
            }],
            ..GraphRun::default()
        };

        cancel_graph_nodes(&mut run);

        assert_eq!(run.nodes[0].state, "cancelled");
        assert_eq!(run.nodes[0].attempts[0].outcome, "cancelled");
        assert_eq!(
            run.nodes[0].attempts[0].reason.as_deref(),
            Some("Turn cancelled.")
        );
        assert!(run.nodes[0].attempts[0].ended.is_some());
    }

    #[tokio::test]
    async fn graph_cancellation_marks_open_nodes_cancelled() {
        let directory = tempfile::tempdir().expect("graph data");
        let (state, parent, server, active, _) = delegation_test_state(
            directory.path(),
            std::time::Duration::from_secs(5),
            "VERDICT: PASS",
        )
        .await;
        let (sender, _receiver) = mpsc::unbounded_channel();
        let request = json!({"title":"Graph","goal":"Complete graph","nodes":[
            {"id":"a","label":"A","prompt":"Build A","deps":[]}
        ]});
        let cancellation = CancellationToken::new();
        let task_cancel = cancellation.clone();
        let task_state = state.clone();
        let task = tokio::spawn(async move {
            run_plan_graph(&task_state, &parent, &request, &sender, &task_cancel).await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while active.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("graph child started");
        cancellation.cancel();
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), task)
            .await
            .expect("graph cancellation")
            .expect("graph task")
            .expect("cancelled graph result");
        let result: Value = serde_json::from_str(&result).expect("graph JSON");
        assert_eq!(result["state"], "cancelled");
        let stored = state.store.state.lock().await;
        let run = stored.runs.first().expect("persisted cancelled graph");
                assert_eq!(run.state, "cancelled");
        assert_eq!(run.nodes[0].state, "cancelled");
        assert_eq!(
            run.nodes[0].attempts.last().map(|attempt| attempt.outcome.as_str()),
            Some("cancelled")
        );
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn graph_executor_persists_cancellation_after_caller_is_dropped() {
        let directory = tempfile::tempdir().expect("graph data");
        let (state, mut parent, server, active, _) = delegation_test_state(
            directory.path(),
            std::time::Duration::from_secs(5),
            "VERDICT: PASS",
        )
        .await;
        parent.autonomy = Autonomy::High;
        parent.auto_approve = true;
        let thread_id = parent.id.clone();
        {
            let mut stored = state.store.state.lock().await;
            let thread = stored
                .threads
                .iter_mut()
                .find(|thread| thread.id == thread_id)
                .expect("parent thread");
            thread.autonomy = Autonomy::High;
            thread.auto_approve = true;
        }
        let provider = {
            let stored = state.store.state.lock().await;
            stored
                .providers
                .iter()
                .find(|provider| provider.id == "mock")
                .expect("mock provider")
                .clone()
        };
        let mut notes = Vec::new();
        let toolset = agent_toolset(
            &state,
            parent.project_dir.as_deref(),
            Mode::Build,
            &mut notes,
        )
        .await;
        let call = provider::ToolCall {
            id: "graph-call".into(),
            name: "plan_graph".into(),
            arguments: json!({
                "title":"Cancelled",
                "goal":"Cancel an active graph",
                "nodes":[{"id":"a","label":"A","prompt":"Build A","deps":[]}]
            }),
        };
        let (sender, _receiver) = mpsc::unbounded_channel();
        let cancellation = CancellationToken::new();
        let task_cancellation = cancellation.clone();
        let task_state = state.clone();
        let task = tokio::spawn(async move {
            let context = AgentToolContext {
                state: &task_state,
                thread: &parent,
                provider: &provider,
                toolset: &toolset,
                sender: &sender,
                cancellation: &task_cancellation,
            };
            execute_agent_tool(&context, &call, &mut AgentToolRunState::default()).await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while active.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("graph child provider request started");
        cancellation.cancel();
        task.abort();
        assert!(task.await.is_err());
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let stored = state.store.state.lock().await;
                if stored.runs.iter().any(|run| {
                    run.thread_id == thread_id
                        && run.state == "cancelled"
                        && run.nodes.iter().all(|node| node.state != "running")
                }) {
                    break;
                }
                drop(stored);
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("detached graph saved cancellation");
        let stored = state.store.state.lock().await;
        let run = stored
            .runs
            .iter()
            .find(|run| run.thread_id == thread_id)
            .expect("persisted graph run");
        assert_eq!(run.state, "cancelled");
        assert!(run.nodes.iter().all(|node| node.state != "running"));
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn graph_parked_dependency_runs_after_resume() {
        let data = tempfile::tempdir().expect("graph data");
        let project = tempfile::tempdir().expect("graph project");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("fake provider listener");
        let address = listener.local_addr().expect("fake provider address");
        let calls = Arc::new(AtomicUsize::new(0));
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let calls = Arc::clone(&calls);
                move |_body: Json<Value>| {
                    let call = calls.fetch_add(1, Ordering::SeqCst);
                    async move {
                        if call > 0 {
                            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                        }
                        let content = match call {
                            0 => "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"ask-1\",\"type\":\"function\",\"function\":{\"name\":\"ask_user\",\"arguments\":\"{\\\"question\\\":\\\"Which greeting?\\\",\\\"choices\\\":[\\\"hello\\\"]}\"}}]}}]}\n\ndata: [DONE]\n\n",
                            1 => "data: {\"choices\":[{\"delta\":{\"content\":\"The greeting is hello.\"}}]}\n\ndata: [DONE]\n\n",
                            2 => "data: {\"choices\":[{\"delta\":{\"content\":\"The dependent task is complete.\"}}]}\n\ndata: [DONE]\n\n",
                            _ => "data: {\"choices\":[{\"delta\":{\"content\":\"VERDICT: PASS\"}}]}\n\ndata: [DONE]\n\n",
                        };
                        Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from(content))
                            .expect("fake provider response")
                    }
                }
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake)
                .await
                .expect("fake provider server");
        });
        let store = Store::open(data.path()).await.expect("store");
        let project_dir = project.path().to_string_lossy().into_owned();
        let route = vec![RouteEntry {
            provider_id: "mock".into(),
            model: "test-model".into(),
        }];
        let mut parent = Thread::new("Parent".into(), Some(project_dir.clone()), route);
        parent.id = "parent".into();
        parent.agent_id = Some("agent".into());
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "mock".into(),
                kind: ProviderKind::Openai,
                name: "Mock".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["test-model".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.threads.push(parent.clone());
            store.save(&stored).await.expect("persist graph state");
        }
        let state = AppState::test(store.clone());
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let parent_id = parent.id.clone();
        let request = json!({
            "title":"Greeting",
            "goal":"Use the user's greeting choice",
            "nodes":[
                {"id":"ask","label":"Ask","prompt":"Ask which greeting to use.","deps":[]},
                {"id":"dependent","label":"Dependent","prompt":"Complete after the greeting is chosen.","deps":["ask"]}
            ]
        });
        let task_state = state.clone();
        let task_parent = parent.clone();
        let task_sender = sender.clone();
        let task = tokio::spawn(async move {
            let cancellation = CancellationToken::new();
            run_plan_graph(
                &task_state,
                &task_parent,
                &request,
                &task_sender,
                &cancellation,
            )
            .await
        });
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let frame = receiver.recv().await.expect("forwarded question");
                let data = frame
                    .trim()
                    .strip_prefix("data: ")
                    .map_or(frame.trim(), |data| data);
                let event: Value = serde_json::from_str(data).expect("forwarded event JSON");
                if event["type"] == "clarify" {
                    break event;
                }
            }
        })
        .await
        .expect("question event");
        let child_id = event["session"].as_str().expect("child session").to_owned();
        assert_eq!(event["question"], "Which greeting?");
        {
            let stored = store.state.lock().await;
            let run = stored
                .runs
                .iter()
                .find(|run| run.thread_id == parent_id)
                .expect("persisted graph");
            let node = run.nodes.iter().find(|node| node.id == "ask").expect("ask node");
            let dependent = run
                .nodes
                .iter()
                .find(|node| node.id == "dependent")
                .expect("dependent node");
            assert_eq!(node.state, "parked");
            assert_eq!(node.summary.as_deref(), Some("Needs you: Which greeting?"));
            assert_eq!(node.attempts[0].outcome, "blocked");
            assert_eq!(dependent.state, "waiting");
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            let turn_id = node.attempts[0]
                .turn_id
                .as_deref()
                .expect("graph child turn id");
            assert!(stored.threads.iter().any(|thread| {
                thread.id == child_id
                    && thread
                        .messages
                        .iter()
                        .any(|message| message.id == turn_id && message.role == "user")
            }));
        }
        respond_bridge_clarification(&state, &child_id, "ask-1", "hello".into())
            .await
            .expect("answer question");
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let stored = store.state.lock().await;
                let run = stored
                    .runs
                    .iter()
                    .find(|run| run.thread_id == parent_id)
                    .expect("persisted graph");
                let node = run.nodes.iter().find(|node| node.id == "ask").expect("ask node");
                if node.state == "running"
                    && node.summary.is_none()
                    && node.attempts[0].outcome == "open"
                {
                    break;
                }
                drop(stored);
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
            .expect("node resumed after answer");
        let result = tokio::time::timeout(std::time::Duration::from_secs(10), task)
            .await
            .expect("graph completion")
            .expect("graph task")
            .expect("graph result");
        let result: Value = serde_json::from_str(&result).expect("graph JSON");
        assert_eq!(result["state"], "done");
        assert_eq!(result["verdict"], "PASS");
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        let stored = store.state.lock().await;
        let run = stored
            .runs
            .iter()
            .find(|run| run.thread_id == parent_id)
            .expect("completed graph");
        assert_eq!(run.nodes.iter().find(|node| node.id == "ask").unwrap().state, "done");
        assert_eq!(
            run.nodes.iter().find(|node| node.id == "dependent").unwrap().state,
            "done"
        );
        server.abort();
    }

    #[tokio::test]
    async fn plugin_tools_are_enabled_in_build_and_creator_and_load_skill_is_read_only() {
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        let example =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins/word-count");
        crate::plugin::install(&store, &example, false)
            .await
            .expect("install example plugin");
        crate::plugin::toggle(&store, "word-count", true)
            .await
            .expect("enable example plugin");
        let state = AppState {
            store: store.clone(),
            client: reqwest::Client::new(),
            team_client: reqwest::Client::new(),
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            ..AppState::test(store.clone())
        };
        let project = tempfile::tempdir().expect("project directory");
        let project_dir = project.path().to_string_lossy().into_owned();
        let mut notes = Vec::new();
        let build = agent_toolset(&state, Some(&project_dir), Mode::Build, &mut notes).await;
        assert!(
            build
                .targets
                .contains_key("plugin__word-count__count_words")
        );
        assert!(!build.targets.contains_key("plugin_manager"));
        assert!(build.targets.contains_key("load_skill"));
        assert!(build.targets.contains_key("terminal_list"));
        assert!(build.targets.contains_key("terminal_read"));
        assert!(build.targets.contains_key("terminal_send"));
        let prompt = agent_system_prompt(
            &state,
            &Thread::new("Thread".into(), Some(project_dir.clone()), Vec::new()),
        )
        .await
        .expect("skill prompt");
        assert!(prompt.contains("word-count"));
        assert!(prompt.contains("Use the word-count tool"));
        assert!(!prompt.contains("Use `plugin__word-count__count_words`"));
        let thread = Thread::new("Thread".into(), Some(project_dir.clone()), Vec::new());
        let provider = Provider {
            id: "provider".into(),
            kind: ProviderKind::Openai,
            name: "Provider".into(),
            enabled: true,
            base_url: Some("http://127.0.0.1".into()),
            api_key: None,
            models: vec!["model".into()],
            prices: Default::default(),
            cli: None,
            pool: None,
            limits: None,
        };
        let (sender, _receiver) = mpsc::unbounded_channel();
        let call = provider::ToolCall {
            id: "skill-call".into(),
            name: "load_skill".into(),
            arguments: serde_json::json!({"name":"word-count"}),
        };
        let context = AgentToolContext {
            state: &state,
            thread: &thread,
            provider: &provider,
            toolset: &build,
            sender: &sender,
            cancellation: &CancellationToken::new(),
        };
        let (ok, skill, _) =
            execute_agent_tool(&context, &call, &mut AgentToolRunState::default()).await;
        assert!(ok);
        assert!(skill.contains("plugin__word-count__count_words"));

        let mut plan_notes = Vec::new();
        let plan = agent_toolset(&state, Some(&project_dir), Mode::Plan, &mut plan_notes).await;
        assert!(!plan.targets.contains_key("plugin__word-count__count_words"));
        assert!(!plan.targets.contains_key("plugin_manager"));
        assert!(plan.targets.contains_key("load_skill"));
        assert!(!plan.targets.contains_key("terminal_list"));
        assert!(!plan.targets.contains_key("terminal_read"));
        assert!(!plan.targets.contains_key("terminal_send"));

        let mut creator_notes = Vec::new();
        let creator = agent_toolset(
            &state,
            Some(&project_dir),
            Mode::Creator,
            &mut creator_notes,
        )
        .await;
        assert!(creator.targets.contains_key("plugin_manager"));
        assert!(creator.targets.contains_key("terminal_list"));
        assert!(creator.targets.contains_key("terminal_read"));
        assert!(creator.targets.contains_key("terminal_send"));
        assert!(
            creator
                .targets
                .contains_key("plugin__word-count__count_words")
        );
        let creator_prompt = agent_system_prompt(
            &state,
            &Thread {
                mode: Mode::Creator,
                ..thread.clone()
            },
        )
        .await
        .expect("creator prompt");
        assert!(creator_prompt.contains("Creator mode: the user wants a Capri plugin. Load the plugin-development skill first, then build the plugin in .capri/plugins/<id>/ in this project, install it with plugin_manager, and test every new tool before you finish."));
        let builtin_call = provider::ToolCall {
            id: "builtin-skill".into(),
            name: "load_skill".into(),
            arguments: serde_json::json!({"name":"plugin-development"}),
        };
        let creator_thread = Thread {
            mode: Mode::Creator,
            ..thread.clone()
        };
        let context = AgentToolContext {
            state: &state,
            thread: &creator_thread,
            provider: &provider,
            toolset: &creator,
            sender: &sender,
            cancellation: &CancellationToken::new(),
        };
        let (ok, body, _) =
            execute_agent_tool(&context, &builtin_call, &mut AgentToolRunState::default()).await;
        assert!(ok);
        assert!(body.contains("Capri plugin"));

        crate::plugin::toggle(&store, "word-count", false)
            .await
            .expect("disable plugin");
        let mut disabled_notes = Vec::new();
        let disabled =
            agent_toolset(&state, Some(&project_dir), Mode::Build, &mut disabled_notes).await;
        assert!(
            !disabled
                .targets
                .contains_key("plugin__word-count__count_words")
        );
    }

    #[tokio::test]
    async fn creator_plugin_manager_install_is_approved_and_can_be_denied() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let source = project.path().join(".capri/plugins/approval-plugin");
        tokio::fs::create_dir_all(&source)
            .await
            .expect("plugin source");
        let manifest = serde_json::json!({
            "id":"approval-plugin",
            "name":"Approval Plugin",
            "version":"1.0.0",
            "description":"Approval test plugin.",
            "tools":[{
                "name":"run",
                "description":"Run a tool.",
                "command":["cat"],
                "input_schema":{"type":"object"}
            }],
            "skills":[],
            "mcp":[],
            "panels":[]
        });
        tokio::fs::write(
            source.join("capri-plugin.json"),
            serde_json::to_vec(&manifest).expect("manifest json"),
        )
        .await
        .expect("write manifest");
        let store = Store::open(data.path()).await.expect("store");
        let mut thread = Thread::new(
            "Thread".into(),
            Some(project.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        thread.id = "thread".into();
        thread.mode = Mode::Creator;
        store.state.lock().await.threads.push(thread.clone());
        let state = AppState {
            store: store.clone(),
            client: reqwest::Client::new(),
            team_client: reqwest::Client::new(),
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            ..AppState::test(store.clone())
        };
        let provider = Provider {
            id: "provider".into(),
            kind: ProviderKind::Openai,
            name: "Provider".into(),
            enabled: true,
            base_url: Some("http://127.0.0.1".into()),
            api_key: None,
            models: vec!["model".into()],
            prices: Default::default(),
            cli: None,
            pool: None,
            limits: None,
        };
        let mut notes = Vec::new();
        let toolset = agent_toolset(
            &state,
            thread.project_dir.as_deref(),
            Mode::Creator,
            &mut notes,
        )
        .await;
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let task_state = state.clone();
        let task_thread = thread.clone();
        let task_toolset = toolset;
        let task_sender = sender.clone();
        let task_provider = provider.clone();
        let task = tokio::spawn(async move {
            let context = AgentToolContext {
                state: &task_state,
                thread: &task_thread,
                provider: &task_provider,
                toolset: &task_toolset,
                sender: &task_sender,
                cancellation: &CancellationToken::new(),
            };
            execute_agent_tool(
                &context,
                &provider::ToolCall {
                    id: "install".into(),
                    name: "plugin_manager".into(),
                    arguments: serde_json::json!({
                        "action":"install",
                        "path":".capri/plugins/approval-plugin"
                    }),
                },
                &mut AgentToolRunState::default(),
            )
            .await
        });
        let approval: Value = serde_json::from_str(
            receiver
                .recv()
                .await
                .expect("approval event")
                .trim_start_matches("data: ")
                .trim(),
        )
        .expect("approval json");
        assert_eq!(approval["type"], "approval");
        assert_eq!(
            approval["args"]["manifest_summary"]["tools"][0]["argv"],
            serde_json::json!(["cat"])
        );
        respond_bridge_approval(&state, "thread", "install", false)
            .await
            .expect("deny plugin install");
        let (ok, output, refresh) = task.await.expect("plugin manager task");
        assert!(!ok);
        assert!(!refresh);
        assert!(output.contains("declined"));
        assert!(
            crate::plugin::list(&store)
                .await
                .expect("plugins")
                .is_empty()
        );

        let mut notes = Vec::new();
        let toolset = agent_toolset(
            &state,
            thread.project_dir.as_deref(),
            Mode::Creator,
            &mut notes,
        )
        .await;
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let task_state = state.clone();
        let task_thread = thread.clone();
        let task_provider = provider.clone();
        let task = tokio::spawn(async move {
            let context = AgentToolContext {
                state: &task_state,
                thread: &task_thread,
                provider: &task_provider,
                toolset: &toolset,
                sender: &sender,
                cancellation: &CancellationToken::new(),
            };
            execute_agent_tool(
                &context,
                &provider::ToolCall {
                    id: "install-approved".into(),
                    name: "plugin_manager".into(),
                    arguments: serde_json::json!({
                        "action":"install",
                        "path":".capri/plugins/approval-plugin"
                    }),
                },
                &mut AgentToolRunState::default(),
            )
            .await
        });
        let _approval = receiver.recv().await.expect("install approval");
        respond_bridge_approval(&state, "thread", "install-approved", true)
            .await
            .expect("approve plugin install");
        let (ok, output, refresh) = task.await.expect("approved plugin manager task");
        assert!(ok, "{output}");
        assert!(refresh);
        assert!(
            crate::plugin::list(&store)
                .await
                .expect("installed plugins")
                .iter()
                .any(|plugin| plugin.id == "approval-plugin" && plugin.enabled)
        );
    }

    #[tokio::test]
    async fn creator_plugin_manager_rejects_paths_outside_the_project() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let store = Store::open(data.path()).await.expect("store");
        let mut thread = Thread::new(
            "Thread".into(),
            Some(project.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        thread.id = "thread".into();
        thread.mode = Mode::Creator;
        store.state.lock().await.threads.push(thread.clone());
        let state = AppState {
            store: store.clone(),
            client: reqwest::Client::new(),
            team_client: reqwest::Client::new(),
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            ..AppState::test(store.clone())
        };
        let mut notes = Vec::new();
        let toolset = agent_toolset(
            &state,
            thread.project_dir.as_deref(),
            Mode::Creator,
            &mut notes,
        )
        .await;
        let provider = Provider {
            id: "provider".into(),
            kind: ProviderKind::Openai,
            name: "Provider".into(),
            enabled: true,
            base_url: Some("http://127.0.0.1".into()),
            api_key: None,
            models: vec!["model".into()],
            prices: Default::default(),
            cli: None,
            pool: None,
            limits: None,
        };
        let (sender, _receiver) = mpsc::unbounded_channel();
        let context = AgentToolContext {
            state: &state,
            thread: &thread,
            provider: &provider,
            toolset: &toolset,
            sender: &sender,
            cancellation: &CancellationToken::new(),
        };
        let (ok, output, _) = execute_agent_tool(
            &context,
            &provider::ToolCall {
                id: "install".into(),
                name: "plugin_manager".into(),
                arguments: serde_json::json!({"action":"install","path":"../outside"}),
            },
            &mut AgentToolRunState::default(),
        )
        .await;
        assert!(!ok);
        assert!(output.contains("project-relative"));
        assert!(
            crate::plugin::list(&store)
                .await
                .expect("plugins")
                .is_empty()
        );
    }

    #[tokio::test]
    async fn creator_install_exposes_the_plugin_tool_on_the_next_model_step() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let source = project.path().join(".capri/plugins/same-turn");
        tokio::fs::create_dir_all(&source)
            .await
            .expect("plugin source");
        let manifest = serde_json::json!({
            "id":"same-turn",
            "name":"Same Turn",
            "version":"1.0.0",
            "description":"Same turn test.",
            "tools":[{
                "name":"echo",
                "description":"Echo JSON input.",
                "command":["cat"],
                "input_schema":{"type":"object"}
            }],
            "skills":[],
            "mcp":[],
            "panels":[]
        });
        tokio::fs::write(
            source.join("capri-plugin.json"),
            serde_json::to_vec(&manifest).expect("manifest json"),
        )
        .await
        .expect("write manifest");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let requests = Arc::new(AtomicUsize::new(0));
        let saw_plugin_tool = Arc::new(AtomicBool::new(false));
        let saw_thought_signature = Arc::new(AtomicBool::new(false));
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let requests = Arc::clone(&requests);
                let saw_plugin_tool = Arc::clone(&saw_plugin_tool);
                let saw_thought_signature = Arc::clone(&saw_thought_signature);
                move |Json(body): Json<Value>| {
                    let step = requests.fetch_add(1, Ordering::SeqCst);
                    if step == 1 {
                        saw_plugin_tool.store(
                            body["tools"].as_array().is_some_and(|tools| {
                                tools.iter().any(|tool| {
                                    tool["function"]["name"] == "plugin__same-turn__echo"
                                })
                            }),
                            Ordering::SeqCst,
                        );
                        saw_thought_signature.store(
                            body["messages"].as_array().is_some_and(|messages| {
                                messages.iter().any(|message| {
                                    message["role"] == "assistant"
                                        && message["tool_calls"][0]["extra_content"]["google"]
                                            ["thought_signature"]
                                            == "opaque-signature"
                                })
                            }),
                            Ordering::SeqCst,
                        );
                    }
                    async move {
                        let stream = match step {
                            0 => r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"install","type":"function","extra_content":{"google":{"thought_signature":"opaque-signature"}},"function":{"name":"plugin_manager","arguments":"{\"action\":\"install\",\"path\":\".capri/plugins/same-turn\"}"}}]}}]}

data: [DONE]

"#,
                            1 => r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"plugin-tool","type":"function","function":{"name":"plugin__same-turn__echo","arguments":"{\"value\":\"ok\"}"}}]}}]}

data: [DONE]

"#,
                            _ => "data: {\"choices\":[{\"delta\":{\"content\":\"Plugin tested.\"}}]}\n\ndata: [DONE]\n\n",
                        };
                        Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from(stream))
                            .expect("fake response")
                    }
                }
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let store = Store::open(data.path()).await.expect("store");
        let route = vec![RouteEntry {
            provider_id: "mock".into(),
            model: "m".into(),
        }];
        let mut thread = Thread::new(
            "Thread".into(),
            Some(project.path().to_string_lossy().into_owned()),
            route.clone(),
        );
        thread.id = "thread".into();
        thread.mode = Mode::Creator;
        thread.auto_approve = true;
        thread.autonomy = crate::store::Autonomy::High;
        thread
            .messages
            .push(stored_message("user", "user", "Install and test it."));
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "mock".into(),
                kind: ProviderKind::Openai,
                name: "Mock".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["m".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.threads.push(thread.clone());
            store.save(&stored).await.expect("save fixture");
        }
        let state = AppState {
            store: store.clone(),
            client: reqwest::Client::new(),
            team_client: reqwest::Client::new(),
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            ..AppState::test(store.clone())
        };
        let (sender, _receiver) = mpsc::unbounded_channel();
        run_route(state, thread, route, sender, CancellationToken::new()).await;
        assert!(saw_plugin_tool.load(Ordering::SeqCst));
        assert!(saw_thought_signature.load(Ordering::SeqCst));
        let stored = store.state.lock().await;
        let assistant = stored.threads[0]
            .messages
            .last()
            .expect("assistant response");
        assert_eq!(assistant.content, "Plugin tested.");
        assert!(
            assistant
                .tools
                .iter()
                .any(|tool| tool.name == "plugin__same-turn__echo" && tool.ok)
        );
        server.abort();
    }

    #[tokio::test]
    async fn plugin_tool_waits_for_approval_and_returns_a_denial_to_the_model() {
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        let source = tempfile::tempdir().expect("plugin source");
        let manifest = serde_json::json!({
            "id":"approval-plugin",
            "name":"Approval Plugin",
            "version":"1.0.0",
            "description":"Approval test plugin.",
            "tools":[{
                "name":"run",
                "description":"Run an approved command.",
                "command":["node","-e","process.stdout.write('ran')"],
                "input_schema":{"type":"object"}
            }],
            "skills":[],
            "mcp":[],
            "panels":[]
        });
        tokio::fs::write(
            source.path().join("capri-plugin.json"),
            serde_json::to_vec(&manifest).expect("manifest json"),
        )
        .await
        .expect("write manifest");
        crate::plugin::install(&store, source.path(), false)
            .await
            .expect("install plugin");
        crate::plugin::toggle(&store, "approval-plugin", true)
            .await
            .expect("enable plugin");

        let mut thread = Thread::new(
            "Thread".into(),
            Some(source.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        thread.id = "thread".into();
        store.state.lock().await.threads.push(thread.clone());
        let state = AppState {
            store: store.clone(),
            client: reqwest::Client::new(),
            team_client: reqwest::Client::new(),
            team_locks: new_team_thread_locks(),
            running: Arc::new(Mutex::new(HashMap::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            session_auto_approve: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            cooldowns: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            clarifications: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            ..AppState::test(store.clone())
        };
        let provider = Provider {
            id: "provider".into(),
            kind: ProviderKind::Openai,
            name: "Provider".into(),
            enabled: true,
            base_url: Some("http://127.0.0.1".into()),
            api_key: None,
            models: vec!["model".into()],
            prices: Default::default(),
            cli: None,
            pool: None,
            limits: None,
        };
        let cancellation = CancellationToken::new();
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let task_state = state.clone();
        let task_thread = thread.clone();
        let task_project = thread.project_dir.clone().expect("project directory");
        let task_provider = provider.clone();
        let task_sender = sender.clone();
        let task_cancellation = cancellation.clone();
        let call = provider::ToolCall {
            id: "call".into(),
            name: "plugin__approval-plugin__run".into(),
            arguments: serde_json::json!({}),
        };
        let task = tokio::spawn(async move {
            let mut notes = Vec::new();
            let toolset =
                agent_toolset(&task_state, Some(&task_project), Mode::Build, &mut notes).await;
            let context = AgentToolContext {
                state: &task_state,
                thread: &task_thread,
                provider: &task_provider,
                toolset: &toolset,
                sender: &task_sender,
                cancellation: &task_cancellation,
            };
            execute_agent_tool(&context, &call, &mut AgentToolRunState::default()).await
        });
        let approval: Value = serde_json::from_str(
            receiver
                .recv()
                .await
                .expect("approval event")
                .trim_start_matches("data: ")
                .trim(),
        )
        .expect("approval json");
        assert_eq!(approval["type"], "approval");
        assert_eq!(approval["name"], "plugin__approval-plugin__run");
        respond_bridge_approval(&state, "thread", "call", false)
            .await
            .expect("deny plugin tool");
        let (ok, output, _) = task.await.expect("tool task");
        assert!(!ok);
        assert!(output.contains("declined"));
        let result: Value = serde_json::from_str(
            receiver
                .recv()
                .await
                .expect("tool result event")
                .trim_start_matches("data: ")
                .trim(),
        )
        .expect("tool result json");
        assert_eq!(result["type"], "tool_result");
        assert_eq!(result["ok"], false);
        assert!(
            result["output"]
                .as_str()
                .unwrap_or_default()
                .contains("declined")
        );
    }
}
