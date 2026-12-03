use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::{
    extract::{
        Extension, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, Uri, header::{HOST, ORIGIN}},
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    api::{AppState, PostMessage},
    plugin, plugin_store,
    store::{Agent, GraphComment, GraphNode, GraphRun, Image, Mode, RouteEntry, Store, Thread},
};

type BridgeError = (&'static str, String);

pub const UNSUPPORTED_OPS: &[&str] = &[
    "elsewhere.list",
    "bots.platforms",
    "bots.routes",
    "bots.routes_set",
    "links.places",
    "computer.status",
    "computer.bot",
    "computer.toggle",
    "computer.install",
    "computer.grant",
    "voice.speak",
    "peers.probe",
    "peers.attach",
    "peers.detach",
    "plugins.update",
    "runs.cli",
    "cli.title",
    "runs.prs",
    "kanban.unblock",
    "bots.kanban_board",
];

#[derive(Clone, Default)]
struct BridgeRuntime {
    inner: Arc<Mutex<RuntimeState>>,
    #[cfg(test)]
    store_index_url: Option<String>,
}

#[derive(Default)]
struct RuntimeState {
    active: HashSet<String>,
    queued: HashMap<String, VecDeque<QueuedMessage>>,
    attachments: HashMap<String, StagedAttachment>,
}

struct QueuedMessage {
    id: String,
    bot: String,
    text: String,
    attachments: Vec<String>,
    images: Vec<Image>,
}

struct StagedAttachment {
    thread_id: String,
    path: Option<String>,
    image: Option<Image>,
}

struct PendingTurn {
    bot: String,
    thread_id: String,
    receiver: tokio::sync::mpsc::UnboundedReceiver<String>,
}

#[derive(Clone)]
pub(crate) struct BridgeAccess {
    pub(crate) access_token: Option<String>,
}

pub(crate) async fn upgrade(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    access: Option<Extension<BridgeAccess>>,
    revoked: Option<Extension<CancellationToken>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let mut origins = headers.get_all(ORIGIN).iter();
    let origin = origins.next();
    let allowed = match origin {
        None => true,
        Some(value) => {
            origins.next().is_none()
                && value.to_str().ok().is_some_and(|origin| {
                    bridge_origin_allowed(
                        origin,
                        headers.get(HOST).and_then(|host| host.to_str().ok()),
                        uri.query(),
                        access
                            .as_ref()
                            .and_then(|Extension(access)| access.access_token.as_deref()),
                    )
                })
        }
    };
    if !allowed {
        return StatusCode::FORBIDDEN.into_response();
    }
    let revoked = revoked.map(|Extension(token)| token).unwrap_or_default();
    upgrade.on_upgrade(move |socket| run(state, socket, revoked, BridgeRuntime::default()))
}

fn bridge_origin_allowed(
    origin: &str,
    request_host: Option<&str>,
    query: Option<&str>,
    access_token: Option<&str>,
) -> bool {
    let Ok(origin) = url::Url::parse(origin) else {
        return false;
    };
    let host = origin.host();
    let tauri_local = match host {
        Some(url::Host::Domain(host)) if host.eq_ignore_ascii_case("localhost") => {
            origin.scheme() == "tauri"
        }
        Some(url::Host::Domain(host)) if host.eq_ignore_ascii_case("tauri.localhost") => {
            matches!(origin.scheme(), "http" | "https")
        }
        _ => false,
    };
    if tauri_local
        || request_host.is_some_and(|host| origin_matches_request_host(&origin, host))
    {
        return true;
    }
    let loopback = match host {
        Some(url::Host::Ipv4(host)) => host.is_loopback(),
        Some(url::Host::Ipv6(host)) => host.is_loopback(),
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        None => false,
    };
    loopback
        && access_token.is_none_or(|token| {
            query.is_some_and(|query| {
                url::form_urlencoded::parse(query.as_bytes())
                    .any(|(key, value)| key == "token" && value == token)
            })
        })
}

fn origin_matches_request_host(origin: &url::Url, request_host: &str) -> bool {
    if !matches!(origin.scheme(), "http" | "https") {
        return false;
    }
    let Ok(request_host) = request_host.parse::<axum::http::uri::Authority>() else {
        return false;
    };
    let Some(origin_host) = origin.host_str() else {
        return false;
    };
    let request_host_name = request_host.host();
    let default_port = match origin.scheme() {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    };
    normalize_authority_host(origin_host).eq_ignore_ascii_case(normalize_authority_host(request_host_name))
        && origin.port().or(default_port)
            == request_host.port_u16().or(default_port)
}

fn normalize_authority_host(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host)
}

async fn run(
    state: AppState,
    socket: WebSocket,
    revoked: CancellationToken,
    runtime: BridgeRuntime,
) {
    let (mut sink, mut stream) = socket.split();
    let (outgoing, mut messages) = mpsc::unbounded_channel::<Message>();
    let mut events = state.store.subscribe_events();
    let event_outgoing = outgoing.clone();
    let event_revoked = revoked.clone();
    let (stop_events, mut stop_receiver) = oneshot::channel();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = event_revoked.cancelled() => break,
                _ = &mut stop_receiver => break,
                event = events.recv() => match event {
                    Ok(event) => {
                        if send_frame(&event_outgoing, event).is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    });
    tokio::spawn(async move {
        while let Some(message) = messages.recv().await {
            let close = matches!(message, Message::Close(_));
            if sink.send(message).await.is_err() || close {
                break;
            }
        }
    });
    let mut revoked_now = false;
    loop {
        let message = tokio::select! {
            _ = revoked.cancelled() => {
                revoked_now = true;
                break;
            }
            message = stream.next() => message,
        };
        let Some(Ok(Message::Text(text))) = message else {
            break;
        };
        let request: Value = match serde_json::from_str(&text) {
            Ok(request) => request,
            Err(_) => {
                if send_frame(
                    &outgoing,
                    json!({"error":{"code":"bad_request","message":"Invalid JSON request."}}),
                )
                .is_err()
                {
                    break;
                }
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let op = request
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let request_state = state.clone();
        let request_runtime = runtime.clone();
        let request_outgoing = outgoing.clone();
        let handling = tokio::spawn(async move {
            if op == "chat.send" {
                match prepare_send(
                    &request_state,
                    &request_runtime,
                    &request_outgoing,
                    &request,
                )
                .await
                {
                    Ok((result, pending)) => (Ok(result), pending.into_iter().collect()),
                    Err(error) => (Err(error), Vec::new()),
                }
            } else if op == "chat.compare" {
                match prepare_compare(
                    &request_state,
                    &request_runtime,
                    &request_outgoing,
                    &request,
                )
                .await
                {
                    Ok((result, pending)) => (Ok(result), pending),
                    Err(error) => (Err(error), Vec::new()),
                }
            } else if op == "chat.steer" {
                (
                    steer(
                        &request_state,
                        &request_runtime,
                        &request_outgoing,
                        &request,
                    )
                    .await,
                    Vec::new(),
                )
            } else {
                (
                    dispatch(
                        &request_state,
                        &request_runtime,
                        &request_outgoing,
                        &op,
                        &request,
                    )
                    .await,
                    Vec::new(),
                )
            }
        });
        let (result, pending) = tokio::select! {
            _ = revoked.cancelled() => {
                revoked_now = true;
                break;
            }
            result = handling => match result {
                Ok(result) => result,
                Err(_) => (Err(("internal", "Request handler failed.".into())), Vec::new()),
            },
        };
        let frame = match result {
            Ok(result) => json!({"id":id,"ok":true,"result":result}),
            Err((code, message)) => {
                json!({"id":id,"ok":false,"error":{"code":code,"message":message}})
            }
        };
        if send_frame(&outgoing, frame).is_err() {
            break;
        }
        for pending in pending {
            tokio::spawn(run_turns(
                state.clone(),
                runtime.clone(),
                outgoing.clone(),
                pending,
            ));
        }
    }
    if revoked_now {
        let _ = outgoing.send(Message::Close(None));
    }
    let active = runtime
        .inner
        .lock()
        .await
        .active
        .iter()
        .cloned()
        .collect::<Vec<_>>();
    for thread_id in active {
        crate::api::interrupt_bridge_thread(&state, &thread_id).await;
    }
    let _ = stop_events.send(());
}

fn send_frame(
    outgoing: &mpsc::UnboundedSender<Message>,
    frame: Value,
) -> Result<(), mpsc::error::SendError<Message>> {
    outgoing.send(Message::Text(frame.to_string().into()))
}

fn send_event(outgoing: &mpsc::UnboundedSender<Message>, event: Value) -> bool {
    send_frame(outgoing, event).is_ok()
}

async fn prepare_send(
    state: &AppState,
    runtime: &BridgeRuntime,
    outgoing: &mpsc::UnboundedSender<Message>,
    request: &Value,
) -> Result<(Value, Option<PendingTurn>), BridgeError> {
    let bot = bot_param(request)?;
    let text = request
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let thread_id = chat_thread_id(
        state,
        &bot,
        request.get("session").and_then(Value::as_str),
        true,
    )
    .await?;
    if request.get("session").and_then(Value::as_str).is_none() {
        let mut stored = state.store.state.lock().await;
        let route = stored.providers.iter().find(|provider| provider.enabled).map(|provider| RouteEntry {
                provider_id: provider.id.clone(),
                model: provider.models.first().cloned().unwrap_or_default(),
        });
        if let Some(thread) = stored
            .threads
            .iter_mut()
            .find(|thread| thread.id == thread_id && thread.title == "Bot Chat")
            && thread.route.is_empty()
            && let Some(route) = route
        {
            thread.route.push(route);
            state
                .store
                .save(&stored)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
        }
    }
    let input_id = Uuid::new_v4().to_string();
    let attachment_ids = request
        .get("attachment_ids")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if text.trim().is_empty() && attachment_ids.is_empty() {
        return Err((
            "bad_request",
            "Message text or an attachment is required.".into(),
        ));
    }
    if runtime.inner.lock().await.active.contains(&thread_id)
        && request.get("queued").and_then(Value::as_bool) != Some(true)
    {
        return Err(("busy", "This chat is already running.".into()));
    }
    let (attachments, images) = take_attachments(runtime, &thread_id, &attachment_ids).await?;
    {
        let mut inner = runtime.inner.lock().await;
        if inner.active.contains(&thread_id) {
            inner
                .queued
                .entry(thread_id.clone())
                .or_default()
                .push_back(QueuedMessage {
                    id: input_id.clone(),
                    bot: bot.clone(),
                    text,
                    attachments,
                    images,
                });
            let mut queued = json!({"event":"message.queued","bot":bot,"id":input_id});
            if request.get("session").and_then(Value::as_str).is_some() {
                queued["session"] = json!(thread_id);
            }
            send_event(outgoing, queued);
            return Ok((json!({"input_id":input_id,"paused":true}), None));
        }
    }
    let post = PostMessage {
        content: text.clone(),
        route: None,
        replace_from: None,
        attachments,
        images,
        auto: false,
    };
    let receiver = crate::api::start_bridge_message(state, &thread_id, post)
        .await
        .map_err(|error| ("bad_request", error))?;
    if request.get("session").and_then(Value::as_str).is_some() && !text.trim().is_empty() {
        let title = text
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(80)
            .collect::<String>();
        if !title.is_empty() {
            let mut stored = state.store.state.lock().await;
            if let Some(thread) = stored
                .threads
                .iter_mut()
                .find(|thread| thread.id == thread_id)
                && matches!(thread.title.as_str(), "" | "New Chat")
            {
                thread.title = title.clone();
                state
                    .store
                    .save(&stored)
                    .await
                    .map_err(|error| ("internal", error.to_string()))?;
                send_event(
                    outgoing,
                    json!({
                        "event":"session.title","bot":bot,"session":thread_id,"title":title
                    }),
                );
            }
        }
    }
    runtime.inner.lock().await.active.insert(thread_id.clone());
    Ok((
        json!({"input_id":input_id}),
        Some(PendingTurn {
            bot,
            thread_id,
            receiver,
        }),
    ))
}

async fn prepare_compare(
    state: &AppState,
    runtime: &BridgeRuntime,
    outgoing: &mpsc::UnboundedSender<Message>,
    request: &Value,
) -> Result<(Value, Vec<PendingTurn>), BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot.clone()).await?;
    let text = request.get("text").and_then(Value::as_str).unwrap_or_default();
    if text.trim().is_empty() {
        return Err(("bad_request", "Message text is required.".into()));
    }
    let routes = request.get("routes").and_then(Value::as_array)
        .filter(|routes| routes.len() == 2)
        .ok_or(("bad_request", "Exactly two model routes are required.".into(),
        ))?;
    let routes = routes.iter().map(|route| {
        let provider_id = route.get("provider").and_then(Value::as_str).filter(|v| !v.is_empty());
        let model = route.get("model").and_then(Value::as_str).filter(|v| !v.is_empty());
        match (provider_id, model) {
            (Some(provider_id), Some(model)) => Ok(RouteEntry { provider_id: provider_id.into(), model: model.into(),
                }),
            _ => Err(("bad_request", "Each route needs a provider and model.".into(),
                )),
        }
    }).collect::<std::result::Result<Vec<_>, BridgeError>>()?;
    let stored = state.store.state.lock().await;
    let project_dir = request.get("project_dir").and_then(Value::as_str).map(str::to_owned)
        .or_else(|| {
            request.get("from_thread").and_then(Value::as_str).and_then(|thread_id| {
            stored.threads.iter().find(|thread| {
                thread.id == thread_id && thread.agent_id.as_deref() == Some(agent.id.as_str())
            }).and_then(|thread| thread.project_dir.clone())
        })
        })
        .or_else(|| {
            stored.threads.iter().find(|thread| {
                    thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
                }).and_then(|thread| thread.project_dir.clone())
        })
        .or_else(|| {
            std::env::current_dir().ok().map(|path| path.to_string_lossy().into_owned())
        });
    drop(stored);
    let title = text.chars().take(60).collect::<String>();
    let group = Uuid::new_v4().to_string();
    let mode = match request.get("mode").and_then(Value::as_str) {
        Some("plan") => Mode::Plan,
        Some("creator") => Mode::Creator,
        _ => Mode::Build,
    };
    let mut rows = Vec::new();
    let mut threads = Vec::new();
    let mut worktrees = Vec::new();
    for route in routes {
        let mut thread = Thread::new(title.clone(), project_dir.clone(), vec![route.clone()]);
        thread.agent_id = Some(agent.id.clone());
        thread.compare_group = Some(group.clone());
        thread.mode = mode;
        if request.get("worktree").and_then(Value::as_bool) == Some(true) {
            let Some(project) = thread.project_dir.as_deref() else {
                rollback_compare(state, &[], &worktrees).await;
                return Err(("bad_request", "This folder isn't a git repository.".into()));
            };
            let worktree = match crate::git::create_worktree(
                state.store.data_dir(),
                std::path::Path::new(project),
                &thread.id,
                &thread.title,
            )
            .await
            {
                Ok(worktree) => worktree,
                Err(error) => {
                    rollback_compare(state, &[], &worktrees).await;
                    let message = error.to_string();
                    return Err((
                        "bad_request",
                        message
                            .strip_prefix("Invalid request: ")
                            .unwrap_or(&message)
                            .to_owned(),
                    ));
                }
            };
            thread.project_dir = Some(worktree.path.clone());
            worktrees.push(worktree.clone());
            thread.worktree = Some(worktree);
        }
        rows.push(json!({
            "thread":thread.id,"title":thread.title,"cwd":thread.project_dir.as_deref().unwrap_or(""),
            "started_at":thread.created_at as f64 / 1000.0,"running":false,"needs":false,"auto_approve":false,"autonomy":"low",
            "shared":false,
            "message_count":0,"preview":"","last":thread.updated_at as f64 / 1000.0,
            "provider":route.provider_id,"model":route.model,"compare_group":group,"worktree":thread.worktree
        }));
        threads.push(thread);
    }
    let ids = threads.iter().map(|thread| thread.id.clone()).collect::<Vec<_>>();
    let save_result = {
        let mut stored = state.store.state.lock().await;
        stored.threads.extend(threads);
        state.store.save(&stored).await
    };
    if let Err(error) = save_result {
        rollback_compare(state, &ids, &worktrees).await;
        return Err(("internal", error.to_string()));
    }
    let mut pending = Vec::new();
    for id in &ids {
        let send_request = json!({"bot":bot,"session":id,"text":text});
        match prepare_send(state, runtime, outgoing, &send_request).await {
            Ok((_, Some(turn))) => pending.push(turn),
            Ok((_, None)) => {}
            Err(error) => {
                rollback_compare(state, &ids, &worktrees).await;
                return Err(error);
            }
        }
    }
    for id in &ids {
        send_event(outgoing, json!({"event":"thread.added","bot":bot,"thread":id,"title":title}),
        );
    }
    Ok((json!({"threads":rows}), pending))
}

async fn rollback_compare(state: &AppState, ids: &[String], worktrees: &[crate::store::ThreadWorktree],
) {
    for id in ids {
        crate::api::interrupt_bridge_thread(state, id).await;
    }
    {
        let mut stored = state.store.state.lock().await;
        stored.threads.retain(|thread| !ids.contains(&thread.id));
        let _ = state.store.save(&stored).await;
    }
    for worktree in worktrees {
        let _ = crate::git::remove_worktree_force(worktree).await;
    }
}

async fn take_attachments(
    runtime: &BridgeRuntime,
    thread_id: &str,
    ids: &[String],
) -> Result<(Vec<String>, Vec<Image>), BridgeError> {
    let mut inner = runtime.inner.lock().await;
    for id in ids {
        if !inner
            .attachments
            .get(id)
            .is_some_and(|attachment| attachment.thread_id == thread_id)
        {
            return Err(("not_found", "Attachment not found for this chat.".into()));
        }
    }
    let mut files = Vec::new();
    let mut images = Vec::new();
    for id in ids {
        if let Some(attachment) = inner.attachments.remove(id) {
            if let Some(path) = attachment.path {
                files.push(path);
            }
            if let Some(image) = attachment.image {
                images.push(image);
            }
        }
    }
    Ok((files, images))
}

async fn attach(
    state: &AppState,
    runtime: &BridgeRuntime,
    request: &Value,
) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let thread_id = chat_thread_id(
        state,
        &bot,
        request.get("session").and_then(Value::as_str),
        true,
    )
    .await?;
    let kind = request
        .get("kind")
        .and_then(Value::as_str)
        .filter(|kind| matches!(*kind, "image" | "pdf" | "file"))
        .ok_or((
            "bad_request",
            "Attachment kind must be image, pdf, or file.".into(),
        ))?;
    let name = request
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .ok_or(("bad_request", "Attachment name is required.".into()))?;
    let safe_name = Path::new(name)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty() && name != "." && name != "..")
        .ok_or(("bad_request", "Attachment name is invalid.".into()))?;
    let data = request
        .get("data_base64")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "Attachment data is required.".into()))?;
    if data.len() > 28 * 1024 * 1024 {
        return Err((
            "bad_request",
            "Attachments must be no larger than 20 MB.".into(),
        ));
    }
    let bytes = decode_base64(data)?;
    if bytes.len() > 20 * 1024 * 1024 {
        return Err((
            "bad_request",
            "Attachments must be no larger than 20 MB.".into(),
        ));
    }
    let attachment_id = Uuid::new_v4().to_string();
    let (path, image, ref_text) = if kind == "image" {
        let media_type = match Path::new(&safe_name)
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            _ => {
                return Err((
                    "bad_request",
                    "Images must be PNG, JPEG, GIF, or WebP.".into(),
                ));
            }
        };
        (
            None,
            Some(Image {
                media_type: media_type.into(),
                data: data.to_owned(),
            }),
            String::new(),
        )
    } else {
        let project_dir = {
            let stored = state.store.state.lock().await;
            stored
                .threads
                .iter()
                .find(|thread| thread.id == thread_id)
                .and_then(|thread| thread.project_dir.clone())
                .ok_or((
                    "bad_request",
                    "Attachments require a project folder.".into(),
                ))?
        };
        let root = tokio::fs::canonicalize(&project_dir)
            .await
            .map_err(|_| ("bad_request", "Project folder not found.".into()))?;
        let relative = format!(".capri-{}-{safe_name}", attachment_id);
        let destination = root.join(&relative);
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
            .await
            .map_err(|_| ("internal", "Could not stage attachment.".into()))?;
        use tokio::io::AsyncWriteExt;
        file.write_all(&bytes)
            .await
            .map_err(|_| ("internal", "Could not stage attachment.".into()))?;
        (Some(relative.clone()), None, format!("@file:{relative}"))
    };
    runtime.inner.lock().await.attachments.insert(
        attachment_id.clone(),
        StagedAttachment {
            thread_id,
            path,
            image,
        },
    );
    Ok(json!({
        "kind":kind,
        "name":safe_name,
        "text":format!("[User attached {kind}: {safe_name}]"),
        "ref_text":ref_text,
        "attachment_id":attachment_id
    }))
}

fn decode_base64(input: &str) -> Result<Vec<u8>, BridgeError> {
    if !input.len().is_multiple_of(4) || !input.is_ascii() {
        return Err(("bad_request", "Attachment data is not valid base64.".into()));
    }
    let mut decoded = Vec::with_capacity(input.len() / 4 * 3);
    for (index, chunk) in input.as_bytes().as_chunks::<4>().0.iter().enumerate() {
        let last = index + 1 == input.len() / 4;
        if chunk[0] == b'=' || chunk[1] == b'=' {
            return Err(("bad_request", "Attachment data is not valid base64.".into()));
        }
        let a = base64_value(chunk[0])
            .ok_or(("bad_request", "Attachment data is not valid base64.".into()))?;
        let b = base64_value(chunk[1])
            .ok_or(("bad_request", "Attachment data is not valid base64.".into()))?;
        let c = if chunk[2] == b'=' {
            if !last || chunk[3] != b'=' {
                return Err(("bad_request", "Attachment data is not valid base64.".into()));
            }
            0
        } else {
            base64_value(chunk[2])
                .ok_or(("bad_request", "Attachment data is not valid base64.".into()))?
        };
        let d = if chunk[3] == b'=' {
            if !last {
                return Err(("bad_request", "Attachment data is not valid base64.".into()));
            }
            0
        } else {
            base64_value(chunk[3])
                .ok_or(("bad_request", "Attachment data is not valid base64.".into()))?
        };
        if (chunk[2] == b'=' && b & 0x0f != 0) || (chunk[3] == b'=' && c & 0x03 != 0) {
            return Err(("bad_request", "Attachment data is not valid base64.".into()));
        }
        decoded.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            decoded.push((b << 4) | (c >> 2));
        }
        if chunk[3] != b'=' {
            decoded.push((c << 6) | d);
        }
    }
    Ok(decoded)
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

async fn steer(
    state: &AppState,
    runtime: &BridgeRuntime,
    outgoing: &mpsc::UnboundedSender<Message>,
    request: &Value,
) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let thread_id = chat_thread_id(
        state,
        &bot,
        request.get("session").and_then(Value::as_str),
        false,
    )
    .await?;
    let text = request
        .get("text")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .ok_or(("bad_request", "Message text is required.".into()))?
        .to_owned();
    let id = Uuid::new_v4().to_string();
    let queued = {
        let mut inner = runtime.inner.lock().await;
        if !inner.active.contains(&thread_id) {
            false
        } else {
            inner
                .queued
                .entry(thread_id.clone())
                .or_default()
                .push_back(QueuedMessage {
                    id: id.clone(),
                    bot: bot.clone(),
                    text,
                    attachments: Vec::new(),
                    images: Vec::new(),
                });
            true
        }
    };
    if queued {
        let mut event = json!({"event":"message.queued","bot":bot,"id":id});
        if request.get("session").and_then(Value::as_str).is_some() {
            event["session"] = json!(thread_id);
        }
        send_event(outgoing, event);
        Ok(json!({"status":"queued"}))
    } else {
        Ok(json!({"status":"rejected"}))
    }
}

async fn run_turns(
    state: AppState,
    runtime: BridgeRuntime,
    outgoing: mpsc::UnboundedSender<Message>,
    mut pending: PendingTurn,
) {
    let is_main = is_main_thread(&state, &pending.thread_id).await;
    loop {
        let mut started = json!({"event":"turn.start","bot":pending.bot});
        let mut status =
            json!({"event":"bot.status","bot":pending.bot,"status":"online","running":true});
        if !is_main {
            started["session"] = json!(pending.thread_id);
            status["session"] = json!(pending.thread_id);
        }
        if !send_event(&outgoing, started) {
            crate::api::interrupt_bridge_thread(&state, &pending.thread_id).await;
            break;
        }
        send_event(&outgoing, status);
        let mut ended = false;
        let mut tool_names = HashMap::new();
        while let Some(chunk) = pending.receiver.recv().await {
            for line in chunk.lines() {
                let Some(data) = line.strip_prefix("data: ") else {
                    continue;
                };
                let Ok(source) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                for event in translate_core_event(&pending.bot, &source, &mut tool_names) {
                    let mut event = event;
                    if event.get("event").and_then(Value::as_str) == Some("turn.end")
                        && !finish_open_tools(
                            &outgoing,
                            &pending.bot,
                            &pending.thread_id,
                            is_main,
                            &mut tool_names,
                        )
                    {
                        crate::api::interrupt_bridge_thread(&state, &pending.thread_id).await;
                        return;
                    }
                    if event.get("event").and_then(Value::as_str) == Some("thread.run") {
                        event["thread"] = json!(pending.thread_id);
                    } else if !is_main && event.get("session").is_none() {
                        event["session"] = json!(pending.thread_id);
                    }
                    ended |= event.get("event").and_then(Value::as_str) == Some("turn.end");
                    if !send_event(&outgoing, event) {
                        crate::api::interrupt_bridge_thread(&state, &pending.thread_id).await;
                        return;
                    }
                }
            }
        }
        if !ended {
            if !finish_open_tools(
                &outgoing,
                &pending.bot,
                &pending.thread_id,
                is_main,
                &mut tool_names,
            ) {
                break;
            }
            let message = "The chat stream ended before the turn completed.".to_owned();
            let mut message_event =
                json!({"event":"message","bot":pending.bot,"id":"error-1","text":message});
            let mut end_event = json!({
                "event":"turn.end","bot":pending.bot,"outcome":"error","error":message
            });
            if !is_main {
                message_event["session"] = json!(pending.thread_id);
                end_event["session"] = json!(pending.thread_id);
            }
            send_event(&outgoing, message_event);
            send_event(&outgoing, end_event);
        }
        let next = {
            let mut inner = runtime.inner.lock().await;
            let next = inner
                .queued
                .get_mut(&pending.thread_id)
                .and_then(VecDeque::pop_front);
            if inner
                .queued
                .get(&pending.thread_id)
                .is_some_and(VecDeque::is_empty)
            {
                inner.queued.remove(&pending.thread_id);
            }
            if next.is_none() {
                inner.active.remove(&pending.thread_id);
            }
            next
        };
        let Some(next) = next else {
            let mut status = json!({
                "event":"bot.status","bot":pending.bot,"status":"online","running":false
            });
            if !is_main {
                status["session"] = json!(pending.thread_id);
            }
            send_event(&outgoing, status);
            break;
        };
        let mut taken = json!({"event":"message.taken","bot":next.bot,"id":next.id});
        if !is_main {
            taken["session"] = json!(pending.thread_id);
        }
        send_event(&outgoing, taken);
        let receiver = match crate::api::start_bridge_message(
            &state,
            &pending.thread_id,
            PostMessage {
                content: next.text,
                route: None,
                replace_from: None,
                attachments: next.attachments,
                images: next.images,
                auto: false,
            },
        )
        .await
        {
            Ok(receiver) => receiver,
            Err(error) => {
                let mut message_event =
                    json!({"event":"message","bot":next.bot,"id":"error-1","text":error});
                let mut end_event =
                    json!({"event":"turn.end","bot":next.bot,"outcome":"error","error":error});
                if !is_main {
                    message_event["session"] = json!(pending.thread_id);
                    end_event["session"] = json!(pending.thread_id);
                }
                send_event(&outgoing, message_event);
                send_event(&outgoing, end_event);
                continue;
            }
        };
        pending = PendingTurn {
            bot: next.bot,
            thread_id: pending.thread_id,
            receiver,
        };
    }
}

