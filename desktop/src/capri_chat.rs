use futures_util::StreamExt;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex,
    },
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio_util::sync::CancellationToken;

use crate::agent_chat::{ev, Adapter, ChatOut, Event, Input, Step};

#[derive(Clone)]
pub(crate) struct Api {
    base: String,
    cookie: String,
    client: reqwest::Client,
}

impl Api {
    pub(crate) fn new(base: String, token: &str) -> Self {
        let suffix: String = token
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(8)
            .collect();
        Self {
            base,
            cookie: format!("capri_token_{suffix}={token}"),
            client: reqwest::Client::new(),
        }
    }

    pub(crate) async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        if !api_path_allowed(path) {
            return Err("Capri API paths must start with /api/.".into());
        }
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .header(reqwest::header::COOKIE, &self.cookie);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(format!("Capri API returned {status}: {body}"));
        }
        if response.status() == reqwest::StatusCode::NO_CONTENT {
            Ok(Value::Null)
        } else {
            response.json().await.map_err(|error| error.to_string())
        }
    }

    pub(crate) async fn request_bytes(&self, path: &str) -> Result<(String, Option<String>, Vec<u8>), String> {
        if !api_path_allowed(path) {
            return Err("Capri API paths must start with /api/.".into());
        }
        let response = self
            .client
            .get(format!("{}{path}", self.base))
            .header(reqwest::header::COOKIE, &self.cookie)
            .send()
            .await
            .map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(format!("Capri API returned {status}: {body}"));
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_owned();
        let etag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = response
            .bytes()
            .await
            .map_err(|error| error.to_string())?
            .to_vec();
        Ok((content_type, etag, bytes))
    }

    pub(crate) async fn has_endpoint_provider(&self) -> bool {
        self.request(reqwest::Method::GET, "/api/providers", None)
            .await
            .is_ok_and(|providers| {
                providers.as_array().is_some_and(|providers| {
                    providers.iter().any(|provider| {
                        provider.get("kind").and_then(Value::as_str) != Some("cli")
                            && provider
                                .get("enabled")
                                .and_then(Value::as_bool)
                                .unwrap_or(true)
                    })
                })
            })
    }
}

pub(crate) fn api_path_allowed(path: &str) -> bool {
    let (route, query_allowed) = match path.split_once('?') {
        Some((route, query)) => (route, allowed_query(route, query)),
        None => (path, true),
    };
    route.starts_with("/api/")
        && !route
            .chars()
            .any(|character| matches!(character, '#' | '\\'))
        && !has_parent_traversal(route)
        && !route.split('/').any(|segment| matches!(segment, "." | ".."))
        && query_allowed
}

fn allowed_query(route: &str, query: &str) -> bool {
    if route.starts_with("/api/threads/") && route.ends_with("/raw") {
        return query.starts_with("path=") && !query.contains('&');
    }
    let value = match route {
        "/api/devin/messages" => query.strip_prefix("after="),
        "/api/projects/scripts" => query.strip_prefix("project="),
        _ => None,
    };
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return false;
    };
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'!' | b'*' | b'\'' | b'(' | b')')
        {
            index += 1;
        } else if byte == b'%' && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            index += 3;
        } else {
            return false;
        }
    }
    true
}

fn has_parent_traversal(path: &str) -> bool {
    let mut decoded = path.to_ascii_lowercase();
    for _ in 0..3 {
        if decoded.contains("..") {
            return true;
        }
        let next = decoded.replace("%2e", ".").replace("%25", "%");
        if next == decoded {
            return false;
        }
        decoded = next;
    }
    decoded.contains("..")
}

fn api_segment(value: &str) -> Result<String, String> {
    if value.is_empty()
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("Capri API identifiers contain unsupported characters.".into());
    }
    Ok(value.to_owned())
}

struct Live {
    input: UnboundedSender<Input>,
    cancel: CancellationToken,
    turn: Arc<Mutex<Option<CancellationToken>>>,
}

pub(crate) struct CapriChats {
    live: Mutex<HashMap<u32, Live>>,
    next: AtomicU32,
}

impl Default for CapriChats {
    fn default() -> Self {
        Self {
            live: Mutex::new(HashMap::new()),
            next: AtomicU32::new(1 << 31),
        }
    }
}

