use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path as PathParam, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::{fs, io::AsyncWriteExt, net::TcpListener, sync::Mutex};
use uuid::Uuid;

const BODY_LIMIT: usize = 2 * 1024 * 1024;
const CONTENT_LIMIT: usize = 64 * 1024;
const THREAD_LIMIT: usize = 500;
const MESSAGE_LIMIT: usize = 2000;
const LABEL_LIMIT: usize = 200;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TeamState {
    pub threads: Vec<TeamThread>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TeamThread {
    pub id: String,
    pub title: String,
    pub owner: String,
    pub updated_at: u64,
    pub messages: Vec<TeamMessage>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TeamMessage {
    pub id: String,
    pub role: String,
    pub author: String,
    pub content: String,
    pub created_at: u64,
}

#[derive(Clone)]
pub struct TeamStore {
    state: Arc<Mutex<TeamState>>,
    path: PathBuf,
}

impl TeamStore {
    pub async fn open(data_dir: &Path) -> crate::Result<Self> {
        fs::create_dir_all(data_dir).await?;
        let path = data_dir.join("team.json");
        let state = match fs::read(&path).await {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => TeamState::default(),
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            state: Arc::new(Mutex::new(state)),
            path,
        })
    }

    async fn save(&self, state: &TeamState) -> crate::Result<()> {
        let bytes = serde_json::to_vec_pretty(state)?;
        let temporary_path = self
            .path
            .with_file_name(format!(".team-{}.tmp", Uuid::new_v4()));
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            options.mode(0o600);
        }
        let mut file = options.open(&temporary_path).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .await?;
        }
        let result = async {
            file.write_all(&bytes).await?;
            file.sync_all().await?;
            drop(file);
            fs::rename(&temporary_path, &self.path).await
        }
        .await;
        if result.is_err() {
            let _ = fs::remove_file(&temporary_path).await;
        }
        result?;
        Ok(())
    }
}

#[derive(Clone)]
struct ServerState {
    store: TeamStore,
}

pub fn router(store: TeamStore, token: String) -> Router {
    let secret: Arc<[u8]> = Arc::from(token.into_bytes());
    Router::new()
        .route("/v1/threads", get(list_threads))
        .route(
            "/v1/threads/{id}",
            get(get_thread).put(put_thread).delete(delete_thread),
        )
        .route("/v1/threads/{id}/comments", post(post_comment))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(middleware::from_fn_with_state(secret, require_auth))
        .with_state(ServerState { store })
}

pub async fn run(args: &[String]) -> crate::Result<()> {
    let token = match std::env::var("CAPRI_TEAM_TOKEN") {
        Ok(token) => token,
        Err(_) => {
            return Err(crate::Error::Invalid(
                "CAPRI_TEAM_TOKEN is required.".into(),
            ));
        }
    };
    if token.chars().count() < 32 {
        return Err(crate::Error::Invalid(
            "CAPRI_TEAM_TOKEN must contain at least 32 characters.".into(),
        ));
    }
    let (data_dir, address) = parse_args(args)?;
    let store = TeamStore::open(&data_dir).await?;
    let app = router(store, token);
    let listener = TcpListener::bind(address).await?;
    println!("Capri team server listening on http://{address}");
    axum::serve(listener, app).await.map_err(crate::Error::Io)?;
    Ok(())
}

fn parse_args(args: &[String]) -> crate::Result<(PathBuf, SocketAddr)> {
    let mut data_dir = None;
    let mut address = SocketAddr::from(([127, 0, 0, 1], 8790));
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--data" => {
                index += 1;
                let Some(path) = args.get(index).filter(|path| !path.is_empty()) else {
                    return Err(crate::Error::Invalid("--data requires a directory.".into()));
                };
                data_dir = Some(PathBuf::from(path));
            }
            "--bind" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(crate::Error::Invalid("--bind requires an address.".into()));
                };
                address = value.parse().map_err(|_| {
                    crate::Error::Invalid("--bind must be a socket address.".into())
                })?;
            }
            _ => {
                return Err(crate::Error::Invalid(format!(
                    "Unknown team-server argument '{}'.",
                    args[index]
                )));
            }
        }
        index += 1;
    }
    let Some(data_dir) = data_dir else {
        return Err(crate::Error::Invalid(
            "team-server requires --data <dir>.".into(),
        ));
    };
    Ok((data_dir, address))
}