fn finish_open_tools(
    outgoing: &mpsc::UnboundedSender<Message>,
    bot: &str,
    thread_id: &str,
    is_main: bool,
    tool_names: &mut HashMap<String, String>,
) -> bool {
    for (tool_id, name) in tool_names.drain() {
        let mut event = json!({
            "event":"tool.end","bot":bot,"tool_id":tool_id,"name":name,
            "ok":false,"ms":0,"error":"The turn ended before this tool completed."
        });
        if !is_main {
            event["session"] = json!(thread_id);
        }
        if !send_event(outgoing, event) {
            return false;
        }
    }
    true
}

async fn is_main_thread(state: &AppState, thread_id: &str) -> bool {
    state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .any(|thread| thread.id == thread_id && thread.title == "Bot Chat")
}

async fn chat_thread_id(
    state: &AppState,
    bot: &str,
    session: Option<&str>,
    create: bool,
) -> Result<String, BridgeError> {
    let agent = find_agent(&state.store, bot.to_owned()).await?;
    let mut stored = state.store.state.lock().await;
    if let Some(session) = session {
        return stored
            .threads
            .iter()
            .find(|thread| {
                thread.id == session && thread.agent_id.as_deref() == Some(agent.id.as_str())
            })
            .map(|thread| thread.id.clone())
            .ok_or(("not_found", "Chat not found.".into()));
    }
    if let Some(thread) = stored.threads.iter().find(|thread| {
        thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
    }) {
        return Ok(thread.id.clone());
    }
    if !create {
        return Err(("not_found", "Main chat does not exist.".into()));
    }
    let route = stored
        .providers
        .iter()
        .find(|provider| provider.enabled)
        .map(|provider| {
            vec![RouteEntry {
                provider_id: provider.id.clone(),
                model: provider.models.first().cloned().unwrap_or_default(),
            }]
        })
        .unwrap_or_default();
    let project_dir = std::env::current_dir()
        .ok()
        .map(|path| path.to_string_lossy().into_owned());
    let mut thread = Thread::new("Bot Chat".into(), project_dir, route);
    thread.agent_id = Some(agent.id);
    let id = thread.id.clone();
    stored.threads.push(thread);
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(id)
}

async fn dispatch(
    state: &AppState,
    runtime: &BridgeRuntime,
    outgoing: &mpsc::UnboundedSender<Message>,
    op: &str,
    request: &Value,
) -> Result<Value, BridgeError> {
    match op {
        "hello" => Ok(json!({
            "bridge":"real",
            "version":env!("CARGO_PKG_VERSION"),
            "unsupported":UNSUPPORTED_OPS,
            "hermes":{"home":"","version":"Capri"}
        })),
        "bots.list" => bots_list(&state.store, runtime).await,
        "bots.restart_scope" => {
            let bot = bot_param(request)?;
            let agent = find_agent(&state.store, bot.clone()).await?;
            Ok(json!({
                "gateway":"capri",
                "bots":[{"name":bot,"display_name":agent.name}]
            }))
        }
        "bots.restart" => bots_restart(state, outgoing, request).await,
        "panel.worktrees" => panel_worktrees(state, request).await,
        "panel.terminal" => panel_terminal(state, request).await,
        "term.git_status" => term_git_status(request).await,
        "term.git_stamps" => term_git_stamps(request).await,
        "media.read" => media_read(state, request).await,
        "folder.open" => folder_open(state, request).await,
        "folder.resume" => folder_resume(state, request).await,
        "folder.close" => folder_close(request),
        "bots.info" => {
            let agent = find_agent(&state.store, bot_param(request)?).await?;
            Ok(json!({
                "places":{},"first_active":null,"last_active":null,
                "skills":0,"routines":0,"description":agent.system_prompt,"sessions":0
            }))
        }
        "bots.avatar" => bot_avatar(state, request).await,
        "bots.set_avatar" => bot_set_avatar(state, request).await,
        "bots.create" => {
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .ok_or(("bad_request", "A bot name is required.".into()))?;
            let mut stored = state.store.state.lock().await;
            let agent = Agent {
                id: Uuid::new_v4().to_string(),
                name: name.trim().to_owned(),
                system_prompt: match (
                    request
                        .get("system_prompt")
                        .and_then(Value::as_str)
                        .filter(|prompt| !prompt.trim().is_empty()),
                    request
                        .get("description")
                        .and_then(Value::as_str)
                        .filter(|role| !role.trim().is_empty()),
                ) {
                    (Some(prompt), Some(role)) => format!("{prompt}\n\n{role}"),
                    (Some(prompt), None) => prompt.to_owned(),
                    (None, Some(role)) => role.to_owned(),
                    (None, None) => String::new(),
                },
                avatar_rev: None,
            };
            stored.agents.push(agent.clone());
            state
                .store
                .save(&stored)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
            Ok(json!({"outcome":"ok","bot":agent.id}))
        }
        "bots.rename" => {
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .ok_or(("bad_request", "A bot name is required.".into()))?;
            let bot = bot_param(request)?;
            let mut stored = state.store.state.lock().await;
            let agent = stored
                .agents
                .iter_mut()
                .find(|agent| agent.id == bot || agent.name == bot)
                .ok_or(("not_found", "Bot not found.".into()))?;
            agent.name = name.trim().to_owned();
            let display_name = agent.name.clone();
            state
                .store
                .save(&stored)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
            Ok(json!({"display_name":display_name}))
        }
        "bots.delete" => {
            let bot = bot_param(request)?;
            if request.get("confirm").and_then(Value::as_str) != Some(bot.as_str()) {
                return Err((
                    "bad_request",
                    "Bot deletion confirmation did not match.".into(),
                ));
            }
            let mut stored = state.store.state.lock().await;
            let old_len = stored.agents.len();
            let agent_id = stored
                .agents
                .iter()
                .find(|agent| agent.id == bot || agent.name == bot)
                .map(|agent| agent.id.clone())
                .ok_or(("not_found", "Bot not found.".into()))?;
            stored.agents.retain(|agent| agent.id != agent_id);
            if old_len == 1 {
                stored.agents.push(default_agent());
            }
            state
                .store
                .save(&stored)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
            Ok(json!({"outcome":"ok","bot":bot}))
        }
        "bots.ready" => {
            let agent = find_agent(&state.store, bot_param(request)?).await?;
            let model = main_route(&state.store, &agent.id).await;
            let provider = model
                .as_ref()
                .and_then(|route| route.first())
                .map(|route| route.provider_id.clone())
                .unwrap_or_default();
            let model_name = model
                .as_ref()
                .and_then(|route| route.first())
                .map(|route| route.model.clone())
                .unwrap_or_default();
            Ok(json!({"ok":!provider.is_empty(),"provider":provider,"model":model_name,"error":""}))
        }
        "models.options" => models_options(state, bot_param(request)?).await,
        "fallback.get" => fallback_get(state, bot_param(request)?).await,
        "fallback.set" => fallback_set(state, request).await,
        "voice.info" => Ok(crate::api::bridge_voice_info(state).await),
        "voice.transcribe" => {
            let data = request
                .get("data_base64")
                .and_then(Value::as_str)
                .ok_or(("bad_request", "Audio data is required.".into()))?;
            let mime = request
                .get("mime")
                .and_then(Value::as_str)
                .ok_or(("bad_request", "Audio MIME type is required.".into()))?;
            crate::api::bridge_voice_transcribe(state, data, mime)
                .await
                .map_err(|error| ("upstream", error))
        }
        "usage.read" => usage_read(state, request).await,
        "panel.diff" => turn_diff(state, request).await,
        "chat.undo" => undo_chat_turn(state, runtime, request).await,
        "commands.list" => Ok(json!({"commands":[
            {"name":"new","description":"Start a new chat","prefix":"/"},
            {"name":"model","description":"Change the model","prefix":"/"},
            {"name":"plan","description":"Switch to Plan mode","prefix":"/"},
            {"name":"build","description":"Switch to Build mode","prefix":"/"},
            {"name":"creator","description":"Switch to Creator mode","prefix":"/"},
            {"name":"compact","description":"Compact the conversation","prefix":"/"},
            {"name":"rewind","description":"Rewind the last turn","prefix":"/"}
        ]})),
        "skills.list" => skills_list(state, request).await,
        "chat.open" => {
            let mut opened = chat_open(state, request).await?;
            if let Some(session) = opened.get("session_id").and_then(Value::as_str) {
                opened["running"] = json!(runtime.inner.lock().await.active.contains(session));
            }
            Ok(opened)
        }
        "thread.list" => thread_list(state, runtime, request).await,
        "thread.create" => thread_create(state, request).await,
        "thread.set_auto_approve" => thread_set_auto_approve(state, request).await,
        "thread.set_autonomy" => thread_set_autonomy(state, request).await,
        "thread.set_goal" => thread_set_goal(state, request).await,
        "thread.clear_goal" => thread_clear_goal(state, request).await,
        "thread.set_check_loop" => thread_set_check_loop(state, request).await,
        "thread.resume" => thread_resume(state, runtime, outgoing, request).await,
        "thread.dismiss_run" => thread_dismiss_run(state, request).await,
        "thread.open" => thread_open(state, runtime, request).await,
        "thread.remove" => thread_remove(state, runtime, request).await,
        "chat.compare.keep" => compare_keep(state, runtime, request).await,
        "git.status" => git_status(state, request).await,
        "git.diff" => git_diff(state, request).await,
        "git.revert" => git_revert(state, request).await,
        "git.commit" => git_commit(state, request).await,
        "git.push" => git_push(state, request).await,
        "chat.interrupt" => chat_interrupt(state, request).await,
        "chat.set_model" => set_model(state, request).await,
        "chat.attach" => attach(state, runtime, request).await,
        "chat.discard" => Ok(json!({"discarded":0})),
        "chat.command" => chat_command(state, outgoing, request).await,
        "approval.respond" => {
            let bot = bot_param(request)?;
            let thread_id = chat_thread_id(
                state,
                &bot,
                request.get("session").and_then(Value::as_str),
                false,
            )
            .await?;
            let request_id = request
                .get("request_id")
                .and_then(Value::as_str)
                .ok_or(("bad_request", "An approval request id is required.".into()))?;
            let choice = request
                .get("choice")
                .and_then(Value::as_str)
                .unwrap_or("deny");
            let allow = choice != "deny";
            crate::api::respond_bridge_approval(state, &thread_id, request_id, allow)
                .await
                .map_err(|error| ("not_found", error))?;
            if choice == "always" {
                let mut stored = state.store.state.lock().await;
                let thread = stored
                    .threads
                    .iter_mut()
                    .find(|thread| thread.id == thread_id)
                    .ok_or(("not_found", "Chat not found.".into()))?;
                thread.autonomy = crate::store::Autonomy::High;
                thread.auto_approve = true;
                state
                    .store
                    .save(&stored)
                    .await
                    .map_err(|error| ("internal", error.to_string()))?;
            } else if choice == "session" {
                state.session_auto_approve.lock().await.insert(thread_id);
            }
            Ok(json!({}))
        }
        "clarify.respond" => {
            let bot = bot_param(request)?;
            let thread_id = chat_thread_id(
                state,
                &bot,
                request.get("session").and_then(Value::as_str),
                false,
            )
            .await?;
            let request_id = request.get("request_id").and_then(Value::as_str).ok_or((
                "bad_request",
                "A clarification request id is required.".into(),
            ))?;
            let answer = request
                .get("answer")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| request.get("answers").map(Value::to_string))
                .ok_or(("bad_request", "A clarification answer is required.".into()))?;
            crate::api::respond_bridge_clarification(state, &thread_id, request_id, answer)
                .await
                .map_err(|error| ("not_found", error))?;
            Ok(json!({}))
        }
        "plugins.list" => {
            Ok(json!({"plugins":plugin::list(&state.store).await.map_err(plugin_bridge_error)?}))
        }
        "automations.list" => {
            let automations = state.store.state.lock().await.automations.clone();
            Ok(json!({"automations":automations}))
        }
        "automations.add" => add_automation(state, request).await,
        "automations.pause" | "automations.resume" => {
            set_automation_enabled(state, request, op == "automations.resume").await
        }
        "automations.remove" => remove_automation(state, request).await,
        "automations.clear_memory" => clear_automation_memory(state, request).await,
        "automations.run_now" => {
            let id = automation_id_param(request)?;
            crate::automation::run_now(&state.store, &id)
                .await
                .map_err(|error| ("not_found", error))?;
            Ok(json!({"id":id}))
        }
        "apps.list" => {
            let (mcp, skills) = crate::apps::list(&state.store)
                .await
                .map_err(apps_bridge_error)?;
            Ok(json!({"mcp":mcp,"skills":skills}))
        }
        "apps.presets" => Ok(crate::apps::presets()),
        "apps.install" => {
            let input = crate::apps::InstallInput {
                preset: request
                    .get("preset")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                name: request
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                folder: request
                    .get("folder")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                env: request
                    .get("env")
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|_| ("bad_request", "MCP environment must be an object.".into()))?
                    .unwrap_or_default(),
                server: request
                    .get("server")
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|_| ("bad_request", "Custom MCP configuration is invalid.".into()))?,
            };
            let server = crate::apps::install(&state.store, input)
                .await
                .map_err(apps_bridge_error)?;
            state
                .store
                .publish_event(json!({"event":"apps.update","bot":""}));
            Ok(json!({"id":server.id,"name":server.name}))
        }
        "apps.toggle" => {
            let id = app_id_param(request)?;
            let enabled = request
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or(("bad_request", "An enabled state is required.".into()))?;
            crate::apps::toggle(&state.store, &id, enabled)
                .await
                .map_err(apps_bridge_error)?;
            state
                .store
                .publish_event(json!({"event":"apps.update","bot":""}));
            Ok(json!({"id":id,"enabled":enabled}))
        }
        "apps.remove" => {
            let id = app_id_param(request)?;
            crate::apps::remove(&state.store, &id)
                .await
                .map_err(apps_bridge_error)?;
            state
                .store
                .publish_event(json!({"event":"apps.update","bot":""}));
            Ok(json!({"id":id}))
        }
        "apps.tools" => {
            let id = app_id_param(request)?;
            let tools = crate::apps::tools(&state.store, &id)
                .await
                .map_err(apps_bridge_error)?;
            Ok(json!({"tools":tools}))
        }
        "plugins.catalog" => plugin_store_catalog(&state.store).await,
        "plugins.store_install" => {
            let id = plugin_id_param(request)?;
            let client = Client::builder()
                .build()
                .map_err(|error| ("upstream", error.to_string()))?;
            let index = fetch_plugin_store_index(runtime, &client)
                .await
                .map_err(plugin_store_bridge_error)?;
            let entry = index
                .plugins
                .iter()
                .find(|entry| entry.id == id)
                .ok_or(("not_found", "Plugin is not in the store index.".into()))?;
            let plugin = plugin_store::install(&state.store, &client, entry)
                .await
                .map_err(plugin_store_bridge_error)?;
            Ok(json!({"plugin":plugin}))
        }
        "plugins.inspect" => {
            let id = plugin_id_param(request)?;
            Ok(
                json!({"plugin":plugin::inspect(&state.store, &id).await.map_err(plugin_bridge_error)?}),
            )
        }
        "plugins.install" => {
            let path = request
                .get("path")
                .and_then(Value::as_str)
                .filter(|path| !path.trim().is_empty())
                .ok_or((
                    "bad_request",
                    "A local plugin folder path is required.".into(),
                ))?;
            let replace = request
                .get("replace")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let plugin = plugin::install(&state.store, Path::new(path), replace)
                .await
                .map_err(plugin_bridge_error)?;
            Ok(json!({"plugin":plugin}))
        }
        "plugins.toggle" => {
            let id = plugin_id_param(request)?;
            let enabled = request
                .get("enabled")
                .or_else(|| request.get("enable"))
                .and_then(Value::as_bool)
                .ok_or(("bad_request", "An enabled state is required.".into()))?;
            plugin::toggle(&state.store, &id, enabled)
                .await
                .map_err(plugin_bridge_error)?;
            Ok(json!({"id":id,"enabled":enabled}))
        }
        "plugins.remove" => {
            let id = plugin_id_param(request)?;
            plugin::remove(&state.store, &id)
                .await
                .map_err(plugin_bridge_error)?;
            Ok(json!({"id":id}))
        }
        "plugins.reload" => {
            Ok(json!({"plugins":plugin::reload(&state.store).await.map_err(plugin_bridge_error)?}))
        }
        "plugins.panel" => {
            let id = plugin_id_param(request)?;
            let panel = request
                .get("panel")
                .or_else(|| request.get("panel_id"))
                .and_then(Value::as_str)
                .ok_or(("bad_request", "A panel id is required.".into()))?;
            let html = plugin::panel_html(&state.store, &id, panel)
                .await
                .map_err(plugin_bridge_error)?;
            Ok(json!({"html":html}))
        }
        "tasks.linear" => {
            let server = state.store.state.lock().await.mcp_servers.iter().find(|server| {
                server.name.to_ascii_lowercase().contains("linear")
                    || matches!(&server.transport, crate::store::McpTransport::Http { url, .. } if url.to_ascii_lowercase().contains("linear"))
            }).map(|server| server.name.clone()).unwrap_or_default();
            Ok(json!({"configured":!server.is_empty(),"server":server}))
        }
        "runs.list" => graph_runs_list(state, request).await,
        "runs.get" => graph_run_get(state, request).await,
        "runs.node_session" => graph_node_session(state, request).await,
        "kanban.list" => graph_kanban_list(state, request).await,
        "kanban.show" => graph_kanban_show(state, request).await,
        "kanban.comment" => graph_kanban_comment(state, request).await,
        "accounts.pool" => accounts_pool(state, request).await,
        "routines.list" => {
            let agent = find_agent(&state.store, bot_param(request)?).await?;
            let state = state.store.state.lock().await;
            let routines = state
                .automations
                .iter()
                .filter(|a| a.bot == agent.id || a.bot == agent.name)
                .map(|a| {
                    json!({
                        "id":a.id,"name":a.name,"schedule":a.schedule,
                        "next_run_at":a.next_run.map(|at| at as f64 / 1000.0),
                        "last_run_at":a.last_run.map(|at| at as f64 / 1000.0),
                        "last_status":a.last_status,"enabled":a.enabled
                    })
                })
                .collect::<Vec<_>>();
            Ok(json!({"routines":routines}))
        }
        "bots.page" => {
            let agent = find_agent(&state.store, bot_param(request)?).await?;
            let state = if agent.system_prompt.is_empty() {
                "missing"
            } else {
                "ok"
            };
            Ok(
                json!({"soul":{"file":"","state":state,"size":null,"text":agent.system_prompt,"lossy":false},"memory":[]}),
            )
        }
        "bots.templates" => Ok(json!({"omh":"ok","templates":[
            {"id":"coder","title":"Coder","summary":"","skills":[],"schedules":[],"webhooks":[],"apps":[],"system_prompt":"Write and maintain clear, reliable software."},
            {"id":"reviewer","title":"Reviewer","summary":"","skills":[],"schedules":[],"webhooks":[],"apps":[],"system_prompt":"Review code for correctness, security, and maintainability."},
            {"id":"researcher","title":"Researcher","summary":"","skills":[],"schedules":[],"webhooks":[],"apps":[],"system_prompt":"Research questions using evidence and concise citations."},
            {"id":"site-builder","title":"Site builder","summary":"","skills":[],"schedules":[],"webhooks":[],"apps":[],"system_prompt":"Build accessible, responsive websites."},
            {"id":"app-builder","title":"App builder","summary":"","skills":[],"schedules":[],"webhooks":[],"apps":[],"system_prompt":"Build polished applications that solve user needs."},
            {"id":"writer","title":"Writer","summary":"","skills":[],"schedules":[],"webhooks":[],"apps":[],"system_prompt":"Write clear prose for its intended audience."}
        ]})),
        "accounts.list"
        | "accounts.add"
        | "accounts.remove"
        | "accounts.label"
        | "accounts.discard"
        | "accounts.set_active" => {
            let state = state.clone();
            let op = op.to_owned();
            let request = request.clone();
            tokio::task::spawn_blocking(move || state.desktop_bridge(&op, &request))
                .await
                .map_err(|error| ("internal", error.to_string()))?
                .map_err(|error| ("bad_request", error))
        }
        _ => not_available(op),
    }
}

fn to_agent_run(run: &GraphRun, summary_only: bool) -> Value {
    let layers = crate::api::graph_layers(&run.nodes).unwrap_or_default();
    let mut value = json!({
        "id":run.id,
        "kind":"dag",
        "owner":{"type":"bot","id":run.agent_id},
        "title":run.title,
        "state":match run.state.as_str() {
            "running" | "done" | "failed" | "cancelled" => run.state.as_str(),
            _ => "failed"
        },
        "started":run.started,
        "updated":run.updated
    });
    if let Some(cwd) = run.cwd.as_deref() {
        value["cwd"] = json!(cwd);
    }
    if !run.goal.is_empty() {
        value["goal"] = json!(run.goal);
    }
    if let Some(ended) = run.ended {
        value["ended"] = json!(ended);
    }
    if summary_only {
        let mut counts = json!({
            "nodes":run.nodes.len(),
            "done":run.nodes.iter().filter(|node| node.state == "done").count(),
            "running":run.nodes.iter().filter(|node| node.state == "running").count(),
            "failed":0
        });
        let mut failed = 0;
        let mut repaired = 0;
        for node in &run.nodes {
            if !matches!(node.state.as_str(), "failed" | "blocked") {
                continue;
            }
            let fixes = run
                .nodes
                .iter()
                .filter(|candidate| candidate.repair_of.as_deref() == Some(node.id.as_str()))
                .collect::<Vec<_>>();
            if !fixes.is_empty() && fixes.iter().all(|fix| fix.state == "done") {
                repaired += 1;
            } else {
                failed += 1;
            }
        }
        counts["failed"] = json!(failed);
        if repaired > 0 {
            counts["repaired"] = json!(repaired);
        }
        value["counts"] = counts;
        return value;
    }
    value["nodes"] = json!(run.nodes.iter().map(|node| {
        let mut item = json!({
            "id":node.id,
            "label":node.label,
            "deps":node.deps,
            "layer":layers.get(&node.id).copied().unwrap_or(0),
            "state":match node.state.as_str() {
            "running" | "done" | "failed" | "blocked" | "parked" | "cancelled" => {
                node.state.as_str()
            }
                _ => "waiting"
            },
            "attempts":node.attempts.iter().map(|attempt| {
                let mut value = json!({"n":attempt.n,"outcome":attempt.outcome});
                if let Some(reason) = attempt.reason.as_deref() {
                    value["reason"] = json!(reason.chars().take(600).collect::<String>());
                }
                if let Some(started) = attempt.started {
                    value["started"] = json!(started);
                }
                if let Some(ended) = attempt.ended {
                    value["ended"] = json!(ended);
                }
                if let Some(lane) = attempt.lane.as_deref() {
                    value["lane"] = json!(lane);
                }
                if let Some(model) = attempt.model.as_deref() {
                    value["model"] = json!(model);
                }
                value
            }).collect::<Vec<_>>()
        });
        if let Some(repair_of) = node.repair_of.as_deref() {
            item["repairOf"] = json!(repair_of);
        }
        if let Some(summary) = node.summary.as_deref() {
            item["summary"] = json!(summary.chars().take(600).collect::<String>());
        }
        if !node.role.is_empty() {
            item["role"] = json!(node.role);
        }
        if let Some(lane) = node.lane.as_deref() {
            item["lane"] = json!(lane);
        }
        if let Some(model) = node.model.as_deref() {
            item["model"] = json!(model);
        }
        if let Some(provider) = node.provider_id.as_deref() {
            item["provider"] = json!(provider);
        }
        if let Some(started) = node.attempts.iter().find_map(|attempt| attempt.started) {
            item["started"] = json!(started);
        }
        if let Some(ended) = node.attempts.iter().rev().find_map(|attempt| attempt.ended) {
            item["ended"] = json!(ended);
        }
        item
    }).collect::<Vec<_>>());
    value
}

async fn graph_runs_list(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let stored = state.store.state.lock().await;
    let mut runs = stored
        .runs
        .iter()
        .filter(|run| run.agent_id == agent.id)
        .collect::<Vec<_>>();
    runs.sort_by(|left, right| {
        right
            .started
            .cmp(&left.started)
            .then_with(|| right.updated.cmp(&left.updated))
    });
    Ok(json!({"runs":runs.iter().map(|run| to_agent_run(run, true)).collect::<Vec<_>>()}))
}

