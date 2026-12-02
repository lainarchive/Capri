use std::path::{Path, PathBuf};

use axum::{
    Router,
    extract::{Extension, State},
    http::{
        Method, StatusCode,
        header::{self, HeaderValue},
    },
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
};
use tokio_util::sync::CancellationToken;
use tower_http::services::{ServeDir, ServeFile};

use crate::{Result, api, automation, bridge::BridgeAccess, store::Store};

pub async fn open_state(data_dir: &Path) -> Result<api::AppState> {
    let store = Store::open(data_dir).await?;
    let state = api::AppState::new(store.clone())?;
    let resumptions = {
        let mut stored = store.state.lock().await;
        let auto_resume = stored.auto_resume;
        let mut resumptions = Vec::new();
        for thread in &mut stored.threads {
            if let Some(run) = thread.run.as_mut()
                && run.status == "running"
            {
                run.status = "interrupted".into();
                run.reason = Some("Capri closed while this was running".into());
            }
            if let Some(run) = thread.run.as_mut()
                && run.status == "interrupted"
                && run.resumes < 3
                && auto_resume
                && thread.autonomy == crate::store::Autonomy::High
            {
                run.resumes += 1;
                resumptions.push((thread.id.clone(), run.reason.clone().unwrap_or_default()));
            }
        }
        store.save(&stored).await?;
        resumptions
    };
    for (thread, reason) in resumptions {
        let content = format!(
            "Resume: your previous run was interrupted ({reason}). Check the current state of the files and continue where you left off."
        );
        if let Ok(mut receiver) = api::start_bridge_message(
            &state,
            &thread,
            api::PostMessage {
                content,
                route: None,
                replace_from: None,
                attachments: Vec::new(),
                images: Vec::new(),
                auto: false,
            },
        )
        .await
        {
            tokio::spawn(async move {
                while receiver.recv().await.is_some() {}
            });
        }
    }
    automation::start_scheduler(store);
    Ok(state)
}

pub fn router(
    state: api::AppState,
    web_dir: &Path,
    allowed_hosts: Vec<String>,
    access_token: Option<String>,
    revoked: Option<CancellationToken>,
) -> Result<Router> {
    validate_access_token(access_token.as_deref())?;
    let api = api::router_with_state(state, allowed_hosts)?;
    let static_files =
        ServeDir::new(web_dir).not_found_service(ServeFile::new(web_dir.join("index.html")));
    let mut router = api
        .fallback_service(static_files)
        .layer(middleware::from_fn_with_state(
            access_token.clone(),
            token_guard,
        ))
        .layer(middleware::from_fn_with_state(
            access_token,
            token_bootstrap,
        ));
    if let Some(revoked) = revoked {
        router = router
            .layer(Extension(revoked.clone()))
            .layer(middleware::from_fn_with_state(revoked, reject_revoked));
    }
    Ok(router)
}

pub async fn app(
    data_dir: &Path,
    web_dir: &Path,
    allowed_hosts: Vec<String>,
    access_token: Option<String>,
) -> Result<Router> {
    validate_access_token(access_token.as_deref())?;
    let state = open_state(data_dir).await?;
    router(state, web_dir, allowed_hosts, access_token, None)
}

fn validate_access_token(access_token: Option<&str>) -> Result<()> {
    if access_token.is_some_and(|token| !valid_cookie_token(token)) {
        return Err(crate::Error::Invalid(
            "CAPRI_TOKEN must use cookie-safe characters.".into(),
        ));
    }
    Ok(())
}

async fn reject_revoked(
    State(revoked): State<CancellationToken>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    if revoked.is_cancelled() {
        StatusCode::UNAUTHORIZED.into_response()
    } else {
        next.run(request).await
    }
}

fn valid_cookie_token(token: &str) -> bool {
    !token.is_empty()
        && token.bytes().all(|byte| {
            matches!(
                byte,
                0x21 | 0x23..=0x2b | 0x2d..=0x3a | 0x3c..=0x5b | 0x5d..=0x7e
            )
        })
}