impl CapriChats {
    pub(crate) async fn start<F>(
        &self,
        api: Api,
        cwd: String,
        resume: Option<String>,
        sink: F,
    ) -> Result<u32, String>
    where
        F: FnMut(ChatOut) + Send + 'static,
    {
        let providers = api
            .request(reqwest::Method::GET, "/api/providers", None)
            .await?;
        let options = model_options(&providers);
        let selected = options
            .first()
            .ok_or("Add an endpoint provider with at least one model in Settings.")?;
        let thread = match resume {
            Some(id) => {
                let id = api_segment(&id)?;
                api.request(reqwest::Method::GET, &format!("/api/threads/{id}"), None).await?
            }
            None => {
                api.request(
                    reqwest::Method::POST,
                    "/api/threads",
                    Some(json!({"title":"","project_dir":cwd,"route":[{"provider_id":selected["provider_id"],"model":selected["model"]}]})),
                )
                .await?
            }
        };
        let thread_id = api_segment(
            thread
                .get("id")
                .and_then(Value::as_str)
                .ok_or("Capri returned a thread without an id.")?,
        )?;
        let active_model = thread
            .get("route")
            .and_then(Value::as_array)
            .and_then(|route| route.first())
            .and_then(|entry| entry.get("model"))
            .cloned()
            .unwrap_or_else(|| selected["model"].clone());
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let turn = Arc::new(Mutex::new(None));
        {
            let mut sessions = self
                .live
                .lock()
                .map_err(|_| "Capri chat state is unavailable.")?;
            sessions.insert(
                id,
                Live {
                    input: tx,
                    cancel: cancel.clone(),
                    turn: turn.clone(),
                },
            );
        }
        let mut sink = sink;
        let models: Vec<Value> = options.iter().map(|option| json!({"id":format!("{}/{}",option["provider_id"].as_str().unwrap_or_default(),option["model"].as_str().unwrap_or_default()),"label":option["model"],"detail":option["provider_name"]})).collect();
        sink(ChatOut::Event(ev(
            "session.models",
            json!({"options":models}),
        )));
        sink(ChatOut::Event(ev(
            "session.efforts",
            json!({"levels":["low","medium","high"]}),
        )));
        sink(ChatOut::Event(ev(
            "session.info",
            json!({"agent_session":thread_id.clone(),"model":active_model}),
        )));
        tokio::spawn(run_session(api, thread_id, rx, cancel, turn, sink));
        Ok(id)
    }

    pub(crate) fn contains(&self, id: u32) -> bool {
        self.live
            .lock()
            .is_ok_and(|sessions| sessions.contains_key(&id))
    }

    pub(crate) fn input(&self, id: u32, input: Input) -> Result<(), String> {
        match &input {
            Input::Rewind => return Err("Rewind is not supported for Capri model sessions.".into()),
            Input::Steer { .. } => {
                return Err("Steer is not supported for Capri model sessions.".into())
            }
            Input::Clarify { .. } => {
                return Err("Clarify is not supported for Capri model sessions.".into())
            }
            _ => {}
        }
        let sessions = self
            .live
            .lock()
            .map_err(|_| "Capri chat state is unavailable.")?;
        let live = sessions.get(&id).ok_or("no such session")?;
        if matches!(&input, Input::Interrupt) {
            if let Ok(turn) = live.turn.lock() {
                if let Some(turn) = turn.as_ref() {
                    turn.cancel();
                }
            }
        }
        live.input
            .send(input)
            .map_err(|_| "Capri chat session has ended.".into())
    }

    pub(crate) fn close(&self, id: u32) {
        if let Ok(mut sessions) = self.live.lock() {
            if let Some(live) = sessions.remove(&id) {
                live.cancel.cancel();
            }
        }
    }

    pub(crate) fn close_all(&self) {
        if let Ok(mut sessions) = self.live.lock() {
            for (_, live) in sessions.drain() {
                live.cancel.cancel();
            }
        }
    }
}

fn model_options(providers: &Value) -> Vec<Value> {
    providers.as_array().into_iter().flatten().filter(|provider| {
        matches!(provider["kind"].as_str(), Some("openai" | "anthropic"))
            && provider["enabled"].as_bool().unwrap_or(true)
            && provider["base_url"].as_str().is_some()
            && provider["models"].as_array().is_some_and(|models| !models.is_empty())
    }).flat_map(|provider| {
        provider["models"].as_array().into_iter().flatten().filter_map(move |model| {
            let model = model.as_str()?;
            Some(json!({"provider_id":provider["id"],"provider_name":provider["name"],"model":model}))
        })
    }).collect()
}