async fn graph_run_get(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let run_id = request
        .get("run")
        .and_then(Value::as_str)
        .filter(|run| !run.trim().is_empty())
        .ok_or(("bad_request", "A run id is required.".into()))?;
    let stored = state.store.state.lock().await;
    let run = stored
        .runs
        .iter()
        .find(|run| run.id == run_id && run.agent_id == agent.id)
        .ok_or(("not_found", "Run not found.".into()))?;
    let handoffs = run
        .nodes
        .iter()
        .map(|node| {
            (
                node.id.clone(),
                node.prompt.chars().take(8_000).collect::<String>(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    Ok(json!({"run":to_agent_run(run, false),"handoffs":handoffs}))
}

async fn graph_node_session(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    if request.get("ref").is_some() || request.get("goal").is_some() {
        return Ok(json!({"session":null,"why":"no_cli_session"}));
    }
    let run_id = request
        .get("run")
        .and_then(Value::as_str)
        .filter(|run| !run.trim().is_empty())
        .ok_or(("bad_request", "A run id is required.".into()))?;
    let node_id = request
        .get("node")
        .and_then(Value::as_str)
        .filter(|node| !node.trim().is_empty())
        .ok_or(("bad_request", "A node id is required.".into()))?;
    let stored = state.store.state.lock().await;
    let run = stored
        .runs
        .iter()
        .find(|run| run.id == run_id && run.agent_id == agent.id)
        .ok_or(("not_found", "Run not found.".into()))?;
    let node = run
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .ok_or(("not_found", "Node not found.".into()))?;
    let Some(child_id) = node.child_thread_id.as_deref() else {
        return Ok(json!({"session":null,"why":"no_cli_session"}));
    };
    let Some(thread) = stored
        .threads
        .iter()
        .find(|thread| thread.id == child_id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
    else {
        return Ok(json!({"session":null,"why":"no_cli_session"}));
    };
    let prompt = thread
        .messages
        .iter()
        .find(|message| message.role == "user")
        .map(|message| message.content.clone())
        .unwrap_or_default();
    let last_assistant = thread.messages.iter().rev().find(|message| message.role == "assistant");
    let answer = last_assistant.map_or("", |message| message.content.as_str());
    let mut steps = Vec::new();
    let mut items = Vec::new();
    for message in &thread.messages {
        let ts = message.created_at as f64 / 1_000.0;
        if message.role == "user" {
            items.push(json!({"type":"user","text":message.content,"ts":ts}));
        } else if message.role == "assistant" {
            for tool in &message.tools {
                let input = match serde_json::to_string(&tool.args) {
                    Ok(input) => input,
                    Err(_) => "{}".into(),
                };
                let mut step = json!({
                    "tool":tool.name,
                    "input":input,
                    "result":tool.output,
                    "ok":tool.ok
                });
                steps.push(step.clone());
                step["type"] = json!("step");
                step["ts"] = json!(ts);
                items.push(step);
            }
            if !message.content.is_empty() {
                items.push(json!({"type":"assistant","text":message.content,"ts":ts}));
            }
        }
    }
    let mut session = json!({
        "kind":"capri",
        "prompt":prompt,
        "steps":steps,
        "answer":answer,
        "children":[],
        "items":items,
        "title":thread.title,
        "cwd":thread.project_dir,
        "started":thread.created_at as f64 / 1000.0,
        "state":node.state
    });
    if node.state != "running" && node.state != "waiting" {
        session["ended"] = json!(thread.updated_at as f64 / 1000.0);
    }
    if let Some(model) = last_assistant.and_then(|message| message.model.as_deref()) {
        session["model"] = json!(model);
    }
    if let Some(provider) = last_assistant.and_then(|message| {
        message.provider_name.as_deref().or(message.provider_id.as_deref())
    }) {
        session["provider"] = json!(provider);
    }
    Ok(json!({"session":session}))
}

fn graph_kanban_task(run: &GraphRun, node: &GraphNode) -> Value {
    let state = match node.state.as_str() {
        "waiting" => "todo",
        "running" if node.role == "verify" => "review",
        "running" => "running",
        "done" => "done",
        "failed" | "blocked" | "parked" => "blocked",
        "cancelled" => "archived",
        _ => "todo",
    };
    let error = if matches!(node.state.as_str(), "failed" | "blocked" | "parked") {
        node.attempts
            .iter()
            .rev()
            .find_map(|attempt| attempt.reason.as_deref())
            .or(node.summary.as_deref())
    } else {
        None
    };
    let started = node.attempts.iter().find_map(|attempt| attempt.started);
    let completed = node.attempts.iter().rev().find_map(|attempt| attempt.ended);
    json!({
        "id":format!("{}/{}",run.id,node.id),
        "title":node.label,
        "status":state,
        "assignee":node.lane.as_deref().or(node.model.as_deref()).map_or("", |value| value),
        "body":node.prompt,
        "result":node.summary.as_deref().map_or("", |value| value),
        "created_at":run.started,
        "started_at":started,
        "completed_at":completed,
        "session_id":node.child_thread_id,
        "error":error,
        "pr":null,
        "waiting":error
    })
}

async fn graph_kanban_list(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let stored = state.store.state.lock().await;
    let mut runs = stored
        .runs
        .iter()
        .filter(|run| run.agent_id == agent.id)
        .collect::<Vec<_>>();
    runs.sort_by(|left, right| {
        right
            .started
            .cmp(&left.started)
            .then_with(|| right.updated.cmp(&left.updated))
    });
    let tasks = runs
        .into_iter()
        .take(20)
        .flat_map(|run| {
            run.nodes
                .iter()
                .map(move |node| graph_kanban_task(run, node))
        })
        .collect::<Vec<_>>();
    Ok(json!({"tasks":tasks}))
}

fn graph_task_ref(value: &str) -> Option<(&str, &str)> {
    value.split_once('/')
}

async fn graph_kanban_show(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let task = request
        .get("task")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "A task id is required.".into()))?;
    let (run_id, node_id) = graph_task_ref(task)
        .ok_or(("bad_request", "A task id must include a run and node.".into()))?;
    let stored = state.store.state.lock().await;
    let run = stored
        .runs
        .iter()
        .find(|run| run.id == run_id && run.agent_id == agent.id)
        .ok_or(("not_found", "Task not found.".into()))?;
    let node = run
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .ok_or(("not_found", "Task not found.".into()))?;
    let mut detail = graph_kanban_task(run, node);
    detail["summary"] = json!(node.summary);
    detail["parents"] = json!(node.deps.iter().map(|dep| format!("{run_id}/{dep}")).collect::<Vec<_>>());
    detail["children"] = json!(run.nodes.iter().filter(|candidate| candidate.deps.contains(&node.id)).map(|child| format!("{run_id}/{}", child.id)).collect::<Vec<_>>());
    detail["comments"] = json!(node.comments.iter().map(|comment| json!({
        "author":comment.author,
        "body":comment.text,
        "at":comment.at
    })).collect::<Vec<_>>());
    detail["events"] = json!(node.attempts.iter().map(|attempt| json!({
        "kind":attempt.outcome,
        "line":attempt.reason.as_deref().map_or_else(
            || format!("Attempt {}: {}", attempt.n, attempt.outcome),
            |reason| format!("Attempt {}: {} — {}", attempt.n, attempt.outcome, reason)
        ),
        "at":attempt.ended.or(attempt.started)
    })).collect::<Vec<_>>());
    Ok(json!({"task":detail}))
}

async fn graph_kanban_comment(
    state: &AppState,
    request: &Value,
) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let task = request
        .get("task")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "A task id is required.".into()))?;
    let (run_id, node_id) = graph_task_ref(task)
        .ok_or(("bad_request", "A task id must include a run and node.".into()))?;
    let text = request
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty() && text.chars().count() <= 4_000)
        .ok_or(("bad_request", "A comment of at most 4,000 characters is required.".into()))?;
    let mut stored = state.store.state.lock().await;
    let run = stored
        .runs
        .iter_mut()
        .find(|run| run.id == run_id && run.agent_id == agent.id)
        .ok_or(("not_found", "Task not found.".into()))?;
    let node = run
        .nodes
        .iter_mut()
        .find(|node| node.id == node_id)
        .ok_or(("not_found", "Task not found.".into()))?;
    node.comments.push(GraphComment {
        author: "You".into(),
        text: text.to_owned(),
        at: crate::store::now_seconds(),
    });
    run.updated = crate::store::now_seconds();
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(json!({}))
}

async fn add_automation(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = request
        .get("bot")
        .and_then(Value::as_str)
        .filter(|bot| !bot.trim().is_empty())
        .ok_or(("bad_request", "An automation bot is required.".into()))?;
    let name = request
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or(("bad_request", "An automation name is required.".into()))?;
    let prompt = request
        .get("prompt")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|prompt| !prompt.is_empty())
        .ok_or(("bad_request", "An automation prompt is required.".into()))?;
    let schedule_text = request
        .get("schedule")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "An automation schedule is required.".into()))?;
    let schedule = crate::automation::Schedule::parse(schedule_text)
        .map_err(|error| ("bad_request", error))?;
    let mode = match request
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("plan")
    {
        "plan" => crate::automation::AutomationMode::Plan,
        "build" => crate::automation::AutomationMode::Build,
        _ => {
            return Err((
                "bad_request",
                "Automation mode must be plan or build.".into(),
            ));
        }
    };
    let now = chrono::Local::now();
    let next_run = crate::automation::next_run_local(&schedule, now)
        .and_then(|next| u64::try_from(next.timestamp_millis()).ok());
    let mut stored = state.store.state.lock().await;
    let agent = stored
        .agents
        .iter()
        .find(|agent| agent.id == bot || agent.name == bot)
        .ok_or(("not_found", "Bot not found.".into()))?;
    let bot_id = agent.id.clone();
    let automation = crate::automation::Automation {
        id: Uuid::new_v4().to_string(),
        name: name.to_owned(),
        prompt: prompt.to_owned(),
        bot: bot_id.clone(),
        schedule: schedule_text.to_owned(),
        mode,
        enabled: true,
        goal_check: request
            .get("goal_check")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|check| !check.trim().is_empty()),
        memory: None,
        last_run: None,
        next_run,
        last_status: None,
        last_error: None,
    };
    let id = automation.id.clone();
    stored.automations.push(automation.clone());
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    state
        .store
        .publish_event(json!({"event":"automations.update","bot":bot_id}));
    Ok(json!({"automation":automation,"id":id}))
}

async fn set_automation_enabled(
    state: &AppState,
    request: &Value,
    enabled: bool,
) -> Result<Value, BridgeError> {
    let id = automation_id_param(request)?;
    let mut stored = state.store.state.lock().await;
    let automation = stored
        .automations
        .iter_mut()
        .find(|automation| automation.id == id)
        .ok_or(("not_found", "Automation not found.".into()))?;
    automation.enabled = enabled;
    let bot = automation.bot.clone();
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    state
        .store
        .publish_event(json!({"event":"automations.update","bot":bot}));
    Ok(json!({"id":id,"enabled":enabled}))
}

async fn remove_automation(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let id = automation_id_param(request)?;
    let mut stored = state.store.state.lock().await;
    let index = stored
        .automations
        .iter()
        .position(|automation| automation.id == id)
        .ok_or(("not_found", "Automation not found.".into()))?;
    let automation = stored.automations.remove(index);
    if let Err(error) = state.store.save(&stored).await {
        stored.automations.insert(index, automation);
        return Err(("internal", error.to_string()));
    }
    state
        .store
        .publish_event(json!({"event":"automations.update","bot":automation.bot}));
    Ok(json!({"id":id}))
}

async fn clear_automation_memory(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let id = automation_id_param(request)?;
    let mut stored = state.store.state.lock().await;
    let automation = stored
        .automations
        .iter_mut()
        .find(|automation| automation.id == id)
        .ok_or(("not_found", "Automation not found.".into()))?;
    automation.memory = None;
    let bot = automation.bot.clone();
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    state
        .store
        .publish_event(json!({"event":"automations.update","bot":bot}));
    Ok(json!({"id":id}))
}

fn automation_id_param(request: &Value) -> Result<String, BridgeError> {
    request
        .get("automation_id")
        .or_else(|| request.get("id"))
        .or_else(|| request.get("job"))
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .map(str::to_owned)
        .ok_or(("bad_request", "An automation id is required.".into()))
}

fn app_id_param(request: &Value) -> Result<String, BridgeError> {
    request
        .get("app_id")
        .or_else(|| request.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .map(str::to_owned)
        .ok_or(("bad_request", "An MCP server id is required.".into()))
}

fn apps_bridge_error(error: crate::Error) -> BridgeError {
    let code = match &error {
        crate::Error::NotFound(_) => "not_found",
        crate::Error::Invalid(_) => "bad_request",
        crate::Error::Busy(_) => "busy",
        _ => "internal",
    };
    (code, error.to_string())
}

fn plugin_id_param(request: &Value) -> Result<String, BridgeError> {
    request
        .get("plugin_id")
        .or_else(|| request.get("id"))
        .or_else(|| request.get("name"))
        .or_else(|| request.get("key"))
        .or_else(|| request.get("catalog_name"))
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .map(str::to_owned)
        .ok_or(("bad_request", "A plugin id is required.".into()))
}

fn plugin_bridge_error(error: plugin::PluginError) -> BridgeError {
    let code = match &error {
        plugin::PluginError::NotFound => "not_found",
        plugin::PluginError::Exists => "conflict",
        plugin::PluginError::State(_) => "internal",
        _ => "bad_request",
    };
    (code, error.to_string())
}

fn plugin_store_bridge_error(error: plugin_store::PluginStoreError) -> BridgeError {
    match error {
        plugin_store::PluginStoreError::Plugin(error) => plugin_bridge_error(error),
        error => {
            let code = match &error {
                plugin_store::PluginStoreError::Http(_)
                | plugin_store::PluginStoreError::Status(_) => "upstream",
                plugin_store::PluginStoreError::Io(_) => "internal",
                _ => "bad_request",
            };
            (code, error.to_string())
        }
    }
}

async fn fetch_plugin_store_index(
    runtime: &BridgeRuntime,
    client: &Client,
) -> Result<plugin_store::StoreIndex, plugin_store::PluginStoreError> {
    #[cfg(test)]
    if let Some(url) = runtime.store_index_url.as_deref() {
        return plugin_store::fetch_index_at(client, url).await;
    }
    #[cfg(not(test))]
    let _ = runtime;
    plugin_store::fetch_index(client).await
}

async fn plugin_store_catalog(store: &Store) -> Result<Value, BridgeError> {
    plugin_store_catalog_at(store, &plugin_store::configured_index_url()).await
}

async fn plugin_store_catalog_at(store: &Store, url: &str) -> Result<Value, BridgeError> {
    let client = match Client::builder().build() {
        Ok(client) => client,
        Err(error) => return Ok(json!({"entries":[],"error":error.to_string()})),
    };
    let index = match plugin_store::fetch_index_at(&client, url).await {
        Ok(index) => index,
        Err(error) => return Ok(json!({"entries":[],"error":error.to_string()})),
    };
    let installed = plugin::list(store).await.map_err(plugin_bridge_error)?;
    let installed_versions = installed
        .iter()
        .map(|plugin| (plugin.id.as_str(), plugin.version.as_str()))
        .collect::<HashMap<_, _>>();
    let entries = index
        .plugins
        .into_iter()
        .map(|entry| {
            let installed_version = installed_versions
                .get(entry.id.as_str())
                .map(|version| (*version).to_owned());
            let update_available = installed_version
                .as_ref()
                .is_some_and(|version| plugin_store::version_newer(&entry.version, version));
            json!({
                "id":entry.id,
                "name":entry.name,
                "version":entry.version,
                "description":entry.description,
                "author":entry.author,
                "installed_version":installed_version,
                "update_available":update_available,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({"entries":entries,"error":null}))
}

async fn thread_list(
    state: &AppState,
    runtime: &BridgeRuntime,
    request: &Value,
) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let active = runtime.inner.lock().await.active.clone();
    let stored = state.store.state.lock().await;
    let threads = stored
        .threads
        .iter()
        .filter(|thread| {
            thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title != "Bot Chat"
        })
        .map(|thread| {
            let route = thread.route.first();
            json!({
                "thread":thread.id,
                "title":thread.title,
                "parent_thread_id":thread.parent_thread_id,
                "graph_node":stored.runs.iter().any(|run| {
                    run.agent_id == agent.id
                        && run.nodes.iter().any(|node| {
                            node.child_thread_id.as_deref() == Some(thread.id.as_str())
                        })
                }),
                "cwd":thread.project_dir.as_deref().unwrap_or(""),
                "started_at":thread.created_at as f64 / 1000.0,
                "running":active.contains(&thread.id),
                "needs":false,
                "auto_approve":thread.autonomy == crate::store::Autonomy::High,
                "autonomy":thread.autonomy,
                "run":thread.run,
                "shared":thread.shared,
                "worktree":thread.worktree,
                "port":thread.port,
                "compare_group":thread.compare_group,
                "provider":route.map(|route| route.provider_id.clone()).unwrap_or_default(),
                "model":route.map(|route| route.model.clone()).unwrap_or_default(),
                "message_count":thread.messages.len(),
                "preview":thread.messages.last().map(|message| message.content.chars().take(120).collect::<String>()).unwrap_or_default(),
                "last":thread.updated_at as f64 / 1000.0
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({"threads":threads}))
}

fn allocate_thread_port() -> std::io::Result<u16> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}

async fn thread_create(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let mut stored = state.store.state.lock().await;
    let main = stored.threads.iter().find(|thread| {
        thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
    });
    let route = main
        .map(|thread| thread.route.clone())
        .filter(|route| !route.is_empty())
        .or_else(|| {
            stored
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| {
                    vec![RouteEntry {
                        provider_id: provider.id.clone(),
                        model: provider.models.first().cloned().unwrap_or_default(),
                    }]
                })
        })
        .unwrap_or_default();
    let project_dir = request
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| main.and_then(|thread| thread.project_dir.clone()))
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|path| path.to_string_lossy().into_owned())
        });
    let title = request
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("New Chat")
        .to_owned();
    let mut thread = Thread::new(title, project_dir, route);
    thread.agent_id = Some(agent.id);
    let mut setup_task = None;
    if request.get("worktree").and_then(Value::as_bool) == Some(true) {
        let Some(project_dir) = thread.project_dir.as_deref() else {
            return Err(("bad_request", "This folder isn't a git repository.".into()));
        };
        let canonical_project = std::fs::canonicalize(project_dir).map_err(|error| {
            (
                "bad_request",
                format!("Project folder could not be resolved: {error}"),
            )
        })?;
        let scripts = stored
            .project_scripts
            .get(&canonical_project.to_string_lossy().into_owned())
            .cloned()
            .unwrap_or_default();
        let worktree = crate::git::create_worktree(
            state.store.data_dir(),
            std::path::Path::new(project_dir),
            &thread.id,
            &thread.title,
        )
        .await
        .map_err(|error| {
            let message = error.to_string();
            (
                "bad_request",
                message
                    .strip_prefix("Invalid request: ")
                    .unwrap_or(&message)
                    .to_owned(),
            )
        })?;
        let port = allocate_thread_port().map_err(|error| {
            (
                "internal",
                format!("Could not assign a project port: {error}"),
            )
        })?;
        let worktree_path = worktree.path.clone();
        thread.project_dir = Some(worktree.path.clone());
        thread.worktree = Some(worktree);
        thread.port = Some(port);
        if !scripts.setup.trim().is_empty() {
            thread.setup_notice = Some(crate::store::SetupNotice {
                status: "Setup running".into(),
                output: String::new(),
            });
            setup_task = Some((thread.id.clone(), worktree_path, port, scripts.setup));
        }
    }
    let model = thread
        .route
        .first()
        .map(|route| route.model.clone())
        .unwrap_or_default();
    let provider = thread
        .route
        .first()
        .map(|route| route.provider_id.clone())
        .unwrap_or_default();
    let id = thread.id.clone();
    let row = json!({
        "thread":id,
        "title":thread.title,
        "cwd":thread.project_dir.as_deref().unwrap_or(""),
        "started_at":thread.created_at as f64 / 1000.0,
        "running":false,
        "needs":false,
        "auto_approve":thread.autonomy == crate::store::Autonomy::High,
        "autonomy":thread.autonomy,
        "run":thread.run,
        "goal":thread.goal,
        "check_loop":thread.check_loop,
        "shared":thread.shared,
        "worktree":thread.worktree,
        "port":thread.port,
        "message_count":0,
        "preview":"",
        "last":thread.updated_at as f64 / 1000.0,
        "model":model,
        "provider":provider,
        "reasoning":""
    });
    stored.threads.push(thread);
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    if let Some((thread_id, project_dir, port, command)) = setup_task {
        let store = state.store.clone();
        tokio::spawn(async move {
            let cancellation = tokio_util::sync::CancellationToken::new();
            let result = crate::api::run_project_command_with_timeout(
                &project_dir,
                &command,
                Some(port),
                std::time::Duration::from_secs(10 * 60),
                &cancellation,
            )
            .await;
            let (status, output) = match result {
                Ok(output) => ("Setup finished", output),
                Err(error) => ("Setup failed", error.to_string()),
            };
            let output = output
                .lines()
                .rev()
                .take(40)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            let mut stored = store.state.lock().await;
            if let Some(thread) = stored
                .threads
                .iter_mut()
                .find(|thread| thread.id == thread_id)
            {
                thread.setup_notice = Some(crate::store::SetupNotice {
                    status: status.into(),
                    output,
                });
                let _ = store.save(&stored).await;
            }
        });
    }
    Ok(row)
}

async fn thread_set_auto_approve(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let auto_approve = request
        .get("auto_approve")
        .and_then(Value::as_bool)
        .ok_or(("bad_request", "An access choice is required.".into()))?;
    let request = json!({
        "bot": request.get("bot"),
        "thread": request.get("thread"),
        "autonomy": if auto_approve { "high" } else { "low" }
    });
    thread_set_autonomy(state, &request).await
}

async fn thread_set_autonomy(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let id = request
        .get("thread")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    let autonomy = request
        .get("autonomy")
        .and_then(Value::as_str)
        .and_then(|value| match value {
            "off" => Some(crate::store::Autonomy::Off),
            "low" => Some(crate::store::Autonomy::Low),
            "medium" => Some(crate::store::Autonomy::Medium),
            "high" => Some(crate::store::Autonomy::High),
            _ => None,
        })
        .ok_or(("bad_request", "An autonomy level is required.".into()))?;
    let mut stored = state.store.state.lock().await;
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
        .ok_or(("not_found", "Thread not found.".into()))?;
    thread.autonomy = autonomy;
    thread.auto_approve = autonomy == crate::store::Autonomy::High;
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    if autonomy != crate::store::Autonomy::High {
        state.session_auto_approve.lock().await.remove(id);
    }
    Ok(json!({
        "auto_approve":autonomy == crate::store::Autonomy::High,
        "autonomy":autonomy
    }))
}

async fn thread_set_goal(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let id = request
        .get("thread")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    if !state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .any(|thread| thread.id == id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
    {
        return Err(("not_found", "Thread not found.".into()));
    }
    let objective = request
        .get("objective")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let check = request
        .get("check")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let max_turns = request
        .get("max_turns")
        .and_then(Value::as_u64)
        .unwrap_or(20) as u32;
    let goal = crate::api::set_thread_goal(state, id, objective, check, max_turns)
        .await
        .map_err(|error| ("bad_request", error.to_string()))?;
    Ok(json!({"goal":goal}))
}

async fn thread_clear_goal(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let id = request
        .get("thread")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    if !state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .any(|thread| thread.id == id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
    {
        return Err(("not_found", "Thread not found.".into()));
    }
    let goal = crate::api::clear_thread_goal(state, id)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(json!({"goal":goal}))
}

async fn thread_set_check_loop(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let id = request
        .get("thread")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    if !state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .any(|thread| thread.id == id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
    {
        return Err(("not_found", "Thread not found.".into()));
    }
    let enabled = request
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    crate::api::set_thread_check_loop(state, id, enabled)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(json!({"enabled":enabled}))
}

async fn thread_resume(
    state: &AppState,
    runtime: &BridgeRuntime,
    outgoing: &mpsc::UnboundedSender<Message>,
    request: &Value,
) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot.clone()).await?;
    let id = request
        .get("thread")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    {
        let stored = state.store.state.lock().await;
        if !stored
            .threads
            .iter()
            .any(|thread| thread.id == id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
        {
            return Err(("not_found", "Thread not found.".into()));
        }
    }
    {
        let mut inner = runtime.inner.lock().await;
        if inner.active.contains(id) {
            return Err(("busy", "This chat is already running.".into()));
        }
        inner.active.insert(id.to_owned());
    }
    let receiver = match crate::api::resume_bridge_thread(state, id).await {
        Ok(receiver) => receiver,
        Err(error) => {
            runtime.inner.lock().await.active.remove(id);
            return Err(("bad_request", error));
        }
    };
    tokio::spawn(run_turns(
        state.clone(),
        runtime.clone(),
        outgoing.clone(),
        PendingTurn {
            bot,
            thread_id: id.to_owned(),
            receiver,
        },
    ));
    Ok(json!({}))
}

async fn thread_dismiss_run(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let id = request
        .get("thread")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    let mut stored = state.store.state.lock().await;
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
        .ok_or(("not_found", "Thread not found.".into()))?;
    thread.run = None;
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(json!({}))
}

async fn thread_open(
    state: &AppState,
    runtime: &BridgeRuntime,
    request: &Value,
) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let id = request
        .get("thread")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    let thread = {
        let stored = state.store.state.lock().await;
        stored
            .threads
            .iter()
            .find(|thread| thread.id == id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
            .cloned()
            .ok_or(("not_found", "Thread not found.".into()))?
    };
    let route = thread.route.first();
    let messages = opened_messages(state.store.data_dir(), &thread)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(json!({
        "thread":thread.id,
        "session_id":thread.id,
        "title":thread.title,
        "cwd":thread.project_dir.as_deref().unwrap_or(""),
        "messages":messages,
        "running":runtime.inner.lock().await.active.contains(&thread.id),
        "model":route.map(|route| route.model.clone()).unwrap_or_default(),
        "provider":route.map(|route| route.provider_id.clone()).unwrap_or_default(),
        "reasoning":"",
        "worktree":thread.worktree,
        "compare_group":thread.compare_group,
        "mode":match thread.mode {
            crate::store::Mode::Build => "build",
            crate::store::Mode::Plan => "plan",
            crate::store::Mode::Creator => "creator"
        },
        "auto_approve":thread.autonomy == crate::store::Autonomy::High,
        "autonomy":thread.autonomy,
        "run":thread.run,
        "goal":thread.goal,
        "check_loop":thread.check_loop,
        "shared":thread.shared,
        "todos":thread.todos.iter().map(|todo| json!({
            "text":todo.text,
            "status":match todo.status {
                crate::store::TodoStatus::Pending => "pending",
                crate::store::TodoStatus::InProgress => "in_progress",
                crate::store::TodoStatus::Done => "completed"
            }
        })).collect::<Vec<_>>()
    }))
}

async fn opened_messages(data_dir: &Path, thread: &Thread) -> crate::Result<Vec<Value>> {
    let diffs =
        crate::checkpoint::transcript_diffs(data_dir, &thread.id, &thread.messages).await?;
    Ok(thread
        .messages
        .iter()
        .enumerate()
        .map(|(index, message)| {
            let mut row = json!({
                "id":message.id,
                "role":message.role,
                "text":message.content,
                "ts":message.created_at as f64 / 1000.0,
                "auto":message.auto,
                "duration_ms":message.duration_ms,
                "tools":message.tools,
                "changes":message.changes
            });
            if !diffs[index].is_empty() {
                row["turn_diffs"] = json!(diffs[index]);
            }
            row
        })
        .collect())
}

async fn thread_remove(
    state: &AppState,
    runtime: &BridgeRuntime,
    request: &Value,
) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let id = request
        .get("thread")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    if runtime.inner.lock().await.active.contains(id) {
        return Err(("busy", "Stop the thread before removing it.".into()));
    }
    let worktree = {
        let stored = state.store.state.lock().await;
        let target = stored
            .threads
            .iter()
            .position(|thread| {
                thread.id == id
                    && thread.agent_id.as_deref() == Some(agent.id.as_str())
                    && thread.title != "Bot Chat"
            })
            .ok_or(("not_found", "Thread not found.".into()))?;
        stored.threads[target].worktree.clone()
    };
    let kept_worktree = if let Some(worktree) = worktree {
        if crate::git::remove_worktree(&worktree)
            .await
            .map_err(|error| ("internal", error.to_string()))?
        {
            None
        } else {
            Some(worktree.path)
        }
    } else {
        None
    };
    let mut stored = state.store.state.lock().await;
    let target = stored
        .threads
        .iter()
        .position(|thread| {
            thread.id == id
                && thread.agent_id.as_deref() == Some(agent.id.as_str())
                && thread.title != "Bot Chat"
        })
        .ok_or(("not_found", "Thread not found.".into()))?;
    stored.threads.remove(target);
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    let mut result = json!({"thread":id,"archived":false});
    if let Some(path) = kept_worktree {
        result["kept_worktree"] = json!(path);
    }
    Ok(result)
}

async fn git_thread(state: &AppState, request: &Value,
) -> Result<crate::store::Thread, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let id = request.get("thread").and_then(Value::as_str)
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    state.store.state.lock().await.threads.iter()
        .find(|thread| thread.id == id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
        .cloned().ok_or(("not_found", "Thread not found.".into()))
}

async fn git_status(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let thread = git_thread(state, request).await?;
    let project = thread.project_dir.as_deref().ok_or(("bad_request", "Project folder not found.".into()))?;
    crate::git::status(std::path::Path::new(project)).await.map_err(|error| ("bad_request", error.to_string()))
}

async fn git_diff(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let thread = git_thread(state, request).await?;
    let project = thread.project_dir.as_deref().ok_or(("bad_request", "Project folder not found.".into()))?;
    let path = request.get("path").and_then(Value::as_str);
    let diff = crate::git::diff(std::path::Path::new(project), path).await.map_err(|error| ("bad_request", error.to_string()))?;
    Ok(json!({"diff":diff}))
}

async fn git_revert(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let thread = git_thread(state, request).await?;
    let project = thread.project_dir.as_deref().ok_or(("bad_request", "Project folder not found.".into()))?;
    let path = request.get("path").and_then(Value::as_str).ok_or(("bad_request", "A file path is required.".into()))?;
    crate::git::revert(std::path::Path::new(project), path).await.map_err(|error| ("bad_request", error.to_string()))?;
    Ok(json!({"ok":true}))
}

async fn git_commit(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let thread = git_thread(state, request).await?;
    let project = thread.project_dir.as_deref().ok_or(("bad_request", "Project folder not found.".into()))?;
    let message = request.get("message").and_then(Value::as_str).ok_or(("bad_request", "A commit message is required.".into()))?;
    crate::git::commit(std::path::Path::new(project), message).await.map_err(|error| ("bad_request", error.to_string()))?;
    Ok(json!({"ok":true}))
}

async fn git_push(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let thread = git_thread(state, request).await?;
    let project = thread.project_dir.as_deref().ok_or(("bad_request", "Project folder not found.".into()))?;
    let compare_url = crate::git::push(std::path::Path::new(project)).await.map_err(|error| ("upstream", error.to_string()))?;
    Ok(json!({"compare_url":compare_url}))
}

async fn compare_keep(
    state: &AppState,
    runtime: &BridgeRuntime,
    request: &Value,
) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot.clone()).await?;
    let id = request.get("thread").and_then(Value::as_str)
        .ok_or(("bad_request", "A thread id is required.".into()))?;
    let (group, siblings) = {
        let stored = state.store.state.lock().await;
        let kept = stored.threads.iter().find(|thread| thread.id == id && thread.agent_id.as_deref() == Some(agent.id.as_str()))
            .ok_or(("not_found", "Thread not found.".into()))?;
        let group = kept.compare_group.clone().ok_or(("bad_request", "Thread is not part of a comparison.".into()))?;
        let siblings = stored.threads.iter().filter(|thread| {
                thread.compare_group.as_deref() == Some(group.as_str()) && thread.id != id
            })
            .map(|thread| thread.id.clone()).collect::<Vec<_>>();
        (group, siblings)
    };
    let active = runtime.inner.lock().await.active.clone();
    if siblings.iter().any(|sibling| active.contains(sibling)) {
        return Err(("busy", "Stop the comparison before keeping a thread.".into(),
        ));
    }
    {
        let mut stored = state.store.state.lock().await;
        if let Some(thread) = stored.threads.iter_mut().find(|thread| thread.id == id) {
            thread.compare_group = None;
        }
        state.store.save(&stored).await.map_err(|error| ("internal", error.to_string()))?;
    }
    let mut removed = Vec::new();
    for sibling in siblings {
        let result = thread_remove(state, runtime, &json!({"bot":bot,"thread":sibling})).await?;
        removed.push(result);
    }
    Ok(json!({"thread":id,"compare_group":group,"removed":removed}))
}