async fn token_bootstrap(
    State(access_token): State<Option<String>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let Some(access_token) = access_token else {
        return next.run(request).await;
    };
    let supplied_token = request.uri().query().is_some_and(|query| {
        url::form_urlencoded::parse(query.as_bytes())
            .any(|(key, value)| key == "token" && value == access_token)
    });
    if request.method() != Method::GET || request.uri().path() != "/" || !supplied_token {
        return next.run(request).await;
    }
    let cookie_name = format!(
        "capri_token_{}",
        access_token
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(8)
            .collect::<String>()
    );
    let Ok(cookie) = HeaderValue::from_str(&format!(
        "{cookie_name}={access_token}; HttpOnly; SameSite=Strict; Path=/; Max-Age=2592000"
    )) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let mut response = Redirect::to("/").into_response();
    *response.status_mut() = StatusCode::SEE_OTHER;
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    response
}

async fn token_guard(
    State(access_token): State<Option<String>>,
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    let Some(access_token) = access_token else {
        if request.uri().path() == "/bridge" {
            request
                .extensions_mut()
                .insert(BridgeAccess { access_token: None });
        }
        return next.run(request).await;
    };
    let path = request.uri().path();
    if path != "/api" && !path.starts_with("/api/") && path != "/bridge" {
        return next.run(request).await;
    }
    let cookie_authorized = request
        .headers()
        .get(header::COOKIE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|cookies| {
            cookies
                .split(';')
                .filter_map(|cookie| cookie.trim().split_once('='))
                .any(|(name, value)| name.starts_with("capri_token") && value == access_token)
        });
    let query_authorized = path == "/bridge"
        && request.uri().query().is_some_and(|query| {
            url::form_urlencoded::parse(query.as_bytes())
                .any(|(key, value)| key == "token" && value == access_token)
        });
    let authorized = cookie_authorized || query_authorized;
    if authorized {
        if path == "/bridge" {
            request.extensions_mut().insert(BridgeAccess {
                access_token: Some(access_token),
            });
        }
        next.run(request).await
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

pub fn default_data_dir() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("CAPRI_DATA_DIR") {
        return Ok(PathBuf::from(path));
    }
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("APPDATA") {
        return Ok(PathBuf::from(path).join("Capri"));
    }
    if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        return Ok(PathBuf::from(path).join("capri"));
    }
    std::env::var_os("HOME")
        .map(|path| PathBuf::from(path).join(".local/share/capri"))
        .ok_or_else(|| crate::Error::Invalid("HOME is not set.".into()))
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode, header},
        routing::post,
    };
    use serde_json::Value;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn startup_resumes_an_interrupted_run_once_with_the_required_prompt() {
        let directory = tempfile::tempdir().expect("data directory");
        let data_dir = directory.path().join("data");
        let project = directory.path().join("project");
        tokio::fs::create_dir(&project).await.expect("project");
        let seen = std::sync::Arc::new(tokio::sync::Mutex::new(None::<Value>));
        let fake = Router::new().route(
            "/v1/chat/completions",
            post({
                let seen = std::sync::Arc::clone(&seen);
                move |axum::Json(body): axum::Json<Value>| {
                    let seen = std::sync::Arc::clone(&seen);
                    async move {
                        *seen.lock().await = Some(body);
                        axum::response::Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from(
                                "data: {\"choices\":[{\"delta\":{\"content\":\"continued\"}}]}\n\ndata: [DONE]\n\n",
                            ))
                            .expect("fake response")
                    }
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            axum::serve(listener, fake).await.expect("fake server");
        });
        let store = Store::open(&data_dir).await.expect("store");
        let route = vec![crate::store::RouteEntry {
            provider_id: "resume".into(),
            model: "model".into(),
        }];
        let mut thread = crate::store::Thread::new(
            String::new(),
            Some(project.to_string_lossy().into_owned()),
            route,
        );
        thread.autonomy = crate::store::Autonomy::High;
        thread.id = "resume-thread".into();
        thread.run = Some(crate::store::RunMark {
            started_at: 1,
            status: "running".into(),
            reason: None,
            resumes: 0,
        });
        thread.messages.push(crate::store::ChatMessage {
            id: "previous-user".into(),
            role: "user".into(),
            content: "Work on the project".into(),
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
            created_at: 1,
        });
        {
            let mut stored = store.state.lock().await;
            stored.providers.push(crate::store::Provider {
                id: "resume".into(),
                kind: crate::provider::ProviderKind::Openai,
                name: "Resume".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: None,
                models: vec!["model".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            stored.threads.push(thread);
            store.save(&stored).await.expect("save fixture");
        }

        let _state = open_state(&data_dir).await.expect("state");
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if seen.lock().await.is_some() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("resume request");
        let request = seen.lock().await.clone().expect("request body");
        assert!(request["messages"].as_array().is_some_and(|messages| {
            messages.iter().any(|message| {
                message["role"] == "user"
                    && message["content"]
                        == "Resume: your previous run was interrupted (Capri closed while this was running). Check the current state of the files and continue where you left off."
            })
        }));
        server.abort();
    }

    #[tokio::test]
    async fn startup_marks_running_run_interrupted_when_auto_resume_is_disabled() {
        let directory = tempfile::tempdir().expect("data directory");
        let data_dir = directory.path().join("data");
        let store = Store::open(&data_dir).await.expect("store");
        {
            let mut stored = store.state.lock().await;
            stored.auto_resume = false;
            let mut thread = crate::store::Thread::new(String::new(), None, Vec::new());
            thread.id = "interrupted-thread".into();
            thread.run = Some(crate::store::RunMark {
                started_at: 1,
                status: "running".into(),
                reason: None,
                resumes: 0,
            });
            stored.threads.push(thread);
            store.save(&stored).await.expect("save fixture");
        }
        let state = open_state(&data_dir).await.expect("state");
        let stored = state.store.state.lock().await;
        let run = stored.threads[0].run.as_ref().expect("run mark");
        assert_eq!(run.status, "interrupted");
        assert_eq!(
            run.reason.as_deref(),
            Some("Capri closed while this was running")
        );
        assert_eq!(run.resumes, 0);
    }

    #[tokio::test]
    async fn startup_does_not_auto_resume_low_autonomy_threads() {
        let directory = tempfile::tempdir().expect("data directory");
        let data_dir = directory.path().join("data");
        let store = Store::open(&data_dir).await.expect("store");
        {
            let mut stored = store.state.lock().await;
            let mut thread = crate::store::Thread::new(String::new(), None, Vec::new());
            thread.id = "low-autonomy-thread".into();
            thread.run = Some(crate::store::RunMark {
                started_at: 1,
                status: "interrupted".into(),
                reason: Some("interrupted before".into()),
                resumes: 0,
            });
            stored.threads.push(thread);
            store.save(&stored).await.expect("save fixture");
        }
        let state = open_state(&data_dir).await.expect("state");
        let stored = state.store.state.lock().await;
        let run = stored.threads[0].run.as_ref().expect("run mark");
        assert_eq!(run.status, "interrupted");
        assert_eq!(run.resumes, 0);
    }

    #[tokio::test]
    async fn startup_leaves_runs_at_the_resume_cap_interrupted() {
        let directory = tempfile::tempdir().expect("data directory");
        let data_dir = directory.path().join("data");
        let store = Store::open(&data_dir).await.expect("store");
        {
            let mut stored = store.state.lock().await;
            let mut thread = crate::store::Thread::new(String::new(), None, Vec::new());
            thread.id = "resume-cap-thread".into();
            thread.run = Some(crate::store::RunMark {
                started_at: 1,
                status: "interrupted".into(),
                reason: Some("interrupted before".into()),
                resumes: 3,
            });
            stored.threads.push(thread);
            store.save(&stored).await.expect("save fixture");
        }
        let state = open_state(&data_dir).await.expect("state");
        let stored = state.store.state.lock().await;
        let run = stored.threads[0].run.as_ref().expect("run mark");
        assert_eq!(run.status, "interrupted");
        assert_eq!(run.resumes, 3);
    }

    async fn token_test_app() -> (Router, tempfile::TempDir) {
        token_test_app_with_settings(Some("secret"), Vec::new()).await
    }

    async fn token_test_app_with_token(token: &str) -> (Router, tempfile::TempDir) {
        token_test_app_with_settings(Some(token), Vec::new()).await
    }

    async fn token_test_app_with_settings(
        access_token: Option<&str>,
        allowed_hosts: Vec<String>,
    ) -> (Router, tempfile::TempDir) {
        let directory = tempfile::tempdir().expect("temporary directory");
        let web_dir = directory.path().join("web");
        std::fs::create_dir(&web_dir).expect("web directory");
        std::fs::write(web_dir.join("index.html"), "Capri").expect("index file");
        let app = app(
            &directory.path().join("data"),
            &web_dir,
            allowed_hosts,
            access_token.map(str::to_owned),
        )
        .await
        .expect("app");
        (app, directory)
    }

    #[tokio::test]
    async fn raw_preview_requires_the_same_cookie_as_other_api_routes() {
        let (app, _directory) = token_test_app().await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/threads/thread-id/raw?path=index.html")
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("raw request"),
            )
            .await
            .expect("raw response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    async fn api_health(app: Router, cookie: Option<&str>) -> StatusCode {
        let mut request = Request::builder()
            .uri("/api/health")
            .header(header::HOST, "localhost");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        app.oneshot(request.body(Body::empty()).expect("request"))
            .await
            .expect("response")
            .status()
    }

    #[tokio::test]
    async fn routers_from_one_state_share_store_updates() {
        let directory = tempfile::tempdir().expect("data directory");
        let state = open_state(&directory.path().join("data"))
            .await
            .expect("shared state");
        let first = router(
            state.clone(),
            directory.path(),
            Vec::new(),
            None,
            None)
        .expect("first router");
        let second = router(state, directory.path(), Vec::new(), None, None)
            .expect("second router");

        let response = first
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/providers")
                    .header(header::HOST, "localhost")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"kind":"openai","name":"Shared","base_url":"http://localhost:1234/v1","models":[]}"#,
                    ))
                    .expect("create request"),
            )
            .await
            .expect("create response");
        assert_eq!(response.status(), StatusCode::OK);

        let response = second
            .oneshot(
                Request::builder()
                    .uri("/api/providers")
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("list request"),
            )
            .await
            .expect("list response");
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("provider list");
        let providers: serde_json::Value =
            serde_json::from_slice(&body).expect("provider list JSON");
        assert_eq!(providers[0]["name"], "Shared");
    }

    #[tokio::test]
    async fn revoked_router_rejects_requests_after_cancellation() {
        let directory = tempfile::tempdir().expect("data directory");
        let state = open_state(&directory.path().join("data"))
            .await
            .expect("shared state");
        let revoked = CancellationToken::new();
        let app = router(
            state,
            directory.path(),
            Vec::new(),
            Some("secret".into()),
            Some(revoked.clone()),
        )
        .expect("phone router");
        let request = || {
            Request::builder()
                .uri("/api/health")
                .header(header::HOST, "localhost")
                .header(header::COOKIE, "capri_token_secret=secret")
                .body(Body::empty())
                .expect("health request")
        };
        assert_eq!(
            app.clone()
                .oneshot(request())
                .await
                .expect("health response")
                .status(),
            StatusCode::OK
        );
        revoked.cancel();
        assert_eq!(
            app.oneshot(request())
                .await
                .expect("revoked response")
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn api_requires_the_access_token_cookie() {
        let (app, _directory) = token_test_app().await;
        assert_eq!(
            api_health(app.clone(), None).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            api_health(app.clone(), Some("capri_token=wrong")).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            api_health(
                app.clone(),
                Some("capri_token_other12=other12; capri_token_secret=secret")
            )
            .await,
            StatusCode::OK
        );
        assert_eq!(
            api_health(app, Some("capri_token_secret=secret")).await,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn raw_route_requires_authentication() {
        let (app, _directory) = token_test_app().await;
        let raw_get = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/threads/thread-id/raw?path=index.html")
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("raw file request"),
            )
            .await
            .expect("raw file response");
        assert_eq!(raw_get.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn bridge_requires_the_launch_token() {
        let (app, _directory) = token_test_app().await;
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/bridge")
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/bridge")
                    .header(header::HOST, "localhost")
                    .header(header::COOKIE, "capri_token_secret=secret")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_ne!(response.status(), StatusCode::UNAUTHORIZED);

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/bridge?token=wrong")
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/bridge?token=secret")
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_ne!(response.status(), StatusCode::UNAUTHORIZED);
    }

    async fn websocket_status(
        address: std::net::SocketAddr,
        host: &str,
        target: &str,
        origin: Option<&str>,
        cookie: Option<&str>,
    ) -> StatusCode {
        let mut stream = TcpStream::connect(address).await.expect("connect");
        let origin = origin
            .map(|origin| format!("Origin: {origin}\r\n"))
            .unwrap_or_default();
        let cookie = cookie
            .map(|cookie| format!("Cookie: {cookie}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "GET {target} HTTP/1.1\r\n\
             Host: {host}\r\n\
             Connection: Upgrade\r\n\
             Upgrade: websocket\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\
             {origin}{cookie}\r\n"
        );
        stream.write_all(request.as_bytes()).await.expect("request");
        let mut response = Vec::new();
        let mut bytes = [0; 1024];
        loop {
            let count = stream.read(&mut bytes).await.expect("response");
            if count == 0 {
                break;
            }
            response.extend_from_slice(&bytes[..count]);
            if response.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let status = std::str::from_utf8(&response)
            .expect("HTTP response")
            .split_whitespace()
            .nth(1)
            .expect("status")
            .parse::<u16>()
            .expect("status code");
        let _ = stream.shutdown().await;
        StatusCode::from_u16(status).expect("HTTP status")
    }

    #[tokio::test]
    async fn bridge_origin_policy_distinguishes_same_origin_tauri_and_loopback_auth() {
        let (app, _directory) =
            token_test_app_with_settings(Some("secret"), vec!["capri.example".into()]).await;
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("server");
        });

        assert_eq!(
            websocket_status(
                address,
                "localhost:5308",
                "/bridge",
                Some("http://localhost:3000"),
                Some("capri_token_secret=secret"),
            )
            .await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            websocket_status(
                address,
                "localhost:5308",
                "/bridge?token=secret",
                Some("http://localhost:3000"),
                None,
            )
            .await,
            StatusCode::SWITCHING_PROTOCOLS
        );
        assert_eq!(
            websocket_status(
                address,
                "localhost:5308",
                "/bridge?token=secret",
                Some("http://127.0.0.1:5207"),
                None,
            )
            .await,
            StatusCode::SWITCHING_PROTOCOLS
        );
        assert_eq!(
            websocket_status(
                address,
                "capri.example",
                "/bridge",
                Some("https://capri.example"),
                Some("capri_token_secret=secret"),
            )
            .await,
            StatusCode::SWITCHING_PROTOCOLS
        );
        assert_eq!(
            websocket_status(
                address,
                "localhost:5308",
                "/bridge?token=secret",
                Some("https://evil.example"),
                None,
            )
            .await,
            StatusCode::FORBIDDEN
        );
        for origin in ["tauri://localhost", "https://tauri.localhost"] {
            assert_eq!(
                websocket_status(
                    address,
                    "localhost:5308",
                    "/bridge?token=secret",
                    Some(origin),
                    None,
                )
                .await,
                StatusCode::SWITCHING_PROTOCOLS
            );
        }
        assert_eq!(
            websocket_status(
                address,
                "localhost:5308",
                "/bridge?token=secret",
                None,
                None,
            )
            .await,
            StatusCode::SWITCHING_PROTOCOLS
        );
        server.abort();

        let (app, _directory) = token_test_app_with_settings(None, Vec::new()).await;
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("server");
        });
        assert_eq!(
            websocket_status(
                address,
                "localhost:5308",
                "/bridge",
                Some("http://localhost:3000"),
                None,
            )
            .await,
            StatusCode::SWITCHING_PROTOCOLS
        );
        server.abort();
    }

    #[tokio::test]
    async fn matching_query_token_sets_cookie_and_redirects() {
        let (app, _directory) = token_test_app().await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/?token=secret")
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            response
                .headers()
                .get(header::SET_COOKIE)
                .and_then(|value| value.to_str().ok()),
            Some("capri_token_secret=secret; HttpOnly; SameSite=Strict; Path=/; Max-Age=2592000")
        );
        assert_eq!(
            response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok()),
            Some("/")
        );
    }

    #[tokio::test]
    async fn separator_token_bootstrap_cookie_passes_the_guard() {
        let token = "a=b=c-secret";
        let (app, _directory) = token_test_app_with_token(token).await;
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/?token=a%3Db%3Dc-secret")
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let set_cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .expect("set-cookie header");
        let cookie = set_cookie.split(';').next().expect("cookie pair");
        assert_eq!(cookie, "capri_token_abcsecre=a=b=c-secret");
        assert_eq!(api_health(app, Some(cookie)).await, StatusCode::OK);
    }
}
