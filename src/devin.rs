use std::time::Duration;

use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Error, Result,
    store::DevinSettings,
};

const API_BASE: &str = "https://api.devin.ai";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const PAGE_SIZE: &str = "100";
const MAX_PAGES: usize = 20;
const REJECTED_KEY: &str = "Devin rejected the API key (401). Check that it's a current personal access token or service-user key.";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct SessionMessage {
    pub created_at: i64,
    pub event_id: String,
    pub message: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Messages {
    pub items: Vec<SessionMessage>,
    pub end_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    items: Vec<SessionMessage>,
    #[serde(default)]
    end_cursor: Option<String>,
    #[serde(default)]
    has_next_page: bool,
}

#[derive(Serialize)]
struct SendMessage<'a> {
    message: &'a str,
}

pub fn validate_ids(org_id: &str, bot_id: &str, session_id: &str) -> Result<()> {
    if !valid_id(org_id, "org-") {
        return Err(Error::Invalid(
            "Organization ID must start with org- and contain 5–80 letters, numbers, underscores, or hyphens.".into(),
        ));
    }
    if !valid_id(bot_id, "bot-") {
        return Err(Error::Invalid(
            "Bot ID must start with bot- and contain 5–80 letters, numbers, underscores, or hyphens.".into(),
        ));
    }
    if !session_id.is_empty()
        && !valid_id(session_id, "bot-")
        && !valid_id(session_id, "devin-")
    {
        return Err(Error::Invalid(
            "Current conversation session ID must start with bot- or devin- and contain 5–80 letters, numbers, underscores, or hyphens.".into(),
        ));
    }
    Ok(())
}