async fn set_model(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let thread_id = chat_thread_id(
        state,
        &bot,
        request.get("session").and_then(Value::as_str),
        true,
    )
    .await?;
    let requested_provider = request.get("provider").and_then(Value::as_str);
    let requested_model = request.get("model").and_then(Value::as_str);
    let mut stored = state.store.state.lock().await;
    let thread_index = stored
        .threads
        .iter()
        .position(|thread| thread.id == thread_id)
        .ok_or(("not_found", "Chat not found.".into()))?;
    let current = stored.threads[thread_index].route.first().cloned();
    let provider = requested_provider
        .and_then(|provider| {
            stored.providers.iter().find(|candidate| {
                candidate.enabled && (candidate.id == provider || candidate.name == provider)
            })
        })
        .or_else(|| {
            current.as_ref().and_then(|route| {
                stored
                    .providers
                    .iter()
                    .find(|provider| provider.id == route.provider_id && provider.enabled)
            })
        })
        .cloned()
        .ok_or(("not_found", "Provider not found or disabled.".into()))?;
    let model = requested_model
        .map(str::to_owned)
        .or_else(|| {
            current
                .as_ref()
                .filter(|route| route.provider_id == provider.id)
                .map(|route| route.model.clone())
        })
        .or_else(|| provider.models.first().cloned())
        .ok_or(("bad_request", "Provider has no configured models.".into()))?;
    if !provider.models.iter().any(|candidate| candidate == &model) {
        return Err((
            "bad_request",
            "Model is not configured for this provider.".into(),
        ));
    }
    let route = RouteEntry {
        provider_id: provider.id.clone(),
        model: model.clone(),
    };
    if stored.threads[thread_index].route.is_empty() {
        stored.threads[thread_index].route.push(route);
    } else {
        stored.threads[thread_index].route[0] = route;
    }
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(json!({
        "provider":provider.id,
        "model":model,
        "reasoning":request.get("reasoning").and_then(Value::as_str).unwrap_or(""),
        "reasoning_levels":["none","low","medium","high"]
    }))
}

async fn chat_command(
    state: &AppState,
    outgoing: &mpsc::UnboundedSender<Message>,
    request: &Value,
) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let text = request
        .get("text")
        .and_then(Value::as_str)
        .ok_or(("bad_request", "Command text is required.".into()))?
        .trim();
    let command = text
        .strip_prefix('/')
        .ok_or(("bad_request", "Commands must start with /.".into()))?;
    let (name, argument) = command
        .split_once(char::is_whitespace)
        .unwrap_or((command, ""));
    let session = request.get("session").and_then(Value::as_str);
    let thread_id = chat_thread_id(state, &bot, session, true).await?;
    let output = match name {
        "model" if !argument.trim().is_empty() => {
            set_model(
                state,
                &json!({"bot":bot,"session":session,"model":argument.trim()}),
            )
            .await?;
            format!("Model changed to {}.", argument.trim())
        }
        "model" => {
            let stored = state.store.state.lock().await;
            let model = stored
                .threads
                .iter()
                .find(|thread| thread.id == thread_id)
                .and_then(|thread| thread.route.first())
                .map(|route| route.model.as_str())
                .unwrap_or("not set");
            format!("Current model: {model}")
        }
        "plan" | "build" | "creator" => {
            let mut stored = state.store.state.lock().await;
            let thread = stored
                .threads
                .iter_mut()
                .find(|thread| thread.id == thread_id)
                .ok_or(("not_found", "Chat not found.".into()))?;
            let (mode, label) = mode_command(name);
            thread.mode = mode;
            state
                .store
                .save(&stored)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
            format!("Switched to {label} mode.")
        }
        "compact" => {
            crate::api::compact_bridge_thread(state, &thread_id)
                .await
                .map_err(|error| ("bad_request", error))?;
            "Conversation compacted.".to_owned()
        }
        "new" => {
            let mut params = json!({"bot":bot});
            if !argument.trim().is_empty() {
                params["title"] = json!(argument.trim());
            }
            let thread = thread_create(state, &params).await?;
            let id = thread["thread"].as_str().unwrap_or_default();
            let title = thread["title"].as_str().unwrap_or("New Chat");
            send_event(
                outgoing,
                json!({"event":"thread.added","bot":bot,"thread":id,"title":title}),
            );
            format!("Started thread: {title}")
        }
        "rewind" => {
            crate::api::rewind_bridge_thread(state, &thread_id)
                .await
                .map_err(|error| ("bad_request", error))?;
            "Last turn rewound.".to_owned()
        }
        _ => return Err(("bad_request", format!("Unknown command: /{name}"))),
    };
    send_event(
        outgoing,
        json!({
            "event":"command.output","bot":bot,"id":Uuid::new_v4().to_string(),
            "text":output,"command":text
        }),
    );
    Ok(json!({}))
}

fn not_available(op: &str) -> Result<Value, (&'static str, String)> {
    Err((
        "not_available",
        format!("{op} is not available in Capri yet."),
    ))
}

async fn bots_list(
    store: &Store,
    runtime: &BridgeRuntime,
) -> Result<Value, (&'static str, String)> {
    let mut stored = store.state.lock().await;
    if stored.agents.is_empty() {
        stored.agents.push(default_agent());
        store
            .save(&stored)
            .await
            .map_err(|error| ("internal", error.to_string()))?;
    }
    let provider = stored.providers.iter().find(|provider| provider.enabled);
    let active = runtime.inner.lock().await.active.clone();
    let bots: Vec<_> = stored
        .agents
        .iter()
        .enumerate()
        .map(|(index, agent)| {
            let route = stored
                .threads
                .iter()
                .find(|thread| {
                    thread.agent_id.as_deref() == Some(agent.id.as_str())
                        && thread.title == "Bot Chat"
                })
                .and_then(|thread| thread.route.first());
            let running = stored
                .threads
                .iter()
                .any(|thread| {
                    thread.agent_id.as_deref() == Some(agent.id.as_str())
                        && active.contains(&thread.id)
                });
            json!({
                "name":agent.id,
                "display_name":agent.name,
                "is_default":index == 0,
                "model":route.map(|route|route.model.as_str()).unwrap_or(""),
                "provider":route.map(|route|route.provider_id.as_str()).unwrap_or_else(||provider.map(|provider|provider.id.as_str()).unwrap_or("")),
                "description":agent.system_prompt,
                "avatar_rev":agent.avatar_rev,
                "status":if provider.is_some() {"online"} else {"offline"},
                "running":running
            })
        })
        .collect();
    Ok(json!({"bots":bots}))
}

async fn bots_restart(
    state: &AppState,
    outgoing: &mpsc::UnboundedSender<Message>,
    request: &Value,
) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot.clone()).await?;
    let bot_threads = {
        let stored = state.store.state.lock().await;
        stored
            .threads
            .iter()
            .filter(|thread| thread.agent_id.as_deref() == Some(agent.id.as_str()))
            .map(|thread| (thread.id.clone(), thread.title.clone()))
            .collect::<Vec<_>>()
    };
    let active_threads = bot_threads
        .into_iter()
        .filter(|(thread_id, _)| crate::api::thread_running(state, thread_id))
        .collect::<Vec<_>>();
    if !active_threads.is_empty()
        && request.get("interrupt").and_then(Value::as_bool) != Some(true)
    {
        return Ok(json!({
            "outcome":"refused",
            "work":active_threads.iter().map(|(_, title)| json!({
                "kind":"chat","name":title,"secs":null,"bot":bot
            })).collect::<Vec<_>>()
        }));
    }
    if !active_threads.is_empty() {
        for (thread_id, _) in &active_threads {
            chat_interrupt(state, &json!({"bot":bot,"session":thread_id})).await?;
        }
    }
    match plugin::reload(&state.store).await {
        Ok(_) => {
            send_event(
                outgoing,
                json!({"event":"bot.status","bot":bot,"status":"online","running":false}),
            );
            send_event(
                outgoing,
                json!({"event":"bot.restarted","bot":bot,"ok":true}),
            );
            Ok(json!({"outcome":"ok","bots":[bot]}))
        }
        Err(error) => Ok(json!({"outcome":"failed","line":error.to_string()})),
    }
}

async fn chat_interrupt(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let thread_id = chat_thread_id(
        state,
        &bot,
        request.get("session").and_then(Value::as_str),
        false,
    )
    .await?;
    crate::api::interrupt_bridge_thread(state, &thread_id).await;
    Ok(json!({}))
}

async fn find_agent(store: &Store, bot: String) -> Result<Agent, (&'static str, String)> {
    let stored = store.state.lock().await;
    stored
        .agents
        .iter()
        .find(|agent| agent.id == bot || agent.name == bot)
        .cloned()
        .ok_or(("not_found", "Bot not found.".into()))
}

async fn main_route(store: &Store, agent_id: &str) -> Option<Vec<RouteEntry>> {
    let stored = store.state.lock().await;
    stored
        .threads
        .iter()
        .find(|thread| thread.agent_id.as_deref() == Some(agent_id) && thread.title == "Bot Chat")
        .map(|thread| thread.route.clone())
        .or_else(|| {
            stored
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| {
                    vec![RouteEntry {
                        provider_id: provider.id.clone(),
                        model: provider.models.first().cloned().unwrap_or_default(),
                    }]
                })
        })
}

async fn models_options(state: &AppState, bot: String) -> Result<Value, (&'static str, String)> {
    let agent = find_agent(&state.store, bot).await?;
    let stored = state.store.state.lock().await;
    let providers: Vec<_> = stored
        .providers
        .iter()
        .filter(|provider| provider.enabled)
        .map(|provider| {
            json!({
                "id":provider.id,
                "slug":provider.id,
                "name":provider.name,
                "base_url":provider.base_url,
                "models":provider.models
            })
        })
        .collect();
    let route = stored
        .threads
        .iter()
        .find(|thread| {
            thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
        })
        .and_then(|thread| thread.route.first());
    let current_provider = route
        .map(|route| route.provider_id.clone())
        .or_else(|| {
            stored
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| provider.id.clone())
        })
        .unwrap_or_default();
    let current_model = route
        .map(|route| route.model.clone())
        .or_else(|| {
            stored
                .providers
                .iter()
                .find(|provider| provider.id == current_provider)
                .and_then(|provider| provider.models.first().cloned())
        })
        .unwrap_or_default();
    Ok(json!({
        "providers":providers,
        "current":{"model":current_model,"provider":current_provider,"reasoning":"","reasoning_wire":""},
        "reasoning_levels":[]
    }))
}

async fn fallback_get(state: &AppState, bot: String) -> Result<Value, (&'static str, String)> {
    let agent = find_agent(&state.store, bot).await?;
    let route = main_route(&state.store, &agent.id)
        .await
        .unwrap_or_default();
    let chain: Vec<_> = route
        .iter()
        .skip(1)
        .map(|entry| json!({"provider":entry.provider_id,"model":entry.model}))
        .collect();
    Ok(json!({"chain":chain,"editable":true}))
}

async fn fallback_set(state: &AppState, request: &Value) -> Result<Value, (&'static str, String)> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let base = request
        .get("base")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let chain = request
        .get("chain")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut stored = state.store.state.lock().await;
    let thread_index = stored
        .threads
        .iter()
        .position(|thread| {
            thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
        })
        .ok_or(("not_found", "Main chat has not been created.".into()))?;
    let current: Vec<_> = stored.threads[thread_index]
        .route
        .iter()
        .skip(1)
        .map(|entry| json!({"provider":entry.provider_id,"model":entry.model}))
        .collect();
    if current != base {
        return Err((
            "changed",
            "Fallback list changed; reload it before editing.".into(),
        ));
    }
    let mut next = stored.threads[thread_index]
        .route
        .first()
        .cloned()
        .into_iter()
        .collect::<Vec<_>>();
    for entry in &chain {
        let provider = entry.get("provider").and_then(Value::as_str).unwrap_or("");
        let model = entry.get("model").and_then(Value::as_str).unwrap_or("");
        if !stored.providers.iter().any(|candidate| {
            candidate.id == provider
                && candidate.enabled
                && candidate.models.iter().any(|item| item == model)
        }) {
            return Err(("bad_request", "Fallback model is not configured.".into()));
        }
        next.push(RouteEntry {
            provider_id: provider.to_owned(),
            model: model.to_owned(),
        });
    }
    stored.threads[thread_index].route = next;
    let response = json!({"chain":chain,"editable":true,"outcome":"ok"});
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(response)
}

async fn chat_open(state: &AppState, request: &Value) -> Result<Value, (&'static str, String)> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let mut stored = state.store.state.lock().await;
    let index = stored.threads.iter().position(|thread| {
        thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
    });
    let index = match index {
        Some(index) => index,
        None if request.get("existing_only").and_then(Value::as_bool) == Some(true) => {
            return Err(("not_found", "Main chat does not exist.".into()));
        }
        None => {
            let route = stored
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| {
                    vec![RouteEntry {
                        provider_id: provider.id.clone(),
                        model: provider.models.first().cloned().unwrap_or_default(),
                    }]
                })
                .unwrap_or_default();
            let project_dir = std::env::current_dir()
                .ok()
                .map(|path| path.to_string_lossy().into_owned());
            let mut thread = Thread::new("Bot Chat".into(), project_dir, route);
            thread.agent_id = Some(agent.id);
            stored.threads.push(thread);
            stored.threads.len() - 1
        }
    };
    let route = stored.providers.iter().find(|provider| provider.enabled).map(|provider| RouteEntry {
            provider_id: provider.id.clone(),
            model: provider.models.first().cloned().unwrap_or_default(),
    });
    if stored.threads[index].route.is_empty()
        && let Some(route) = route
    {
        stored.threads[index].route.push(route);
    }
    let thread = stored.threads[index].clone();
    let route = thread.route.first();
    let provider = route
        .map(|route| route.provider_id.clone())
        .unwrap_or_default();
    let model = route.map(|route| route.model.clone()).unwrap_or_default();
    let session = thread.id.clone();
    let mut result = json!({
        "session_id":session,"messages":[],"running":thread.run.as_ref().is_some_and(|run| run.status == "running"),
        "run":thread.run.clone(),
        "goal":thread.goal.clone(),
        "check_loop":thread.check_loop,
        "model":model,"provider":provider,"reasoning":"","reasoning_wire":"",
        "auto_approve":thread.autonomy == crate::store::Autonomy::High,
        "autonomy":thread.autonomy,
        "shared":thread.shared,
        "worktree":thread.worktree,
        "compare_group":thread.compare_group,
        "mode":match thread.mode { Mode::Build => "build", Mode::Plan => "plan", Mode::Creator => "creator" },
        "todos":thread.todos.iter().map(|todo| json!({
            "text":todo.text,
            "status":match todo.status {
                crate::store::TodoStatus::Pending => "pending",
                crate::store::TodoStatus::InProgress => "in_progress",
                crate::store::TodoStatus::Done => "completed"
            }
        })).collect::<Vec<_>>()
    });
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    drop(stored);
    result["messages"] = json!(
        opened_messages(state.store.data_dir(), &thread)
            .await
            .map_err(|error| ("internal", error.to_string()))?
    );
    Ok(result)
}

async fn skills_list(state: &AppState, _request: &Value) -> Result<Value, BridgeError> {
    let mut notes = Vec::new();
    let skills = crate::plugin::skill_sources(&state.store, &mut notes).await;
    Ok(json!({
        "skills":skills.into_iter().map(|skill| json!({
            "name":skill.name,
            "description":skill.description
        })).collect::<Vec<_>>()
    }))
}

fn default_agent() -> Agent {
    Agent {
        id: Uuid::new_v4().to_string(),
        name: "Capri".into(),
        avatar_rev: None,
        system_prompt: "You are Capri, a helpful coding assistant.".into(),
    }
}

async fn bot_avatar(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    use base64::Engine as _;
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let Some(rev) = agent.avatar_rev else {
        return Ok(json!({"rev":null,"data":null}));
    };
    let path = avatar_path(state, &agent)?;
    let bytes = match tokio::fs::read(path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({"rev":null,"data":null}));
        }
        Err(error) => return Err(("internal", error.to_string())),
    };
    if bytes.len() > 2 * 1024 * 1024 {
        return Ok(json!({"rev":null,"data":null}));
    }
    let Some(mime) = image_mime(&bytes) else {
        return Ok(json!({"rev":null,"data":null}));
    };
    Ok(
        json!({"rev":rev,"data":format!("data:{mime};base64,{}",base64::engine::general_purpose::STANDARD.encode(bytes))}),
    )
}

fn avatar_path(state: &AppState, agent: &Agent) -> Result<PathBuf, BridgeError> {
    if !agent
        .id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err((
            "internal",
            "Bot id cannot be used as an avatar filename.".into(),
        ));
    }
    Ok(state.store.data_dir().join("avatars").join(&agent.id))
}

async fn bot_set_avatar(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    use base64::Engine as _;
    let bot = bot_param(request)?;
    let clear = request.get("clear").and_then(Value::as_bool) == Some(true)
        || request.get("data").is_none_or(Value::is_null);
    let bytes = if clear {
        None
    } else {
        let data = request
            .get("data")
            .and_then(Value::as_str)
            .ok_or(("bad_request", "Avatar data is required.".into()))?;
        if data.len() > 2_800_000 {
            return Err(("bad_request", "Avatar must be at most 2 MB.".into()));
        }
        let (declared, encoded) = data.split_once(',').ok_or((
            "bad_request",
            "Avatar data must be a PNG, JPEG, WebP, or GIF data URL.".into(),
        ))?;
        let declared = declared
            .strip_prefix("data:")
            .and_then(|s| s.strip_suffix(";base64"))
            .ok_or((
                "bad_request",
                "Avatar data must be a PNG, JPEG, WebP, or GIF data URL.".into(),
            ))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| ("bad_request", "Avatar data is not valid base64.".into()))?;
        if bytes.len() > 2 * 1024 * 1024 || image_mime(&bytes) != Some(declared) {
            return Err((
                "bad_request",
                "Avatar must be a valid PNG, JPEG, WebP, or GIF image no larger than 2 MB.".into(),
            ));
        }
        Some(bytes)
    };
    let mut stored = state.store.state.lock().await;
    let agent = stored
        .agents
        .iter_mut()
        .find(|a| a.id == bot || a.name == bot)
        .ok_or(("not_found", "Bot not found.".into()))?;
    let path = avatar_path(state, agent)?;
    if let Some(bytes) = bytes {
        let parent = path
            .parent()
            .ok_or(("internal", "Avatar path has no parent.".into()))?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| ("internal", error.to_string()))?;
        let temp = path.with_extension("tmp");
        tokio::fs::write(&temp, bytes)
            .await
            .map_err(|error| ("internal", error.to_string()))?;
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            tokio::fs::remove_file(&path)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
        }
        tokio::fs::rename(temp, &path)
            .await
            .map_err(|error| ("internal", error.to_string()))?;
        let next = agent.avatar_rev.unwrap_or_default().saturating_add(1);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or_default();
        agent.avatar_rev = Some(now.max(next));
    } else {
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            tokio::fs::remove_file(&path)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
        }
        agent.avatar_rev = None;
    }
    let rev = agent.avatar_rev;
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(json!({"avatar_rev":rev}))
}

fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

async fn accounts_pool(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let stored = state.store.state.lock().await;
    let current_id = stored
        .threads
        .iter()
        .find(|thread| {
            thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
        })
        .and_then(|thread| thread.route.first())
        .map(|route| route.provider_id.as_str())
        .or_else(|| {
            stored
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| provider.id.as_str())
        })
        .unwrap_or("");
    let provider = stored
        .providers
        .iter()
        .find(|provider| provider.id == current_id);
    let pool = provider.and_then(|provider| provider.pool.as_deref());
    let candidates = stored
        .providers
        .iter()
        .filter(|candidate| {
            candidate.id == current_id
                || pool.is_some_and(|pool| candidate.pool.as_deref() == Some(pool))
        })
        .enumerate()
        .map(|(index, candidate)| {
            json!({
                "n":index + 1,
                "label":candidate.name,
                "auth_type":"provider",
                "entry_id":candidate.id,
                "priority":index + 1,
                "source":"capri",
                "status":"unknown",
                "current":candidate.id == current_id
            })
        })
        .collect::<Vec<_>>();
    let credentials = json!({
        "id":current_id,
        "credentials":candidates
    });
    let free = stored
        .providers
        .iter()
        .filter(|candidate| candidate.pool.is_none() && candidate.id != current_id)
        .map(|candidate| json!({"id":candidate.id,"label":candidate.name}))
        .collect::<Vec<_>>();
    Ok(json!({
        "bot":agent.id,
        "provider":current_id,
        "via_cpa":false,
        "version":"Capri",
        "providers":if current_id.is_empty() { Vec::<Value>::new() } else { vec![credentials] },
        "free":free
    }))
}

async fn panel_worktrees(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let worktrees = {
        let stored = state.store.state.lock().await;
        stored
            .threads
            .iter()
            .filter(|thread| thread.agent_id.as_deref() == Some(agent.id.as_str()))
            .filter_map(|thread| {
                thread.worktree.as_ref().map(|worktree| {
                    let last = thread
                        .messages
                        .iter()
                        .filter(|message| {
                            message.tools.iter().any(|tool| tool.name == "run_command")
                        })
                        .map(|message| message.created_at as f64 / 1000.0)
                        .max_by(f64::total_cmp)
                        .unwrap_or(0.0);
                    (worktree.clone(), last)
                })
            })
            .collect::<Vec<_>>()
    };
    let mut result = Vec::with_capacity(worktrees.len());
    for (worktree, last) in worktrees {
        let path = Path::new(&worktree.path);
        let dirty = crate::git::status(path)
            .await
            .ok()
            .and_then(|status| status["files"].as_array().map(|files| files.len() as u64));
        let head = git_output(path, &["rev-parse", "--verify", "HEAD"])
            .await
            .unwrap_or_else(|| worktree.base.clone());
        result.push(json!({
            "path":worktree.path,
            "branch":worktree.branch,
            "head":head,
            "repo":worktree.repo,
            "dirty":dirty,
            "last":last
        }));
    }
    Ok(json!({"worktrees":result}))
}

