use std::{
    collections::HashSet,
    convert::Infallible,
    path::Path,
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
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio_stream::{StreamExt, wrappers::UnboundedReceiverStream};
use uuid::Uuid;

use crate::{
    Error, Result,
    provider::{self, ChatMessage, ProviderKind, ProviderView},
    store::{ChatMessage as StoredMessage, Provider, RouteEntry, Store, Thread, now_ms},
};

const BODY_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Clone)]
struct AppState {
    store: Store,
    client: reqwest::Client,
    running: Arc<Mutex<HashSet<String>>>,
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

fn validate_project_dir(kind: ProviderKind, project_dir: Option<&str>) -> Result<()> {
    if kind == ProviderKind::Cli
        && let Some(dir) = project_dir
        && !Path::new(dir).is_dir()
    {
        return Err(Error::Invalid(format!("Project folder {dir} not found.")));
    }
    Ok(())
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

        let started = Instant::now();
        let sender_for_delta = sender.clone();
        let request = provider::stream_chat(
            &state.client,
            &candidate,
            &entry.model,
            &messages,
            cwd,
            move |text| emit(&sender_for_delta, json!({ "type": "delta", "text": text })),
        );
        let result = tokio::select! {
            result = request => result,
            _ = sender.closed() => return,
        };
        match result {
            Ok(content) => {
                let now = now_ms();
                let assistant = StoredMessage {
                    id: Uuid::new_v4().to_string(),
                    role: "assistant".into(),
                    content,
                    provider_id: Some(candidate.id),
                    provider_name: Some(candidate.name),
                    model: Some(entry.model.clone()),
                    duration_ms: Some(
                        started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
                    ),
                    notes,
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
            Err(error) => {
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
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
        routing::post,
    };
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;
    use crate::{provider::ProviderKind, store::Thread};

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