async fn run_session<F>(
    api: Api,
    thread: String,
    mut inputs: UnboundedReceiver<Input>,
    cancel: CancellationToken,
    turn: Arc<Mutex<Option<CancellationToken>>>,
    mut sink: F,
) where
    F: FnMut(ChatOut) + Send + 'static,
{
    let mut pending = None;
    'session: loop {
        let input = if let Some(input) = pending.take() {
            input
        } else {
            tokio::select! {
                _ = cancel.cancelled() => break,
                input = inputs.recv() => match input { Some(input) => input, None => break },
            }
        };
        match input {
            Input::Send { text, images, .. } => {
                let token = CancellationToken::new();
                if let Ok(mut active) = turn.lock() {
                    *active = Some(token.clone());
                }
                sink(ChatOut::Event(ev("turn.start", json!({}))));
                let body = json!({"content":text,"images":images.iter().filter(|image| !image.data.is_empty()).map(|image| json!({"media_type":image.mime,"data":image.data})).collect::<Vec<_>>()});
                let response = api
                    .client
                    .post(format!("{}/api/threads/{thread}/messages", api.base))
                    .header(reqwest::header::COOKIE, &api.cookie)
                    .json(&body)
                    .send();
                let response = tokio::select! {
                    _ = cancel.cancelled() => {
                        stop_thread(&api, &thread).await;
                        clear_active_turn(&turn);
                        break 'session;
                    },
                    _ = token.cancelled() => {
                        stop_thread(&api, &thread).await;
                        sink(ChatOut::Event(ev("turn.end", json!({"outcome":"interrupted"}))));
                        clear_active_turn(&turn);
                        continue 'session;
                    },
                    result = response => result,
                };
                let response = match response {
                    Ok(response) => response,
                    Err(error) => {
                        emit_turn_error(&mut sink, error.to_string());
                        clear_active_turn(&turn);
                        continue;
                    }
                };
                if !response.status().is_success() {
                    emit_turn_error(
                        &mut sink,
                        format!("Capri API returned {}.", response.status()),
                    );
                    clear_active_turn(&turn);
                    continue;
                }
                let mut stream = response.bytes_stream();
                let mut buffer = Vec::new();
                let mut translator = CapriTurn {
                    in_turn: true,
                    ..CapriTurn::default()
                };
                loop {
                    tokio::select! {
                        _ = cancel.cancelled() => {
                            stop_thread(&api, &thread).await;
                            translator.in_turn = false;
                            break;
                        },
                        _ = token.cancelled() => {
                            stop_thread(&api, &thread).await;
                            translator.in_turn = false;
                            sink(ChatOut::Event(ev("turn.end", json!({"outcome":"interrupted"}))));
                            break;
                        }
                        input = inputs.recv() => match input {
                            Some(next @ Input::Send { .. }) => {
                                pending = Some(next);
                                token.cancel();
                            }
                            Some(next) => {
                                if let Err(error) = apply_control(&api, &thread, next).await {
                                    sink(ChatOut::Event(ev("session.error", json!({"message":error}))));
                                }
                            }
                            None => {
                                cancel.cancel();
                                stop_thread(&api, &thread).await;
                                translator.in_turn = false;
                                break;
                            }
                        },
                        chunk = stream.next() => match chunk {
                            Some(Ok(bytes)) => {
                                buffer.extend_from_slice(&bytes);
                                while let Some(index) = buffer.iter().position(|byte| *byte == b'\n') {
                                    let line = String::from_utf8_lossy(&buffer[..index]).to_string();
                                    buffer.drain(..=index);
                                    for event in translator.on_line(&line).events {
                                        sink(ChatOut::Event(event));
                                    }
                                }
                            }
                            Some(Err(error)) => {
                                translator.in_turn = false;
                                emit_turn_error(&mut sink, error.to_string());
                                break;
                            }
                            None => {
                                if !buffer.is_empty() {
                                    let line = String::from_utf8_lossy(&buffer).to_string();
                                    for event in translator.on_line(&line).events {
                                        sink(ChatOut::Event(event));
                                    }
                                }
                                break;
                            }
                        }
                    }
                }
                if translator.in_turn {
                    emit_turn_error(
                        &mut sink,
                        "Capri ended the response stream before a final event.",
                    );
                }
                clear_active_turn(&turn);
            }
            Input::Interrupt => {}
            other => {
                if let Err(error) = apply_control(&api, &thread, other).await {
                    sink(ChatOut::Event(ev(
                        "session.error",
                        json!({"message":error}),
                    )));
                }
            }
        }
    }
    sink(ChatOut::Exit(None, String::new()));
}

