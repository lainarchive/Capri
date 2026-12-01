use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path as PathParam, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{io::AsyncReadExt, process::Command};
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::sync::oneshot;
use tokio_stream::{StreamExt, wrappers::UnboundedReceiverStream};
use uuid::Uuid;

use crate::{
    Error, Result, mcp,
    provider::{self, ChatMessage, ProviderKind, ProviderView},
    store::{
        ChatMessage as StoredMessage, McpServer, McpTransport, Provider, RouteEntry, Store, Thread,
        ToolRun, now_ms,
    },
};

const BODY_LIMIT: usize = 2 * 1024 * 1024;
const READ_FILE_MAX_BYTES: usize = 256 * 1024;
const READ_FILE_TRUNCATION: &str = "\n[truncated]";
type ApprovalKey = (String, String);
type ApprovalMap = Arc<tokio::sync::Mutex<HashMap<ApprovalKey, oneshot::Sender<bool>>>>;

#[derive(Clone)]
struct AppState {
    store: Store,
    client: reqwest::Client,
    running: Arc<Mutex<HashSet<String>>>,
    approvals: ApprovalMap,
}

struct RunningGuard {
    running: Arc<Mutex<HashSet<String>>>,
    thread_id: String,
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        lock_running(&self.running).remove(&self.thread_id);
    }
}