async fn require_auth(
    State(secret): State<Arc<[u8]>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let authorized = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|provided| constant_time_equal(&secret, provided.as_bytes()));
    if authorized {
        next.run(request).await
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

fn constant_time_equal(expected: &[u8], provided: &[u8]) -> bool {
    let mut difference = expected.len() ^ provided.len();
    for index in 0..expected.len().max(provided.len()) {
        let expected_byte = match expected.get(index) {
            Some(byte) => *byte,
            None => 0,
        };
        let provided_byte = match provided.get(index) {
            Some(byte) => *byte,
            None => 0,
        };
        difference |= usize::from(expected_byte ^ provided_byte);
    }
    difference == 0
}

#[derive(Debug)]
struct TeamApiError(StatusCode, String);

impl TeamApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, message.into())
    }

    fn not_found() -> Self {
        Self(StatusCode::NOT_FOUND, "Team thread not found.".into())
    }

    fn storage() -> Self {
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not persist team threads.".into(),
        )
    }
}

impl IntoResponse for TeamApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}

#[derive(Serialize)]
struct ThreadSummary {
    id: String,
    title: String,
    owner: String,
    updated_at: u64,
    message_count: usize,
}

async fn list_threads(State(state): State<ServerState>) -> Json<Vec<ThreadSummary>> {
    let stored = state.store.state.lock().await;
    let mut threads = stored.threads.iter().collect::<Vec<_>>();
    threads.sort_by_key(|thread| std::cmp::Reverse(thread.updated_at));
    Json(
        threads
            .into_iter()
            .map(|thread| ThreadSummary {
                id: thread.id.clone(),
                title: thread.title.clone(),
                owner: thread.owner.clone(),
                updated_at: thread.updated_at,
                message_count: thread.messages.len(),
            })
            .collect(),
    )
}

