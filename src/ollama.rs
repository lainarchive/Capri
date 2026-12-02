use std::{collections::BTreeMap, time::Duration};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    Error, Result,
    provider::ProviderKind,
    store::{ModelPrice, Provider, State, Store},
};

const TAGS_URL: &str = "http://127.0.0.1:11434/api/tags";
const PULL_URL: &str = "http://127.0.0.1:11434/api/pull";
const OLLAMA_ID: &str = "ollama";
const OLLAMA_BASE_URL: &str = "http://localhost:11434/v1/";
const TAGS_TIMEOUT: Duration = Duration::from_millis(1500);
const PULL_TIMEOUT: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Deserialize, Serialize)]
pub struct Status {
    pub running: bool,
    pub models: Vec<String>,
}

#[derive(Deserialize)]
struct Tags {
    models: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
}

async fn status(client: &Client) -> Status {
    status_at(client, TAGS_URL).await
}

pub async fn local_status() -> Status {
    match local_client(TAGS_TIMEOUT, TAGS_TIMEOUT) {
        Ok(client) => status(&client).await,
        Err(_) => Status {
            running: false,
            models: Vec::new(),
        },
    }
}

async fn status_at(client: &Client, url: &str) -> Status {
    match fetch_tags_at(client, url).await {
        Ok(models) => Status {
            running: true,
            models,
        },
        Err(_) => Status {
            running: false,
            models: Vec::new(),
        },
    }
}

pub async fn connect(store: &Store) -> Result<Provider> {
    let client = local_client(TAGS_TIMEOUT, TAGS_TIMEOUT)?;
    let models = fetch_tags_at(&client, TAGS_URL).await?;
    let mut stored = store.state.lock().await;
    let provider = upsert_provider(&mut stored, models);
    store.save(&stored).await?;
    Ok(provider)
}

pub async fn pull(store: &Store, model: &str) -> Result<Status> {
    validate_model_name(model)?;
    let pull_client = local_client(Duration::from_secs(5), PULL_TIMEOUT)?;
    pull_at(&pull_client, PULL_URL, model).await?;
    let models = fetch_tags_at(&pull_client, TAGS_URL).await?;
    let mut stored = store.state.lock().await;
    upsert_provider(&mut stored, models.clone());
    store.save(&stored).await?;
    Ok(Status {
        running: true,
        models,
    })
}

fn local_client(connect_timeout: Duration, timeout: Duration) -> Result<Client> {
    Ok(Client::builder()
        .no_proxy()
        .connect_timeout(connect_timeout)
        .timeout(timeout)
        .build()?)
}

async fn fetch_tags_at(client: &Client, url: &str) -> Result<Vec<String>> {
    let response = client.get(url).timeout(TAGS_TIMEOUT).send().await?;
    if !response.status().is_success() {
        return Err(Error::Upstream(format!(
            "Ollama returned HTTP {}.",
            response.status()
        )));
    }
    parse_tags(&response.text().await?)
}

// shortcut: no pull progress, stream /api/pull when the UI needs a progress bar
async fn pull_at(client: &Client, url: &str, model: &str) -> Result<()> {
    let response = client
        .post(url)
        .timeout(PULL_TIMEOUT)
        .json(&json!({"model": model, "stream": false}))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(Error::Upstream(format!(
            "Ollama returned HTTP {} while pulling the model.",
            response.status()
        )));
    }
    Ok(())
}

fn parse_tags(body: &str) -> Result<Vec<String>> {
    let tags: Tags = serde_json::from_str(body)?;
    Ok(tags.models.into_iter().map(|tag| tag.name).collect())
}

fn validate_model_name(model: &str) -> Result<()> {
    let length = model.chars().count();
    if length == 0
        || length > 200
        || model
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(Error::Invalid(
            "Model name must be 1–200 characters without whitespace or control characters.".into(),
        ));
    }
    Ok(())
}

fn upsert_provider(stored: &mut State, models: Vec<String>) -> Provider {
    upsert_openai_provider(
        stored,
        OLLAMA_ID,
        "Ollama",
        OLLAMA_BASE_URL,
        models,
    )
}