fn valid_id(id: &str, prefix: &str) -> bool {
    (5..=80).contains(&id.len())
        && id.starts_with(prefix)
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

pub fn validate_message(message: &str) -> Result<()> {
    let length = message.chars().count();
    if length == 0 || length > 20_000 {
        return Err(Error::Invalid(
            "Message must contain 1–20,000 characters.".into(),
        ));
    }
    Ok(())
}

fn conversation_id(settings: &DevinSettings) -> &str {
    if settings.session_id.is_empty() {
        &settings.bot_id
    } else {
        &settings.session_id
    }
}

fn messages_url(base_url: &str, settings: &DevinSettings) -> Result<String> {
    validate_ids(&settings.org_id, &settings.bot_id, &settings.session_id)?;
    Ok(format!(
        "{}/v3/organizations/{}/sessions/{}/messages",
        base_url.trim_end_matches('/'),
        settings.org_id,
        conversation_id(settings),
    ))
}

fn client() -> Result<Client> {
    Ok(Client::builder().timeout(REQUEST_TIMEOUT).build()?)
}

// Dev builds can target a local fake for UI testing; release builds stay pinned to Devin.
fn select_api_base(debug_build: bool, env_base: Option<&str>) -> &str {
    match (debug_build, env_base) {
        (true, Some(base)) => match reqwest::Url::parse(base) {
            Ok(url) if matches!(url.scheme(), "http" | "https") && url.host_str().is_some() => base,
            _ => API_BASE,
        },
        _ => API_BASE,
    }
}

fn configured_api_base() -> String {
    let env_base = if cfg!(debug_assertions) {
        std::env::var("CAPRI_DEVIN_API_BASE").ok()
    } else {
        None
    };
    select_api_base(cfg!(debug_assertions), env_base.as_deref()).to_owned()
}

pub async fn list_messages(
    settings: &DevinSettings,
    after: Option<&str>,
) -> Result<Messages> {
    let client = client()?;
    let base_url = configured_api_base();
    list_messages_at(&client, &base_url, settings, after).await
}

async fn list_messages_at(
    client: &Client,
    base_url: &str,
    settings: &DevinSettings,
    after: Option<&str>,
) -> Result<Messages> {
    let url = messages_url(base_url, settings)?;
    let mut cursor = after.map(str::to_owned);
    let mut end_cursor = cursor.clone();
    let mut items = Vec::new();
    for _ in 0..MAX_PAGES {
        let mut request = client
            .get(&url)
            .bearer_auth(&settings.api_key)
            .query(&[("first", PAGE_SIZE)]);
        if let Some(cursor) = cursor.as_deref() {
            request = request.query(&[("after", cursor)]);
        }
        let response = request.send().await?;
        let response = ensure_success(
            response,
            settings,
            "ViewOrgSessions (or view access to this session)",
        )
        .await?;
        let page: Page = response.json().await?;
        items.extend(page.items);
        end_cursor.clone_from(&page.end_cursor);
        if !page.has_next_page {
            break;
        }
        let Some(next_cursor) = page.end_cursor else {
            break;
        };
        if cursor.as_deref() == Some(next_cursor.as_str()) {
            break;
        }
        cursor = Some(next_cursor);
    }
    Ok(Messages { items, end_cursor })
}

pub async fn send_message(settings: &DevinSettings, message: &str) -> Result<()> {
    let client = client()?;
    let base_url = configured_api_base();
    send_message_at(&client, &base_url, settings, message).await
}

async fn send_message_at(
    client: &Client,
    base_url: &str,
    settings: &DevinSettings,
    message: &str,
) -> Result<()> {
    validate_message(message)?;
    let url = messages_url(base_url, settings)?;
    let response = client
        .post(url)
        .bearer_auth(&settings.api_key)
        .json(&SendMessage { message })
        .send()
        .await?;
    ensure_success(response, settings, "ManageOrgSessions").await?;
    Ok(())
}

async fn ensure_success(
    response: reqwest::Response,
    settings: &DevinSettings,
    needs: &str,
) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        Ok(response)
    } else if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        let detail = response
            .json::<Value>()
            .await
            .ok()
            .and_then(|body| {
                body.get("detail")
                    .and_then(Value::as_str)
                    .filter(|detail| !detail.is_empty())
                    .or_else(|| {
                        body.get("message")
                            .and_then(Value::as_str)
                            .filter(|message| !message.is_empty())
                    })
                    .map(str::to_owned)
            })
            .map(|detail| {
                let detail = if settings.api_key.is_empty() {
                    detail
                } else {
                    detail.replace(&settings.api_key, "[REDACTED]")
                };
                detail.chars().take(200).collect::<String>()
            });
        let message = if status == StatusCode::UNAUTHORIZED {
            REJECTED_KEY.to_owned()
        } else {
            let bot_hint = if conversation_id(settings).starts_with("bot-") {
                " — or paste the conversation's devin- session ID instead of the bot ID"
            } else {
                ""
            };
            format!(
                "Devin refused access (403): the key needs {needs} in {}{}.",
                settings.org_id, bot_hint,
            )
        };
        Err(Error::Upstream(
            detail.map_or(message.clone(), |detail| format!("{message}: {detail}")),
        ))
    } else if matches!(status, StatusCode::NOT_FOUND | StatusCode::GONE) {
        Err(Error::ConversationChanged)
    } else {
        Err(Error::Upstream(format!("Devin API returned HTTP {status}.")))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use axum::{
        Json, Router,
        extract::Query,
        http::StatusCode,
        routing::{get, post},
    };
    use serde_json::{Value, json};

    use super::*;

    fn settings() -> DevinSettings {
        DevinSettings {
            api_key: "test-token".into(),
            org_id: "org-abc".into(),
            bot_id: "bot-abc".into(),
            session_id: "devin-xyz".into(),
        }
    }

    #[test]
    fn only_debug_builds_select_an_http_devin_api_override() {
        assert_eq!(
            select_api_base(true, Some("http://127.0.0.1:8911")),
            "http://127.0.0.1:8911"
        );
        assert_eq!(
            select_api_base(true, Some("https://devin.test")),
            "https://devin.test"
        );
        assert_eq!(
            select_api_base(false, Some("http://127.0.0.1:8911")),
            API_BASE
        );
        assert_eq!(select_api_base(true, Some("ftp://127.0.0.1:8911")), API_BASE);
        assert_eq!(select_api_base(true, None), API_BASE);
    }

    fn test_client() -> Client {
        Client::new()
    }

    async fn mock_server(app: Router) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("mock listener");
        let address = listener.local_addr().expect("mock address");
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("mock server");
        });
        (format!("http://{address}"), task)
    }

    fn message(id: &str, source: &str) -> Value {
        json!({"created_at":1,"event_id":id,"message":id,"source":source})
    }

    #[test]
    fn validates_organization_bot_and_optional_session_ids() {
        assert!(validate_ids("org-abc", "bot-abc", "").is_ok());
        assert!(validate_ids("org-abc", "bot-abc", "devin-xyz").is_ok());
        assert!(validate_ids("org-abc", "bot-abc", "bot-xyz").is_ok());
        assert!(validate_ids("organization", "bot-abc", "").is_err());
        assert!(validate_ids("org-abc", "devin-abc", "").is_err());
        assert!(validate_ids("org-abc", "bot-abc", "bad/xyz").is_err());
        assert!(validate_ids("org-abc", "bot-abc", &format!("devin-{}", "x".repeat(75))).is_err());
    }

    #[test]
    fn validates_message_length() {
        assert!(validate_message("hello").is_ok());
        assert!(validate_message("").is_err());
        assert!(validate_message(&"x".repeat(20_001)).is_err());
    }

    #[test]
    fn empty_session_uses_bot_id_in_the_path() {
        let settings = DevinSettings {
            session_id: String::new(),
            ..settings()
        };
        assert_eq!(
            messages_url("https://api.devin.ai/", &settings).expect("URL"),
            "https://api.devin.ai/v3/organizations/org-abc/sessions/bot-abc/messages"
        );
    }

    #[tokio::test]
    async fn merges_cursor_pages_using_after_and_first() {
        let app = Router::new().route(
            "/v3/organizations/org-abc/sessions/devin-xyz/messages",
            get(|Query(query): Query<HashMap<String, String>>| async move {
                assert_eq!(query.get("first").map(String::as_str), Some("100"));
                if query.get("after").map(String::as_str) == Some("cursor-1") {
                    Json(json!({
                        "items":[message("event-2","devin")],
                        "end_cursor":"cursor-2",
                        "has_next_page":false
                    }))
                } else {
                    Json(json!({
                        "items":[message("event-1","user")],
                        "end_cursor":"cursor-1",
                        "has_next_page":true
                    }))
                }
            }),
        );
        let (base, task) = mock_server(app).await;

        let result = list_messages_at(&test_client(), &base, &settings(), None)
            .await
            .expect("messages");

        task.abort();
        assert_eq!(result.items.len(), 2);
        assert_eq!(result.items[0].event_id, "event-1");
        assert_eq!(result.items[1].event_id, "event-2");
        assert_eq!(result.end_cursor.as_deref(), Some("cursor-2"));
    }

    #[tokio::test]
    async fn empty_session_requests_the_bot_id_path() {
        let app = Router::new().route(
            "/v3/organizations/org-abc/sessions/bot-abc/messages",
            get(|| async { Json(json!({"items":[],"end_cursor":null,"has_next_page":false})) }),
        );
        let (base, task) = mock_server(app).await;
        let mut config = settings();
        config.session_id.clear();

        let result = list_messages_at(&test_client(), &base, &config, None).await;

        task.abort();
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn maps_unauthorized_to_a_clear_key_error() {
        let app = Router::new().route(
            "/v3/organizations/org-abc/sessions/devin-xyz/messages",
            get(|| async { StatusCode::UNAUTHORIZED }),
        );
        let (base, task) = mock_server(app).await;

        let result = list_messages_at(&test_client(), &base, &settings(), None).await;

        task.abort();
        assert!(
            matches!(result, Err(Error::Upstream(message)) if message == "Devin rejected the API key (401). Check that it's a current personal access token or service-user key.")
        );
    }

    #[tokio::test]
    async fn maps_forbidden_to_permission_error_with_bot_id_hint() {
        let app = Router::new().route(
            "/v3/organizations/org-abc/sessions/bot-abc/messages",
            get(|| async { StatusCode::FORBIDDEN }),
        );
        let (base, task) = mock_server(app).await;
        let config = DevinSettings {
            session_id: String::new(),
            ..settings()
        };

        let result = list_messages_at(&test_client(), &base, &config, None).await;

        task.abort();
        let expected = "Devin refused access (403): the key needs ViewOrgSessions (or view access to this session) in org-abc — or paste the conversation's devin- session ID instead of the bot ID.";
        assert!(matches!(result, Err(Error::Upstream(message)) if message == expected));
    }

    #[tokio::test]
    async fn maps_forbidden_to_permission_error_without_bot_id_hint() {
        let app = Router::new().route(
            "/v3/organizations/org-abc/sessions/devin-xyz/messages",
            post(|| async { StatusCode::FORBIDDEN }),
        );
        let (base, task) = mock_server(app).await;

        let result = send_message_at(&test_client(), &base, &settings(), "hello").await;

        task.abort();
        let expected = "Devin refused access (403): the key needs ManageOrgSessions in org-abc.";
        assert!(matches!(result, Err(Error::Upstream(message)) if message == expected));
    }

    #[tokio::test]
    async fn appends_truncated_detail_or_message_without_echoing_the_api_key() {
        for (field, status, send) in [
            ("detail", StatusCode::UNAUTHORIZED, false),
            ("message", StatusCode::FORBIDDEN, true),
        ] {
            let config = settings();
            let detail = format!("Access denied for {} {}", config.api_key, "x".repeat(220));
            let mut body = json!({});
            body[field] = json!(detail);
            let path = "/v3/organizations/org-abc/sessions/devin-xyz/messages";
            let app = if send {
                Router::new().route(
                    path,
                    post(move || {
                        let body = body.clone();
                        async move { (status, Json(body)) }
                    }),
                )
            } else {
                Router::new().route(
                    path,
                    get(move || {
                        let body = body.clone();
                        async move { (status, Json(body)) }
                    }),
                )
            };
            let (base, task) = mock_server(app).await;
            let error = if send {
                send_message_at(&test_client(), &base, &config, "hello")
                    .await
                    .expect_err("forbidden response")
            } else {
                list_messages_at(&test_client(), &base, &config, None)
                    .await
                    .expect_err("unauthorized response")
            };
            task.abort();

            let base_message = if status == StatusCode::UNAUTHORIZED {
                REJECTED_KEY.to_owned()
            } else {
                "Devin refused access (403): the key needs ManageOrgSessions in org-abc."
                    .to_owned()
            };
            let safe_detail = detail
                .replace(&config.api_key, "[REDACTED]")
                .chars()
                .take(200)
                .collect::<String>();
            let message = match error {
                Error::Upstream(message) => message,
                other => panic!("unexpected error: {other:?}"),
            };
            assert_eq!(message, format!("{base_message}: {safe_detail}"));
            assert!(!message.contains(&config.api_key));
        }
    }

    #[tokio::test]
    async fn maps_missing_or_expired_conversations_to_conversation_changed() {
        for status in [StatusCode::NOT_FOUND, StatusCode::GONE] {
            let app = Router::new().route(
                "/v3/organizations/org-abc/sessions/devin-xyz/messages",
                get(move || async move { status }),
            );
            let (base, task) = mock_server(app).await;

            let result = list_messages_at(&test_client(), &base, &settings(), None).await;

            task.abort();
            assert!(matches!(result, Err(Error::ConversationChanged)));
        }
    }

    #[tokio::test]
    async fn sends_message_json_to_the_configured_session() {
        let app = Router::new().route(
            "/v3/organizations/org-abc/sessions/devin-xyz/messages",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body, json!({"message":"hello"}));
                StatusCode::OK
            }),
        );
        let (base, task) = mock_server(app).await;

        let result = send_message_at(&test_client(), &base, &settings(), "hello").await;

        task.abort();
        assert!(result.is_ok());
    }
}
