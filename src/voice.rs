use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;

use crate::{
    Error, Result,
    provider::{self, ProviderKind},
    store::Store,
};

#[cfg(test)]
use crate::store::VoiceSettings;

const MAX_AUDIO_BYTES: usize = 25 * 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

pub async fn info(store: &Store) -> Value {
    let stored = store.state.lock().await;
    let settings = &stored.voice;
    let provider = settings.provider_id.as_deref().and_then(|id| {
        stored
            .providers
            .iter()
            .find(|provider| provider.id == id && provider.enabled)
    });
    let configured = provider.is_some_and(|provider| {
        provider.kind == ProviderKind::Openai && provider.base_url.is_some()
    });
    let provider_name = provider
        .map(|provider| provider.name.as_str())
        .unwrap_or("");
    let line = if configured {
        String::new()
    } else {
        "Choose an enabled OpenAI-compatible provider in Settings > Voice.".into()
    };
    serde_json::json!({
        "supported":false,
        "configured":configured,
        "line":line,
        "stt":{
            "enabled":configured,
            "provider":provider_name,
            "where":if configured { "online" } else { "off" }
        },
        "tts":{"provider":"","where":"off"},
        "text_max":0
    })
}

pub async fn transcribe(
    client: &reqwest::Client,
    store: &Store,
    data_base64: &str,
    mime: &str,
) -> Result<Value> {
    let audio = decode_audio(data_base64, mime)?;
    let (provider, model) = configured_provider(store).await?;
    let api_key = provider::resolved_api_key(&provider);
    let base = provider
        .base_url
        .as_deref()
        .ok_or_else(|| Error::Invalid("Voice provider has no base URL.".into()))?;
    let url = provider::endpoint(base, "audio/transcriptions")?;
    let mime = mime.split(';').next().unwrap_or(mime).trim();
    let filename = audio_filename(mime)?;
    let part = reqwest::multipart::Part::bytes(audio)
        .file_name(filename)
        .mime_str(mime)
        .map_err(|_| Error::Invalid("Unsupported audio MIME type.".into()))?;
    let form = reqwest::multipart::Form::new()
        .text("model", model)
        .part("file", part);
    let mut request = client
        .post(url)
        .timeout(Duration::from_secs(90))
        .multipart(form);
    if let Some(key) = api_key.as_deref() {
        request = request.bearer_auth(key);
    }
    let host = base
        .parse::<url::Url>()
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| "voice provider".into());
    let response = request
        .send()
        .await
        .map_err(|error| provider::request_error(&error, &host))?;
    let status = response.status();
    let body = response
        .bytes()
        .await
        .map_err(|error| provider::request_error(&error, &host))?;
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(Error::Upstream(
            "Transcription provider returned an oversized response.".into(),
        ));
    }
    if !status.is_success() {
        let body = String::from_utf8_lossy(&body);
        return Err(provider::upstream_error(
            status.as_u16(),
            &body,
            api_key.as_deref(),
        ));
    }
    let result: Value = serde_json::from_slice(&body)?;
    let transcript = result
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Upstream("Transcription provider returned no transcript.".into()))?;
    Ok(serde_json::json!({
        "transcript":transcript,
        "provider":provider.name
    }))
}

async fn configured_provider(store: &Store) -> Result<(crate::store::Provider, String)> {
    let stored = store.state.lock().await;
    let settings = &stored.voice;
    let id = settings
        .provider_id
        .as_deref()
        .ok_or_else(|| Error::Invalid("Voice transcription provider is not configured.".into()))?;
    let provider = stored
        .providers
        .iter()
        .find(|provider| provider.id == id && provider.enabled)
        .filter(|provider| provider.kind == ProviderKind::Openai)
        .cloned()
        .ok_or_else(|| Error::Invalid("Voice transcription provider is unavailable.".into()))?;
    Ok((provider, settings.model.clone()))
}

fn decode_audio(data_base64: &str, mime: &str) -> Result<Vec<u8>> {
    let mime = mime.split(';').next().unwrap_or(mime).trim();
    audio_filename(mime)?;
    if data_base64.len() > MAX_AUDIO_BYTES.saturating_add(2) / 3 * 4 + 8 {
        return Err(Error::Invalid(
            "Audio recordings must be no larger than 25 MB.".into(),
        ));
    }
    let audio = STANDARD
        .decode(data_base64)
        .map_err(|_| Error::Invalid("The audio recording could not be decoded.".into()))?;
    if audio.len() > MAX_AUDIO_BYTES {
        return Err(Error::Invalid(
            "Audio recordings must be no larger than 25 MB.".into(),
        ));
    }
    Ok(audio)
}