pub(crate) fn upsert_openai_provider(
    stored: &mut State,
    id: &str,
    name: &str,
    base_url: &str,
    models: Vec<String>,
) -> Provider {
    let mut provider = stored
        .providers
        .iter()
        .find(|provider| provider.id == id)
        .cloned()
        .unwrap_or(Provider {
            id: id.into(),
            kind: ProviderKind::Openai,
            name: name.into(),
            enabled: true,
            base_url: Some(base_url.into()),
            api_key: None,
            models: Vec::new(),
            prices: BTreeMap::new(),
            cli: None,
            pool: None,
            limits: None,
        });
    let prices: BTreeMap<String, ModelPrice> = models
        .iter()
        .map(|model| {
            (
                model.clone(),
                ModelPrice {
                    input_per_mtok: 0.0,
                    output_per_mtok: 0.0,
                },
            )
        })
        .collect();
    provider.kind = ProviderKind::Openai;
    provider.name = name.into();
    provider.base_url = Some(base_url.into());
    provider.api_key = None;
    provider.models = models;
    provider.prices = prices.clone();
    provider.cli = None;
    stored.providers.retain(|candidate| candidate.id != id);
    stored.providers.push(provider.clone());
    stored.model_prices.insert(id.into(), prices);
    provider
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::{
        Json, Router,
        routing::{get, post},
    };
    use serde_json::{Value, json};
    use tokio::sync::Mutex;

    use super::*;

    fn test_client() -> Client {
        Client::builder().no_proxy().build().expect("mock client")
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

    #[test]
    fn parses_model_names_from_tags() {
        assert_eq!(
            parse_tags(r#"{"models":[{"name":"llama3.2:latest"},{"name":"qwen3"}]}"#)
                .expect("tags"),
            vec!["llama3.2:latest".to_owned(), "qwen3".to_owned()]
        );
    }

    #[test]
    fn upsert_updates_the_ollama_provider_and_zero_prices() {
        let mut stored = State::default();
        upsert_provider(&mut stored, vec!["llama3.2".into()]);
        stored.providers[0].api_key = Some("must be cleared".into());
        let provider = upsert_provider(&mut stored, vec!["qwen3".into()]);

        assert_eq!(stored.providers.len(), 1);
        assert_eq!(provider.id, OLLAMA_ID);
        assert_eq!(provider.kind, ProviderKind::Openai);
        assert_eq!(provider.name, "Ollama");
        assert_eq!(provider.base_url.as_deref(), Some(OLLAMA_BASE_URL));
        assert!(provider.api_key.is_none());
        assert_eq!(provider.models, vec!["qwen3".to_owned()]);
        assert_eq!(
            provider.prices["qwen3"],
            ModelPrice {
                input_per_mtok: 0.0,
                output_per_mtok: 0.0,
            }
        );
        assert_eq!(stored.model_prices["ollama"], provider.prices);
    }

    #[test]
    fn rejects_invalid_pull_model_names() {
        for model in ["", "llama 3", "line\nbreak", "\u{0007}"] {
            assert!(validate_model_name(model).is_err(), "{model:?}");
        }
        assert!(validate_model_name(&"x".repeat(201)).is_err());
        assert!(validate_model_name("llama3.2:latest").is_ok());
    }

    #[tokio::test]
    async fn fetches_tags_from_ollama() {
        let app = Router::new().route(
            "/api/tags",
            get(|| async { Json(json!({"models":[{"name":"llama3.2"}]})) }),
        );
        let (base, server) = mock_server(app).await;
        let models = fetch_tags_at(&test_client(), &format!("{base}/api/tags"))
            .await
            .expect("tags response");

        assert_eq!(models, vec!["llama3.2".to_owned()]);
        server.abort();
    }

    #[tokio::test]
    async fn reports_stopped_when_tags_cannot_be_reached() {
        let status = status_at(&test_client(), "http://127.0.0.1:0/api/tags").await;
        assert!(!status.running);
        assert!(status.models.is_empty());
    }

    #[tokio::test]
    async fn pulls_without_streaming_progress() {
        let request = Arc::new(Mutex::new(None::<Value>));
        let app = Router::new().route(
            "/api/pull",
            post({
                let request = Arc::clone(&request);
                move |Json(body): Json<Value>| {
                    let request = Arc::clone(&request);
                    async move {
                        *request.lock().await = Some(body);
                        Json(json!({"status":"success"}))
                    }
                }
            }),
        );
        let (base, server) = mock_server(app).await;
        pull_at(&test_client(), &format!("{base}/api/pull"), "llama3.2")
            .await
            .expect("pull response");

        assert_eq!(
            *request.lock().await,
            Some(json!({"model":"llama3.2","stream":false}))
        );
        server.abort();
    }
}