async fn apply_control(api: &Api, thread: &str, input: Input) -> Result<(), String> {
    let (method, path, body) = match input {
        Input::Approve { request_id, choice } => {
            let request_id = api_segment(&request_id)?;
            let allow = match choice.as_str() {
                "deny" => false,
                "once" => true,
                _ => {
                    return Err("Approval choice is not supported for Capri model sessions.".into())
                }
            };
            (
                reqwest::Method::POST,
                format!("/api/threads/{thread}/approvals/{request_id}"),
                Some(json!({"allow":allow})),
            )
        }
        Input::Model { model } => {
            let (provider, name) = model
                .split_once('/')
                .ok_or("Select a provider and model.")?;
            if name.is_empty() {
                return Err("Select a provider and model.".into());
            }
            let provider = api_segment(provider)?;
            (
                reqwest::Method::PATCH,
                format!("/api/threads/{thread}"),
                Some(json!({"route":[{"provider_id":provider,"model":name}]})),
            )
        }
        Input::Mode { mode } if matches!(mode.as_str(), "build" | "plan") => (
            reqwest::Method::PATCH,
            format!("/api/threads/{thread}"),
            Some(json!({"mode":mode})),
        ),
        Input::Mode { .. } => return Err("Mode must be Build or Plan.".into()),
        Input::Effort { effort } if matches!(effort.as_str(), "low" | "medium" | "high") => (
            reqwest::Method::PATCH,
            format!("/api/threads/{thread}"),
            Some(json!({"effort":effort})),
        ),
        Input::Effort { .. } => return Err("Effort must be low, medium, or high.".into()),
        Input::Rewind => return Err("Rewind is not supported for Capri model sessions.".into()),
        Input::Steer { .. } => {
            return Err("Steer is not supported for Capri model sessions.".into())
        }
        Input::Clarify { .. } => {
            return Err("Clarify is not supported for Capri model sessions.".into())
        }
        Input::Send { .. } | Input::Interrupt => return Ok(()),
    };
    api.request(method, &path, body).await?;
    Ok(())
}

fn clear_active_turn(turn: &Arc<Mutex<Option<CancellationToken>>>) {
    if let Ok(mut active) = turn.lock() {
        *active = None;
    }
}

async fn stop_thread(api: &Api, thread: &str) {
    let _ = api
        .request(
            reqwest::Method::POST,
            &format!("/api/threads/{thread}/stop"),
            None,
        )
        .await;
}

fn emit_turn_error(sink: &mut impl FnMut(ChatOut), message: impl Into<String>) {
    let message = message.into();
    sink(ChatOut::Event(ev(
        "session.error",
        json!({"message":message.clone()}),
    )));
    sink(ChatOut::Event(ev(
        "turn.end",
        json!({"outcome":"error","error":message}),
    )));
}

#[derive(Default)]
pub(crate) struct CapriTurn {
    in_turn: bool,
    tools: HashMap<String, String>,
}