async fn get_thread(
    State(state): State<ServerState>,
    PathParam(id): PathParam<String>,
) -> Result<Json<TeamThread>, TeamApiError> {
    validate_id(&id)?;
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
        .ok_or_else(TeamApiError::not_found)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateThread {
    title: String,
    owner: String,
    messages: Vec<TeamMessage>,
}

async fn put_thread(
    State(state): State<ServerState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<UpdateThread>,
) -> Result<Json<TeamThread>, TeamApiError> {
    validate_id(&id)?;
    validate_label(&input.title, "title")?;
    validate_label(&input.owner, "owner")?;
    if input.messages.len() > MESSAGE_LIMIT {
        return Err(TeamApiError::bad_request(
            "A team thread supports at most 2000 messages.",
        ));
    }
    for message in &input.messages {
        validate_message(message, false)?;
    }

    let mut stored = state.store.state.lock().await;
    let existing_index = stored.threads.iter().position(|thread| thread.id == id);
    if existing_index.is_none() && stored.threads.len() >= THREAD_LIMIT {
        return Err(TeamApiError::bad_request(
            "Team server supports at most 500 threads.",
        ));
    }

    let mut messages_by_id = HashMap::new();
    let mut teammate_ids = HashSet::new();
    let mut teammate_messages = Vec::new();
    if let Some(index) = existing_index {
        for message in stored.threads[index].messages.iter().cloned() {
            if message.role == "teammate" {
                teammate_ids.insert(message.id.clone());
                teammate_messages.push(message);
            } else {
                messages_by_id.insert(message.id.clone(), message);
            }
        }
    }
    for message in input.messages {
        if !teammate_ids.contains(&message.id) {
            messages_by_id.insert(message.id.clone(), message);
        }
    }
    let mut messages = messages_by_id
        .into_values()
        .chain(teammate_messages)
        .collect::<Vec<_>>();
    messages.sort_by_key(|message| message.created_at);
    if messages.len() > MESSAGE_LIMIT {
        let mut excess = messages.len() - MESSAGE_LIMIT;
        if messages
            .iter()
            .filter(|message| message.role != "teammate")
            .count()
            < excess
        {
            return Err(TeamApiError::bad_request(
                "A team thread supports at most 2000 messages.",
            ));
        }
        messages.retain(|message| {
            if excess > 0 && message.role != "teammate" {
                excess -= 1;
                false
            } else {
                true
            }
        });
    }
    let updated_at = crate::store::now_ms();
    let thread = TeamThread {
        id,
        title: input.title,
        owner: input.owner,
        updated_at,
        messages,
    };
    if let Some(index) = existing_index {
        stored.threads[index] = thread.clone();
    } else {
        stored.threads.push(thread.clone());
    }
    state
        .store
        .save(&stored)
        .await
        .map_err(|_| TeamApiError::storage())?;
    Ok(Json(thread))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewComment {
    author: String,
    content: String,
}

async fn post_comment(
    State(state): State<ServerState>,
    PathParam(id): PathParam<String>,
    Json(input): Json<NewComment>,
) -> Result<(StatusCode, Json<TeamMessage>), TeamApiError> {
    validate_id(&id)?;
    validate_label(&input.author, "author")?;
    validate_content(&input.content)?;

    let mut stored = state.store.state.lock().await;
    let thread = stored
        .threads
        .iter_mut()
        .find(|thread| thread.id == id)
        .ok_or_else(TeamApiError::not_found)?;
    if thread.messages.len() >= MESSAGE_LIMIT {
        return Err(TeamApiError::bad_request(
            "A team thread supports at most 2000 messages.",
        ));
    }
    let message = TeamMessage {
        id: Uuid::new_v4().to_string(),
        role: "teammate".into(),
        author: input.author,
        content: input.content,
        created_at: crate::store::now_ms(),
    };
    thread.messages.push(message.clone());
    thread.updated_at = message.created_at;
    thread.messages.sort_by_key(|message| message.created_at);
    state
        .store
        .save(&stored)
        .await
        .map_err(|_| TeamApiError::storage())?;
    Ok((StatusCode::CREATED, Json(message)))
}

async fn delete_thread(
    State(state): State<ServerState>,
    PathParam(id): PathParam<String>,
) -> Result<StatusCode, TeamApiError> {
    validate_id(&id)?;
    let mut stored = state.store.state.lock().await;
    let length = stored.threads.len();
    stored.threads.retain(|thread| thread.id != id);
    if stored.threads.len() == length {
        return Err(TeamApiError::not_found());
    }
    state
        .store
        .save(&stored)
        .await
        .map_err(|_| TeamApiError::storage())?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_id(id: &str) -> Result<(), TeamApiError> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(TeamApiError::bad_request(
            "Thread ID must match [A-Za-z0-9-]{1,64}.",
        ))
    }
}

pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn validate_label(value: &str, name: &str) -> Result<(), TeamApiError> {
    if value.trim().is_empty() || value.chars().count() > LABEL_LIMIT {
        Err(TeamApiError::bad_request(format!(
            "{name} must contain 1 to 200 characters."
        )))
    } else {
        Ok(())
    }
}

fn validate_content(content: &str) -> Result<(), TeamApiError> {
    if content.len() > CONTENT_LIMIT {
        Err(TeamApiError::bad_request(
            "Message content must not exceed 64 KB.",
        ))
    } else {
        Ok(())
    }
}

fn validate_message(message: &TeamMessage, teammate: bool) -> Result<(), TeamApiError> {
    validate_id(&message.id)?;
    if message.role != "user"
        && message.role != "assistant"
        && !(teammate && message.role == "teammate")
    {
        return Err(TeamApiError::bad_request(
            "Pushed message roles must be user or assistant.",
        ));
    }
    validate_label(&message.author, "author")?;
    validate_content(&message.content)
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::{Method, Request},
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;

    const TOKEN: &str = "test-team-token-with-more-than-thirty-two-characters";

    async fn team_app(data_dir: &Path) -> Router {
        let store = TeamStore::open(data_dir).await.expect("open team store");
        router(store, TOKEN.into())
    }

    async fn request(
        app: &Router,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> axum::response::Response {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let body = match body {
            Some(value) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(value.to_string())
            }
            None => Body::empty(),
        };
        app.clone()
            .oneshot(builder.body(body).expect("request body"))
            .await
            .expect("team response")
    }

    async fn response_json(response: axum::response::Response) -> Value {
        let bytes = to_bytes(response.into_body(), BODY_LIMIT)
            .await
            .expect("response body");
        serde_json::from_slice(&bytes).expect("JSON response")
    }

    fn message(id: &str, role: &str, created_at: u64) -> Value {
        json!({
            "id":id,
            "role":role,
            "author":"Jaden",
            "content":"Hello",
            "created_at":created_at
        })
    }

    #[tokio::test]
    async fn every_route_requires_a_matching_bearer_token() {
        let data = tempfile::tempdir().expect("data directory");
        let app = team_app(data.path()).await;
        let missing = request(&app, Method::GET, "/v1/threads", None, None).await;
        let wrong = request(&app, Method::GET, "/v1/threads", Some("wrong"), None).await;
        assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn put_and_get_round_trip_thread_data() {
        let data = tempfile::tempdir().expect("data directory");
        let app = team_app(data.path()).await;
        let response = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"Shared thread",
                "owner":"Jaden",
                "messages":[message("msg-1", "user", 10)]
            })),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);

        let response = request(&app, Method::GET, "/v1/threads/thread-1", Some(TOKEN), None).await;
        let thread = response_json(response).await;
        assert_eq!(thread["title"], "Shared thread");
        assert_eq!(thread["messages"][0]["id"], "msg-1");
    }

    #[tokio::test]
    async fn message_updates_preserve_teammate_comments() {
        let data = tempfile::tempdir().expect("data directory");
        let app = team_app(data.path()).await;
        let initial = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"Shared thread",
                "owner":"Jaden",
                "messages":[message("msg-1", "user", 10)]
            })),
        )
        .await;
        assert_eq!(initial.status(), StatusCode::OK);
        let comment = request(
            &app,
            Method::POST,
            "/v1/threads/thread-1/comments",
            Some(TOKEN),
            Some(json!({"author":"Teammate","content":"Looks good."})),
        )
        .await;
        assert_eq!(comment.status(), StatusCode::CREATED);
        let comment_id = response_json(comment).await["id"]
            .as_str()
            .expect("comment id")
            .to_owned();

        let update = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"Renamed",
                "owner":"Jaden",
                "messages":[message("msg-1", "user", 10), message("msg-2", "assistant", 30)]
            })),
        )
        .await;
        assert_eq!(update.status(), StatusCode::OK);
        let response = request(&app, Method::GET, "/v1/threads/thread-1", Some(TOKEN), None).await;
        let thread = response_json(response).await;
        let messages = thread["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 3);
        assert!(messages.iter().any(|message| message["id"] == "msg-1"));
        assert!(messages.iter().any(|message| message["id"] == "msg-2"));
        let teammate = messages
            .iter()
            .find(|message| message["id"] == comment_id)
            .expect("teammate comment");
        assert_eq!(teammate["role"], "teammate");
        assert!(messages.windows(2).all(|pair| {
            pair[0]["created_at"].as_u64().expect("timestamp")
                <= pair[1]["created_at"].as_u64().expect("timestamp")
        }));
    }

    #[tokio::test]
    async fn team_thread_updates_keep_the_newest_messages_within_the_limit() {
        let data = tempfile::tempdir().expect("data directory");
        let app = team_app(data.path()).await;
        let initial_messages = (0..MESSAGE_LIMIT)
            .map(|index| message(&format!("old-{index}"), "user", index as u64))
            .collect::<Vec<_>>();
        let initial = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"Shared thread",
                "owner":"Jaden",
                "messages":initial_messages
            })),
        )
        .await;
        assert_eq!(initial.status(), StatusCode::OK);

        let newer_messages = (0..MESSAGE_LIMIT)
            .map(|index| message(
                &format!("new-{index}"),
                "assistant",
                (MESSAGE_LIMIT + index) as u64,
            ))
            .collect::<Vec<_>>();
        let update = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"Shared thread",
                "owner":"Jaden",
                "messages":newer_messages
            })),
        )
        .await;
        assert_eq!(update.status(), StatusCode::OK);
        let thread = response_json(update).await;
        let messages = thread["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), MESSAGE_LIMIT);
        assert_eq!(messages[0]["id"], "new-0");
        assert_eq!(messages[MESSAGE_LIMIT - 1]["id"], format!("new-{}", MESSAGE_LIMIT - 1));

        let too_many = (0..=MESSAGE_LIMIT)
            .map(|index| message(&format!("overflow-{index}"), "user", index as u64))
            .collect::<Vec<_>>();
        let rejected = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-2",
            Some(TOKEN),
            Some(json!({
                "title":"Too many",
                "owner":"Jaden",
                "messages":too_many
            })),
        )
        .await;
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn team_thread_sync_keeps_teammate_comments_when_trimming_old_chat() {
        let data = tempfile::tempdir().expect("data directory");
        let app = team_app(data.path()).await;
        let initial_messages = (0..MESSAGE_LIMIT - 1)
            .map(|index| message(&format!("old-{index}"), "user", index as u64))
            .collect::<Vec<_>>();
        let initial = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"Shared thread",
                "owner":"Jaden",
                "messages":initial_messages
            })),
        )
        .await;
        assert_eq!(initial.status(), StatusCode::OK);

        let comment = request(
            &app,
            Method::POST,
            "/v1/threads/thread-1/comments",
            Some(TOKEN),
            Some(json!({"author":"Teammate","content":"Keep this comment."})),
        )
        .await;
        assert_eq!(comment.status(), StatusCode::CREATED);
        let comment: Value = response_json(comment).await;
        let comment_id = comment["id"].as_str().expect("comment id");
        let comment_created_at = comment["created_at"].as_u64().expect("comment timestamp");

        let newer_messages = (0..MESSAGE_LIMIT)
            .map(|index| {
                message(
                    &format!("new-{index}"),
                    "assistant",
                    comment_created_at + index as u64 + 1,
                )
            })
            .collect::<Vec<_>>();
        let update = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"Shared thread",
                "owner":"Jaden",
                "messages":newer_messages
            })),
        )
        .await;
        assert_eq!(update.status(), StatusCode::OK);
        let thread = response_json(update).await;
        let messages = thread["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), MESSAGE_LIMIT);
        assert!(messages.iter().any(|message| message["id"] == comment_id));
        assert!(!messages.iter().any(|message| message["id"] == "old-0"));
        assert!(messages.iter().any(|message| message["id"] == "new-1999"));
        assert!(messages.windows(2).all(|pair| {
            pair[0]["created_at"].as_u64().expect("timestamp")
                <= pair[1]["created_at"].as_u64().expect("timestamp")
        }));
    }

    #[tokio::test]
    async fn pushed_roles_and_field_limits_are_rejected() {
        let data = tempfile::tempdir().expect("data directory");
        let app = team_app(data.path()).await;
        let bad_role = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"Thread",
                "owner":"Jaden",
                "messages":[message("msg-1", "tool", 10)]
            })),
        )
        .await;
        assert_eq!(bad_role.status(), StatusCode::BAD_REQUEST);

        let long_content = "x".repeat(CONTENT_LIMIT + 1);
        let too_long = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"Thread",
                "owner":"Jaden",
                "messages":[{"id":"msg-1","role":"user","author":"Jaden","content":long_content,"created_at":10}]
            })),
        )
        .await;
        assert_eq!(too_long.status(), StatusCode::BAD_REQUEST);

        let long_title = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({
                "title":"t".repeat(LABEL_LIMIT + 1),
                "owner":"Jaden",
                "messages":[]
            })),
        )
        .await;
        assert_eq!(long_title.status(), StatusCode::BAD_REQUEST);

        let invalid_id =
            request(&app, Method::GET, "/v1/threads/bad%2Fid", Some(TOKEN), None).await;
        assert_eq!(invalid_id.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn oversized_body_is_rejected_with_payload_too_large() {
        let data = tempfile::tempdir().expect("data directory");
        let app = team_app(data.path()).await;
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PUT)
                    .uri("/v1/threads/thread-1")
                    .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(vec![b' '; BODY_LIMIT + 1]))
                    .expect("large request"),
            )
            .await
            .expect("team response");
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn thread_and_message_count_limits_are_enforced() {
        let data = tempfile::tempdir().expect("data directory");
        let store = TeamStore::open(data.path()).await.expect("store");
        {
            let mut state = store.state.lock().await;
            state.threads = (0..THREAD_LIMIT)
                .map(|index| TeamThread {
                    id: format!("thread-{index}"),
                    title: "Thread".into(),
                    owner: "Jaden".into(),
                    updated_at: index as u64,
                    messages: Vec::new(),
                })
                .collect();
        }
        let app = router(store, TOKEN.into());
        let too_many_threads = request(
            &app,
            Method::PUT,
            "/v1/threads/new-thread",
            Some(TOKEN),
            Some(json!({"title":"Thread","owner":"Jaden","messages":[]})),
        )
        .await;
        assert_eq!(too_many_threads.status(), StatusCode::BAD_REQUEST);

        let messages = (0..=MESSAGE_LIMIT)
            .map(|index| {
                json!({
                    "id":format!("message-{index}"),
                    "role":"user",
                    "author":"Jaden",
                    "content":"x",
                    "created_at":index
                })
            })
            .collect::<Vec<_>>();
        let too_many_messages = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-0",
            Some(TOKEN),
            Some(json!({"title":"Thread","owner":"Jaden","messages":messages})),
        )
        .await;
        assert_eq!(too_many_messages.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn delete_removes_a_thread() {
        let data = tempfile::tempdir().expect("data directory");
        let app = team_app(data.path()).await;
        let created = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({"title":"Thread","owner":"Jaden","messages":[]})),
        )
        .await;
        assert_eq!(created.status(), StatusCode::OK);
        let deleted = request(
            &app,
            Method::DELETE,
            "/v1/threads/thread-1",
            Some(TOKEN),
            None,
        )
        .await;
        assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
        let missing = request(&app, Method::GET, "/v1/threads/thread-1", Some(TOKEN), None).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn atomic_persistence_survives_reopen() {
        let data = tempfile::tempdir().expect("data directory");
        let app = team_app(data.path()).await;
        let created = request(
            &app,
            Method::PUT,
            "/v1/threads/thread-1",
            Some(TOKEN),
            Some(json!({"title":"Thread","owner":"Jaden","messages":[]})),
        )
        .await;
        assert_eq!(created.status(), StatusCode::OK);

        let reopened = team_app(data.path()).await;
        let response = request(
            &reopened,
            Method::GET,
            "/v1/threads/thread-1",
            Some(TOKEN),
            None,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response_json(response).await["title"], "Thread");
    }
}
