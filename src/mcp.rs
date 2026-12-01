use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use axum::http::{HeaderName, HeaderValue, header};
use futures_util::{StreamExt, stream::BoxStream};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, ContentBlock, Tool},
    service::RunningService,
    transport::{
        child_process::TokioChildProcess,
        streamable_http_client::{
            StreamableHttpClient, StreamableHttpClientTransport,
            StreamableHttpClientTransportConfig, StreamableHttpError, StreamableHttpPostResponse,
            SseError,
        },
    },
};
use serde::Serialize;
use serde_json::Value;
use sse_stream::{Sse, SseStream};
use tokio::process::Command;
use url::Url;

use crate::{
    Error, Result,
    command_path::resolve_executable,
    store::{McpServer, McpTransport},
};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
pub const CALL_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug, Serialize)]
pub struct McpServerView {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub transport: McpTransportView,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum McpTransportView {
    Stdio {
        command: String,
        args: Vec<String>,
        env_keys: Vec<String>,
    },
    Http {
        url: String,
        header_keys: Vec<String>,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct McpToolView {
    pub name: String,
    pub description: String,
}

#[derive(Debug)]
pub struct ToolResult {
    pub ok: bool,
    pub output: String,
}

pub struct Connection(RunningService<RoleClient, ()>);

#[derive(Clone)]
pub struct McpHttpClient {
    client: reqwest::Client,
}

impl McpServer {
    pub fn view(&self) -> McpServerView {
        let transport = match &self.transport {
            McpTransport::Stdio { command, args, env } => McpTransportView::Stdio {
                command: command.clone(),
                args: args.clone(),
                env_keys: env.keys().cloned().collect(),
            },
            McpTransport::Http { url, headers } => McpTransportView::Http {
                url: url.clone(),
                header_keys: headers.keys().cloned().collect(),
            },
        };
        McpServerView {
            id: self.id.clone(),
            name: self.name.clone(),
            enabled: self.enabled,
            transport,
        }
    }
}

pub fn validate_server(server: &mut McpServer) -> Result<()> {
    let name = server.name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("MCP server name is required.".into()));
    }
    server.name = name.to_owned();
    match &mut server.transport {
        McpTransport::Stdio { command, .. } => {
            let trimmed = command.trim();
            if trimmed.is_empty() {
                return Err(Error::Invalid("MCP command is required.".into()));
            }
            *command = trimmed.to_owned();
        }
        McpTransport::Http { url, .. } => {
            let value = url.trim();
            let parsed =
                Url::parse(value).map_err(|_| Error::Invalid("Invalid MCP server URL.".into()))?;
            if !matches!(parsed.scheme(), "http" | "https")
                || parsed.host_str().is_none()
                || !parsed.username().is_empty()
                || parsed.password().is_some()
            {
                return Err(Error::Invalid("Invalid MCP server URL.".into()));
            }
            *url = parsed.to_string();
        }
    }
    Ok(())
}

pub fn redact_error(server: &McpServer, error: &str) -> String {
    let mut redacted = error.to_owned();
    let secrets = match &server.transport {
        McpTransport::Stdio { env, .. } => env.values().collect::<Vec<_>>(),
        McpTransport::Http { headers, .. } => headers.values().collect::<Vec<_>>(),
    };
    for secret in secrets.into_iter().filter(|secret| !secret.is_empty()) {
        redacted = redacted.replace(secret, "[redacted]");
    }
    redacted
}

pub fn tool_alias(server_id: &str, tool_name: &str) -> String {
    format!("mcp__{server_id}__{tool_name}")
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
        .take(64)
        .collect()
}

pub fn unique_tool_alias(server_id: &str, tool_name: &str, used: &HashSet<String>) -> String {
    let base = tool_alias(server_id, tool_name);
    if !used.contains(&base) {
        return base;
    }
    let mut suffix_index = 2_usize;
    loop {
        let suffix = format!("_{suffix_index}");
        let prefix = base.chars().take(64 - suffix.len()).collect::<String>();
        let alias = format!("{prefix}{suffix}");
        if !used.contains(&alias) {
            return alias;
        }
        suffix_index += 1;
    }
}

pub async fn connect(server: &McpServer) -> Result<Connection> {
    let connection = match &server.transport {
        McpTransport::Stdio { command, args, env } => {
            let executable = resolve_executable(command).unwrap_or_else(|| PathBuf::from(command));
            let mut process = Command::new(executable);
            process.args(args).envs(env).kill_on_drop(true);
            #[cfg(windows)]
            {
                let additional_path = env
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
                    .map(|(_, path)| std::ffi::OsStr::new(path));
                process.env(
                    "PATH",
                    crate::command_path::child_search_path(additional_path),
                );
            }
            let transport = TokioChildProcess::new(process)
                .map_err(|error| Error::Upstream(redact_error(server, &error.to_string())))?;
            let service = tokio::time::timeout(CONNECT_TIMEOUT, ().serve(transport))
                .await
                .map_err(|_| Error::Upstream("MCP server connection timed out.".into()))?
                .map_err(|error| Error::Upstream(redact_error(server, &error.to_string())))?;
            Connection(service)
        }
        McpTransport::Http { url, headers } => {
            let client = reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .read_timeout(CALL_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            let headers = http_headers(server, headers)?;
            let config = StreamableHttpClientTransportConfig::with_uri(url.clone())
                .custom_headers(headers);
            let transport =
                StreamableHttpClientTransport::with_client(McpHttpClient { client }, config);
            let service = tokio::time::timeout(CONNECT_TIMEOUT, ().serve(transport))
                .await
                .map_err(|_| Error::Upstream("MCP server connection timed out.".into()))?
                .map_err(|error| Error::Upstream(redact_error(server, &error.to_string())))?;
            Connection(service)
        }
    };
    Ok(connection)
}

pub async fn list_tools(connection: &Connection) -> Result<Vec<Tool>> {
    tokio::time::timeout(CALL_TIMEOUT, connection.0.peer().list_all_tools())
        .await
        .map_err(|_| Error::Upstream("MCP tool listing timed out.".into()))?
        .map_err(|error| Error::Upstream(error.to_string()))
}

pub async fn call_tool(
    connection: &Connection,
    name: &str,
    arguments: &Value,
) -> Result<ToolResult> {
    let arguments = arguments
        .as_object()
        .cloned()
        .ok_or_else(|| Error::Invalid("MCP tool arguments must be an object.".into()))?;
    let params = CallToolRequestParams::new(name.to_owned()).with_arguments(arguments);
    let result = tokio::time::timeout(CALL_TIMEOUT, connection.0.peer().call_tool(params))
        .await
        .map_err(|_| Error::Upstream("MCP tool call timed out.".into()))?
        .map_err(|error| Error::Upstream(error.to_string()))?;
    let output = format_tool_output(&result.content, result.structured_content.as_ref());
    Ok(ToolResult {
        ok: result.is_error != Some(true),
        output,
    })
}

fn format_tool_output(content: &[ContentBlock], structured_content: Option<&Value>) -> String {
    let mut output = Vec::new();
    if let Some(structured_content) = structured_content {
        let structured_json = match serde_json::to_string_pretty(structured_content) {
            Ok(json) => json,
            Err(_) => structured_content.to_string(),
        };
        output.push(structured_json);
    }
    output.extend(
        content
            .iter()
            .map(|block| match block {
                ContentBlock::Text(text) => text.text.clone(),
                ContentBlock::Image(image) => format!("[image: {} omitted]", image.mime_type),
                ContentBlock::Audio(audio) => format!("[audio: {} omitted]", audio.mime_type),
                ContentBlock::Resource(resource) => {
                    let text = resource.get_text();
                    if text.is_empty() {
                        "[resource omitted]".to_owned()
                    } else {
                        text
                    }
                }
                ContentBlock::ResourceLink(_) => "[resource link omitted]".to_owned(),
                _ => "[content omitted]".to_owned(),
            })
            .filter(|text| !text.is_empty()),
    );
    if output.is_empty() {
        "[non-text content omitted]".to_owned()
    } else {
        output.join("\n")
    }
}

pub async fn connect_and_list(server: &McpServer) -> Result<Vec<McpToolView>> {
    let connection = connect(server).await?;
    let tools = list_tools(&connection)
        .await
        .map_err(|error| Error::Upstream(redact_error(server, &error.to_string())))?;
    Ok(tools
        .into_iter()
        .map(|tool| McpToolView {
            name: tool.name.to_string(),
            description: tool.description.map_or_else(String::new, |text| text.to_string()),
        })
        .collect())
}

fn http_headers(
    server: &McpServer,
    headers: &BTreeMap<String, String>,
) -> Result<HashMap<HeaderName, HeaderValue>> {
    headers
        .iter()
        .map(|(name, value)| {
            let name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| Error::Invalid("Invalid MCP header name.".into()))?;
            let value = HeaderValue::from_str(value)
                .map_err(|_| Error::Invalid("Invalid MCP header value.".into()))?;
            let reserved = matches!(
                name.as_str(),
                "accept"
                    | "content-type"
                    | "mcp-protocol-version"
                    | "mcp-session-id"
            );
            if reserved {
                return Err(Error::Invalid(format!(
                    "MCP header {} is reserved.",
                    name.as_str()
                )));
            }
            Ok((name, value))
        })
        .collect::<Result<HashMap<_, _>>>()
        .map_err(|error| Error::Upstream(redact_error(server, &error.to_string())))
}

fn apply_headers(
    mut request: reqwest::RequestBuilder,
    headers: HashMap<HeaderName, HeaderValue>,
) -> reqwest::RequestBuilder {
    for (name, value) in headers {
        request = request.header(name, value);
    }
    request
}

impl StreamableHttpClient for McpHttpClient {
    type Error = reqwest::Error;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: rmcp::model::ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> std::result::Result<StreamableHttpPostResponse, StreamableHttpError<Self::Error>> {
        let mut request = self
            .client
            .post(uri.as_ref())
            .header(header::ACCEPT, "application/json, text/event-stream")
            .json(&message);
        if let Some(session_id) = session_id {
            request = request.header("mcp-session-id", session_id.as_ref());
        }
        if let Some(token) = auth_header {
            request = request.bearer_auth(token);
        }
        let response = apply_headers(request, custom_headers)
            .send()
            .await
            .map_err(StreamableHttpError::Client)?;
        let status = response.status();
        let session_id = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        if status == reqwest::StatusCode::ACCEPTED
            || status == reqwest::StatusCode::NO_CONTENT
        {
            return Ok(StreamableHttpPostResponse::Accepted);
        }
        if !status.is_success() {
            return Err(StreamableHttpError::HttpStatus(
                rmcp::transport::streamable_http_client::HttpStatusError::new(
                    status.as_u16(),
                    None,
                ),
            ));
        }
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if content_type.starts_with("application/json") {
            let body = response
                .bytes()
                .await
                .map_err(StreamableHttpError::Client)?;
            let message = serde_json::from_slice(&body)?;
            return Ok(StreamableHttpPostResponse::Json(message, session_id));
        }
        if content_type.starts_with("text/event-stream") {
            let stream = SseStream::from_bytes_stream(response.bytes_stream()).boxed();
            return Ok(StreamableHttpPostResponse::Sse(stream, session_id));
        }
        Err(StreamableHttpError::UnexpectedContentType(Some(
            content_type,
        )))
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session_id: Arc<str>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> std::result::Result<(), StreamableHttpError<Self::Error>> {
        let mut request = self
            .client
            .delete(uri.as_ref())
            .header("mcp-session-id", session_id.as_ref());
        if let Some(token) = auth_header {
            request = request.bearer_auth(token);
        }
        let response = apply_headers(request, custom_headers)
            .send()
            .await
            .map_err(StreamableHttpError::Client)?;
        if response.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED {
            return Ok(());
        }
        response
            .error_for_status()
            .map_err(StreamableHttpError::Client)?;
        Ok(())
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> std::result::Result<
        BoxStream<'static, std::result::Result<Sse, SseError>>,
        StreamableHttpError<Self::Error>,
    > {
        let mut request = self
            .client
            .get(uri.as_ref())
            .header(header::ACCEPT, "text/event-stream");
        if let Some(session_id) = session_id {
            request = request.header("mcp-session-id", session_id.as_ref());
        }
        if let Some(last_event_id) = last_event_id {
            request = request.header("last-event-id", last_event_id);
        }
        if let Some(token) = auth_header {
            request = request.bearer_auth(token);
        }
        let response = apply_headers(request, custom_headers)
            .send()
            .await
            .map_err(StreamableHttpError::Client)?;
        if response.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED {
            return Err(StreamableHttpError::ServerDoesNotSupportSse);
        }
        let response = response
            .error_for_status()
            .map_err(StreamableHttpError::Client)?;
        let stream = SseStream::from_bytes_stream(response.bytes_stream()).boxed();
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_views_expose_secret_keys_not_values() {
        let server = McpServer {
            id: "mcp-id".into(),
            name: "Local".into(),
            enabled: true,
            transport: McpTransport::Stdio {
                command: "node".into(),
                args: Vec::new(),
                env: BTreeMap::from([("TOKEN".into(), "secret".into())]),
            },
        };
        let view = serde_json::to_value(server.view()).expect("serialize view");
        assert_eq!(view["transport"]["env_keys"][0], "TOKEN");
        assert!(view.get("env").is_none());
        assert!(!view.to_string().contains("secret"));
    }

    #[test]
    fn validates_mcp_server_fields_and_http_credentials() {
        let mut server = McpServer {
            id: "mcp-id".into(),
            name: "  ".into(),
            enabled: true,
            transport: McpTransport::Stdio {
                command: "node".into(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
        };
        assert!(validate_server(&mut server).is_err());
        server.name = "Local".into();
        server.transport = McpTransport::Http {
            url: "https://user:pass@example.test/mcp".into(),
            headers: BTreeMap::new(),
        };
        assert!(validate_server(&mut server).is_err());
    }

    #[test]
    fn redacts_environment_and_header_values_from_errors() {
        let server = McpServer {
            id: "mcp-id".into(),
            name: "Local".into(),
            enabled: true,
            transport: McpTransport::Http {
                url: "https://example.test/mcp".into(),
                headers: BTreeMap::from([("Authorization".into(), "secret".into())]),
            },
        };
        assert_eq!(
            redact_error(&server, "request failed: secret"),
            "request failed: [redacted]"
        );
    }

    #[test]
    fn sanitizes_mcp_tool_names() {
        assert_eq!(
            tool_alias("work space", "read file"),
            "mcp__workspace__readfile"
        );
        assert!(tool_alias(&"x".repeat(100), &"y".repeat(100)).len() <= 64);
    }

    #[test]
    fn colliding_tool_aliases_get_unique_short_suffixes() {
        let server = "server";
        let first_tool = "x".repeat(100);
        let second_tool = format!("{first_tool}y");
        let first = tool_alias(server, &first_tool);
        let used = HashSet::from([first.clone()]);
        let second = unique_tool_alias(server, &second_tool, &used);

        assert_eq!(first.len(), 64);
        assert_eq!(second.len(), 64);
        assert!(second.ends_with("_2"));
        assert_ne!(first, second);
    }

    #[test]
    fn non_text_tool_content_has_visible_placeholders() {
        assert_eq!(
            format_tool_output(&[ContentBlock::image("base64", "image/png")], None),
            "[image: image/png omitted]"
        );
        assert_eq!(
            format_tool_output(&[ContentBlock::audio("base64", "audio/wav")], None),
            "[audio: audio/wav omitted]"
        );
        assert_eq!(
            format_tool_output(&[], None),
            "[non-text content omitted]"
        );
    }

    #[test]
    fn structured_content_is_included_with_non_text_placeholders() {
        let structured_content = serde_json::json!({"ok": true});
        assert_eq!(
            format_tool_output(
                &[ContentBlock::image("base64", "image/png")],
                Some(&structured_content)
            ),
            "{\n  \"ok\": true\n}\n[image: image/png omitted]"
        );
    }
}