impl CapriTurn {
    pub(crate) fn translate_line(&mut self, line: &str) -> Vec<Event> {
        let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else {
            return Vec::new();
        };
        if data.is_empty() || data == "[DONE]" {
            return Vec::new();
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            return Vec::new();
        };
        let Some(kind) = value.get("type").and_then(Value::as_str) else {
            return Vec::new();
        };
        let string = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
        match kind {
            "delta" => {
                self.in_turn = true;
                vec![ev("delta", json!({"text": string("text")}))]
            }
            "tool" => {
                let id = string("id").to_owned();
                let name = string("name").to_owned();
                self.tools.insert(id.clone(), name.clone());
                vec![ev(
                    "tool.start",
                    json!({"tool_id": id, "name": name, "detail": value.get("args").map(Value::to_string).unwrap_or_default()}),
                )]
            }
            "tool_result" => {
                let id = string("id").to_owned();
                let name = value
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| self.tools.remove(&id))
                    .unwrap_or_default();
                let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(false);
                let mut event = json!({"tool_id": id, "name": name, "ok": ok, "ms": 0});
                if !ok && !string("output").is_empty() {
                    event["error"] = json!(string("output"));
                }
                vec![ev("tool.end", event)]
            }
            "approval" => vec![ev(
                "approval.request",
                json!({"request_id": string("id"), "title": format!("Allow {}?", string("name")), "command": value.get("args").map(Value::to_string).unwrap_or_default(), "choices": ["deny", "once"]}),
            )],
            "fallback" => vec![ev(
                "status",
                json!({"text": format!("{} failed; trying the next model: {}", string("provider_name"), string("error"))}),
            )],
            "error" => {
                self.in_turn = false;
                let error = string("error").to_owned();
                vec![
                    ev("session.error", json!({"message": error.clone()})),
                    ev("turn.end", json!({"outcome": "error","error": error})),
                ]
            }
            "done" => {
                self.in_turn = false;
                let mut events = Vec::new();
                let message = value.get("message").unwrap_or(&Value::Null);
                let content = message
                    .get("content")
                    .and_then(Value::as_str)
                    .or_else(|| message.as_str())
                    .unwrap_or_default();
                let id = message
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                events.push(ev("message", json!({"id": id, "text": content})));
                if let Some(changes) = message.get("changes").and_then(Value::as_array) {
                    let tool_id = message
                        .get("tools")
                        .and_then(Value::as_array)
                        .and_then(|tools| tools.last())
                        .and_then(|tool| tool.get("id"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    let files: Vec<Value> = changes.iter().filter_map(|change| {
                        let path = change.get("path")?.as_str()?;
                        let before = change.get("before").and_then(Value::as_str);
                        let after = change.get("after").and_then(Value::as_str);
                        let before_text = before.unwrap_or_default();
                        let after_text = after.unwrap_or_default();
                        let lines: Vec<String> = before_text.lines().map(|line| format!("-{line}")).chain(after_text.lines().map(|line| format!("+{line}"))).collect();
                        let kind = if before.is_none() { "add" } else { "update" };
                        Some(json!({"path":path,"kind":kind,"lines":lines,"added":after_text.lines().count(),"removed":before_text.lines().count()}))
                    }).collect();
                    if !files.is_empty() {
                        events.push(ev("tool.diff", json!({"tool_id":tool_id,"files":files})));
                    }
                }
                if let Some(usage) = value.get("usage").filter(|usage| !usage.is_null()) {
                    let input = usage
                        .get("input")
                        .and_then(Value::as_u64)
                        .unwrap_or_default();
                    let output = usage
                        .get("output")
                        .and_then(Value::as_u64)
                        .unwrap_or_default();
                    events.push(ev(
                        "session.usage",
                        json!({"used":input.saturating_add(output),"max":null}),
                    ));
                }
                events.push(ev("turn.end", json!({"outcome": "done"})));
                events
            }
            _ => Vec::new(),
        }
    }
}

impl Adapter for CapriTurn {
    fn start(&mut self) -> Step {
        Step::default()
    }

    fn on_line(&mut self, line: &str) -> Step {
        Step {
            write: Vec::new(),
            events: self.translate_line(line),
        }
    }

    fn on_input(&mut self, input: Input) -> Result<Step, String> {
        Err(match input {
            Input::Rewind => "Rewind is not supported for Capri model sessions.".to_owned(),
            Input::Steer { .. } => "Steer is not supported for Capri model sessions.".to_owned(),
            Input::Clarify { .. } => {
                "Clarify is not supported for Capri model sessions.".to_owned()
            }
            _ => "Capri model session input is handled by its HTTP transport.".to_owned(),
        })
    }

    fn in_turn(&self) -> bool {
        self.in_turn
    }