fn audio_filename(mime: &str) -> Result<&'static str> {
    match mime {
        "audio/webm" => Ok("recording.webm"),
        "audio/wav" | "audio/x-wav" => Ok("recording.wav"),
        "audio/mp4" => Ok("recording.mp4"),
        "audio/mpeg" => Ok("recording.mp3"),
        "audio/ogg" => Ok("recording.ogg"),
        _ => Err(Error::Invalid("Unsupported audio MIME type.".into())),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{Router, body::to_bytes, http::Request, routing::post};
    use tokio::net::TcpListener;

    use super::*;
    use crate::store::Provider;

    async fn capture(request: Request<axum::body::Body>) -> axum::Json<Value> {
        let body = to_bytes(request.into_body(), MAX_RESPONSE_BYTES)
            .await
            .map(|body| String::from_utf8_lossy(&body).into_owned())
            .unwrap_or_default();
        let captured = CAPTURE.get().expect("capture").clone();
        if let Ok(mut captured) = captured.lock() {
            *captured = body;
        }
        axum::Json(serde_json::json!({"text":"hello from audio"}))
    }

    static CAPTURE: std::sync::OnceLock<Arc<Mutex<String>>> = std::sync::OnceLock::new();

    #[tokio::test]
    async fn multipart_request_contains_model_and_recording() {
        let captured = Arc::new(Mutex::new(String::new()));
        let _ = CAPTURE.set(captured.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route("/v1/audio/transcriptions", post(capture)),
            )
            .await
            .expect("server");
        });
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        {
            let mut state = store.state.lock().await;
            state.providers.push(Provider {
                id: "voice".into(),
                kind: ProviderKind::Openai,
                name: "Test Voice".into(),
                enabled: true,
                base_url: Some(format!("http://{address}/v1")),
                api_key: Some("test-secret".into()),
                models: vec!["whisper-1".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            state.voice = VoiceSettings {
                provider_id: Some("voice".into()),
                model: "whisper-1".into(),
            };
        }
        let audio = STANDARD.encode(b"audio-data");
        let result = transcribe(&reqwest::Client::new(), &store, &audio, "audio/webm")
            .await
            .expect("transcribe");
        assert_eq!(result["transcript"], "hello from audio");
        let body = captured.lock().expect("captured body").clone();
        assert!(body.contains("name=\"model\""));
        assert!(body.contains("whisper-1"));
        assert!(body.contains("name=\"file\"; filename=\"recording.webm\""));
        assert!(body.contains("audio-data"));
        server.abort();
    }

    #[test]
    fn enforces_audio_size_and_mime_before_request() {
        assert!(
            decode_audio(&STANDARD.encode(vec![0; MAX_AUDIO_BYTES + 1]), "audio/webm").is_err()
        );
        assert!(decode_audio(&STANDARD.encode(b"audio"), "text/plain").is_err());
    }

    #[tokio::test]
    async fn unconfigured_voice_returns_a_clear_error() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let error = transcribe(
            &reqwest::Client::new(),
            &store,
            &STANDARD.encode(b"audio"),
            "audio/webm",
        )
        .await
        .expect_err("unconfigured provider");
        assert_eq!(
            error.to_string(),
            "Invalid request: Voice transcription provider is not configured."
        );
    }

    #[tokio::test]
    async fn info_reports_provider_configuration_without_enabling_speech_output() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let unconfigured = info(&store).await;
        assert_eq!(unconfigured["configured"], false);
        {
            let mut state = store.state.lock().await;
            state.providers.push(Provider {
                id: "voice".into(),
                kind: ProviderKind::Openai,
                name: "Test Voice".into(),
                enabled: true,
                base_url: Some("https://voice.example/v1".into()),
                api_key: None,
                models: vec!["whisper-1".into()],
                prices: Default::default(),
                cli: None,
                pool: None,
                limits: None,
            });
            state.voice = VoiceSettings {
                provider_id: Some("voice".into()),
                model: "whisper-1".into(),
            };
        }
        let configured = info(&store).await;
        assert_eq!(configured["configured"], true);
        assert_eq!(configured["supported"], false);
        assert_eq!(configured["stt"]["provider"], "Test Voice");
    }
}