async fn panel_terminal(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let stored = state.store.state.lock().await;
    let mut runs = stored
        .threads
        .iter()
        .filter(|thread| thread.agent_id.as_deref() == Some(agent.id.as_str()))
        .flat_map(|thread| {
            thread.messages.iter().flat_map(move |message| {
                message
                    .tools
                    .iter()
                    .filter(|tool| tool.name == "run_command")
                    .map(move |tool| {
                        json!({
                            "id":tool.id,
                            "command":tool.args.get("command").and_then(Value::as_str).unwrap_or(""),
                            "output":tool.output,
                            "exit_code":if tool.ok { Some(0) } else { None::<i32> },
                            "cwd":thread.project_dir.as_deref().unwrap_or(""),
                            "source":"tui",
                            "session_id":thread.id,
                            "ts":message.created_at as f64 / 1000.0
                        })
                    })
            })
        })
        .collect::<Vec<_>>();
    runs.sort_by(|a, b| {
        b.get("ts")
            .and_then(Value::as_f64)
            .unwrap_or_default()
            .total_cmp(&a.get("ts").and_then(Value::as_f64).unwrap_or_default())
    });
    runs.truncate(50);
    Ok(json!({"runs":runs}))
}

async fn git_output(folder: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()
        .await
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

async fn git_stamp(folder: &Path) -> Option<String> {
    git_output(folder, &["rev-parse", "--show-toplevel"]).await?;
    let head = git_output(folder, &["rev-parse", "--verify", "HEAD"])
        .await
        .unwrap_or_default();
    let index = git_output(folder, &["rev-parse", "--git-path", "index"])
        .await
        .map(PathBuf::from)
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                folder.join(path)
            }
        });
    let modified = match index {
        Some(index) => tokio::fs::metadata(index)
            .await
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos())
            .unwrap_or_default(),
        None => 0,
    };
    Some(format!("{head}:{modified}"))
}

async fn term_git_stamps(request: &Value) -> Result<Value, BridgeError> {
    let folders = request
        .get("folders")
        .and_then(Value::as_array)
        .ok_or(("bad_request", "A folders list is required.".into()))?;
    if folders.len() > 256 {
        return Err((
            "bad_request",
            "At most 256 folders can be checked at once.".into(),
        ));
    }
    let mut stamps = serde_json::Map::new();
    for folder in folders.iter().filter_map(Value::as_str) {
        stamps.insert(
            folder.to_owned(),
            git_stamp(Path::new(folder))
                .await
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
    }
    Ok(json!({"stamps":stamps}))
}

async fn term_git_status(request: &Value) -> Result<Value, BridgeError> {
    let folder = request
        .get("folder")
        .and_then(Value::as_str)
        .filter(|folder| !folder.is_empty())
        .ok_or(("bad_request", "A folder is required.".into()))?;
    let path = Path::new(folder);
    let status = match crate::git::status(path).await {
        Ok(status) => status,
        Err(crate::Error::Invalid(_)) => return Ok(json!({"state":null})),
        Err(error) => return Err(("internal", error.to_string())),
    };
    let branch = status.get("branch").cloned().unwrap_or(Value::Null);
    let changed = status
        .get("files")
        .and_then(Value::as_array)
        .map_or(0, |files| files.len());
    let commit = git_output(path, &["rev-parse", "--short=7", "--verify", "HEAD"])
        .await
        .map(Value::String)
        .unwrap_or(Value::Null);
    let upstream = git_output(
        path,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )
    .await;
    let has_upstream = upstream.is_some();
    let (ahead, behind) = if has_upstream {
        git_output(
            path,
            &["rev-list", "--left-right", "--count", "HEAD...@{u}"],
        )
        .await
        .and_then(|counts| {
            let mut counts = counts
                .split_whitespace()
                .filter_map(|part| part.parse::<u64>().ok());
            Some((counts.next()?, counts.next()?))
        })
        .map(|(ahead, behind)| (json!(ahead), json!(behind)))
        .unwrap_or((Value::Null, Value::Null))
    } else {
        (Value::Null, Value::Null)
    };
    Ok(json!({"state":{
        "branch":branch,
        "commit":commit,
        "upstream":upstream,
        "ahead":if has_upstream { ahead } else { Value::Null },
        "behind":if has_upstream { behind } else { Value::Null },
        "changed":changed,
        "more":false
    }}))
}

fn media_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "gif" => "image/gif",
        "jpeg" | "jpg" => "image/jpeg",
        "json" => "application/json",
        "md" => "text/markdown",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "txt" => "text/plain",
        "wav" => "audio/wav",
        "webm" => "video/webm",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

async fn media_read(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    use base64::Engine as _;
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let raw = request
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .ok_or(("bad_request", "A media path is required.".into()))?;
    let project_dirs = {
        let stored = state.store.state.lock().await;
        let mut dirs = stored
            .threads
            .iter()
            .filter(|thread| thread.agent_id.as_deref() == Some(agent.id.as_str()))
            .filter_map(|thread| thread.project_dir.as_ref().map(PathBuf::from))
            .collect::<Vec<_>>();
        if let Some(main) = stored
            .threads
            .iter()
            .find(|thread| {
                thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
            })
            .and_then(|thread| thread.project_dir.as_ref())
            .map(PathBuf::from)
        {
            dirs.retain(|dir| dir != &main);
            dirs.insert(0, main);
        }
        dirs
    };
    let mut project_roots = Vec::new();
    for root in project_dirs {
        if let Ok(root) = tokio::fs::canonicalize(root).await
            && !project_roots.contains(&root)
        {
            project_roots.push(root);
        }
    }
    let mut roots = project_roots.clone();
    let data_root = tokio::fs::canonicalize(state.store.data_dir()).await.ok();
    let mut data_media_roots = Vec::new();
    if let Some(data_root) = &data_root {
        for name in ["avatars", "artifacts"] {
            let root = data_root.join(name);
            if tokio::fs::symlink_metadata(&root)
                .await
                .is_ok_and(|metadata| metadata.file_type().is_dir())
                && let Ok(canonical) = tokio::fs::canonicalize(&root).await
                && canonical == root
            {
                if !roots.contains(&canonical) {
                    roots.push(canonical.clone());
                }
                data_media_roots.push(canonical);
            }
        }
    }
    if let Ok(root) = tokio::fs::canonicalize(std::env::temp_dir()).await
        && !roots.contains(&root)
    {
        roots.push(root);
    }
    if roots.is_empty() {
        return Err((
            "forbidden",
            "No permitted local directories are available for this bot.".into(),
        ));
    }
    let requested = if let Some(relative) = raw.strip_prefix("~/") {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .filter(|home| !home.as_os_str().is_empty())
            .ok_or(("bad_request", "Could not resolve the media path home directory.".into()))?;
        home.join(relative)
    } else {
        PathBuf::from(raw)
    };
    let candidates = if requested.is_absolute() {
        vec![requested]
    } else {
        project_roots
            .iter()
            .map(|root| root.join(&requested))
            .collect::<Vec<_>>()
    };
    let mut resolved = None;
    for candidate in candidates {
        let data_candidate = candidate.starts_with(state.store.data_dir())
            || data_root
                .as_ref()
                .is_some_and(|root| candidate.starts_with(root));
        if let Ok(path) = tokio::fs::canonicalize(candidate).await {
            let in_data_root = data_root
                .as_ref()
                .is_some_and(|root| path.starts_with(root));
            let in_project = project_roots.iter().any(|root| {
                path.starts_with(root)
                    && (!in_data_root
                        || data_root.as_ref().is_some_and(|data| {
                            root != data && root.starts_with(data)
                        }))
            });
            if ((!data_candidate && !in_data_root)
                || in_project
                || data_media_roots.iter().any(|root| path.starts_with(root)))
                && roots.iter().any(|root| path.starts_with(root))
            {
                resolved = Some(path);
                break;
            }
        }
    }
    let path = resolved.ok_or((
        "forbidden",
        "Media path must resolve to a file inside one of this bot's project folders, Capri's avatar or browser-artifact folders, or the system temp directory.".into(),
    ))?;
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|_| ("unreadable", "Media file could not be inspected.".into()))?;
    if !metadata.file_type().is_file() {
        return Err(("forbidden", "Media path is not a regular file.".into()));
    }
    let size = metadata.len();
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_owned();
    let mime = media_mime(&path);
    let mut result = json!({
        "path":path.to_string_lossy(),
        "name":name,
        "mime":mime,
        "size":size,
        "remote":false
    });
    const MAX_MEDIA_BYTES: u64 = 20 * 1024 * 1024;
    if size > MAX_MEDIA_BYTES {
        result["too_big"] = json!(true);
    } else if request.get("info").and_then(Value::as_bool) != Some(true) {
        let file = tokio::fs::File::open(&path)
            .await
            .map_err(|_| ("unreadable", "Media file could not be read.".into()))?;
        let mut bytes = Vec::new();
        file.take(MAX_MEDIA_BYTES + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| ("unreadable", "Media file could not be read.".into()))?;
        if bytes.len() as u64 > MAX_MEDIA_BYTES {
            result["too_big"] = json!(true);
        } else {
            result["data_base64"] = json!(base64::engine::general_purpose::STANDARD.encode(bytes));
        }
    }
    Ok(result)
}

fn folder_close(request: &Value) -> Result<Value, BridgeError> {
    let _ = bot_param(request)?;
    request
        .get("session")
        .and_then(Value::as_str)
        .filter(|session| !session.is_empty())
        .ok_or(("bad_request", "A session is required.".into()))?;
    Ok(json!({}))
}

async fn folder_open(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let cwd = request
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.is_empty())
        .ok_or(("bad_request", "A folder is required.".into()))?;
    let cwd = tokio::fs::canonicalize(cwd)
        .await
        .map_err(|_| ("bad_request", "The folder does not exist.".into()))?;
    if !tokio::fs::metadata(&cwd)
        .await
        .is_ok_and(|metadata| metadata.is_dir())
    {
        return Err(("bad_request", "The folder is not a directory.".into()));
    }
    let mut stored = state.store.state.lock().await;
    let route = stored
        .threads
        .iter()
        .find(|thread| {
            thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
        })
        .map(|thread| thread.route.clone())
        .filter(|route| !route.is_empty())
        .or_else(|| {
            stored
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| {
                    vec![RouteEntry {
                        provider_id: provider.id.clone(),
                        model: provider.models.first().cloned().unwrap_or_default(),
                    }]
                })
        })
        .filter(|route| !route.is_empty())
        .ok_or((
            "bad_request",
            "Configure a provider before opening a folder chat.".into(),
        ))?;
    let model = route
        .first()
        .map(|entry| entry.model.clone())
        .unwrap_or_default();
    let provider = route
        .first()
        .map(|entry| entry.provider_id.clone())
        .unwrap_or_default();
    let title = cwd
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Folder chat");
    let mut thread = Thread::new(
        title.to_owned(),
        Some(cwd.to_string_lossy().into_owned()),
        route,
    );
    thread.agent_id = Some(agent.id);
    let session = thread.id.clone();
    stored.threads.push(thread);
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(json!({
        "session":session,
        "stored":session,
        "recorded":true,
        "cwd":cwd.to_string_lossy(),
        "model":model,
        "provider":provider,
        "reasoning":""
    }))
}

async fn folder_resume(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let agent = find_agent(&state.store, bot_param(request)?).await?;
    let cwd = request
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.is_empty())
        .ok_or(("bad_request", "A folder is required.".into()))?;
    let cwd = tokio::fs::canonicalize(cwd)
        .await
        .map_err(|_| ("bad_request", "The folder does not exist.".into()))?;
    let cwd = cwd.to_string_lossy().into_owned();
    let stored_id = request
        .get("stored")
        .and_then(Value::as_str)
        .filter(|stored| !stored.is_empty())
        .ok_or(("bad_request", "A stored session is required.".into()))?;
    let thread = state
        .store
        .state
        .lock()
        .await
        .threads
        .iter()
        .find(|thread| {
            thread.id == stored_id
                && thread.agent_id.as_deref() == Some(agent.id.as_str())
                && thread.project_dir.as_deref() == Some(cwd.as_str())
        })
        .cloned();
    let Some(thread) = thread else {
        return Ok(
            json!({"outcome":"refused","reason":"This folder session does not exist for this bot and folder."}),
        );
    };
    let route = thread.route.first();
    let messages = thread
        .messages
        .iter()
        .filter(|message| matches!(message.role.as_str(), "user" | "assistant"))
        .map(|message| {
            json!({
                "id":message.id,
                "role":message.role,
                "text":message.content,
                "ts":message.created_at as f64 / 1000.0,
                "auto":message.auto
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "outcome":"ok",
        "session":thread.id,
        "stored":thread.id,
        "recorded":true,
        "cwd":cwd,
        "model":route.map(|route| route.model.as_str()).unwrap_or(""),
        "provider":route.map(|route| route.provider_id.as_str()).unwrap_or(""),
        "reasoning":"",
        "messages":messages,
        "running":crate::api::thread_running(state, &thread.id)
    }))
}

fn bot_param(request: &Value) -> Result<String, (&'static str, String)> {
    request
        .get("bot")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(("bad_request", "A bot is required.".into()))
}

fn translate_core_event(
    bot: &str,
    source: &Value,
    tool_names: &mut HashMap<String, String>,
) -> Vec<Value> {
    let text = |key: &str| source.get(key).and_then(Value::as_str).unwrap_or("");
    let event = |name: &str| {
        let mut value = json!({"event":name,"bot":bot});
        if let Some(session) = source.get("session") {
            value["session"] = session.clone();
        }
        value
    };
    match text("type") {
        "user" => {
            let message = source.get("message").cloned().unwrap_or(Value::Null);
            if message.get("auto").and_then(Value::as_bool) != Some(true) {
                return Vec::new();
            }
            let mut value = event("thread.auto_message");
            value["message"] = message;
            vec![value]
        }
        "turn_start" => vec![event("turn.start")],
        "diagnostics" => {
            let mut value = event("thread.diagnostics");
            value["command"] = source.get("command").cloned().unwrap_or(Value::Null);
            value["count"] = source.get("count").cloned().unwrap_or(Value::Null);
            value["lines"] = source.get("lines").cloned().unwrap_or_else(|| json!([]));
            value["skipped"] = source.get("skipped").cloned().unwrap_or(Value::Bool(false));
            value["failed"] = source.get("failed").cloned().unwrap_or(Value::Bool(false));
            vec![value]
        }
        "goal" => {
            let mut value = event("thread.goal");
            value["goal"] = source.get("goal").cloned().unwrap_or(Value::Null);
            vec![value]
        }
        "delta" => {
            let mut value = event("delta");
            value["text"] = source
                .get("text")
                .cloned()
                .unwrap_or(Value::String(String::new()));
            vec![value]
        }
        "status" => {
            let mut value = event("status");
            value["text"] = source
                .get("text")
                .cloned()
                .unwrap_or(Value::String(String::new()));
            vec![value]
        }
        "attempt" => {
            let mut value = event("status");
            value["text"] = json!(format!(
                "Using {} with model {}",
                text("provider_name"),
                text("model")
            ));
            vec![value]
        }
        "tool" => {
            let id = text("id").to_owned();
            let name = text("name").to_owned();
            tool_names.insert(id.clone(), name.clone());
            let mut value = event("tool.start");
            value["tool_id"] = json!(id);
            value["name"] = json!(name);
            value["detail"] = if name == "browser" {
                json!("Using the browser")
            } else {
                json!(
                    source
                        .get("args")
                        .cloned()
                        .unwrap_or(Value::Null)
                        .to_string()
                )
            };
            vec![value]
        }
        "tool_result" => {
            let id = text("id").to_owned();
            let name = tool_names.remove(&id).unwrap_or_default();
            let ok = source.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let mut value = event("tool.end");
            value["tool_id"] = json!(id);
            value["name"] = json!(name);
            value["ok"] = json!(ok);
            value["ms"] = json!(0);
            if name == "run_command"
                && let Some(url) = crate::api::first_project_url(text("output"))
            {
                value["url"] = json!(url);
            }
            if name == "browser"
                && let Some(artifact) = text("output").strip_prefix("Saved screenshot ")
            {
                value["artifact"] = json!(artifact);
            }
            if !ok {
                value["error"] = json!(text("output"));
            }
            vec![value]
        }
        "tool_diff" => {
            let mut value = event("tool.diff");
            value["tool_id"] = source.get("id").cloned().unwrap_or(Value::Null);
            value["files"] = source.get("files").cloned().unwrap_or_else(|| json!([]));
            vec![value]
        }
        "plan" => {
            let mut value = event("plan");
            value["items"] = source.get("items").cloned().unwrap_or_else(|| json!([]));
            vec![value]
        }
        "thread_added" => {
            let mut value = event("thread.added");
            value["thread"] = source.get("thread").cloned().unwrap_or(Value::Null);
            value["title"] = source.get("title").cloned().unwrap_or(Value::Null);
            value["parent_thread_id"] = source
                .get("parent_thread_id")
                .cloned()
                .unwrap_or(Value::Null);
            vec![value]
        }
        "approval" => {
            let mut value = event("approval.request");
            value["request_id"] = json!(text("id"));
            value["title"] = json!(format!("Allow {}?", text("name")));
            value["command"] = json!(
                source
                    .get("args")
                    .cloned()
                    .unwrap_or(Value::Null)
                    .to_string()
            );
            value["choices"] = json!(["once", "session", "always", "deny"]);
            vec![value]
        }
        "clarify" => {
            let mut value = event("clarify.request");
            value["request_id"] = json!(text("id"));
            value["question"] = json!(text("question"));
            if let Some(choices) = source.get("choices") {
                value["choices"] = choices.clone();
            }
            value["timeout_s"] = json!(600);
            vec![value]
        }
        "run_state" => {
            let mut value = event("thread.run");
            value["run"] = source.get("run").cloned().unwrap_or(Value::Null);
            vec![value]
        }
        "retry" => {
            let mut value = event("status");
            value["text"] = source
                .get("text")
                .cloned()
                .unwrap_or(Value::String("Network hiccup, retrying".into()));
            vec![value]
        }
        "paused" => {
            let mut status = event("status");
            status["text"] = json!(format!("Paused: {}", text("reason")));
            let mut ended = event("turn.end");
            ended["outcome"] = json!("error");
            vec![status, ended]
        }
        "fallback" => {
            let mut value = event("status");
            value["fallback"] = json!(true);
            value["text"] = source.get("text").cloned().unwrap_or_else(|| {
                json!(format!(
                    "Switching from {} to fallback model {}: {}",
                    text("provider_name"),
                    text("model"),
                    text("error")
                ))
            });
            vec![value]
        }
        "done" => {
            let message = source.get("message").cloned().unwrap_or(Value::Null);
            let mut events = Vec::new();
            if !message.is_null() {
                let mut value = event("message");
                value["id"] = message.get("id").cloned().unwrap_or(Value::Null);
                value["text"] = message
                    .get("content")
                    .cloned()
                    .unwrap_or(Value::String(String::new()));
                events.push(value);
                if let Some(changes) = message.get("changes").and_then(Value::as_array)
                    && !changes.is_empty()
                {
                    let mut diff = event("tool.diff");
                    diff["tool_id"] = json!("turn");
                    diff["files"] = changes_to_diff(changes);
                    events.push(diff);
                }
            }
            if let Some(usage) = source.get("usage") {
                let mut status = event("status");
                status["text"] = json!(format!(
                    "Usage: {} input, {} output tokens",
                    usage.get("input").and_then(Value::as_u64).unwrap_or(0),
                    usage.get("output").and_then(Value::as_u64).unwrap_or(0)
                ));
                events.push(status);
            }
            let mut ended = event("turn.end");
            let stopped = message
                .get("notes")
                .and_then(Value::as_array)
                .is_some_and(|notes| notes.iter().any(|note| note.as_str() == Some("Stopped.")));
            ended["outcome"] = json!(if stopped { "interrupted" } else { "done" });
            events.push(ended);
            events
        }
        "error" => {
            let error = text("error");
            let mut message = event("message");
            message["id"] = json!("error-1");
            message["text"] = json!(error);
            let mut ended = event("turn.end");
            ended["outcome"] = json!("error");
            ended["error"] = json!(error);
            vec![message, ended]
        }
        _ => Vec::new(),
    }
}

fn changes_to_diff(changes: &[Value]) -> Value {
    Value::Array(
        changes
            .iter()
            .map(|change| {
                let before = change.get("before").and_then(Value::as_str).unwrap_or("");
                let after = change.get("after").and_then(Value::as_str).unwrap_or("");
                let kind = if before.is_empty() {
                    "add"
                } else if after.is_empty() {
                    "delete"
                } else {
                    "update"
                };
                let lines = after
                    .lines()
                    .map(|line| format!("+{line}"))
                    .chain(before.lines().map(|line| format!("-{line}")))
                    .collect::<Vec<_>>();
                json!({
                    "path":change.get("path").and_then(Value::as_str).unwrap_or(""),
                    "kind":kind,
                    "lines":lines
                })
            })
            .collect(),
    )
}

async fn turn_diff(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let thread_id = crate::bridge::chat_thread_id(
        state,
        &bot,
        request.get("session").and_then(Value::as_str),
        false,
    )
    .await?;
    let (thread, turn_id) = {
        let stored = state.store.state.lock().await;
        let thread = stored
            .threads
            .iter()
            .find(|thread| thread.id == thread_id)
            .cloned()
            .ok_or(("not_found", "Chat not found.".into()))?;
        let turn_id = request
            .get("turn_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                thread
                    .messages
                    .iter()
                    .rev()
                    .find(|message| message.role == "user")
                    .map(|message| message.id.clone())
            })
            .ok_or(("not_found", "No turn is available.".into()))?;
        (thread, turn_id)
    };
    let files = crate::checkpoint::turn_diff(state.store.data_dir(), &thread.id, &turn_id)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(json!({
        "path":thread.project_dir.as_deref().unwrap_or(""),
        "branch":"",
        "repo":"",
        "scope":"turn",
        "files":[],
        "patch":"",
        "truncated":false,
        "turn_id":turn_id,
        "turn_files":files
    }))
}

async fn undo_chat_turn(
    state: &AppState,
    runtime: &BridgeRuntime,
    request: &Value,
) -> Result<Value, BridgeError> {
    let bot = bot_param(request)?;
    let thread_id = crate::bridge::chat_thread_id(
        state,
        &bot,
        request.get("session").and_then(Value::as_str),
        false,
    )
    .await?;
    if runtime.inner.lock().await.active.contains(&thread_id) {
        return Err(("busy", "Stop the chat before undoing a turn.".into()));
    }
    let (thread, turn_id) = {
        let stored = state.store.state.lock().await;
        let thread = stored
            .threads
            .iter()
            .find(|thread| thread.id == thread_id)
            .cloned()
            .ok_or(("not_found", "Chat not found.".into()))?;
        let turn_id = request
            .get("turn_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                thread
                    .messages
                    .iter()
                    .rev()
                    .find(|message| message.role == "user")
                    .map(|message| message.id.clone())
            })
            .ok_or(("not_found", "No turn is available to undo.".into()))?;
        if !thread
            .messages
            .iter()
            .any(|message| message.id == turn_id && message.role == "user")
        {
            return Err(("not_found", "Turn not found.".into()));
        }
        if stored.runs.iter().any(|run| {
            run.nodes.iter().any(|node| {
                node.child_thread_id.as_deref() == Some(thread_id.as_str())
                    && node
                        .attempts
                        .iter()
                        .any(|attempt| attempt.turn_id.as_deref() == Some(turn_id.as_str()))
            })
        }) {
            return Err(("bad_request", "Undo the parent turn instead".into()));
        }
        (thread, turn_id)
    };
    let project_dir = thread
        .project_dir
        .as_deref()
        .ok_or(("bad_request", "This chat has no project folder.".into()))?;
    let force = request
        .get("force")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let result = crate::checkpoint::undo_turn(
        state.store.data_dir(),
        &thread.id,
        &turn_id,
        project_dir,
        force,
    )
    .await
    .map_err(|error| {
        let code = match error {
            crate::Error::Busy(_) => "busy",
            crate::Error::Invalid(_) => "bad_request",
            _ => "internal",
        };
        (code, error.to_string())
    })?;
    Ok(json!({"turn_id":turn_id,"files":result.files}))
}

async fn usage_read(state: &AppState, request: &Value) -> Result<Value, BridgeError> {
    let Some(bot) = request.get("bot").and_then(Value::as_str) else {
        return Ok(json!({"providers":[],"context":null,"cost":{"total":null,"unpriced_tokens":0,"by_model":[]}}),
        );
    };
    let thread_id = crate::bridge::chat_thread_id(
        state,
        bot,
        request.get("session").and_then(Value::as_str),
        false,
    )
    .await?;
    let stored = state.store.state.lock().await;
    let Some(thread) = stored.threads.iter().find(|thread| thread.id == thread_id) else {
        return Ok(json!({"providers":[],"context":null,"cost":{"total":null,"unpriced_tokens":0,"by_model":[]}}),
        );
    };
    let context_length = thread
        .route
        .first()
        .and_then(|route| stored.model_context_lengths.get(&route.provider_id))
        .and_then(|models| {
            thread
                .route
                .first()
                .and_then(|route| models.get(&route.model))
        })
        .copied();
    Ok(json!({
        "providers":[],
        "context":context_meter(thread, context_length),
        "cost":cost_summary(thread)
    }))
}

fn cost_summary(thread: &crate::store::Thread) -> Value {
    let mut by_model = BTreeMap::<(String, String), (u64, u64, f64, bool, bool)>::new();
    let mut total = 0.0;
    let mut any_priced = false;
    let mut unpriced_tokens = 0u64;
    for message in thread.messages.iter().filter(|message| message.role == "assistant") {
        let Some(usage) = message.usage else { continue };
        let provider = message.provider_id.clone().unwrap_or_default();
        let model = message.model.clone().unwrap_or_default();
        let entry = by_model.entry((provider, model)).or_insert((0, 0, 0.0, true, false));
        entry.0 = entry.0.saturating_add(usage.input);
        entry.1 = entry.1.saturating_add(usage.output);
        if let Some(cost) = usage.cost {
            entry.2 += cost;
            entry.4 = true;
            total += cost;
            any_priced = true;
        } else {
            entry.3 = false;
            unpriced_tokens = unpriced_tokens.saturating_add(usage.input).saturating_add(usage.output);
        }
    }
    let rows = by_model.into_iter().map(|((provider, model), (input, output, cost, complete, priced))| {
        json!({"provider":provider,"model":model,"input":input,"output":output,"cost":(complete && priced).then_some(cost)})
    }).collect::<Vec<_>>();
    json!({"total":any_priced.then_some(total),"unpriced_tokens":unpriced_tokens,"by_model":rows})
}