    fn name(&self) -> &str {
        "Capri"
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::CapriTurn;

    fn translated(line: &str) -> Vec<Value> {
        CapriTurn::default().translate_line(line)
    }

    #[test]
    fn model_options_are_enabled_provider_model_pairs() {
        assert_eq!(
            super::model_options(&json!([
                {"id":"local","kind":"openai","name":"Local","base_url":"https://example.test/v1","models":["model-a"]},
                {"id":"disabled","kind":"anthropic","name":"Disabled","enabled":false,"base_url":"https://example.test","models":["model-b"]},
                {"id":"cli:claude","kind":"cli","name":"Claude","base_url":null,"models":["default"]}
            ])),
            [json!({"provider_id":"local","provider_name":"Local","model":"model-a"})]
        );
    }

    #[test]
    fn translates_delta_tool_and_approval_events() {
        assert_eq!(
            translated(r#"data: {"type":"delta","text":"hello"}"#),
            [json!({"event":"delta","text":"hello"})]
        );
        let mut tool = CapriTurn::default();
        assert_eq!(
            tool.translate_line(
                r#"data: {"type":"tool","id":"c1","name":"read","args":{"path":"a"}}"#
            ),
            [
                json!({"event":"tool.start","tool_id":"c1","name":"read","detail":"{\"path\":\"a\"}"})
            ]
        );
        assert_eq!(
            tool.translate_line(
                r#"data: {"type":"tool_result","id":"c1","ok":true,"output":"done"}"#
            ),
            [json!({"event":"tool.end","tool_id":"c1","name":"read","ok":true,"ms":0})]
        );
        assert_eq!(
            tool.translate_line(
                r#"data: {"type":"tool_result","id":"c1","ok":false,"output":"denied"}"#
            ),
            [
                json!({"event":"tool.end","tool_id":"c1","name":"","ok":false,"ms":0,"error":"denied"})
            ]
        );
        assert_eq!(
            translated(r#"data: {"type":"approval","id":"a1","name":"write_file"}"#),
            [
                json!({"event":"approval.request","request_id":"a1","title":"Allow write_file?","command":"","choices":["deny","once"]})
            ]
        );
    }

    #[test]
    fn translates_done_with_changes_and_usage() {
        assert_eq!(
            translated(
                r#"data: {"type":"done","message":{"id":"m1","content":"done","changes":[{"path":"a","before":null,"after":"x"}],"tools":[{"id":"c1"}]},"usage":{"input":4,"output":2}}"#
            ),
            [
                json!({"event":"message","id":"m1","text":"done"}),
                json!({"event":"tool.diff","tool_id":"c1","files":[{"path":"a","kind":"add","lines":["+x"],"added":1,"removed":0}]}),
                json!({"event":"session.usage","used":6,"max":null}),
                json!({"event":"turn.end","outcome":"done"})
            ]
        );
    }

    #[test]
    fn translates_error_and_fallback() {
        assert_eq!(
            translated(r#"data: {"type":"error","error":"offline"}"#),
            [
                json!({"event":"session.error","message":"offline"}),
                json!({"event":"turn.end","outcome":"error","error":"offline"})
            ]
        );
        assert_eq!(
            translated(r#"data: {"type":"fallback","provider_name":"Local","error":"offline"}"#),
            [json!({"event":"status","text":"Local failed; trying the next model: offline"})]
        );
    }

    #[test]
    fn api_proxy_refuses_paths_outside_api_prefix() {
        assert!(!super::api_path_allowed("/"));
        assert!(!super::api_path_allowed("/settings"));
        assert!(!super::api_path_allowed(
            "https://example.com/api/providers"
        ));
        assert!(!super::api_path_allowed("/api/../settings"));
        assert!(!super::api_path_allowed("/api/providers..old"));
        assert!(!super::api_path_allowed("/api/%2e%2e/settings"));
        assert!(!super::api_path_allowed("/api/%2E.%2e/settings"));
        assert!(!super::api_path_allowed("/api/%252e%252e/settings"));
        assert!(super::api_path_allowed("/api/providers"));
        assert!(super::api_path_allowed("/api/devin/messages?after=cursor-1"));
        assert!(super::api_path_allowed("/api/devin/messages?after=cursor%3D1"));
        assert!(super::api_path_allowed(
            "/api/projects/scripts?project=%2Fhome%2Fuser%2Fproject"
        ));
        assert!(!super::api_path_allowed("/api/devin/messages?after=one&after=two"));
        assert!(!super::api_path_allowed("/api/providers?after=cursor"));
        assert!(!super::api_path_allowed("/api/devin/messages?after=%xx"));
        assert!(!super::api_path_allowed(
            "/api/projects/scripts?project=%xx"
        ));
        assert!(!super::api_path_allowed(
            "/api/projects/scripts?project=%2Fhome%2Fuser%2Fproject&extra=1"
        ));
    }

    #[tokio::test]
    async fn api_proxy_rejects_non_api_paths_before_requesting() {
        let api = super::Api {
            base: "http://127.0.0.1:1".to_owned(),
            cookie: "capri_token_test=value".to_owned(),
            client: reqwest::Client::new(),
        };
        let result = api.request(reqwest::Method::GET, "/settings", None).await;
        assert_eq!(result, Err("Capri API paths must start with /api/.".into()));
    }
}