fn lock_running(running: &Mutex<HashSet<String>>) -> std::sync::MutexGuard<'_, HashSet<String>> {
    match running.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub fn router(store: Store, allowed_hosts: Vec<String>) -> Result<Router> {
    let client = reqwest::Client::builder()
        .connect_timeout(provider::CONNECT_TIMEOUT)
        .read_timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let state = AppState {
        store,
        client,
        running: Arc::new(Mutex::new(HashSet::new())),
        approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
    };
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
        .route("/api/health", get(health))
        .route("/api/providers", get(list_providers).post(create_provider))
        .route("/api/providers/test", post(test_provider))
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
        .route("/api/threads", get(list_threads).post(create_thread))
        .route(
            "/api/threads/{id}",
            get(get_thread).patch(patch_thread).delete(delete_thread),
        )
        .route("/api/threads/{id}/messages", post(post_message))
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
        let (status, message) = match self.0 {
            Error::Invalid(message) => (StatusCode::BAD_REQUEST, message),
            Error::NotFound(message) => (StatusCode::NOT_FOUND, message),
            Error::Busy(message) => (StatusCode::CONFLICT, message),
            Error::Upstream(message) => (StatusCode::BAD_GATEWAY, message),
            Error::ProviderStatus { message, .. } => (StatusCode::BAD_GATEWAY, message),
            Error::Http(_) => (StatusCode::BAD_GATEWAY, "Provider request failed.".into()),
            Error::Io(_) | Error::Json(_) => {
                (StatusCode::BAD_GATEWAY, "Storage operation failed.".into())
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

async fn list_providers(State(state): State<AppState>) -> Json<Vec<ProviderView>> {
    let providers = state.store.state.lock().await.providers.clone();
    let mut views: Vec<_> = providers.iter().map(provider::view).collect();
    views.extend(
        provider::cli_providers()
            .iter()
            .map(|(provider, available)| ProviderView::from_provider(provider, *available)),
    );
    Json(views)
}

#[derive(Deserialize)]
struct CreateProvider {
    kind: ProviderKind,
    name: String,
    base_url: String,
    api_key: Option<String>,
    models: Option<Vec<String>>,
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
        base_url: Some(input.base_url),
        api_key: input.api_key.filter(|key| !key.is_empty()),
        models: input.models.unwrap_or_default(),
        cli: None,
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

#[derive(Deserialize)]
struct PatchProvider {
    name: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
    models: Option<Vec<String>>,
}

async fn patch_provider(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<PatchProvider>,
) -> std::result::Result<Json<ProviderView>, ApiError> {
    let mut stored = state.store.state.lock().await;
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
    if let Some(api_key) = input.api_key {
        provider.api_key = (!api_key.is_empty()).then_some(api_key);
    }
    if let Some(models) = input.models {
        provider.models = models;
    }
    let view = provider::view(provider);
    state.store.save(&stored).await?;
    Ok(Json(view))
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
    let mut candidate = stored.providers[index].clone();
    drop(stored);

    candidate.models = provider::fetch_models(&state.client, &candidate).await?;
    stored = state.store.state.lock().await;
    let current = stored
        .providers
        .iter_mut()
        .find(|provider| provider.id == id)
        .ok_or_else(|| Error::NotFound("Provider not found.".into()))?;
    current.models = candidate.models;
    let view = provider::view(current);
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
        base_url: Some(input.base_url),
        api_key: input.api_key,
        models: Vec::new(),
        cli: None,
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

fn patch_mcp_transport(
    current: &McpTransport,
    patch: PatchMcpTransport,
) -> Result<McpTransport> {
    let transport = match (current, patch) {
        (
            McpTransport::Stdio {
                command,
                args,
                env,
            },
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
            command: command
                .ok_or_else(|| Error::Invalid("MCP command is required.".into()))?,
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
struct PatchThread {
    title: Option<String>,
    project_dir: Option<String>,
    auto_approve: Option<bool>,
    route: Option<Vec<RouteEntry>>,
}

async fn patch_thread(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<PatchThread>,
) -> std::result::Result<Json<Thread>, ApiError> {
    let mut stored = state.store.state.lock().await;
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
    if let Some(auto_approve) = input.auto_approve {
        thread.auto_approve = auto_approve;
    }
    if let Some(route) = input.route {
        thread.route = route;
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
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct PostMessage {
    content: String,
    route: Option<Vec<RouteEntry>>,
}

async fn post_message(
    State(state): State<AppState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<PostMessage>,
) -> std::result::Result<Response, ApiError> {
    if input.content.trim().is_empty() {
        return Err(Error::Invalid("Message content is required.".into()).into());
    }
    let running_guard = {
        let mut running = lock_running(&state.running);
        if !running.insert(id.clone()) {
            return Err(Error::Busy("This thread is already running.".into()).into());
        }
        RunningGuard {
            running: Arc::clone(&state.running),
            thread_id: id.clone(),
        }
    };
    let (thread, route) = {
        let mut stored = state.store.state.lock().await;
        let thread = stored
            .threads
            .iter_mut()
            .find(|thread| thread.id == id)
            .ok_or_else(|| Error::NotFound("Thread not found.".into()))?;
        let route = input.route.unwrap_or_else(|| thread.route.clone());
        let now = now_ms();
        if thread.title.is_empty() {
            thread.title = input.content.chars().take(48).collect();
        }
        thread.route = route.clone();
        thread.updated_at = now;
        thread.messages.push(StoredMessage {
            id: Uuid::new_v4().to_string(),
            role: "user".into(),
            content: input.content,
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            created_at: now,
        });
        let thread = thread.clone();
        state.store.save(&stored).await?;
        (thread, route)
    };

    let (sender, receiver) = mpsc::unbounded_channel::<String>();
    let user_message = thread.messages.last().cloned();
    if let Some(message) = user_message {
        emit(&sender, json!({ "type": "user", "message": message }));
    }
    let task_sender = sender.clone();
    tokio::spawn(async move {
        let _running_guard = running_guard;
        run_route(state, thread, route, task_sender).await;
    });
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
}

#[derive(Clone)]
enum ToolTarget {
    Builtin(BuiltinTool),
    Mcp { server_id: String, tool_name: String },
}

struct AgentToolset {
    definitions: Vec<provider::ProviderTool>,
    targets: HashMap<String, ToolTarget>,
    connections: HashMap<String, mcp::Connection>,
    servers: HashMap<String, McpServer>,
}

struct AgentOutcome {
    content: String,
    tools: Vec<ToolRun>,
}

#[derive(Default)]
struct AgentToolRunState {
    tools: Vec<ToolRun>,
    tools_ran: bool,
}

struct AgentFailure {
    error: Error,
    content: String,
    tools: Vec<ToolRun>,
    tools_ran: bool,
}

fn builtin_definitions() -> [(BuiltinTool, provider::ProviderTool); 4] {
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
    ]
}

async fn agent_toolset(
    state: &AppState,
    project_dir: Option<&str>,
    notes: &mut Vec<String>,
) -> AgentToolset {
    let mut toolset = AgentToolset {
        definitions: Vec::new(),
        targets: HashMap::new(),
        connections: HashMap::new(),
        servers: HashMap::new(),
    };
    let mut aliases = HashSet::new();
    if project_dir.is_some() {
        for (target, definition) in builtin_definitions() {
            toolset
                .targets
                .insert(definition.name.clone(), ToolTarget::Builtin(target));
            toolset.definitions.push(definition);
        }
    }
    let servers = state.store.state.lock().await.mcp_servers.clone();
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
                description: tool.description.map_or_else(String::new, |text| text.to_string()),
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
    };
    state.approvals.lock().await.remove(&key);
    allowed
}

async fn thread_auto_approve(state: &AppState, thread_id: &str) -> bool {
    state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| thread.id == thread_id)
        .is_some_and(|thread| thread.auto_approve)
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

async fn canonical_project_path(project_dir: &str, input: &str) -> Result<(PathBuf, PathBuf)> {
    let path = Path::new(input);
    if path.is_absolute() {
        return Err(Error::Invalid("Tool paths must be relative to the project.".into()));
    }
    let root = tokio::fs::canonicalize(project_dir)
        .await
        .map_err(|_| Error::Invalid("Project folder not found.".into()))?;
    let target = root.join(path);
    Ok((root, target))
}

async fn run_builtin(
    tool: BuiltinTool,
    args: &Value,
    project_dir: &str,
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
                run_project_command(project_dir, command).await
            }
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

async fn run_project_command(project_dir: &str, command: &str) -> Result<String> {
    #[cfg(windows)]
    let shell = ("cmd", "/C");
    #[cfg(not(windows))]
    let shell = ("sh", "-c");
    let mut child = Command::new(shell.0)
        .arg(shell.1)
        .arg(command)
        .current_dir(project_dir)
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
        let status =
            status.map_err(|_| Error::Upstream("Project command failed.".into()))?;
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
    tokio::time::timeout(Duration::from_secs(120), execution)
        .await
        .map_err(|_| Error::Upstream("Project command timed out.".into()))?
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
    state: &AppState,
    thread: &Thread,
    provider: &Provider,
    call: &provider::ToolCall,
    toolset: &AgentToolset,
    sender: &UnboundedSender<String>,
    execution: &mut AgentToolRunState,
) -> (bool, String) {
    let auto_approve = thread_auto_approve(state, &thread.id).await;
    let target = toolset.targets.get(&call.name);
    let safe_args = redact_tool_args(&call.arguments, provider.api_key.as_deref());
    let requires_approval = match target {
        Some(ToolTarget::Builtin(BuiltinTool::ReadFile | BuiltinTool::ListDir)) => false,
        Some(_) => true,
        None => false,
    };
    if requires_approval
        && !auto_approve
        && !request_tool_approval(
            state,
            &thread.id,
            &call.id,
            &call.name,
            &safe_args,
            sender,
        )
        .await
    {
        let output = "The user declined this tool call.".to_owned();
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
        return (false, output);
    }

    emit(
        sender,
        json!({"type":"tool","id":call.id,"name":call.name,"args":safe_args}),
    );
    let result = match target {
        Some(ToolTarget::Builtin(tool)) => {
            if let Some(project_dir) = thread.project_dir.as_deref() {
                execution.tools_ran = true;
                run_builtin(*tool, &call.arguments, project_dir).await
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
    };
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
    (result.ok, result.output)
}

async fn run_agent_attempt(
    state: &AppState,
    provider: &Provider,
    model: &str,
    thread: &Thread,
    toolset: &AgentToolset,
    attempt_notes: &mut Vec<String>,
    sender: &UnboundedSender<String>,
) -> std::result::Result<AgentOutcome, AgentFailure> {
    let mut conversation: Vec<Value> = thread
        .messages
        .iter()
        .filter(|message| !message.content.trim().is_empty())
        .map(|message| json!({"role":message.role,"content":message.content}))
        .collect();
    let mut content = String::new();
    let mut execution = AgentToolRunState::default();
    let mut disable_tools = false;

    for step_index in 0..=25 {
        let offered_tools: &[provider::ProviderTool] = if disable_tools {
            &[]
        } else {
            &toolset.definitions
        };
        let mut step = provider::stream_agent_step(
            &state.client,
            provider,
            model,
            &conversation,
            offered_tools,
            {
                let sender = sender.clone();
                move |text| emit(&sender, json!({"type":"delta","text":text}))
            },
        )
        .await;
        if step_index == 0
            && !disable_tools
            && !toolset.definitions.is_empty()
            && matches!(
                &step,
                Err(Error::ProviderStatus { status, .. }) if (400..=499).contains(status)
            )
        {
            attempt_notes.push("Provider rejected tool definitions; retried without tools.".into());
            disable_tools = true;
            step = provider::stream_agent_step(
                &state.client,
                provider,
                model,
                &conversation,
                &[],
                {
                    let sender = sender.clone();
                    move |text| emit(&sender, json!({"type":"delta","text":text}))
                },
            )
            .await;
        }
        let step = match step {
            Ok(step) => step,
            Err(error) => {
                return Err(AgentFailure {
                    error,
                    content,
                    tools: execution.tools,
                    tools_ran: execution.tools_ran,
                });
            }
        };
        content.push_str(&step.text);
        if step.tool_calls.is_empty() {
            return Ok(AgentOutcome {
                content,
                tools: execution.tools,
            });
        }
        if disable_tools {
            return Err(AgentFailure {
                error: Error::Upstream("Provider returned tool calls after retrying without tools.".into()),
                content,
                tools: execution.tools,
                tools_ran: execution.tools_ran,
            });
        }
        if step_index == 25 {
            return Err(AgentFailure {
                error: Error::Upstream("Stopped after 25 tool steps.".into()),
                content,
                tools: execution.tools,
                tools_ran: execution.tools_ran,
            });
        }
        match provider.kind {
            ProviderKind::Openai => conversation.push(json!({
                "role":"assistant",
                "content": if step.text.is_empty() { Value::Null } else { Value::String(step.text) },
                "tool_calls": step.tool_calls.iter().map(|call| json!({
                    "id":call.id,
                    "type":"function",
                    "function":{"name":call.name,"arguments":call.arguments.to_string()},
                })).collect::<Vec<_>>(),
            })),
            ProviderKind::Anthropic => {
                let mut blocks = Vec::new();
                if !step.text.is_empty() {
                    blocks.push(json!({"type":"text","text":step.text}));
                }
                blocks.extend(step.tool_calls.iter().map(|call| json!({
                    "type":"tool_use",
                    "id":call.id,
                    "name":call.name,
                    "input":call.arguments,
                })));
                conversation.push(json!({"role":"assistant","content":blocks}));
            }
            ProviderKind::Cli => {}
        }
        let mut anthropic_results = Vec::new();
        for call in step.tool_calls {
            let (ok, output) = execute_agent_tool(
                state,
                thread,
                provider,
                &call,
                toolset,
                sender,
                &mut execution,
            )
            .await;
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
        content,
        tools: execution.tools,
        tools_ran: execution.tools_ran,
    })
}

async fn run_route(
    state: AppState,
    thread: Thread,
    route: Vec<RouteEntry>,
    sender: UnboundedSender<String>,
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
    let messages: Vec<_> = thread
        .messages
        .iter()
        .map(|message| ChatMessage {
            role: message.role.clone(),
            content: message.content.clone(),
        })
        .collect();
    let cwd = thread
        .project_dir
        .as_deref()
        .map(Path::new)
        .filter(|directory| directory.is_dir());
    let mut notes = Vec::new();
    let mut toolset: Option<Arc<AgentToolset>> = None;

    for (index, entry) in route.iter().enumerate() {
        if sender.is_closed() {
            return;
        }
        let candidate = {
            let stored = state.store.state.lock().await;
            stored
                .providers
                .iter()
                .find(|provider| provider.id == entry.provider_id)
                .cloned()
                .map(|provider| (provider, true))
                .or_else(|| provider::cli_provider(&entry.provider_id))
        };
        let Some((candidate, available)) = candidate else {
            let error = "Provider not found.".to_owned();
            notes.push(format!("{}: {error}", entry.provider_id));
            if index + 1 < route.len() {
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
            if index + 1 < route.len() {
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
            if index + 1 < route.len() {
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
        if candidate.kind != ProviderKind::Cli && toolset.is_none() {
            toolset = tokio::select! {
                tools = agent_toolset(&state, thread.project_dir.as_deref(), &mut notes) => {
                    Some(Arc::new(tools))
                },
                _ = sender.closed() => return,
            };
        }
        let attempt_toolset = toolset.clone();

        let started = Instant::now();
        let sender_for_delta = sender.clone();
        let request = async {
            if candidate.kind == ProviderKind::Cli {
                provider::stream_chat(
                    &state.client,
                    &candidate,
                    &entry.model,
                    &messages,
                    cwd,
                    move |text| {
                        emit(&sender_for_delta, json!({ "type": "delta", "text": text }))
                    },
                )
                .await
                .map(|content| AgentOutcome {
                    content,
                    tools: Vec::new(),
                })
                .map_err(|error| AgentFailure {
                    error,
                    content: String::new(),
                    tools: Vec::new(),
                    tools_ran: false,
                })
            } else {
                match attempt_toolset.as_deref() {
                    Some(toolset) => {
                        run_agent_attempt(
                            &state,
                            &candidate,
                            &entry.model,
                            &thread,
                            toolset,
                            &mut notes,
                            &sender,
                        )
                        .await
                    }
                    None => Err(AgentFailure {
                        error: Error::Upstream("Agent tools are unavailable.".into()),
                        content: String::new(),
                        tools: Vec::new(),
                        tools_ran: false,
                    }),
                }
            }
        };
        let result = tokio::select! {
            result = request => result,
            _ = sender.closed() => return,
        };
        match result {
            Ok(outcome) => {
                let now = now_ms();
                let assistant = StoredMessage {
                    id: Uuid::new_v4().to_string(),
                    role: "assistant".into(),
                    content: outcome.content,
                    provider_id: Some(candidate.id),
                    provider_name: Some(candidate.name),
                    model: Some(entry.model.clone()),
                    duration_ms: Some(
                        started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
                    ),
                    notes,
                    tools: outcome.tools,
                    created_at: now,
                };
                let mut stored = state.store.state.lock().await;
                if let Some(current) = stored
                    .threads
                    .iter_mut()
                    .find(|current| current.id == thread.id)
                {
                    current.messages.push(assistant.clone());
                    current.updated_at = now;
                    if state.store.save(&stored).await.is_err() {
                        emit(
                            &sender,
                            json!({ "type": "error", "error": "Could not save the assistant response." }),
                        );
                        return;
                    }
                    emit(&sender, json!({ "type": "done", "message": assistant }));
                } else {
                    emit(
                        &sender,
                        json!({ "type": "error", "error": "Thread not found." }),
                    );
                }
                return;
            }
            Err(failure) => {
                let error = failure.error.to_string();
                notes.push(format!("{}: {error}", candidate.name));
                if failure.tools_ran {
                    let now = now_ms();
                    let assistant = StoredMessage {
                        id: Uuid::new_v4().to_string(),
                        role: "assistant".into(),
                        content: failure.content,
                        provider_id: Some(candidate.id),
                        provider_name: Some(candidate.name),
                        model: Some(entry.model.clone()),
                        duration_ms: Some(
                            started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
                        ),
                        notes,
                        tools: failure.tools,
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
                        if state.store.save(&stored).await.is_err() {
                            emit(
                                &sender,
                                json!({"type":"error","error":"Could not save the assistant response."}),
                            );
                            return;
                        }
                    }
                    emit(&sender, json!({"type":"error","error":error}));
                    return;
                }
                if index + 1 < route.len() {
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

fn emit(sender: &UnboundedSender<String>, event: Value) {
    let _ = sender.send(format!("data: {event}\n\n"));
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
        store::{Provider, Thread},
    };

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
        validate_project_dir(ProviderKind::Cli, Some(directory.path().to_str().expect("path")))
            .expect("existing directory");
    }

    #[test]
    fn read_file_output_is_limited_to_256_kb_with_marker() {
        let output = truncate_read_file("a".repeat(READ_FILE_MAX_BYTES + 32));
        assert_eq!(output.len(), READ_FILE_MAX_BYTES);
        assert!(output.ends_with(READ_FILE_TRUNCATION));
    }

    #[tokio::test]
    async fn auto_approve_is_read_from_the_store_for_each_tool_call() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store");
        let mut thread = Thread::new("Thread".into(), None, Vec::new());
        thread.id = "thread".into();
        store.state.lock().await.threads.push(thread);
        let state = AppState {
            store: store.clone(),
            client: reqwest::Client::new(),
            running: Arc::new(Mutex::new(HashSet::new())),
            approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        };

        assert!(!thread_auto_approve(&state, "thread").await);
        let mut stored = store.state.lock().await;
        stored.threads[0].auto_approve = true;
        drop(stored);
        assert!(thread_auto_approve(&state, "thread").await);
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
        let running = Arc::new(Mutex::new(HashSet::from(["thread".to_owned()])));
        drop(RunningGuard {
            running: Arc::clone(&running),
            thread_id: "thread".into(),
        });
        assert!(!lock_running(&running).contains("thread"));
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
        let running = Arc::new(Mutex::new(HashSet::from(["thread".to_owned()])));
        let app = Router::new()
            .route("/api/threads/{id}/messages", post(post_message))
            .with_state(AppState {
                store: store.clone(),
                client: reqwest::Client::new(),
                running,
                approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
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
        let app = router(store, vec!["relay.example".into()]).expect("router");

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
            request_health(app.clone(), Some("relay.example:5173")).await,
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
        tokio::fs::create_dir(&project).await.expect("project directory");
        tokio::fs::write(directory.path().join("secret.txt"), "secret")
            .await
            .expect("outside file");
        let result = run_builtin(
            BuiltinTool::ReadFile,
            &serde_json::json!({"path":"../secret.txt"}),
            project.to_str().expect("project path"),
        )
        .await;
        assert!(!result.ok);
        assert_eq!(result.output, "Invalid request: Tool path escapes the project.");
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
        store
            .state
            .lock()
            .await
            .mcp_servers
            .push(server.clone());
        let app = Router::new()
            .route("/api/mcp/{id}/tools", post(list_mcp_tools))
            .with_state(AppState {
                store: store.clone(),
                client: reqwest::Client::new(),
                running: Arc::new(Mutex::new(HashSet::new())),
                approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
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
        tokio::fs::create_dir(&project).await.expect("project directory");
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
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            created_at: now_ms(),
        });
        thread.messages.push(StoredMessage {
            id: "user".into(),
            role: "user".into(),
            content: "List project files".into(),
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            created_at: now_ms(),
        });
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "mock".into(),
                kind: ProviderKind::Openai,
                name: "Mock".into(),
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["m".into()],
                cli: None,
            });
            stored.threads.push(thread.clone());
            store.save(&stored).await.expect("save fixture");
        }
        let (sender, _receiver) = mpsc::unbounded_channel();
        run_route(
            AppState {
                store: store.clone(),
                client: reqwest::Client::new(),
                running: Arc::new(Mutex::new(HashSet::new())),
                approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            },
            thread,
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
            sender,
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
    async fn retries_first_tool_request_without_tools_after_a_client_error() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project).await.expect("project directory");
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
            provider_id: None,
            provider_name: None,
            model: None,
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            created_at: now_ms(),
        });
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(Provider {
                id: "mock".into(),
                kind: ProviderKind::Openai,
                name: "Mock".into(),
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["m".into()],
                cli: None,
            });
            stored.threads.push(thread.clone());
            store.save(&stored).await.expect("save fixture");
        }
        let (sender, _receiver) = mpsc::unbounded_channel();
        run_route(
            AppState {
                store: store.clone(),
                client: reqwest::Client::new(),
                running: Arc::new(Mutex::new(HashSet::new())),
                approvals: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            },
            thread,
            vec![RouteEntry {
                provider_id: "mock".into(),
                model: "m".into(),
            }],
            sender,
        )
        .await;

        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        assert!(retried_without_tools.load(Ordering::SeqCst));
        let stored = store.state.lock().await;
        let assistant = stored.threads[0].messages.last().expect("assistant message");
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
            base_url: Some("http://127.0.0.1:9/v1".into()),
            api_key: None,
            models: vec!["m".into()],
            cli: None,
        });
        state.providers.push(Provider {
            id: "working".into(),
            kind: ProviderKind::Openai,
            name: "Working".into(),
            base_url: Some(format!("http://{address}/v1")),
            api_key: None,
            models: vec!["m".into()],
            cli: None,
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
            ["user", "attempt", "fallback", "attempt", "delta", "done"]
        );
        assert_eq!(events[4]["text"], "hello");
        assert_eq!(events[2]["error"], "Could not connect to 127.0.0.1.");
        assert_eq!(
            events[5]["message"]["notes"][0],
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
}