fn context_meter(thread: &crate::store::Thread, context_length: Option<u64>) -> Value {
    let input_tokens = thread
        .messages
        .iter()
        .filter_map(|message| message.usage)
        .fold(0u64, |total, usage| total.saturating_add(usage.input));
    let output_tokens = thread
        .messages
        .iter()
        .filter_map(|message| message.usage)
        .fold(0u64, |total, usage| total.saturating_add(usage.output));
    let last_prompt_tokens = thread
        .messages
        .iter()
        .rev()
        .find(|message| message.role == "assistant")
        .and_then(|message| message.usage)
        .map_or(0, |usage| usage.input);
    let percent = context_length.map(|length| {
        if length == 0 {
            0
        } else {
            ((u128::from(last_prompt_tokens) * 100) / u128::from(length)).min(100) as u64
        }
    });
    json!({
        "input_tokens":input_tokens,
        "output_tokens":output_tokens,
        "last_prompt_tokens":last_prompt_tokens,
        "context_length":context_length,
        "percent":percent
    })
}

fn mode_command(name: &str) -> (Mode, &'static str) {
    match name {
        "plan" => (Mode::Plan, "Plan"),
        "creator" => (Mode::Creator, "Creator"),
        _ => (Mode::Build, "Build"),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };

    use axum::{
        Json, Router,
        body::Body,
        extract::{Path as AxumPath, State as AxumState},
        http::header,
        response::{IntoResponse, Response},
        routing::{get, post},
    };
    use sha2::{Digest, Sha256};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        sync::Notify,
        time::timeout,
    };

    use super::*;
    use crate::{provider::ProviderKind, store::Provider};

    #[test]
    fn worktree_port_allocator_returns_a_nonzero_port() {
        assert_ne!(allocate_thread_port().expect("worktree port"), 0);
    }

    #[test]
    fn plugin_id_is_separate_from_the_request_correlation_id() {
        let request = json!({
            "id": "request-17",
            "plugin_id": "word-count",
            "op": "plugins.toggle"
        });
        assert_eq!(plugin_id_param(&request).expect("plugin id"), "word-count");
    }

    #[tokio::test]
    async fn protocol_operations_are_dispatched_or_advertised_unsupported() {
        let source = include_str!("../web/src/lib/protocol.ts");
        let mut in_map = false;
        let mut ops = Vec::new();
        for line in source.lines() {
            if line == "export interface OpMap {" {
                in_map = true;
                continue;
            }
            if in_map && line == "}" {
                break;
            }
            if !in_map || !line.starts_with("  ") || line.starts_with("    ") {
                continue;
            }
            if let Some((name, _)) = line.trim().split_once(": {") {
                ops.push(name.trim().trim_matches('"').to_owned());
            }
        }
        assert!(!ops.is_empty(), "OpMap operation names were not extracted");

        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let state = AppState::test(store);
        let runtime = BridgeRuntime::default();
        let (outgoing, _events) = mpsc::unbounded_channel();
        let unsupported = UNSUPPORTED_OPS.iter().copied().collect::<HashSet<_>>();
        for op in &ops {
            let dispatched = !matches!(
                protocol_test_dispatch(&state, &runtime, &outgoing, op, &json!({})).await,
                Err(("not_available", _))
            );
            assert!(
                unsupported.contains(op.as_str()) || dispatched,
                "{op} neither dispatches nor advertises unsupported"
            );
            assert!(
                !unsupported.contains(op.as_str()) || !dispatched,
                "{op} is dispatched and advertised unsupported"
            );
        }
    }

    async fn protocol_test_dispatch(
        state: &AppState,
        runtime: &BridgeRuntime,
        outgoing: &mpsc::UnboundedSender<Message>,
        op: &str,
        request: &Value,
    ) -> Result<Value, BridgeError> {
        match op {
            "chat.send" => prepare_send(state, runtime, outgoing, request)
                .await
                .map(|(result, _)| result),
            "chat.compare" => prepare_compare(state, runtime, outgoing, request)
                .await
                .map(|(result, _)| result),
            "chat.steer" => steer(state, runtime, outgoing, request).await,
            _ => dispatch(state, runtime, outgoing, op, request).await,
        }
    }

    #[tokio::test]
    async fn graph_runs_and_kanban_use_the_web_contracts() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        {
            let mut stored = store.state.lock().await;
            stored.agents.push(Agent {
                id: "bot-id".into(),
                name: "Bot".into(),
                avatar_rev: None,
                system_prompt: String::new(),
            });
            stored.runs.push(GraphRun {
                id: "run-id".into(),
                agent_id: "bot-id".into(),
                thread_id: "parent".into(),
                title: "Graph".into(),
                goal: "Finish the task".into(),
                cwd: Some("/project".into()),
                state: "done".into(),
                started: 100,
                updated: 110,
                ended: Some(110),
                nodes: vec![
                    GraphNode {
                        id: "base".into(),
                        label: "Base".into(),
                        prompt: "Build the base".into(),
                        state: "failed".into(),
                        summary: Some("Base failed".into()),
                        attempts: vec![crate::store::GraphAttempt {
                            n: 1,
                            outcome: "failed".into(),
                            reason: Some("Build error".into()),
                            started: Some(101),
                            ended: Some(102),
                            ..crate::store::GraphAttempt::default()
                        }],
                        ..GraphNode::default()
                    },
                    GraphNode {
                        id: "repair".into(),
                        label: "Repair".into(),
                        prompt: "Repair the base".into(),
                        deps: vec!["base".into()],
                        role: "repair".into(),
                        repair_of: Some("base".into()),
                        state: "done".into(),
                        summary: Some("Fixed".into()),
                        ..GraphNode::default()
                    },
                    GraphNode {
                        id: "waiting".into(),
                        label: "Waiting".into(),
                        state: "parked".into(),
                        summary: Some("Needs you: Which greeting?".into()),
                        attempts: vec![crate::store::GraphAttempt {
                            n: 1,
                            outcome: "blocked".into(),
                            reason: Some("Needs you: Which greeting?".into()),
                            ..crate::store::GraphAttempt::default()
                        }],
                        ..GraphNode::default()
                    },
                ],
                ..GraphRun::default()
            });
            store.save(&stored).await.expect("save graph");
        }
        let state = AppState::test(store.clone());
        let runtime = BridgeRuntime::default();
        let (sender, _events) = mpsc::unbounded_channel();
        let list = dispatch(&state, &runtime, &sender, "runs.list", &json!({"bot":"Bot"}))
            .await
            .expect("runs list");
        assert_eq!(list["runs"][0]["kind"], "dag");
        assert_eq!(list["runs"][0]["owner"]["type"], "bot");
        assert_eq!(list["runs"][0]["counts"]["repaired"], 1);
        let detail = dispatch(
            &state,
            &runtime,
            &sender,
            "runs.get",
            &json!({"bot":"Bot","run":"run-id"}),
        )
        .await
        .expect("runs get");
        assert_eq!(detail["run"]["nodes"][1]["repairOf"], "base");
        assert_eq!(detail["run"]["nodes"][1]["layer"], 1);
        assert_eq!(detail["run"]["nodes"][2]["state"], "parked");
        assert_eq!(detail["handoffs"]["base"], "Build the base");
        let tasks = dispatch(&state, &runtime, &sender, "kanban.list", &json!({"bot":"Bot"}))
            .await
            .expect("kanban list");
        assert_eq!(tasks["tasks"][0]["status"], "blocked");
        assert_eq!(tasks["tasks"][0]["id"], "run-id/base");
        assert_eq!(tasks["tasks"][2]["status"], "blocked");
        assert_eq!(
            tasks["tasks"][2]["waiting"],
            "Needs you: Which greeting?"
        );
        let task = dispatch(
            &state,
            &runtime,
            &sender,
            "kanban.show",
            &json!({"bot":"Bot","task":"run-id/base"}),
        )
        .await
        .expect("kanban show");
        assert_eq!(task["task"]["events"][0]["line"], "Attempt 1: failed — Build error");
        dispatch(
            &state,
            &runtime,
            &sender,
            "kanban.comment",
            &json!({"bot":"Bot","task":"run-id/base","text":"Please check this."}),
        )
        .await
        .expect("kanban comment");
        let task = dispatch(
            &state,
            &runtime,
            &sender,
            "kanban.show",
            &json!({"bot":"Bot","task":"run-id/base"}),
        )
        .await
        .expect("updated kanban show");
        assert_eq!(task["task"]["comments"][0]["body"], "Please check this.");
        let session = dispatch(
            &state,
            &runtime,
            &sender,
            "runs.node_session",
            &json!({"bot":"Bot","run":"run-id","node":"base"}),
        )
        .await
        .expect("node session");
        assert_eq!(session["session"], Value::Null);
        assert_eq!(session["why"], "no_cli_session");
    }

    #[tokio::test]
    async fn bots_create_stores_the_selected_system_prompt() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let state = AppState::test(store.clone());
        let runtime = BridgeRuntime::default();
        let (outgoing, _events) = mpsc::unbounded_channel();
        let result = dispatch(
            &state,
            &runtime,
            &outgoing,
            "bots.create",
            &json!({
                "name":"researcher",
                "description":"Research a topic",
                "system_prompt":"Research using reliable sources."
            }),
        )
        .await
        .expect("create bot");
        let id = result["bot"].as_str().expect("created id");
        let stored = store.state.lock().await;
        let agent = stored.agents.iter().find(|agent| agent.id == id).expect("created agent");
        assert_eq!(
            agent.system_prompt,
            "Research using reliable sources.\n\nResearch a topic"
        );
    }

    #[tokio::test]
    async fn graph_node_undo_is_refused_and_thread_is_marked() {
        let directory = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(directory.path(), project.path(), Vec::new()).await;
        {
            let mut stored = state.store.state.lock().await;
            let cwd = stored
                .threads
                .first()
                .expect("child thread")
                .project_dir
                .clone();
            let thread = stored.threads.first_mut().expect("child thread");
            thread.title = "Node: Build".into();
            thread.parent_thread_id = Some("parent".into());
            thread.messages = vec![
                crate::store::ChatMessage {
                    id: "graph-turn".into(),
                    role: "user".into(),
                    content: "Graph task".into(),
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
                    created_at: 1,
                },
                crate::store::ChatMessage {
                    id: "follow-up".into(),
                    role: "user".into(),
                    content: "Follow-up task".into(),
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
                    created_at: 2,
                },
            ];
            stored.runs.push(GraphRun {
                id: "run".into(),
                agent_id: "bot".into(),
                thread_id: "parent".into(),
                title: "Graph".into(),
                goal: "Build".into(),
                cwd,
                check: None,
                state: "running".into(),
                nodes: vec![GraphNode {
                    id: "build".into(),
                    child_thread_id: Some("thread".into()),
                    attempts: vec![crate::store::GraphAttempt {
                        n: 1,
                        turn_id: Some("graph-turn".into()),
                        ..crate::store::GraphAttempt::default()
                    }],
                    ..GraphNode::default()
                }],
                started: 1,
                updated: 1,
                ended: None,
            });
            state.store.save(&stored).await.expect("save graph");
        }
        let runtime = BridgeRuntime::default();
        let threads = thread_list(&state, &runtime, &json!({"bot":"Capri"}))
            .await
            .expect("thread list");
        assert_eq!(threads["threads"][0]["graph_node"], true);
        let error = undo_chat_turn(
            &state,
            &runtime,
            &json!({"bot":"Capri","session":"thread","turn_id":"graph-turn"}),
        )
        .await
        .expect_err("graph child undo refused");
        assert_eq!(error.1, "Undo the parent turn instead");
        let project_dir = project.path().to_str().expect("project path");
        let snapshot = crate::checkpoint::begin(
            &state.store,
            "thread",
            "follow-up",
            Some(project_dir),
        )
        .await
        .expect("follow-up checkpoint")
        .expect("project checkpoint");
        let follow_up_file = project.path().join("follow-up.txt");
        tokio::fs::write(&follow_up_file, b"follow-up")
            .await
            .expect("write follow-up");
        crate::checkpoint::finish(snapshot)
            .await
            .expect("finish follow-up checkpoint");
        undo_chat_turn(&state, &runtime, &json!({"bot":"Capri","session":"thread"}))
            .await
            .expect("follow-up turn undo succeeds");
        assert!(!follow_up_file.exists());
        server.abort();
    }

    #[tokio::test]
    async fn verifier_unavailable_preserves_build_turn_ids_for_undo_guard() {
        let directory = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(directory.path(), project.path(), Vec::new()).await;
        let project_dir = project.path().to_string_lossy().into_owned();
        let mut parent = Thread::new("Parent".into(), Some(project_dir.clone()), Vec::new());
        parent.id = "parent".into();
        parent.agent_id = Some("bot".into());
        let stored_run = GraphRun {
            id: "run".into(),
            agent_id: "bot".into(),
            thread_id: parent.id.clone(),
            title: "Graph".into(),
            goal: "Build".into(),
            cwd: Some(project_dir),
            state: "running".into(),
            started: 1,
            updated: 1,
            nodes: vec![
                GraphNode {
                    id: "build".into(),
                    label: "Build".into(),
                    state: "done".into(),
                    child_thread_id: Some("thread".into()),
                    attempts: vec![crate::store::GraphAttempt {
                        n: 1,
                        outcome: "accepted".into(),
                        turn_id: Some("graph-turn".into()),
                        ..crate::store::GraphAttempt::default()
                    }],
                    ..GraphNode::default()
                },
                GraphNode {
                    id: "verify".into(),
                    label: "Verify".into(),
                    role: "verify".into(),
                    state: "waiting".into(),
                    ..GraphNode::default()
                },
            ],
            ..GraphRun::default()
        };
        let mut local_run = stored_run.clone();
        local_run.nodes[0].attempts[0].turn_id = None;
        {
            let mut stored = state.store.state.lock().await;
            let child = stored.threads.first_mut().expect("build child");
            child.title = "Node: Build".into();
            child.parent_thread_id = Some(parent.id.clone());
            child.messages.push(crate::store::ChatMessage {
                id: "graph-turn".into(),
                role: "user".into(),
                content: "Build the requested task".into(),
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
                created_at: 1,
            });
            stored.threads.push(parent.clone());
            stored.runs.push(stored_run);
            state.store.save(&stored).await.expect("save graph");
        }
        let (sender, _events) = mpsc::unbounded_channel();
        assert!(
            crate::api::start_graph_node(
                &state,
                &parent,
                &mut local_run,
                "verify",
                Mode::Plan,
                &sender,
            )
            .await
            .expect("unavailable verifier")
            .is_none()
        );
        {
            let stored = state.store.state.lock().await;
            assert_eq!(
                stored.runs[0].nodes[0].attempts[0].turn_id.as_deref(),
                Some("graph-turn")
            );
            assert_eq!(stored.runs[0].nodes[1].state, "failed");
        }
        let error = undo_chat_turn(
            &state,
            &BridgeRuntime::default(),
            &json!({"bot":"Capri","session":"thread","turn_id":"graph-turn"}),
        )
        .await
        .expect_err("graph build turn remains protected");
        assert_eq!(error.1, "Undo the parent turn instead");
        server.abort();
    }

    #[tokio::test]
    async fn graph_node_session_returns_chat_items_for_the_child_thread() {
        let directory = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(directory.path(), project.path(), Vec::new()).await;
        let mut child = Thread::new(
            "Node: Build".into(),
            Some(project.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        child.id = "child".into();
        child.agent_id = Some("bot".into());
        child.parent_thread_id = Some("thread".into());
        child.messages = vec![
            crate::store::ChatMessage {
                id: "user".into(),
                role: "user".into(),
                content: "Create hello.py".into(),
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
                created_at: 1_000,
            },
            crate::store::ChatMessage {
                id: "assistant".into(),
                role: "assistant".into(),
                content: "The file is ready.".into(),
                provider_id: Some("mock".into()),
                provider_name: Some("Mock".into()),
                model: Some("m".into()),
                duration_ms: None,
                notes: Vec::new(),
                auto: false,
                tools: vec![crate::store::ToolRun {
                    id: "write".into(),
                    name: "write_file".into(),
                    args: json!({"path":"hello.py"}),
                    ok: true,
                    output: "Wrote hello.py".into(),
                }],
                usage: None,
                attachments: Vec::new(),
                images: Vec::new(),
                changes: Vec::new(),
                kind: None,
                created_at: 2_000,
            },
        ];
        {
            let mut stored = state.store.state.lock().await;
            stored.threads.push(child);
            stored.runs.push(GraphRun {
                id: "run".into(),
                agent_id: "bot".into(),
                thread_id: "thread".into(),
                title: "Graph".into(),
                goal: "Create a file".into(),
                cwd: Some(project.path().to_string_lossy().into_owned()),
                check: None,
                state: "done".into(),
                nodes: vec![GraphNode {
                    id: "build".into(),
                    label: "Build".into(),
                    prompt: "Create hello.py".into(),
                    role: "build".into(),
                    state: "done".into(),
                    child_thread_id: Some("child".into()),
                    ..GraphNode::default()
                }],
                started: 1,
                updated: 2,
                ended: Some(2),
            });
            state.store.save(&stored).await.expect("save graph");
        }
        let runtime = BridgeRuntime::default();
        let (sender, _receiver) = mpsc::unbounded_channel();
        let result = dispatch(
            &state,
            &runtime,
            &sender,
            "runs.node_session",
            &json!({"bot":"Capri","run":"run","node":"build"}),
        )
        .await
        .expect("node session");
        let session = &result["session"];
        assert_eq!(session["kind"], "capri");
        assert_eq!(session["prompt"], "Create hello.py");
        assert_eq!(session["answer"], "The file is ready.");
        assert_eq!(session["items"][0]["type"], "user");
        assert_eq!(session["items"][0]["ts"], 1.0);
        assert_eq!(session["items"][1]["type"], "step");
        assert_eq!(session["items"][1]["tool"], "write_file");
        assert_eq!(session["items"][1]["input"], "{\"path\":\"hello.py\"}");
        assert_eq!(session["items"][1]["result"], "Wrote hello.py");
        assert_eq!(session["items"][1]["ok"], true);
        assert_eq!(session["items"][2]["type"], "assistant");
        assert_eq!(session["items"][2]["text"], "The file is ready.");
        assert_eq!(session["steps"].as_array().map(Vec::len), Some(1));
        server.abort();
    }

    #[tokio::test]
    async fn bot_avatar_is_validated_persisted_and_cleared() {
        use base64::Engine as _;
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        store.state.lock().await.agents.push(Agent {
            id: "bot".into(),
            name: "Capri".into(),
            avatar_rev: None,
            system_prompt: String::new(),
        });
        let state = AppState::test(store);
        let png = b"\x89PNG\r\n\x1a\nimage bytes";
        let data = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png)
        );
        let set = bot_set_avatar(&state, &json!({"bot":"bot","data":data}))
            .await
            .expect("set avatar");
        assert!(set["avatar_rev"].as_u64().is_some());
        let read = bot_avatar(&state, &json!({"bot":"bot"}))
            .await
            .expect("read avatar");
        assert_eq!(read["data"], data);

        let error = bot_set_avatar(
            &state,
            &json!({
                "bot":"bot",
                "data":"data:image/svg+xml;base64,PHN2Zy8+"
            }),
        )
        .await
        .expect_err("SVG must be rejected");
        assert_eq!(error.0, "bad_request");
        let cleared = bot_set_avatar(&state, &json!({"bot":"bot","clear":true}))
            .await
            .expect("clear avatar");
        assert!(cleared["avatar_rev"].is_null());
        assert!(!directory.path().join("avatars/bot").exists());
    }

    #[tokio::test]
    async fn media_read_keeps_data_store_private_from_ancestor_projects() {
        let project = tempfile::Builder::new()
            .prefix("capri-media-ancestor-")
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .expect("project directory");
        let data_dir = project.path().join("data");
        std::fs::create_dir_all(&data_dir).expect("create data directory");
        let store = Store::open(&data_dir).await.expect("store");
        {
            let mut stored = store.state.lock().await;
            stored.agents.push(Agent {
                id: "bot".into(),
                name: "Capri".into(),
                avatar_rev: None,
                system_prompt: String::new(),
            });
            let mut thread = Thread::new(
                "Project".into(),
                Some(project.path().to_string_lossy().into_owned()),
                Vec::new(),
            );
            thread.agent_id = Some("bot".into());
            stored.threads.push(thread);
        }
        let state = AppState::test(store);
        let state_file = data_dir.join("state.json");
        std::fs::write(&state_file, "{}").expect("write store state");
        let refused = media_read(
            &state,
            &json!({"bot":"bot","path":state_file.to_string_lossy()}),
        )
        .await
        .expect_err("an ancestor project must not expose the data directory");
        assert_eq!(refused.0, "forbidden");

        let project_file = project.path().join("notes.txt");
        std::fs::write(&project_file, "project").expect("write project file");
        let readable = media_read(
            &state,
            &json!({"bot":"bot","path":project_file.to_string_lossy()}),
        )
        .await
        .expect("read a project file outside the data directory");
        assert_eq!(readable["data_base64"], "cHJvamVjdA==");
    }

    #[tokio::test]
    async fn media_read_is_local_confined_and_supports_metadata_and_size_limits() {
        let directory = tempfile::Builder::new()
            .prefix("capri-media-data-")
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .expect("user home");
        let home_project = tempfile::Builder::new()
            .prefix("capri-media-home-")
            .tempdir_in(&home)
            .expect("home project directory");
        let store = Store::open(directory.path()).await.expect("store");
        {
        let mut stored = store.state.lock().await;
        stored.agents.push(Agent {
            id: "bot".into(),
            name: "Capri".into(),
            avatar_rev: None,
            system_prompt: String::new(),
        });
            let mut thread = Thread::new(
                "Bot Chat".into(),
                Some(project.path().to_string_lossy().into_owned()),
                Vec::new(),
            );
            thread.agent_id = Some("bot".into());
            stored.threads.push(thread);
            let worktree = directory.path().join("worktrees/thread-worktree");
            std::fs::create_dir_all(&worktree).expect("create worktree project");
            let mut worktree_thread = Thread::new(
                "Worktree".into(),
                Some(worktree.to_string_lossy().into_owned()),
                Vec::new(),
            );
            worktree_thread.agent_id = Some("bot".into());
            stored.threads.push(worktree_thread);
            let mut home_thread = Thread::new(
                "Home Project".into(),
                Some(home_project.path().to_string_lossy().into_owned()),
                Vec::new(),
            );
            home_thread.agent_id = Some("bot".into());
            stored.threads.push(home_thread);
        }
        let state = AppState::test(store);
        let state_file = directory.path().join("state.json");
        std::fs::write(&state_file, "{}").expect("write store state");
        let refused = media_read(
            &state,
            &json!({"bot":"bot","path":state_file.to_string_lossy()}),
        )
        .await
        .expect_err("data directory root must not be readable");
        assert_eq!(refused.0, "forbidden");
        let worktree_file = directory
            .path()
            .join("worktrees/thread-worktree/note.txt");
        std::fs::write(&worktree_file, "worktree").expect("write worktree file");
        let worktree = media_read(
            &state,
            &json!({"bot":"bot","path":worktree_file.to_string_lossy()}),
        )
        .await
        .expect("read a file in a worktree under the data directory");
        assert_eq!(worktree["data_base64"], "d29ya3RyZWU=");
        let home_file = home_project.path().join("tilde.txt");
        std::fs::write(&home_file, "home").expect("write home project file");
        let home_relative = home_file
            .strip_prefix(&home)
            .expect("file inside home")
            .to_string_lossy()
            .replace('\\', "/");
        let home_result = media_read(
            &state,
            &json!({"bot":"bot","path":format!("~/{home_relative}")}),
        )
        .await
        .expect("read a path starting with ~/ from the home directory");
        assert_eq!(home_result["data_base64"], "aG9tZQ==");
        let avatar_path = directory.path().join("avatars/bot");
        std::fs::create_dir_all(avatar_path.parent().expect("avatar directory"))
            .expect("create avatar directory");
        std::fs::write(&avatar_path, b"avatar").expect("write avatar");
        let avatar = media_read(
            &state,
            &json!({"bot":"bot","path":avatar_path.to_string_lossy(),"info":true}),
        )
        .await
        .expect("read avatar metadata");
        assert_eq!(avatar["remote"], false);
        let artifact_path = directory.path().join("artifacts/thread-1/shot-123.png");
        std::fs::create_dir_all(artifact_path.parent().expect("artifact directory"))
            .expect("create artifact directory");
        std::fs::write(&artifact_path, b"png").expect("write browser artifact");
        let artifact = media_read(
            &state,
            &json!({"bot":"bot","path":artifact_path.to_string_lossy(),"info":true}),
        )
        .await
        .expect("read browser artifact metadata");
        assert_eq!(artifact["mime"], "image/png");
        std::fs::write(project.path().join("note.txt"), "hello").expect("write note");
        let info = media_read(&state, &json!({"bot":"bot","path":"note.txt","info":true}))
            .await
            .expect("read metadata");
        assert_eq!(info["remote"], false);
        assert_eq!(info["mime"], "text/plain");
        assert!(info.get("data_base64").is_none());
        let bytes = media_read(&state, &json!({"bot":"bot","path":"note.txt"}))
            .await
            .expect("read bytes");
        assert_eq!(bytes["data_base64"], "aGVsbG8=");

        let outside = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let refused = media_read(
            &state,
            &json!({"bot":"bot","path":outside.to_string_lossy()}),
        )
        .await
        .expect_err("outside file must be refused");
        assert_eq!(refused.0, "forbidden");

        let large = project.path().join("large.txt");
        let file = std::fs::File::create(&large).expect("create large file");
        file.set_len(20 * 1024 * 1024 + 1).expect("size large file");
        let too_big = media_read(&state, &json!({"bot":"bot","path":"large.txt"}))
            .await
            .expect("size large file");
        assert_eq!(too_big["too_big"], true);
        assert!(too_big.get("data_base64").is_none());
    }

    #[tokio::test]
    async fn folder_chat_open_resume_and_close_use_native_thread_history() {
        let directory = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let other = tempfile::tempdir().expect("other project directory");
        let store = Store::open(directory.path()).await.expect("store");
        {
            let mut stored = store.state.lock().await;
            stored.agents.push(Agent {
                id: "bot".into(),
                name: "Capri".into(),
                avatar_rev: None,
                system_prompt: String::new(),
            });
            let mut main = Thread::new(
                "Bot Chat".into(),
                None,
                vec![RouteEntry {
                    provider_id: "provider".into(),
                    model: "model".into(),
                }],
            );
            main.agent_id = Some("bot".into());
            stored.threads.push(main);
        }
        let state = AppState::test(store.clone());
        let opened = folder_open(
            &state,
            &json!({"bot":"bot","cwd":project.path().to_string_lossy()}),
        )
        .await
        .expect("open folder chat");
        let session = opened["session"].as_str().expect("session id");
        assert_eq!(opened["stored"], session);

        let resumed = folder_resume(
            &state,
            &json!({
                "bot":"bot",
                "cwd":project.path().to_string_lossy(),
                "stored":session
            }),
        )
        .await
        .expect("resume folder chat");
        assert_eq!(resumed["outcome"], "ok");
        assert_eq!(resumed["session"], session);

        let refused = folder_resume(
            &state,
            &json!({
                "bot":"bot",
                "cwd":other.path().to_string_lossy(),
                "stored":session
            }),
        )
        .await
        .expect("refuse mismatched folder");
        assert_eq!(refused["outcome"], "refused");
        assert!(
            refused["reason"]
                .as_str()
                .is_some_and(|reason| !reason.is_empty())
        );

        folder_close(&json!({"bot":"bot","session":session})).expect("close folder chat");
        assert!(
            store
                .state
                .lock()
                .await
                .threads
                .iter()
                .any(|thread| thread.id == session)
        );
    }

    #[derive(Clone)]
    struct DelayedStore {
        index: Value,
        files: Arc<HashMap<String, Vec<u8>>>,
        file_requested: Arc<Notify>,
        release_file: Arc<Notify>,
    }

    async fn serve_delayed_store(
        AxumState(store): AxumState<DelayedStore>,
        AxumPath(file): AxumPath<String>,
    ) -> Response {
        if file == "index.json" {
            return Json(store.index).into_response();
        }
        if file == "count.mjs" {
            store.file_requested.notify_one();
            store.release_file.notified().await;
        }
        store
            .files
            .get(&format!("/{file}"))
            .map(|bytes| (StatusCode::OK, Body::from(bytes.clone())).into_response())
            .unwrap_or_else(|| StatusCode::NOT_FOUND.into_response())
    }

    async fn open_raw_websocket(address: std::net::SocketAddr) -> TcpStream {
        let mut stream = TcpStream::connect(address).await.expect("connect");
        stream
            .write_all(
                b"GET /bridge HTTP/1.1\r\n\
                  Host: localhost\r\n\
                  Connection: Upgrade\r\n\
                  Upgrade: websocket\r\n\
                  Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                  Sec-WebSocket-Version: 13\r\n\
                  \r\n",
            )
            .await
            .expect("websocket request");
        let mut headers = Vec::new();
        loop {
            let mut byte = [0; 1];
            stream.read_exact(&mut byte).await.expect("response headers");
            headers.push(byte[0]);
            if headers.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        assert!(headers.starts_with(b"HTTP/1.1 101"));
        stream
    }

    async fn send_websocket_text(stream: &mut TcpStream, payload: &str) {
        assert!(payload.len() < 126);
        let mask = [0x13, 0x37, 0x42, 0x99];
        let mut frame = Vec::with_capacity(payload.len() + 6);
        frame.push(0x81);
        frame.push(0x80 | payload.len() as u8);
        frame.extend_from_slice(&mask);
        frame.extend(
            payload
                .bytes()
                .enumerate()
                .map(|(index, byte)| byte ^ mask[index % mask.len()]),
        );
        stream.write_all(&frame).await.expect("websocket text");
    }

    async fn read_websocket_close(stream: &mut TcpStream) {
        let mut close_frame = [0; 2];
        timeout(
            Duration::from_secs(2),
            stream.read_exact(&mut close_frame))
        .await
        .expect("websocket close timeout")
        .expect("close frame");
        assert_eq!(close_frame[0] & 0x0f, 0x08);
    }

    #[tokio::test]
    async fn plugin_store_catalog_offers_a_release_over_an_installed_prerelease() {
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins/word-count");
        plugin::install(&store, &example, false)
            .await
            .expect("install example");
        let manifest_path = data.path().join("plugins/word-count/capri-plugin.json");
        let mut manifest: Value =
            serde_json::from_slice(&tokio::fs::read(&manifest_path).await.expect("manifest"))
                .expect("manifest JSON");
        manifest["version"] = json!("1.0.0-rc.1");
        tokio::fs::write(&manifest_path, manifest.to_string())
            .await
            .expect("write prerelease manifest");
        let app = Router::new().route(
            "/index.json",
            get(|| async {
                Json(json!({
                    "version":1,
                    "plugins":[{
                        "id":"word-count",
                        "name":"Word Count",
                        "version":"1.0.0",
                        "description":"Count words.",
                        "author":"Capri",
                        "files":[]
                    }]
                }))
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("mock listener");
        let address = listener.local_addr().expect("mock address");
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("mock server");
        });

        let catalog = plugin_store_catalog_at(&store, &format!("http://{address}/index.json"))
            .await
            .expect("catalog");
        assert_eq!(catalog["entries"][0]["installed_version"], "1.0.0-rc.1");
        assert_eq!(
            catalog["entries"][0]["update_available"].as_bool(),
            Some(true)
        );
        assert!(catalog["error"].is_null());
        server.abort();
    }

    #[test]
    fn mode_acknowledgements_use_title_case() {
        assert_eq!(mode_command("creator").1, "Creator");
        assert_eq!(mode_command("plan").1, "Plan");
        assert_eq!(mode_command("build").1, "Build");
    }

    #[tokio::test]
    async fn bridge_socket_closes_when_access_is_revoked() {
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        let state = AppState::test(store);
        let revoked = CancellationToken::new();
        let app = crate::server::router(
            state,
            data.path(),
            Vec::new(),
            None,
            Some(revoked.clone()))
        .expect("phone router");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("server");
        });
        let mut stream = TcpStream::connect(address).await.expect("connect");
        stream
            .write_all(
                b"GET /bridge HTTP/1.1\r\n\
                  Host: localhost\r\n\
                  Connection: Upgrade\r\n\
                  Upgrade: websocket\r\n\
                  Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                  Sec-WebSocket-Version: 13\r\n\
                  \r\n",
            )
            .await
            .expect("websocket request");
        let mut headers = Vec::new();
        loop {
            let mut byte = [0; 1];
            stream.read_exact(&mut byte).await.expect("response headers");
            headers.push(byte[0]);
            if headers.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        assert!(headers.starts_with(b"HTTP/1.1 101"));

        revoked.cancel();
        let mut close_frame = [0; 2];
        timeout(
            Duration::from_secs(2),
            stream.read_exact(&mut close_frame))
        .await
        .expect("websocket close timeout")
        .expect("close frame");
        assert_eq!(close_frame[0] & 0x0f, 0x08);
        server.abort();
    }

    #[tokio::test]
    async fn bridge_revocation_closes_during_a_slow_store_install() {
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        let state = AppState::test(store);
        let revoked = CancellationToken::new();

        let index_requested = Arc::new(Notify::new());
        let index_app = Router::new().route(
            "/index.json",
            get({
                let index_requested = index_requested.clone();
                move || {
                    let index_requested = index_requested.clone();
                    async move {
                        index_requested.notify_one();
                        std::future::pending::<axum::http::StatusCode>().await
                    }
                }
            }),
        );
        let index_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("index listener");
        let index_address = index_listener.local_addr().expect("index address");
        let index_server = tokio::spawn(async move {
            axum::serve(index_listener, index_app)
                .await
                .expect("index server");
        });

        let runtime = BridgeRuntime {
            store_index_url: Some(format!("http://{index_address}/index.json")),
            ..BridgeRuntime::default()
        };
        let route_state = state.clone();
        let route_revoked = revoked.clone();
        let route_runtime = runtime.clone();
        let app = Router::new().route(
            "/bridge",
            get(move |upgrade: WebSocketUpgrade| {
                let state = route_state.clone();
                let revoked = route_revoked.clone();
                let runtime = route_runtime.clone();
                async move {
                    upgrade.on_upgrade(move |socket| run(state, socket, revoked, runtime))
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bridge listener");
        let address = listener.local_addr().expect("bridge address");
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("bridge server");
        });

        let mut stream = TcpStream::connect(address).await.expect("connect");
        stream
            .write_all(
                b"GET /bridge HTTP/1.1\r\n\
                  Host: localhost\r\n\
                  Connection: Upgrade\r\n\
                  Upgrade: websocket\r\n\
                  Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                  Sec-WebSocket-Version: 13\r\n\
                  \r\n",
            )
            .await
            .expect("websocket request");
        let mut headers = Vec::new();
        loop {
            let mut byte = [0; 1];
            stream.read_exact(&mut byte).await.expect("response headers");
            headers.push(byte[0]);
            if headers.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        assert!(headers.starts_with(b"HTTP/1.1 101"));

        let payload = json!({
            "id":"slow-request",
            "op":"plugins.store_install",
            "plugin_id":"word-count"
        })
        .to_string();
        assert!(payload.len() < 126);
        let mask = [0x13, 0x37, 0x42, 0x99];
        let mut frame = Vec::with_capacity(payload.len() + 6);
        frame.push(0x81);
        frame.push(0x80 | payload.len() as u8);
        frame.extend_from_slice(&mask);
        frame.extend(
            payload
                .bytes()
                .enumerate()
                .map(|(index, byte)| byte ^ mask[index % mask.len()]),
        );
        stream.write_all(&frame).await.expect("store request");

        timeout(Duration::from_secs(2), index_requested.notified())
            .await
            .expect("store index request timeout");
        revoked.cancel();

        let mut close_frame = [0; 2];
        timeout(
            Duration::from_secs(2),
            stream.read_exact(&mut close_frame))
        .await
        .expect("websocket close timeout")
        .expect("close frame");
        assert_eq!(close_frame[0] & 0x0f, 0x08);
        server.abort();
        index_server.abort();
    }

    #[tokio::test]
    async fn bridge_revocation_leaves_a_stalled_store_install_to_finish() {
        let data = tempfile::tempdir().expect("data directory");
        let store = Store::open(data.path()).await.expect("store");
        let state = AppState::test(store.clone());
        let revoked = CancellationToken::new();

        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins/word-count");
        let names = ["capri-plugin.json", "count.mjs", "panel.html", "SKILL.md"];
        let mut files = HashMap::new();
        for name in names {
            files.insert(
                format!("/{name}"),
                std::fs::read(example.join(name)).expect("example plugin file"),
            );
        }
        let manifest: Value =
            serde_json::from_slice(files.get("/capri-plugin.json").expect("manifest"))
                .expect("manifest JSON");
        let store_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("store listener");
        let store_address = store_listener.local_addr().expect("store address");
        let file_entries = names
            .iter()
            .map(|name| {
                let bytes = files.get(&format!("/{name}")).expect("plugin file");
                json!({
                    "path":name,
                    "url":format!("http://{store_address}/{name}"),
                    "sha256":format!("{:x}", Sha256::digest(bytes)),
                })
            })
            .collect::<Vec<_>>();
        let delayed_store = DelayedStore {
            index: json!({
                "version":1,
                "plugins":[{
                    "id":"word-count",
                    "name":"Word Count",
                    "version":manifest["version"],
                    "description":"Count words in a project file.",
                    "author":"Capri",
                    "files":file_entries,
                }]
            }),
            files: Arc::new(files),
            file_requested: Arc::new(Notify::new()),
            release_file: Arc::new(Notify::new()),
        };
        let file_requested = delayed_store.file_requested.clone();
        let release_file = delayed_store.release_file.clone();
        let store_app = Router::new()
            .route("/{file}", get(serve_delayed_store))
            .with_state(delayed_store);
        let store_server = tokio::spawn(async move {
            axum::serve(store_listener, store_app)
                .await
                .expect("store server");
        });

        let runtime = BridgeRuntime {
            store_index_url: Some(format!("http://{store_address}/index.json")),
            ..BridgeRuntime::default()
        };
        let route_state = state.clone();
        let route_revoked = revoked.clone();
        let route_runtime = runtime.clone();
        let app = Router::new().route(
            "/bridge",
            get(move |upgrade: WebSocketUpgrade| {
                let state = route_state.clone();
                let revoked = route_revoked.clone();
                let runtime = route_runtime.clone();
                async move {
                    upgrade.on_upgrade(move |socket| run(state, socket, revoked, runtime))
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bridge listener");
        let address = listener.local_addr().expect("bridge address");
        let bridge_server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("bridge server");
        });
        let mut stream = open_raw_websocket(address).await;
        send_websocket_text(
            &mut stream,
            &json!({
                "id":"install",
                "op":"plugins.store_install",
                "plugin_id":"word-count"
            })
            .to_string(),
        )
        .await;

        timeout(Duration::from_secs(2), file_requested.notified())
            .await
            .expect("plugin file request timeout");
        revoked.cancel();
        read_websocket_close(&mut stream).await;
        release_file.notify_one();

        let installed = timeout(Duration::from_secs(5), async {
            loop {
                let plugins = plugin::list(&store).await.expect("list installed plugins");
                if plugins.iter().any(|plugin| plugin.id == "word-count") {
                    break plugins;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("store install did not finish");
        assert!(
            !installed
                .iter()
                .find(|plugin| plugin.id == "word-count")
                .expect("installed plugin")
                .enabled
        );
        bridge_server.abort();
        store_server.abort();
    }

    #[tokio::test]
    async fn session_approval_is_runtime_only_and_applies_to_later_tools() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) =
            mock_chat_state(data.path(), project.path(), Vec::new()).await;
        {
            let stored = state.store.state.lock().await;
            state.store.save(&stored).await.expect("save state");
        }
        let (reply, approved) = oneshot::channel();
        state
            .approvals
            .lock()
            .await
            .insert(("thread".into(), "call".into()), reply);
        let (outgoing, _) = mpsc::unbounded_channel();
        dispatch(
            &state,
            &BridgeRuntime::default(),
            &outgoing,
            "approval.respond",
            &json!({"bot":"bot","request_id":"call","choice":"session"}),
        )
        .await
        .expect("approval response");

        assert!(approved.await.expect("approval decision"));
        assert_eq!(
            crate::api::thread_autonomy(&state, "thread").await,
            crate::store::Autonomy::High
        );
        thread_set_auto_approve(
            &state,
            &json!({"bot":"bot","thread":"thread","auto_approve":false}),
        )
        .await
        .expect("turn off thread access");
        assert_eq!(
            crate::api::thread_autonomy(&state, "thread").await,
            crate::store::Autonomy::Low
        );
        let stored = state.store.state.lock().await;
        assert!(!stored.threads[0].auto_approve);
        drop(stored);
        let persisted: Value = serde_json::from_slice(
            &tokio::fs::read(data.path().join("state.json"))
                .await
                .expect("state file"),
        )
        .expect("state JSON");
        assert_eq!(persisted["threads"][0]["auto_approve"], false);
        server.abort();
    }

    #[tokio::test]
    async fn thread_set_autonomy_persists_levels_and_legacy_output() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) =
            mock_chat_state(data.path(), project.path(), Vec::new()).await;
        let created = thread_create(&state, &json!({"bot":"bot","title":"Research"}))
            .await
            .expect("thread create");
        let id = created["thread"].as_str().expect("thread id");
        let response = thread_set_autonomy(
            &state,
            &json!({"bot":"bot","thread":id,"autonomy":"medium"}),
        )
        .await
        .expect("set autonomy");
        assert_eq!(response["autonomy"], "medium");
        assert_eq!(response["auto_approve"], false);
        let stored = state.store.state.lock().await;
        let thread = stored
            .threads
            .iter()
            .find(|thread| thread.id == id)
            .expect("created thread");
        assert_eq!(thread.autonomy, crate::store::Autonomy::Medium);
        assert!(!thread.auto_approve);
        server.abort();
    }

    #[tokio::test]
    async fn unknown_approval_id_does_not_change_approval_scope() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) =
            mock_chat_state(data.path(), project.path(), Vec::new()).await;
        let (outgoing, _) = mpsc::unbounded_channel();
        let error = dispatch(
            &state,
            &BridgeRuntime::default(),
            &outgoing,
            "approval.respond",
            &json!({"bot":"bot","request_id":"missing","choice":"always"}),
        )
        .await
        .expect_err("unknown approval");
        assert_eq!(error.0, "not_found");
        assert_eq!(
            crate::api::thread_autonomy(&state, "thread").await,
            crate::store::Autonomy::Low
        );
        assert!(
            !state
                .session_auto_approve
                .lock()
                .await
                .contains("thread")
        );
        let stored = state.store.state.lock().await;
        assert!(!stored.threads[0].auto_approve);
        server.abort();
    }

    #[test]
    fn context_meter_counts_tokens_and_omits_percentage_without_a_window() {
        let mut thread = crate::store::Thread::new("Thread".into(), None, Vec::new());
        for (id, role, input, output) in [
            ("user", "user", None, None),
            ("assistant-1", "assistant", Some(120), Some(30)),
            ("assistant-2", "assistant", Some(80), Some(20)),
        ] {
            thread.messages.push(crate::store::ChatMessage {
                id: id.into(),
                role: role.into(),
                content: String::new(),
                auto: false,
                provider_id: None,
                provider_name: None,
                model: None,
                duration_ms: None,
                notes: Vec::new(),
                tools: Vec::new(),
                usage: input
                    .zip(output)
                    .map(|(input, output)| crate::store::Usage { input, output, cost: None, billed_input: None,
                    }),
                attachments: Vec::new(),
                images: Vec::new(),
                changes: Vec::new(),
                kind: None,
                created_at: 0,
            });
        }
        let with_window = context_meter(&thread, Some(1000));
        assert_eq!(with_window["input_tokens"], 200);
        assert_eq!(with_window["output_tokens"], 50);
        assert_eq!(with_window["last_prompt_tokens"], 80);
        assert_eq!(with_window["context_length"], 1000);
        assert_eq!(with_window["percent"], 8);
        let without_window = context_meter(&thread, None);
        assert_eq!(without_window["context_length"], Value::Null);
        assert_eq!(without_window["percent"], Value::Null);
        assert_eq!(without_window["last_prompt_tokens"], 80);
    }

    #[test]
    fn cost_summary_distinguishes_free_priced_and_unpriced_messages() {
        let mut thread = Thread::new("Thread".into(), None, Vec::new());
        thread.messages = [
            ("free", "free-model", Some(0.0), 10, 2),
            ("unknown", "unknown-model", None, 5, 1),
            ("paid", "paid-model", Some(0.25), 20, 5),
        ]
        .into_iter()
        .map(|(provider, model, cost, input, output)| crate::store::ChatMessage {
            id: format!("{provider}-{model}"),
            role: "assistant".into(),
            content: String::new(),
            auto: false,
            provider_id: Some(provider.into()),
            provider_name: None,
            model: Some(model.into()),
            duration_ms: None,
            notes: Vec::new(),
            tools: Vec::new(),
            usage: Some(crate::store::Usage { input, output, cost, billed_input: None,
                }),
            attachments: Vec::new(),
            images: Vec::new(),
            changes: Vec::new(),
            kind: None,
            created_at: 0,
        },
        )
        .collect();

        let summary = cost_summary(&thread);
        assert_eq!(summary["total"], 0.25);
        assert_eq!(summary["unpriced_tokens"], 6);
        assert_eq!(summary["by_model"].as_array().map(Vec::len), Some(3));
        assert_eq!(
            summary["by_model"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["provider"] == "free"))
                .and_then(|row| row["cost"].as_f64()),
            Some(0.0)
        );
        assert!(
            summary["by_model"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["provider"] == "unknown"))
                .is_some_and(|row| row["cost"].is_null())
        );
    }

    async fn mock_chat_state(
        directory: &Path,
        project: &Path,
        responses: Vec<&'static str>,
    ) -> (AppState, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let requests = Arc::new(AtomicUsize::new(0));
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let requests = Arc::clone(&requests);
                move |Json(_body): Json<Value>| {
                    let requests = Arc::clone(&requests);
                    let responses = responses.clone();
                    async move {
                        let index = requests.fetch_add(1, Ordering::SeqCst);
                        let body = responses.get(index).copied().unwrap_or("data: [DONE]\n\n");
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
        let store = Store::open(directory).await.expect("store");
        let provider_id = "mock".to_owned();
        let mut thread = Thread::new(
            "Bot Chat".into(),
            Some(project.to_string_lossy().into_owned()),
            vec![RouteEntry {
                provider_id: provider_id.clone(),
                model: "m".into(),
            }],
        );
        thread.id = "thread".into();
        thread.agent_id = Some("bot".into());
        {
            let mut stored = store.state.lock().await;
            stored.agents.push(Agent {
                id: "bot".into(),
                name: "Capri".into(),
                avatar_rev: None,
                system_prompt: String::new(),
            });
            stored.providers.push(Provider {
                id: provider_id,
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
        }
        (AppState::test(store), server)
    }

    async fn mock_blocking_chat_state(
        directory: &Path,
        project: &Path,
    ) -> (AppState, tokio::task::JoinHandle<()>, Arc<Notify>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let requested = Arc::new(Notify::new());
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let requested = Arc::clone(&requested);
                move |Json(_body): Json<Value>| {
                    let requested = Arc::clone(&requested);
                    async move {
                        requested.notify_one();
                        std::future::pending::<Response>().await
                    }
                }
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let store = Store::open(directory).await.expect("store");
        let provider_id = "mock".to_owned();
        let mut thread = Thread::new(
            "Bot Chat".into(),
            Some(project.to_string_lossy().into_owned()),
            vec![RouteEntry {
                provider_id: provider_id.clone(),
                model: "m".into(),
            }],
        );
        thread.id = "thread".into();
        thread.agent_id = Some("bot".into());
        {
            let mut stored = store.state.lock().await;
            stored.agents.push(Agent {
                id: "bot".into(),
                name: "Capri".into(),
                avatar_rev: None,
                system_prompt: String::new(),
            });
            stored.providers.push(Provider {
                id: provider_id,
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
        }
        (AppState::test(store), server, requested)
    }

    async fn start_active_chat(
        directory: &Path,
        project: &Path,
    ) -> (
        AppState,
        BridgeRuntime,
        mpsc::UnboundedSender<Message>,
        mpsc::UnboundedReceiver<Message>,
        tokio::task::JoinHandle<()>,
        tokio::task::JoinHandle<()>,
    ) {
        let (state, server, requested) = mock_blocking_chat_state(directory, project).await;
        let runtime = BridgeRuntime::default();
        let (outgoing, output) = mpsc::unbounded_channel();
        let (_, pending) = prepare_send(
            &state,
            &runtime,
            &outgoing,
            &json!({"bot":"bot","text":"hold"}),
        )
        .await
        .expect("start chat");
        let running = tokio::spawn(run_turns(
            state.clone(),
            runtime.clone(),
            outgoing.clone(),
            pending.expect("pending turn"),
        ));
        timeout(Duration::from_secs(5), requested.notified())
            .await
            .expect("provider request starts");
        (state, runtime, outgoing, output, running, server)
    }

    #[tokio::test]
    async fn empty_main_chat_route_is_repaired_on_open_and_send() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) =
            mock_chat_state(data.path(), project.path(), Vec::new()).await;
        state.store.state.lock().await.threads[0].route.clear();

        let opened = chat_open(&state, &json!({"bot":"bot"}))
            .await
            .expect("chat opens");
        assert_eq!(opened["provider"], "mock");
        assert_eq!(opened["model"], "m");
        assert_eq!(state.store.state.lock().await.threads[0].route.len(), 1);

        state.store.state.lock().await.threads[0].route.clear();
        let (outgoing, _) = mpsc::unbounded_channel();
        let (_, pending) = prepare_send(
            &state,
            &BridgeRuntime::default(),
            &outgoing,
            &json!({"bot":"bot","text":"hello"}),
        )
        .await
        .expect("message prepares");
        assert!(pending.is_some());
        assert_eq!(state.store.state.lock().await.threads[0].route.len(), 1);
        server.abort();
    }

    #[tokio::test]
    async fn compare_requires_two_routes_and_creates_single_route_threads_in_one_group() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(data.path(), project.path(), Vec::new()).await;
        let runtime = BridgeRuntime::default();
        let (outgoing, _) = mpsc::unbounded_channel();
        for routes in [json!([]), json!([{"provider":"mock","model":"m"}]), json!([
            {"provider":"mock","model":"m"},
            {"provider":"mock","model":"m"},
            {"provider":"mock","model":"m"}
        ]),
        ] {
            assert!(prepare_compare(
                &state,
                &runtime,
                &outgoing,
                &json!({"bot":"bot","text":"compare","routes":routes})
            )
            .await
            .is_err());
        }

        let (result, pending) = prepare_compare(
            &state,
            &runtime,
            &outgoing,
            &json!({
                "bot":"bot",
                "text":"compare these models",
                "routes":[
                    {"provider":"mock","model":"first"},
                    {"provider":"mock","model":"second"}
                ]
            }),
        )
        .await
        .expect("compare creates both turns");
        assert_eq!(result["threads"].as_array().map(Vec::len), Some(2));
        assert_eq!(pending.len(), 2);
        let ids = result["threads"].as_array().expect("thread rows");
        assert_eq!(ids[0]["title"], ids[1]["title"]);
        assert_eq!(ids[0]["compare_group"], ids[1]["compare_group"]);
        let stored = state.store.state.lock().await;
        for (row, expected_model) in ids.iter().zip(["first", "second"]) {
            let thread = stored.threads.iter().find(|thread| thread.id == row["thread"]).expect("stored compare thread");
            assert_eq!(thread.route.len(), 1);
            assert_eq!(thread.route[0].model, expected_model);
            assert_eq!(thread.compare_group.as_deref(), ids[0]["compare_group"].as_str());
        }
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn compare_inherits_project_directory_from_same_bot_source_thread() {
        let data = tempfile::tempdir().expect("data directory");
        let bot_chat_project = tempfile::tempdir().expect("bot chat project");
        let source_project = tempfile::tempdir().expect("source thread project");
        let (state, server) = mock_chat_state(data.path(), bot_chat_project.path(), Vec::new()).await;
        let mut source = Thread::new(
            "Source thread".into(),
            Some(source_project.path().to_string_lossy().into_owned()),
            Vec::new(),
        );
        source.agent_id = Some("bot".into());
        let source_id = source.id.clone();
        state.store.state.lock().await.threads.push(source);
        let (outgoing, _) = mpsc::unbounded_channel();

        let (result, _) = prepare_compare(
            &state,
            &BridgeRuntime::default(),
            &outgoing,
            &json!({
                "bot":"bot",
                "from_thread":source_id,
                "text":"compare from this thread",
                "routes":[
                    {"provider":"mock","model":"first"},
                    {"provider":"mock","model":"second"}
                ]
            }),
        )
        .await
        .expect("compare uses its source thread project");

        let expected = source_project.path().to_string_lossy();
        for row in result["threads"].as_array().expect("rows") {
            assert_eq!(row["cwd"], expected.as_ref());
        }
        server.abort();
    }

    #[tokio::test]
    async fn compare_keep_clears_kept_group_and_removes_siblings() {
        let directory = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(directory.path(), project.path(), Vec::new()).await;
        let group = Uuid::new_v4().to_string();
        let mut kept = Thread::new("Kept".into(), None, Vec::new());
        kept.agent_id = Some("bot".into());
        kept.compare_group = Some(group.clone());
        let kept_id = kept.id.clone();
        let mut sibling = Thread::new("Sibling".into(), None, Vec::new());
        sibling.agent_id = Some("bot".into());
        sibling.compare_group = Some(group);
        let sibling_id = sibling.id.clone();
        state.store.state.lock().await.threads.extend([kept, sibling]);

        let result = compare_keep(
            &state,
            &BridgeRuntime::default(),
            &json!({"bot":"bot","thread":kept_id}),
        )
        .await
        .expect("keep compare");
        assert_eq!(result["thread"], kept_id);
        let stored = state.store.state.lock().await;
        assert!(
            stored.threads.iter().find(|thread| thread.id == kept_id).is_some_and(|thread| thread.compare_group.is_none())
        );
        assert!(!stored.threads.iter().any(|thread| thread.id == sibling_id));
        drop(stored);
        server.abort();
    }

    #[tokio::test]
    async fn compare_rollback_removes_created_threads_and_worktrees_but_keeps_branches() {
        async fn git(project: &Path, args: &[&str]) -> String {
            let output = tokio::process::Command::new("git").current_dir(project).args(args).output().await.expect("git");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        }

        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project repository");
        let (state, server) = mock_chat_state(data.path(), project.path(), Vec::new()).await;
        git(project.path(), &["init", "-q"]).await;
        git(project.path(), &["config", "user.name", "Capri Test"]).await;
        git(project.path(), &["config", "user.email", "capri-test@example.test"],
        ).await;
        tokio::fs::write(project.path().join("base.txt"), "base\n").await.expect("base file");
        git(project.path(), &["add", "base.txt"]).await;
        git(project.path(), &["commit", "-qm", "base"]).await;
        let worktree = crate::git::create_worktree(data.path(), project.path(), "compare-thread", "Compare")
            .await.expect("worktree");
        let mut thread = Thread::new("Compare".into(), Some(worktree.path.clone()), Vec::new());
        thread.agent_id = Some("bot".into());
        thread.worktree = Some(worktree.clone());
        let id = thread.id.clone();
        state.store.state.lock().await.threads.push(thread);

        rollback_compare(&state, std::slice::from_ref(&id), std::slice::from_ref(&worktree),
        ).await;

        assert!(!Path::new(&worktree.path).exists());
        assert_eq!(git(project.path(), &["branch", "--list", &worktree.branch]).await, worktree.branch);
        assert!(!state.store.state.lock().await.threads.iter().any(|thread| thread.id == id));
        server.abort();
    }

    #[tokio::test]
    async fn thread_removal_archives_clean_worktrees_and_reports_dirty_ones() {
        async fn git(project: &Path, args: &[&str]) -> String {
            let output = tokio::process::Command::new("git").current_dir(project).args(args).output().await.expect("git");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        }

        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project repository");
        let (state, server) = mock_chat_state(data.path(), project.path(), Vec::new()).await;
        git(project.path(), &["init", "-q"]).await;
        git(project.path(), &["config", "user.name", "Capri Test"]).await;
        git(project.path(), &["config", "user.email", "capri-test@example.test"],
        ).await;
        tokio::fs::write(project.path().join("base.txt"), "base\n").await.expect("base file");
        git(project.path(), &["add", "base.txt"]).await;
        git(project.path(), &["commit", "-qm", "base"]).await;
        let clean = crate::git::create_worktree(data.path(), project.path(), "clean-id", "Clean")
            .await.expect("clean worktree");
        let mut thread = Thread::new("Clean".into(), Some(clean.path.clone()), Vec::new());
        thread.id = "clean-id".into();
        thread.agent_id = Some("bot".into());
        thread.worktree = Some(clean.clone());
        state.store.state.lock().await.threads.push(thread);

        let clean_result = thread_remove(&state, &BridgeRuntime::default(), &json!({"bot":"bot","thread":"clean-id"}),
        )
            .await.expect("remove clean thread");
        assert!(clean_result.get("kept_worktree").is_none());
        assert!(!Path::new(&clean.path).exists());

        let dirty = crate::git::create_worktree(data.path(), project.path(), "dirty-id", "Dirty")
            .await.expect("dirty worktree");
        tokio::fs::write(Path::new(&dirty.path).join("change.txt"), "keep\n").await.expect("dirty file");
        let mut thread = Thread::new("Dirty".into(), Some(dirty.path.clone()), Vec::new());
        thread.id = "dirty-id".into();
        thread.agent_id = Some("bot".into());
        thread.worktree = Some(dirty.clone());
        state.store.state.lock().await.threads.push(thread);

        let dirty_result = thread_remove(&state, &BridgeRuntime::default(), &json!({"bot":"bot","thread":"dirty-id"}),
        )
            .await.expect("remove dirty thread");
        assert_eq!(dirty_result["kept_worktree"], dirty.path);
        assert!(Path::new(&dirty.path).exists());
        assert!(git(project.path(), &["branch", "--list", &clean.branch]).await.contains(&clean.branch));
        assert!(git(project.path(), &["branch", "--list", &dirty.branch]).await.contains(&dirty.branch));
        server.abort();
    }

    #[tokio::test]
    async fn first_bot_is_capri() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store opens");
        let result = bots_list(&store, &BridgeRuntime::default())
            .await
            .expect("bots list");
        assert_eq!(result["bots"][0]["display_name"], "Capri");
        assert_eq!(result["bots"][0]["is_default"], true);
        let stored = store.state.lock().await;
        assert_eq!(stored.agents.len(), 1);
        assert_eq!(stored.agents[0].name, "Capri");
    }

    #[tokio::test]
    async fn restart_scope_names_the_selected_agent() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(data.path(), project.path(), Vec::new()).await;
        let (outgoing, _) = mpsc::unbounded_channel();

        let result = dispatch(
            &state,
            &BridgeRuntime::default(),
            &outgoing,
            "bots.restart_scope",
            &json!({"bot":"bot"}),
        )
        .await
        .expect("restart scope");

        assert_eq!(
            result,
            json!({
                "gateway":"capri",
                "bots":[{"name":"bot","display_name":"Capri"}]
            })
        );
        server.abort();
    }

    #[tokio::test]
    async fn restart_refuses_active_threads_without_cancelling() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, runtime, outgoing, _output, running, server) =
            start_active_chat(data.path(), project.path()).await;

        let result = dispatch(
            &state,
            &runtime,
            &outgoing,
            "bots.restart",
            &json!({"bot":"bot"}),
        )
        .await
        .expect("restart refusal");

        assert_eq!(
            result,
            json!({
                "outcome":"refused",
                "work":[{"kind":"chat","name":"Bot Chat","secs":null,"bot":"bot"}]
            })
        );
        assert!(runtime.inner.lock().await.active.contains("thread"));
        assert!(!running.is_finished());

        dispatch(
            &state,
            &runtime,
            &outgoing,
            "chat.interrupt",
            &json!({"bot":"bot","session":"thread"}),
        )
        .await
        .expect("cleanup interrupt");
        timeout(Duration::from_secs(5), running)
            .await
            .expect("interrupted turn finishes")
            .expect("turn task");
        server.abort();
    }

    #[tokio::test]
    async fn restart_with_interrupt_stops_active_thread_and_returns_ok() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, runtime, outgoing, mut output, running, server) =
            start_active_chat(data.path(), project.path()).await;

        let result = dispatch(
            &state,
            &runtime,
            &outgoing,
            "bots.restart",
            &json!({"bot":"bot","interrupt":true}),
        )
        .await
        .expect("restart");
        assert_eq!(result, json!({"outcome":"ok","bots":["bot"]}));
        timeout(Duration::from_secs(5), running)
            .await
            .expect("interrupted turn finishes")
            .expect("turn task");
        {
            let inner = runtime.inner.lock().await;
            assert!(!inner.active.contains("thread"));
        }
        let events = std::iter::from_fn(|| output.try_recv().ok())
            .filter_map(|message| match message {
                Message::Text(text) => serde_json::from_str::<Value>(&text).ok(),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            events.iter().any(|event| {
                event["event"] == "bot.status"
                    && event["bot"] == "bot"
                    && event["status"] == "online"
                    && event["running"].as_bool() == Some(false)
            })
        );
        assert!(
            events
                .iter()
                .any(|event| event == &json!({"event":"bot.restarted","bot":"bot","ok":true}))
        );
        server.abort();
    }

    #[tokio::test]
    async fn restart_sees_turns_started_from_another_socket() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, runtime, outgoing, _output, running, server) =
            start_active_chat(data.path(), project.path()).await;
        let other_runtime = BridgeRuntime::default();
        assert!(runtime.inner.lock().await.active.contains("thread"));

        let refused = dispatch(
            &state,
            &other_runtime,
            &outgoing,
            "bots.restart",
            &json!({"bot":"bot"}),
        )
        .await
        .expect("restart refusal");
        assert_eq!(
            refused,
            json!({
                "outcome":"refused",
                "work":[{"kind":"chat","name":"Bot Chat","secs":null,"bot":"bot"}]
            })
        );
        assert!(!running.is_finished());

        let restarted = dispatch(
            &state,
            &other_runtime,
            &outgoing,
            "bots.restart",
            &json!({"bot":"bot","interrupt":true}),
        )
        .await
        .expect("restart with interruption");
        assert_eq!(restarted, json!({"outcome":"ok","bots":["bot"]}));
        timeout(Duration::from_secs(5), running)
            .await
            .expect("interrupted turn finishes")
            .expect("turn task");
        server.abort();
    }

    #[tokio::test]
    async fn idle_restart_returns_ok_and_emits_restarted_event() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(data.path(), project.path(), Vec::new()).await;
        let (outgoing, mut output) = mpsc::unbounded_channel();

        let result = dispatch(
            &state,
            &BridgeRuntime::default(),
            &outgoing,
            "bots.restart",
            &json!({"bot":"bot"}),
        )
        .await
        .expect("idle restart");

        assert_eq!(result, json!({"outcome":"ok","bots":["bot"]}));
        let events = std::iter::from_fn(|| output.try_recv().ok())
            .filter_map(|message| match message {
                Message::Text(text) => serde_json::from_str::<Value>(&text).ok(),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(events.iter().any(|event| {
            event["event"] == "bot.status"
                && event["bot"] == "bot"
                && event["status"] == "online"
                && event["running"].as_bool() == Some(false)
        }));
        assert!(
            events
                .iter()
                .any(|event| event == &json!({"event":"bot.restarted","bot":"bot","ok":true}))
        );
        server.abort();
    }

    #[tokio::test]
    async fn restart_operations_reject_unknown_bots() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(data.path(), project.path(), Vec::new()).await;
        let (outgoing, _) = mpsc::unbounded_channel();

        for op in ["bots.restart_scope", "bots.restart"] {
            let error = dispatch(
                &state,
                &BridgeRuntime::default(),
                &outgoing,
                op,
                &json!({"bot":"missing"}),
            )
            .await
            .expect_err("unknown bot");
            assert_eq!(error.0, "not_found");
        }
        server.abort();
    }

    #[test]
    fn unimplemented_methods_have_a_capri_error() {
        let error = not_available("plugins.list").expect_err("unsupported method");
        assert_eq!(error.0, "not_available");
        assert!(error.1.contains("not available in Capri"));
    }

    #[test]
    fn core_events_translate_to_chat_events() {
        let mut tool_names = HashMap::new();
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"clarify","id":"ask","question":"Which?","session":"child"}),
                &mut tool_names
            ),
            vec![json!({
                "event":"clarify.request","bot":"capri","request_id":"ask",
                "question":"Which?","session":"child","timeout_s":600
            })]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"approval","id":"command","name":"run_command","session":"child"}),
                &mut tool_names
            )[0]["session"],
            "child"
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"goal","goal":{"objective":"ship it","status":"active"}}),
                &mut tool_names
            ),
            vec![json!({
                "event":"thread.goal","bot":"capri",
                "goal":{"objective":"ship it","status":"active"}
            })]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"delta","text":"hello"}),
                &mut tool_names
            ),
            vec![json!({"event":"delta","bot":"capri","text":"hello"})]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"tool","id":"tool-1","name":"list_dir","args":{"path":"."}}),
                &mut tool_names
            ),
            vec![json!({
                "event":"tool.start","bot":"capri","tool_id":"tool-1",
                "name":"list_dir","detail":"{\"path\":\".\"}"
            })]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"tool_result","id":"tool-1","ok":true,"output":"README.md"}),
                &mut tool_names
            ),
            vec![json!({
                "event":"tool.end","bot":"capri","tool_id":"tool-1",
                "name":"list_dir","ok":true,"ms":0
            })]
        );
        translate_core_event(
            "capri",
            &json!({"type":"tool","id":"tool-3","name":"run_command","args":{"command":"npm run dev"}}),
            &mut tool_names,
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"tool_result","id":"tool-3","ok":true,"output":"Local: http://0.0.0.0:5173/"}),
                &mut tool_names,
            ),
            vec![json!({
                "event":"tool.end","bot":"capri","tool_id":"tool-3",
                "name":"run_command","ok":true,"ms":0,"url":"http://localhost:5173/"
            })]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"approval","id":"tool-2","name":"run_command","args":{"command":"pwd"}}),
                &mut tool_names
            ),
            vec![json!({
                "event":"approval.request","bot":"capri","request_id":"tool-2",
                "title":"Allow run_command?","command":"{\"command\":\"pwd\"}",
                "choices":["once","session","always","deny"]
            })]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"clarify","id":"ask-1","question":"Which file?","choices":["a","b"]}),
                &mut tool_names
            ),
            vec![json!({
                "event":"clarify.request","bot":"capri","request_id":"ask-1",
                "question":"Which file?","choices":["a","b"],"timeout_s":600
            })]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"done","message":{"id":"msg-1","content":"done"},"usage":{"input":3,"output":2}}),
                &mut tool_names
            ),
            vec![
                json!({"event":"message","bot":"capri","id":"msg-1","text":"done"}),
                json!({"event":"status","bot":"capri","text":"Usage: 3 input, 2 output tokens"}),
                json!({"event":"turn.end","bot":"capri","outcome":"done"})
            ]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"error","error":"provider failed"}),
                &mut tool_names
            ),
            vec![
                json!({"event":"message","bot":"capri","id":"error-1","text":"provider failed"}),
                json!({"event":"turn.end","bot":"capri","outcome":"error","error":"provider failed"})
            ]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"fallback","provider_name":"first","model":"m","error":"busy"}),
                &mut tool_names
            ),
            vec![json!({
                "event":"status","bot":"capri","fallback":true,
                "text":"Switching from first to fallback model m: busy"
            })]
        );
    }

    #[test]
    fn core_retry_pause_and_pool_fallback_events_are_presented() {
        let mut tool_names = HashMap::new();
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"run_state","run":{"status":"paused","reason":"sign in"}}),
                &mut tool_names,
            ),
            vec![json!({
                "event":"thread.run","bot":"capri","run":{"status":"paused","reason":"sign in"}
            })]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"retry","text":"Network hiccup, retrying (1/3)"}),
                &mut tool_names,
            ),
            vec![json!({
                "event":"status","bot":"capri","text":"Network hiccup, retrying (1/3)"
            })]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({"type":"paused","reason":"Provider needs you to sign in again"}),
                &mut tool_names,
            ),
            vec![
                json!({"event":"status","bot":"capri","text":"Paused: Provider needs you to sign in again"}),
                json!({"event":"turn.end","bot":"capri","outcome":"error"})
            ]
        );
        assert_eq!(
            translate_core_event(
                "capri",
                &json!({
                    "type":"fallback",
                    "pool":true,
                    "text":"Switching account: Primary hit its limit"
                }),
                &mut tool_names,
            ),
            vec![json!({
                "event":"status","bot":"capri","fallback":true,"text":"Switching account: Primary hit its limit"
            })]
        );
    }

    #[test]
    fn attachment_base64_is_validated_and_decoded() {
        assert_eq!(decode_base64("aGVsbG8=").expect("valid base64"), b"hello");
        assert!(decode_base64("aGVsbG8").is_err());
        assert!(decode_base64("a=AA").is_err());
    }

    #[tokio::test]
    async fn chat_stream_emits_turn_and_tool_events() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project).await.expect("project");
        tokio::fs::write(project.join("README.md"), "Project overview")
            .await
            .expect("readme");
        let (state, server) = mock_chat_state(
            &directory.path().join("data"),
            &project,
            vec![
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"tool\",\"type\":\"function\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"README.md\\\"}\"}}]}}]}\n\ndata: [DONE]\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"Done.\"}}]}\n\ndata: [DONE]\n\n",
            ],
        )
        .await;
        let runtime = BridgeRuntime::default();
        let (outgoing, mut output) = mpsc::unbounded_channel();
        let (result, pending) = prepare_send(
            &state,
            &runtime,
            &outgoing,
            &json!({"bot":"bot","text":"Read the README"}),
        )
        .await
        .expect("send");
        assert!(result["input_id"].is_string());
        let pending = pending.expect("pending turn");
        run_turns(state.clone(), runtime, outgoing, pending).await;
        let events = std::iter::from_fn(|| output.try_recv().ok())
            .filter_map(|message| match message {
                Message::Text(text) => serde_json::from_str::<Value>(&text).ok(),
                _ => None,
            })
            .collect::<Vec<_>>();
        let names = events
            .iter()
            .filter_map(|event| event["event"].as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "turn.start",
                "bot.status",
                "thread.run",
                "status",
                "tool.start",
                "tool.end",
                "delta",
                "message",
                "status",
                "turn.end",
                "thread.run",
                "bot.status"
            ]
        );
        server.abort();
    }

    #[tokio::test]
    async fn thread_methods_create_list_open_and_remove_agent_threads() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project).await.expect("project");
        let (state, server) =
            mock_chat_state(&directory.path().join("data"), &project, Vec::new()).await;
        let runtime = BridgeRuntime::default();
        let created = thread_create(&state, &json!({"bot":"bot","title":"Research"}))
            .await
            .expect("thread create");
        let id = created["thread"].as_str().expect("thread id");
        assert_eq!(created["title"], "Research");
        assert_eq!(
            thread_set_auto_approve(
                &state,
                &json!({"bot":"bot","thread":id,"auto_approve":true})
            )
            .await
            .expect("thread access")["auto_approve"],
            true
        );
        let listed = thread_list(&state, &runtime, &json!({"bot":"bot"}))
            .await
            .expect("thread list");
        assert_eq!(listed["threads"].as_array().expect("threads").len(), 1);
        assert_eq!(listed["threads"][0]["auto_approve"], true);
        {
            let mut stored = state.store.state.lock().await;
            let thread = stored.threads.iter_mut().find(|thread| thread.id == id).expect("thread");
            thread.goal = Some(crate::store::Goal {
                objective: "finish research".into(),
                check: Some("cargo test".into()),
                max_turns: 10,
                turns: 2,
                status: crate::store::GoalStatus::Active,
                last_check: None,
            });
            thread.check_loop = true;
            state.store.save(&stored).await.expect("save thread settings");
        }
        let opened = thread_open(&state, &runtime, &json!({"bot":"bot","thread":id}))
            .await
            .expect("thread open");
        assert_eq!(opened["thread"], id);
        assert_eq!(opened["model"], "m");
        assert_eq!(opened["auto_approve"], true);
        assert_eq!(opened["goal"]["objective"], "finish research");
        assert_eq!(opened["goal"]["check"], "cargo test");
        assert_eq!(opened["check_loop"], true);
        let persisted = crate::store::Store::open(&directory.path().join("data"))
            .await
            .expect("reopen state");
        assert!(
            persisted
                .state
                .lock()
                .await
                .threads
                .iter()
                .find(|thread| thread.id == id)
                .expect("persisted thread")
                .auto_approve
        );
        thread_remove(&state, &runtime, &json!({"bot":"bot","thread":id}))
            .await
            .expect("thread remove");
        assert_eq!(
            thread_list(&state, &runtime, &json!({"bot":"bot"}))
                .await
                .expect("thread list")["threads"]
                .as_array()
                .expect("threads")
                .len(),
            0
        );
        server.abort();
    }

    #[tokio::test]
    async fn new_threads_use_an_enabled_provider_when_the_main_route_is_empty() {
        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(data.path(), project.path(), Vec::new()).await;
        {
            let mut stored = state.store.state.lock().await;
            stored.threads[0].route.clear();
            stored.providers.clear();
            stored.providers.push(crate::store::Provider {
                id: "first-provider".into(),
                kind: crate::provider::ProviderKind::Openai,
                name: "First".into(),
                enabled: true,
                base_url: None,
                api_key: None,
                models: vec!["first-model".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
        }

        let row = thread_create(&state, &json!({"bot":"bot","title":"New thread"}))
            .await
            .expect("created thread");
        assert_eq!(row["provider"], "first-provider");
        assert_eq!(row["model"], "first-model");
        server.abort();
    }

    #[tokio::test]
    async fn worktree_thread_creation_rewrites_project_folder_and_rejects_non_git_folders() {
        async fn git(project: &Path, args: &[&str]) {
            let output = tokio::process::Command::new("git")
                .current_dir(project)
                .args(args)
                .output()
                .await
                .expect("git command");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        }

        let data = tempfile::tempdir().expect("data directory");
        let project = tempfile::tempdir().expect("project directory");
        let (state, server) = mock_chat_state(data.path(), project.path(), Vec::new()).await;
        git(project.path(), &["init", "-q"]).await;
        git(project.path(), &["config", "user.name", "Capri Test"]).await;
        git(project.path(), &["config", "user.email", "capri-test@example.test"],
        ).await;
        tokio::fs::write(project.path().join("readme.txt"), "base\n").await.expect("initial file");
        git(project.path(), &["add", "readme.txt"]).await;
        git(project.path(), &["commit", "-qm", "initial"]).await;
        let project_key = std::fs::canonicalize(project.path())
            .expect("canonical project path")
            .to_string_lossy()
            .into_owned();
        state.store.state.lock().await.project_scripts.insert(
            project_key,
            crate::store::ProjectScripts {
                setup: "echo setup-ok".into(),
                run: String::new(),
                check: None,
            },
        );

        let created = thread_create(
            &state,
            &json!({"bot":"bot","title":"Fix the parser!","worktree":true}),
        )
        .await
        .expect("worktree thread");
        let thread_id = created["thread"].as_str().expect("thread id");
        assert_eq!(created["cwd"], created["worktree"]["path"]);
        let port = u16::try_from(created["port"].as_u64().expect("thread port"))
            .expect("valid thread port");
        assert_ne!(port, 0);
        assert!(created["worktree"]["branch"].as_str().is_some_and(|branch| branch.starts_with("capri/fix-the-parser-")));
        let stored = state.store.state.lock().await;
        let thread = stored.threads.iter().find(|thread| thread.id == thread_id).expect("thread stored");
        assert_eq!(thread.project_dir.as_deref(), created["worktree"]["path"].as_str());
        assert_eq!(thread.port, Some(port));
        drop(stored);
        let mut setup = None;
        for _ in 0..100 {
            let stored = state.store.state.lock().await;
            if let Some(notice) = stored
                .threads
                .iter()
                .find(|thread| thread.id == thread_id)
                .and_then(|thread| thread.setup_notice.as_ref())
                .filter(|notice| notice.status != "Setup running")
            {
                setup = Some((notice.status.clone(), notice.output.clone()));
                break;
            }
            drop(stored);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(setup.is_some_and(|(status, output)| {
            status == "Setup finished" && output.trim() == "setup-ok"
        }));
        server.abort();

        let data = tempfile::tempdir().expect("non-git data directory");
        let project = tempfile::tempdir().expect("non-git project");
        let (state, server) = mock_chat_state(data.path(), project.path(), Vec::new()).await;
        let error = thread_create(&state, &json!({"bot":"bot","worktree":true})).await.expect_err("non-git rejected");
        assert_eq!(error, ("bad_request", "This folder isn't a git repository.".into()));
        server.abort();
    }

    #[tokio::test]
    async fn steering_queues_and_starts_the_next_turn_after_end() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project).await.expect("project");
        let (state, server) = mock_chat_state(
            &directory.path().join("data"),
            &project,
            vec![
                "data: {\"choices\":[{\"delta\":{\"content\":\"First answer.\"}}]}\n\ndata: [DONE]\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"Second answer.\"}}]}\n\ndata: [DONE]\n\n",
            ],
        )
        .await;
        let runtime = BridgeRuntime::default();
        let (outgoing, mut output) = mpsc::unbounded_channel();
        let (_, pending) = prepare_send(
            &state,
            &runtime,
            &outgoing,
            &json!({"bot":"bot","text":"first"}),
        )
        .await
        .expect("first turn");
        assert_eq!(
            steer(
                &state,
                &runtime,
                &outgoing,
                &json!({"bot":"bot","text":"second"})
            )
            .await
            .expect("steer")["status"],
            "queued"
        );
        run_turns(state, runtime, outgoing, pending.expect("pending turn")).await;
        let events = std::iter::from_fn(|| output.try_recv().ok())
            .filter_map(|message| match message {
                Message::Text(text) => serde_json::from_str::<Value>(&text).ok(),
                _ => None,
            })
            .collect::<Vec<_>>();
        let names = events
            .iter()
            .filter_map(|event| event["event"].as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "message.queued",
                "turn.start",
                "bot.status",
                "thread.run",
                "status",
                "delta",
                "message",
                "status",
                "turn.end",
                "thread.run",
                "message.taken",
                "turn.start",
                "bot.status",
                "thread.run",
                "status",
                "delta",
                "message",
                "status",
                "turn.end",
                "thread.run",
                "bot.status"
            ]
        );
        server.abort();
    }

    #[tokio::test]
    async fn interrupted_tool_emits_tool_end_before_turn_end() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let (state, server) = mock_chat_state(directory.path(), directory.path(), Vec::new()).await;
        let (sender, receiver) = mpsc::unbounded_channel();
        sender
            .send("data: {\"type\":\"tool\",\"id\":\"read-1\",\"name\":\"read_file\"}\n\n".into())
            .expect("tool event");
        sender
            .send("data: {\"type\":\"done\",\"message\":{\"id\":\"stopped\",\"content\":\"\",\"notes\":[\"Stopped.\"]}}\n\n".into())
            .expect("interrupt event");
        drop(sender);
        let (outgoing, mut output) = mpsc::unbounded_channel();
        run_turns(
            state,
            BridgeRuntime::default(),
            outgoing,
            PendingTurn {
                bot: "bot".into(),
                thread_id: "thread".into(),
                receiver,
            },
        )
        .await;
        let events = std::iter::from_fn(|| output.try_recv().ok())
            .filter_map(|message| match message {
                Message::Text(text) => serde_json::from_str::<Value>(&text).ok(),
                _ => None,
            })
            .collect::<Vec<_>>();
        let tool_end = events
            .iter()
            .position(|event| event["event"] == "tool.end")
            .expect("closed tool event");
        let turn_end = events
            .iter()
            .position(|event| event["event"] == "turn.end")
            .expect("turn end event");
        assert!(tool_end < turn_end);
        assert_eq!(events[tool_end]["tool_id"], "read-1");
        assert_eq!(events[tool_end]["ok"], false);
        assert_eq!(events[turn_end]["outcome"], "interrupted");
        assert_eq!(
            events
                .iter()
                .filter(|event| event["event"] == "turn.end")
                .count(),
            1
        );
        server.abort();
    }

    #[test]
    fn app_and_automation_ids_are_separate_from_request_ids() {
        assert_eq!(
            app_id_param(&json!({"id":"r1","app_id":"memory"})).expect("app id"),
            "memory"
        );
        assert_eq!(
            automation_id_param(&json!({"id":"r2","automation_id":"morning"}))
                .expect("automation id"),
            "morning"
        );
    }
}
