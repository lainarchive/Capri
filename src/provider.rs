use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{io::AsyncReadExt, process::Command};
use url::Url;

use crate::store::{Effort, Image, ModelPrice, Provider, Usage};
use crate::{Error, Result, command_path::resolve_executable};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(windows)]
const CLI_PROMPT_MAX_BYTES: usize = 24_000;
#[cfg(not(windows))]
const CLI_PROMPT_MAX_BYTES: usize = 100_000;
const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Clone, Debug, Serialize)]
pub struct ProviderView {
    pub id: String,
    pub kind: ProviderKind,
    pub name: String,
    pub enabled: bool,
    pub base_url: Option<String>,
    pub has_key: bool,
    pub models: Vec<String>,
    pub prices: BTreeMap<String, ModelPrice>,
    pub cli: Option<String>,
    pub pool: Option<String>,
    pub limits: Option<crate::store::ProviderLimits>,
    pub available: bool,
}

impl ProviderView {
    pub fn from_provider(provider: &Provider, available: bool) -> Self {
        Self {
            id: provider.id.clone(),
            kind: provider.kind,
            name: provider.name.clone(),
            enabled: provider.enabled,
            base_url: provider.base_url.clone(),
            has_key: provider.api_key.is_some(),
            models: provider.models.clone(),
            prices: provider.prices.clone(),
            cli: provider.cli.clone(),
            pool: provider.pool.clone(),
            limits: provider.limits.clone(),
            available,
        }
    }
}

pub(crate) fn resolved_api_key(provider: &Provider) -> Option<String> {
    resolve_api_key_value(provider.api_key.as_deref(), |name| std::env::var(name).ok())
}

fn resolve_api_key_value(
    configured: Option<&str>,
    get_env: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let configured = configured?;
    if let Some(name) = configured.strip_prefix("env:") {
        if name.is_empty()
            || !name
                .bytes()
                .enumerate()
                .all(|(index, byte)| {
                    byte == b'_' || byte.is_ascii_uppercase() || (index > 0 && byte.is_ascii_digit())
                })
        {
            return None;
        }
        get_env(name).filter(|value| !value.is_empty())
    } else {
        Some(configured.to_owned())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Openai,
    Anthropic,
    Cli,
}

#[derive(Clone, Copy)]
struct CliPreset {
    id: &'static str,
    name: &'static str,
    executable: &'static str,
    arguments: &'static [&'static str],
}

const CLI_PRESETS: &[CliPreset] = &[
    CliPreset {
        id: "claude",
        name: "Claude Code",
        executable: "claude",
        arguments: &["-p"],
    },
    CliPreset {
        id: "gemini",
        name: "Gemini CLI",
        executable: "gemini",
        arguments: &["-p"],
    },
    CliPreset {
        id: "opencode",
        name: "OpenCode",
        executable: "opencode",
        arguments: &["run"],
    },
    CliPreset {
        id: "codex",
        name: "Codex",
        executable: "codex",
        arguments: &["exec"],
    },
    CliPreset {
        id: "droid",
        name: "Droid",
        executable: "droid",
        arguments: &["exec"],
    },
    CliPreset {
        id: "devin",
        name: "Devin",
        executable: "devin",
        arguments: &["-p"],
    },
];

#[derive(Clone, Debug, Serialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    pub images: Vec<Image>,
}

#[derive(Clone, Debug)]
pub struct ProviderTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Clone, Debug)]
pub struct ProviderStep {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_extras: BTreeMap<String, Value>,
    pub anthropic_content: Option<Vec<Value>>,
    pub usage: Option<Usage>,
}

impl ToolCall {
    pub fn to_openai_value(&self, extra_content: Option<&Value>) -> Value {
        let mut value = serde_json::json!({
            "id": self.id,
            "type": "function",
            "function": {
                "name": self.name,
                "arguments": self.arguments.to_string(),
            },
        });
        if let Some(extra_content) = extra_content {
            value["extra_content"] = extra_content.clone();
        }
        value
    }
}

pub struct AgentStepOptions {
    pub effort: Option<Effort>,
    pub include_options: bool,
}

pub fn endpoint(base: &str, suffix: &str) -> Result<String> {
    let mut url =
        Url::parse(base).map_err(|_| Error::Invalid("Invalid provider base URL.".into()))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::Invalid("Invalid provider base URL.".into()));
    }

    let mut path = url.path().trim_end_matches('/').to_owned();
    path.push('/');
    path.push_str(suffix.trim_start_matches('/'));
    url.set_path(&path);
    Ok(url.to_string())
}

pub fn cli_providers() -> Vec<(Provider, bool)> {
    CLI_PRESETS
        .iter()
        .map(|preset| {
            let available = executable_on_path(preset.executable);
            (
                Provider {
                    id: format!("cli:{}", preset.id),
                    kind: ProviderKind::Cli,
                    name: preset.name.into(),
                    enabled: true,
                    base_url: None,
                    api_key: None,
                    models: vec!["default".into()],
                    prices: Default::default(),
                    cli: Some(preset.id.into()),
                    pool: None,
                    limits: None,
                },
                available,
            )
        })
        .collect()
}

pub fn cli_provider(id: &str) -> Option<(Provider, bool)> {
    cli_providers()
        .into_iter()
        .find(|(provider, _)| provider.id == id)
}

pub fn view(provider: &Provider) -> ProviderView {
    let available = if provider.kind == ProviderKind::Cli {
        provider
            .cli
            .as_deref()
            .and_then(preset_by_id)
            .is_some_and(|preset| executable_on_path(preset.executable))
    } else {
        true
    };
    ProviderView::from_provider(provider, available)
}

pub async fn fetch_models(client: &reqwest::Client, provider: &Provider) -> Result<Vec<String>> {
    fetch_models_with_context(client, provider)
        .await
        .map(|(models, _, _)| models)
}

pub async fn fetch_models_with_context(
    client: &reqwest::Client,
    provider: &Provider,
) -> Result<(Vec<String>, BTreeMap<String, u64>, BTreeMap<String, ModelPrice>)> {
    let api_key = resolved_api_key(provider);
    let base = provider
        .base_url
        .as_deref()
        .ok_or_else(|| Error::Invalid("Provider base URL is required.".into()))?;
    let path = match provider.kind {
        ProviderKind::Openai => "models",
        ProviderKind::Anthropic => "v1/models",
        ProviderKind::Cli => return Ok((vec!["default".into()], BTreeMap::new(), BTreeMap::new())),
    };
    let url = endpoint(base, path)?;
    let mut request = client.get(url);
    if let Some(key) = api_key.as_deref() {
        request = match provider.kind {
            ProviderKind::Openai => request.bearer_auth(key),
            ProviderKind::Anthropic => request.header("x-api-key", key),
            ProviderKind::Cli => request,
        };
    }
    if provider.kind == ProviderKind::Anthropic {
        request = request.header("anthropic-version", ANTHROPIC_VERSION);
    }

    let host = provider_host(base);
    let response = request
        .send()
        .await
        .map_err(|error| request_error(&error, &host))?;
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|error| request_error(&error, &host))?;
    if !status.is_success() {
        return Err(upstream_error(
            status.as_u16(),
            &body,
            api_key.as_deref(),
        ));
    }

    let value: Value = serde_json::from_str(&body)?;
    let data = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::Upstream("Provider returned an invalid models response.".into()))?;
    let mut models = Vec::new();
    let mut context_lengths = std::collections::BTreeMap::new();
    let mut prices = BTreeMap::new();
    for model in data {
        let Some(id) = model.get("id").and_then(Value::as_str) else {
            continue;
        };
        models.push(id.to_owned());
        if let Some(price) = parse_model_price(model) {
            prices.insert(id.to_owned(), price);
        }
        if let Some(length) = model
            .get("context_length")
            .and_then(Value::as_u64)
            .or_else(|| {
                model
                    .pointer("/top_provider/context_length")
                    .and_then(Value::as_u64)
            })
        {
            context_lengths.insert(id.to_owned(), length);
        }
    }
    Ok((models, context_lengths, prices))
}

pub fn parse_model_price(model: &Value) -> Option<ModelPrice> {
    let parse = |path: &str| {
        model.pointer(path).and_then(Value::as_str)?.parse::<f64>().ok()
            .filter(|price| price.is_finite() && *price >= 0.0)
            .map(|price| price * 1_000_000.0)
    };
    Some(ModelPrice {
        input_per_mtok: parse("/pricing/prompt")?,
        output_per_mtok: parse("/pricing/completion")?,
    })
}

pub fn model_price(
    provider: &Provider,
    model: &str,
    fetched: Option<&BTreeMap<String, ModelPrice>>,
) -> Option<ModelPrice> {
    provider
        .prices
        .get(model)
        .copied()
        .or_else(|| fetched.and_then(|prices| prices.get(model).copied()))
}

pub async fn stream_chat(
    client: &reqwest::Client,
    provider: &Provider,
    model: &str,
    messages: &[ChatMessage],
    cwd: Option<&Path>,
    on_delta: impl FnMut(String),
) -> Result<String> {
    stream_chat_with_port(client, provider, model, messages, cwd, None, on_delta).await
}

pub async fn stream_chat_with_port(
    client: &reqwest::Client,
    provider: &Provider,
    model: &str,
    messages: &[ChatMessage],
    cwd: Option<&Path>,
    port: Option<u16>,
    on_delta: impl FnMut(String),
) -> Result<String> {
    match provider.kind {
        ProviderKind::Openai | ProviderKind::Anthropic => {
            stream_http_chat(client, provider, model, messages, on_delta).await
        }
        ProviderKind::Cli => stream_cli_chat(provider, messages, cwd, port, on_delta).await,
    }
}

pub async fn stream_agent_step(
    client: &reqwest::Client,
    provider: &Provider,
    model: &str,
    messages: &[Value],
    tools: &[ProviderTool],
    options: AgentStepOptions,
    mut on_delta: impl FnMut(String),
) -> Result<ProviderStep> {
    let AgentStepOptions {
        effort,
        include_options,
    } = options;
    let api_key = resolved_api_key(provider);
    let base = provider
        .base_url
        .as_deref()
        .ok_or_else(|| Error::Invalid("Provider base URL is required.".into()))?;
    let host = provider_host(base);
    let openai_tools: Vec<_> = tools
        .iter()
        .map(|tool| {
            serde_json::json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.input_schema,
                }
            })
        })
        .collect();
    let anthropic_tools: Vec<_> = tools
        .iter()
        .map(|tool| {
            serde_json::json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.input_schema,
            })
        })
        .collect();
    let (url, mut body) = match provider.kind {
        ProviderKind::Openai => (
            endpoint(base, "chat/completions")?,
            serde_json::json!({
                "model": model,
                "messages": messages,
                "stream": true,
                "tools": openai_tools,
            }),
        ),
        ProviderKind::Anthropic => {
            let system = messages
                .iter()
                .filter(|message| message.get("role").and_then(Value::as_str) == Some("system"))
                .filter_map(|message| message.get("content").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            let messages: Vec<_> = messages
                .iter()
                .filter(|message| message.get("role").and_then(Value::as_str) != Some("system"))
                .cloned()
                .collect();
            let mut body = serde_json::json!({
                "model": model,
                "max_tokens": 8192,
                "messages": messages,
                "stream": true,
                "tools": anthropic_tools,
            });
            if !system.is_empty() {
                body["system"] = Value::String(system);
            }
            (endpoint(base, "v1/messages")?, body)
        }
        ProviderKind::Cli => return Err(Error::Invalid("Invalid HTTP provider.".into())),
    };
    if tools.is_empty()
        && let Some(body) = body.as_object_mut()
    {
        let _ = body.remove("tools");
    }
    if include_options {
        match provider.kind {
            ProviderKind::Openai => {
                body["stream_options"] = serde_json::json!({"include_usage":true});
                if let Some(effort) = effort {
                    body["reasoning_effort"] = serde_json::json!(effort_name(effort));
                }
            }
            ProviderKind::Anthropic => {
                if let Some(effort) = effort {
                    let budget = effort_budget(effort);
                    body["thinking"] = serde_json::json!({
                        "type":"enabled",
                        "budget_tokens":budget,
                    });
                    body["max_tokens"] = serde_json::json!(budget + 8192);
                }
            }
            ProviderKind::Cli => {}
        }
    }
    let mut request = client.post(url).json(&body);
    if let Some(key) = api_key.as_deref() {
        request = match provider.kind {
            ProviderKind::Openai => request.bearer_auth(key),
            ProviderKind::Anthropic => request.header("x-api-key", key),
            ProviderKind::Cli => request,
        };
    }
    if provider.kind == ProviderKind::Anthropic {
        request = request.header("anthropic-version", ANTHROPIC_VERSION);
    }
    let response = request
        .send()
        .await
        .map_err(|error| request_error(&error, &host))?;
    let status = response.status();
    if !status.is_success() {
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = response
            .text()
            .await
            .map_err(|error| request_error(&error, &host))?;
        return Err(provider_status_error(
            status.as_u16(),
            &body,
            api_key.as_deref(),
            retry_after,
        ));
    }

    let mut stream = response.bytes_stream();
    let mut parser = SseParser::default();
    let mut redactor = SecretRedactor::new(api_key.as_deref());
    let mut assembler = ToolCallAssembler::default();
    let mut anthropic_assembler = AnthropicContentAssembler::default();
    let mut usage = UsageAccumulator::default();
    let mut response_shapes = BTreeSet::new();
    let mut output = String::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| request_error(&error, &host))?;
        for data in parser.push(&chunk) {
            if provider.kind == ProviderKind::Openai
                && let Some(shape) = openai_response_shape(&data)
            {
                response_shapes.insert(shape);
            }
            if provider.kind == ProviderKind::Anthropic {
                anthropic_assembler.push(&data)?;
            } else {
                assembler.push(provider.kind, &data)?;
            }
            usage.push(provider.kind, &data);
            if let Some(text) = parse_delta(provider.kind, &data, api_key.as_deref())? {
                let text = redactor.push(&text);
                if !text.is_empty() {
                    output.push_str(&text);
                    on_delta(text);
                }
            }
        }
    }
    for data in parser.finish() {
        if provider.kind == ProviderKind::Openai
            && let Some(shape) = openai_response_shape(&data)
        {
            response_shapes.insert(shape);
        }
        if provider.kind == ProviderKind::Anthropic {
            anthropic_assembler.push(&data)?;
        } else {
            assembler.push(provider.kind, &data)?;
        }
        usage.push(provider.kind, &data);
        if let Some(text) = parse_delta(provider.kind, &data, api_key.as_deref())? {
            let text = redactor.push(&text);
            if !text.is_empty() {
                output.push_str(&text);
                on_delta(text);
            }
        }
    }
    let remaining = redactor.finish();
    output.push_str(&remaining);
    if !remaining.is_empty() {
        on_delta(remaining);
    }
    let tool_call_extras = if provider.kind == ProviderKind::Anthropic {
        BTreeMap::new()
    } else {
        assembler.extra_contents()
    };
    let (tool_calls, anthropic_content) = if provider.kind == ProviderKind::Anthropic {
        let (content, calls) = anthropic_assembler.finish()?;
        (calls, Some(content))
    } else {
        (assembler.finish()?, None)
    };
    ensure_nonempty_response(&output, &tool_calls, &response_shapes)?;
    Ok(ProviderStep {
        text: output,
        tool_calls,
        tool_call_extras,
        anthropic_content,
        usage: usage.finish(),
    })
}

fn ensure_nonempty_response(
    output: &str,
    tool_calls: &[ToolCall],
    response_shapes: &BTreeSet<String>,
) -> Result<()> {
    if output.trim().is_empty() && tool_calls.is_empty() {
        let shape = response_shapes
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        let message = if shape.is_empty() {
            "Provider returned an empty response.".into()
        } else {
            format!("Provider returned an empty response (provider fields: {shape}).")
        };
        return Err(Error::Upstream(message));
    }
    Ok(())
}

fn effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
    }
}

fn effort_budget(effort: Effort) -> u64 {
    match effort {
        Effort::Low => 2048,
        Effort::Medium => 8192,
        Effort::High => 24576,
    }
}

#[derive(Default)]
struct UsageAccumulator {
    input: Option<u64>,
    output: Option<u64>,
}

impl UsageAccumulator {
    fn push(&mut self, kind: ProviderKind, data: &str) {
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            return;
        };
        match kind {
            ProviderKind::Openai => {
                if let Some(usage) = value.get("usage") {
                    self.input = usage.get("prompt_tokens").and_then(Value::as_u64);
                    self.output = usage.get("completion_tokens").and_then(Value::as_u64);
                }
            }
            ProviderKind::Anthropic => match value.get("type").and_then(Value::as_str) {
                Some("message_start") => {
                    if let Some(usage) = value.pointer("/message/usage") {
                        self.input = Some(
                            usage
                                .get("input_tokens")
                                .and_then(Value::as_u64)
                                .unwrap_or_default()
                                .saturating_add(
                                    usage
                                        .get("cache_read_input_tokens")
                                        .and_then(Value::as_u64)
                                        .unwrap_or_default(),
                                )
                                .saturating_add(
                                    usage
                                        .get("cache_creation_input_tokens")
                                        .and_then(Value::as_u64)
                                        .unwrap_or_default(),
                                ),
                        );
                    }
                }
                Some("message_delta") => {
                    self.output = value
                        .pointer("/usage/output_tokens")
                        .and_then(Value::as_u64);
                }
                _ => {}
            },
            ProviderKind::Cli => {}
        }
    }

    fn finish(self) -> Option<Usage> {
        (self.input.is_some() || self.output.is_some()).then_some(Usage {
            input: self.input.unwrap_or_default(),
            output: self.output.unwrap_or_default(),
            cost: None,
            billed_input: None,
        })
    }
}

#[derive(Default)]
struct AnthropicContentAssembler {
    blocks: BTreeMap<usize, AnthropicBlock>,
}

#[derive(Default)]
struct AnthropicBlock {
    kind: String,
    text: String,
    signature: String,
    id: String,
    name: String,
    arguments: String,
    closed: bool,
}

impl AnthropicContentAssembler {
    fn push(&mut self, data: &str) -> Result<()> {
        let value: Value = serde_json::from_str(data).map_err(|_| {
            Error::Upstream("Provider returned an invalid streaming response.".into())
        })?;
        let Some(index) = value.get("index").and_then(Value::as_u64) else {
            return Ok(());
        };
        let index = index as usize;
        match value.get("type").and_then(Value::as_str) {
            Some("content_block_start") => {
                let source = &value["content_block"];
                let mut block = AnthropicBlock {
                    kind: source
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    ..AnthropicBlock::default()
                };
                match block.kind.as_str() {
                    "text" => {
                        block.text = source
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                    }
                    "thinking" => {
                        block.text = source
                            .get("thinking")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        block.signature = source
                            .get("signature")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                    }
                    "tool_use" => {
                        block.id = source
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        block.name = source
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        block.arguments = source
                            .get("input")
                            .filter(|input| !input.is_null())
                            .filter(|input| {
                                input.as_object().is_none_or(|object| !object.is_empty())
                            })
                            .map_or_else(String::new, Value::to_string);
                    }
                    _ => {}
                }
                self.blocks.insert(index, block);
            }
            Some("content_block_delta") => {
                let Some(block) = self.blocks.get_mut(&index) else {
                    return Ok(());
                };
                match value.pointer("/delta/type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        if let Some(text) = value.pointer("/delta/text").and_then(Value::as_str) {
                            block.text.push_str(text);
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(text) = value.pointer("/delta/thinking").and_then(Value::as_str)
                        {
                            block.text.push_str(text);
                        }
                    }
                    Some("signature_delta") => {
                        if let Some(signature) =
                            value.pointer("/delta/signature").and_then(Value::as_str)
                        {
                            block.signature.push_str(signature);
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(arguments) =
                            value.pointer("/delta/partial_json").and_then(Value::as_str)
                        {
                            block.arguments.push_str(arguments);
                        }
                    }
                    _ => {}
                }
            }
            Some("content_block_stop") => {
                if let Some(block) = self.blocks.get_mut(&index) {
                    block.closed = true;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(self) -> Result<(Vec<Value>, Vec<ToolCall>)> {
        let mut content = Vec::new();
        let mut calls = Vec::new();
        for (index, block) in self.blocks {
            match block.kind.as_str() {
                "text" if !block.text.is_empty() => {
                    content.push(serde_json::json!({"type":"text","text":block.text}));
                }
                "thinking" => {
                    let mut thinking = serde_json::json!({
                        "type":"thinking",
                        "thinking":block.text,
                    });
                    if !block.signature.is_empty() {
                        thinking["signature"] = Value::String(block.signature);
                    }
                    content.push(thinking);
                }
                "tool_use" => {
                    if !block.closed {
                        return Err(Error::Upstream(
                            "Provider returned an incomplete tool call.".into(),
                        ));
                    }
                    if block.name.is_empty() {
                        return Err(Error::Upstream(
                            "Provider returned a tool call without a name.".into(),
                        ));
                    }
                    let arguments = if block.arguments.is_empty() {
                        serde_json::json!({})
                    } else {
                        serde_json::from_str(&block.arguments).map_err(|_| {
                            Error::Upstream("Provider returned invalid tool arguments.".into())
                        })?
                    };
                    content.push(serde_json::json!({
                        "type":"tool_use",
                        "id":block.id,
                        "name":block.name,
                        "input":arguments,
                    }));
                    calls.push(ToolCall {
                        id: if block.id.is_empty() {
                            format!("tool-{index}")
                        } else {
                            block.id
                        },
                        name: block.name,
                        arguments,
                    });
                }
                _ => {}
            }
        }
        Ok((content, calls))
    }
}

async fn stream_http_chat(
    client: &reqwest::Client,
    provider: &Provider,
    model: &str,
    messages: &[ChatMessage],
    mut on_delta: impl FnMut(String),
) -> Result<String> {
    let api_key = resolved_api_key(provider);
    let base = provider
        .base_url
        .as_deref()
        .ok_or_else(|| Error::Invalid("Provider base URL is required.".into()))?;
    let host = provider_host(base);
    let (url, body) = match provider.kind {
        ProviderKind::Openai => {
            let messages: Vec<_> = messages
                .iter()
                .map(|message| {
                    serde_json::json!({
                        "role":message.role,
                        "content":openai_message_content(message),
                    })
                })
                .collect();
            (
                endpoint(base, "chat/completions")?,
                serde_json::json!({ "model": model, "messages": messages, "stream": true }),
            )
        }
        ProviderKind::Anthropic => {
            let system = messages
                .iter()
                .filter(|message| message.role == "system")
                .map(|message| message.content.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let chat_messages: Vec<_> = messages
                .iter()
                .filter(|message| message.role != "system")
                .map(|message| {
                    serde_json::json!({
                        "role": message.role,
                        "content": anthropic_message_content(message),
                    })
                })
                .collect();
            let mut body = serde_json::json!({
                "model": model,
                "max_tokens": 8192,
                "messages": chat_messages,
                "stream": true,
            });
            if !system.is_empty() {
                body["system"] = Value::String(system);
            }
            (endpoint(base, "v1/messages")?, body)
        }
        ProviderKind::Cli => return Err(Error::Invalid("Invalid HTTP provider.".into())),
    };

    let mut request = client.post(url).json(&body);
    if let Some(key) = api_key.as_deref() {
        request = match provider.kind {
            ProviderKind::Openai => request.bearer_auth(key),
            ProviderKind::Anthropic => request.header("x-api-key", key),
            ProviderKind::Cli => request,
        };
    }
    if provider.kind == ProviderKind::Anthropic {
        request = request.header("anthropic-version", ANTHROPIC_VERSION);
    }
    let response = request
        .send()
        .await
        .map_err(|error| request_error(&error, &host))?;
    let status = response.status();
    if !status.is_success() {
        let body = response
            .text()
            .await
            .map_err(|error| request_error(&error, &host))?;
        return Err(upstream_error(
            status.as_u16(),
            &body,
            api_key.as_deref(),
        ));
    }

    let mut stream = response.bytes_stream();
    let mut parser = SseParser::default();
    let mut redactor = SecretRedactor::new(api_key.as_deref());
    let mut output = String::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| request_error(&error, &host))?;
        for data in parser.push(&chunk) {
            if let Some(text) = parse_delta(provider.kind, &data, api_key.as_deref())? {
                let text = redactor.push(&text);
                if !text.is_empty() {
                    output.push_str(&text);
                    on_delta(text);
                }
            }
        }
    }
    for data in parser.finish() {
        if let Some(text) = parse_delta(provider.kind, &data, api_key.as_deref())? {
            let text = redactor.push(&text);
            if !text.is_empty() {
                output.push_str(&text);
                on_delta(text);
            }
        }
    }
    let remaining = redactor.finish();
    output.push_str(&remaining);
    if !remaining.is_empty() {
        on_delta(remaining);
    }
    Ok(output)
}

fn openai_message_content(message: &ChatMessage) -> Value {
    if message.images.is_empty() {
        return Value::String(message.content.clone());
    }
    let mut content = vec![serde_json::json!({"type":"text","text":message.content})];
    content.extend(message.images.iter().map(|image| {
        serde_json::json!({
            "type":"image_url",
            "image_url":{
                "url":format!("data:{};base64,{}", image.media_type, image.data),
            },
        })
    }));
    Value::Array(content)
}

fn anthropic_message_content(message: &ChatMessage) -> Value {
    if message.images.is_empty() {
        return Value::String(message.content.clone());
    }
    let mut content = vec![serde_json::json!({"type":"text","text":message.content})];
    content.extend(message.images.iter().map(|image| {
        serde_json::json!({
            "type":"image",
            "source":{
                "type":"base64",
                "media_type":image.media_type,
                "data":image.data,
            },
        })
    }));
    Value::Array(content)
}

fn parse_delta(kind: ProviderKind, data: &str, api_key: Option<&str>) -> Result<Option<String>> {
    if kind == ProviderKind::Openai && data == "[DONE]" {
        return Ok(None);
    }
    let value: Value = serde_json::from_str(data)
        .map_err(|_| Error::Upstream("Provider returned an invalid streaming response.".into()))?;
    let error = match kind {
        ProviderKind::Openai => value.pointer("/error/message").and_then(Value::as_str),
        ProviderKind::Anthropic if value.get("type").and_then(Value::as_str) == Some("error") => {
            value.pointer("/error/message").and_then(Value::as_str)
        }
        ProviderKind::Anthropic | ProviderKind::Cli => None,
    };
    if let Some(message) = error {
        return Err(Error::Upstream(redact_message(message, api_key)));
    }
    let text = match kind {
        ProviderKind::Openai => openai_text(&value),
        ProviderKind::Anthropic => {
            if value.get("type").and_then(Value::as_str) != Some("content_block_delta") {
                None
            } else {
                value
                    .pointer("/delta/text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            }
        }
        ProviderKind::Cli => None,
    };
    Ok(text)
}

fn openai_text(value: &Value) -> Option<String> {
    let choice = value.pointer("/choices/0")?;
    let delta = choice
        .pointer("/delta/content")
        .and_then(openai_content)
        .filter(|text| !text.is_empty());
    delta.or_else(|| choice.pointer("/message/content").and_then(openai_content))
}

fn openai_content(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned).or_else(|| {
        value.as_array().map(|parts| {
            parts
                .iter()
                .filter_map(|part| {
                    (part.get("type").and_then(Value::as_str) == Some("text"))
                        .then(|| part.get("text").and_then(Value::as_str))
                        .flatten()
                })
                .collect()
        })
    })
}

fn openai_response_shape(data: &str) -> Option<String> {
    let value = serde_json::from_str::<Value>(data).ok()?;
    let choice = value.pointer("/choices/0")?;
    let mut fields = Vec::new();
    for field in ["delta", "message"] {
        if let Some(object) = choice.get(field).and_then(Value::as_object) {
            fields.extend(
                object
                    .iter()
                    .map(|(name, value)| format!("{field}.{name}:{}", json_type(value))),
            );
        }
    }
    if let Some(calls) = choice
        .pointer("/delta/tool_calls")
        .and_then(Value::as_array)
    {
        fields.push(format!("delta.tool_calls.len={}", calls.len()));
        if let Some(call) = calls.first().and_then(Value::as_object) {
            fields.extend(
                call.iter().map(|(name, value)| {
                    format!("delta.tool_calls[0].{name}:{}", json_type(value))
                }),
            );
            if let Some(function) = call.get("function").and_then(Value::as_object) {
                fields.extend(function.iter().map(|(name, value)| {
                    format!("delta.tool_calls[0].function.{name}:{}", json_type(value))
                }));
            }
        }
    }
    if fields.is_empty() {
        fields.extend(
            choice
                .as_object()?
                .keys()
                .map(|name| format!("choice.{name}")),
        );
    }
    Some(fields.join(", "))
}

fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[derive(Default)]
struct ToolCallAssembler {
    calls: BTreeMap<usize, PartialToolCall>,
}

#[derive(Default)]
struct PartialToolCall {
    id: String,
    name: String,
    arguments: String,
    extra_content: Option<Value>,
    anthropic: bool,
    closed: bool,
}

impl ToolCallAssembler {
    fn push(&mut self, kind: ProviderKind, data: &str) -> Result<()> {
        if kind == ProviderKind::Openai && data == "[DONE]" {
            return Ok(());
        }
        let value: Value = serde_json::from_str(data).map_err(|_| {
            Error::Upstream("Provider returned an invalid streaming response.".into())
        })?;
        match kind {
            ProviderKind::Openai => {
                let Some(choice) = value.pointer("/choices/0") else {
                    return Ok(());
                };
                if let Some(calls) = choice
                    .pointer("/message/tool_calls")
                    .and_then(Value::as_array)
                {
                    for (index, call) in calls.iter().enumerate() {
                        let partial = self.calls.entry(index).or_default();
                        partial.id = call
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        if let Some(function) = call.get("function") {
                            partial.name = function
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned();
                            partial.arguments = function
                                .get("arguments")
                                .and_then(openai_arguments)
                                .unwrap_or_default();
                        }
                        partial.extra_content = call.get("extra_content").cloned();
                    }
                } else if let Some(function) = choice.pointer("/message/function_call") {
                    self.set_openai_function_call(0, function);
                }
                if let Some(calls) = choice
                    .pointer("/delta/tool_calls")
                    .and_then(Value::as_array)
                {
                    for (fallback_index, call) in calls.iter().enumerate() {
                        let index = call
                            .get("index")
                            .and_then(Value::as_u64)
                            .and_then(|index| usize::try_from(index).ok())
                            .unwrap_or(fallback_index);
                        let partial = self.calls.entry(index).or_default();
                        if let Some(id) = call.get("id").and_then(Value::as_str) {
                            partial.id.push_str(id);
                        }
                        if let Some(function) = call.get("function") {
                            if let Some(name) = function.get("name").and_then(Value::as_str) {
                                partial.name.push_str(name);
                            }
                            if let Some(arguments) =
                                function.get("arguments").and_then(Value::as_str)
                            {
                                partial.arguments.push_str(arguments);
                            }
                        }
                        if let Some(extra_content) = call.get("extra_content") {
                            partial.extra_content = Some(extra_content.clone());
                        }
                    }
                } else if let Some(function) = choice.pointer("/delta/function_call") {
                    let partial = self.calls.entry(0).or_default();
                    if let Some(name) = function.get("name").and_then(Value::as_str) {
                        partial.name.push_str(name);
                    }
                    if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
                        partial.arguments.push_str(arguments);
                    }
                }
            }
            ProviderKind::Anthropic => {
                let Some(index) = value.get("index").and_then(Value::as_u64) else {
                    return Ok(());
                };
                match value.get("type").and_then(Value::as_str) {
                    Some("content_block_start")
                        if value.pointer("/content_block/type").and_then(Value::as_str)
                            == Some("tool_use") =>
                    {
                        let block = &value["content_block"];
                        let partial = self.calls.entry(index as usize).or_default();
                        partial.id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        partial.anthropic = true;
                        partial.name = block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        partial.arguments = block
                            .get("input")
                            .filter(|input| !input.is_null())
                            .filter(|input| {
                                input.as_object().is_none_or(|object| !object.is_empty())
                            })
                            .map_or_else(String::new, Value::to_string);
                    }
                    Some("content_block_delta")
                        if value.pointer("/delta/type").and_then(Value::as_str)
                            == Some("input_json_delta") =>
                    {
                        if let Some(fragment) =
                            value.pointer("/delta/partial_json").and_then(Value::as_str)
                        {
                            self.calls
                                .entry(index as usize)
                                .or_default()
                                .arguments
                                .push_str(fragment);
                        }
                    }
                    Some("content_block_stop") => {
                        if let Some(partial) = self.calls.get_mut(&(index as usize)) {
                            partial.closed = true;
                        }
                    }
                    _ => {}
                }
            }
            ProviderKind::Cli => {}
        }
        Ok(())
    }

    fn set_openai_function_call(&mut self, index: usize, function: &Value) {
        let partial = self.calls.entry(index).or_default();
        partial.name = function
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        partial.arguments = function
            .get("arguments")
            .and_then(openai_arguments)
            .unwrap_or_default();
    }

    fn extra_contents(&self) -> BTreeMap<String, Value> {
        self.calls
            .iter()
            .filter_map(|(index, call)| {
                call.extra_content.as_ref().map(|extra_content| {
                    (
                        if call.id.is_empty() {
                            format!("tool-{index}")
                        } else {
                            call.id.clone()
                        },
                        extra_content.clone(),
                    )
                })
            })
            .collect()
    }

    fn finish(self) -> Result<Vec<ToolCall>> {
        self.calls
            .into_iter()
            .map(|(index, partial)| {
                if partial.name.is_empty() {
                    return Err(Error::Upstream(
                        "Provider returned a tool call without a name.".into(),
                    ));
                }
                if partial.anthropic && !partial.closed {
                    return Err(Error::Upstream(
                        "Provider returned an incomplete tool call.".into(),
                    ));
                }
                let arguments = if partial.arguments.is_empty() {
                    serde_json::json!({})
                } else {
                    serde_json::from_str(&partial.arguments).map_err(|_| {
                        Error::Upstream("Provider returned invalid tool arguments.".into())
                    })?
                };
                Ok(ToolCall {
                    id: if partial.id.is_empty() {
                        format!("tool-{index}")
                    } else {
                        partial.id
                    },
                    name: partial.name,
                    arguments,
                })
            })
            .collect()
    }
}

fn openai_arguments(value: &Value) -> Option<String> {
    match value {
        Value::String(arguments) => Some(arguments.clone()),
        Value::Null => None,
        arguments => Some(arguments.to_string()),
    }
}

pub(crate) fn redact_message(message: &str, api_key: Option<&str>) -> String {
    let mut redactor = SecretRedactor::new(api_key);
    let mut redacted = redactor.push(message);
    redacted.push_str(&redactor.finish());
    redacted
}

pub(crate) fn upstream_error(status: u16, body: &str, api_key: Option<&str>) -> Error {
    Error::Upstream(upstream_error_message(status, body, api_key))
}

fn provider_status_error(
    status: u16,
    body: &str,
    api_key: Option<&str>,
    retry_after: Option<String>,
) -> Error {
    Error::ProviderStatus {
        status,
        message: upstream_error_message(status, body, api_key),
        retry_after,
    }
}

fn upstream_error_message(status: u16, body: &str, api_key: Option<&str>) -> String {
    let sanitized = api_key
        .filter(|key| !key.is_empty())
        .map_or_else(|| body.to_owned(), |key| body.replace(key, "[redacted]"));
    let excerpt: String = sanitized.chars().take(300).collect();
    format!("Provider returned HTTP {status}: {excerpt}")
}

fn provider_host(base_url: &str) -> String {
    Url::parse(base_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| "provider".into())
}

pub(crate) fn request_error(error: &reqwest::Error, host: &str) -> Error {
    let message = if error.is_connect() {
        format!("Could not connect to {host}.")
    } else if error.is_timeout() {
        format!("{host} timed out.")
    } else {
        format!("Request to {host} failed.")
    };
    Error::Upstream(message)
}

struct SecretRedactor {
    secret: Option<String>,
    buffer: String,
}

impl SecretRedactor {
    fn new(secret: Option<&str>) -> Self {
        Self {
            secret: secret
                .filter(|secret| !secret.is_empty())
                .map(str::to_owned),
            buffer: String::new(),
        }
    }

    fn push(&mut self, text: &str) -> String {
        self.buffer.push_str(text);
        let Some(secret) = self.secret.as_deref() else {
            return std::mem::take(&mut self.buffer);
        };
        self.buffer = self.buffer.replace(secret, "[redacted]");
        let boundary = self
            .buffer
            .len()
            .saturating_sub(secret.len().saturating_sub(1));
        let split = self
            .buffer
            .char_indices()
            .map(|(index, _)| index)
            .take_while(|index| *index <= boundary)
            .last()
            .unwrap_or(0);
        let ready = self.buffer[..split].to_owned();
        self.buffer.drain(..split);
        ready
    }

    fn finish(&mut self) -> String {
        if let Some(secret) = self.secret.as_deref() {
            self.buffer = self.buffer.replace(secret, "[redacted]");
        }
        std::mem::take(&mut self.buffer)
    }
}

fn preset_by_id(id: &str) -> Option<&'static CliPreset> {
    CLI_PRESETS.iter().find(|preset| preset.id == id)
}

fn executable_on_path(executable: &str) -> bool {
    resolve_executable(executable).is_some()
}

async fn stream_cli_chat(
    provider: &Provider,
    messages: &[ChatMessage],
    cwd: Option<&Path>,
    port: Option<u16>,
    on_delta: impl FnMut(String),
) -> Result<String> {
    let preset_id = provider
        .cli
        .as_deref()
        .ok_or_else(|| Error::Invalid("CLI preset is required.".into()))?;
    let preset =
        preset_by_id(preset_id).ok_or_else(|| Error::Invalid("Unknown CLI preset.".into()))?;
    let prompt = cli_prompt(messages);
    run_cli_command(
        preset.executable,
        preset.arguments,
        &prompt,
        cwd,
        port,
        on_delta,
        None,
    )
    .await
}

fn cli_prompt(messages: &[ChatMessage]) -> String {
    cli_prompt_with_limit(messages, CLI_PROMPT_MAX_BYTES)
}

fn cli_prompt_with_limit(messages: &[ChatMessage], max_bytes: usize) -> String {
    let Some(latest) = messages.last() else {
        return String::new();
    };
    let latest_content = cli_message_content(latest);
    let turns: Vec<_> = messages[..messages.len() - 1]
        .iter()
        .map(|message| {
            let role = if message.role == "assistant" {
                "Assistant"
            } else {
                "User"
            };
            format!("{role}: {}\n", cli_message_content(message))
        })
        .collect();
    let header = "Conversation so far:\n";
    let latest_turn = format!("\nUser: {latest_content}");
    let mut history_bytes: usize = turns.iter().map(String::len).sum();
    let mut start = 0;
    let mut prompt_bytes = if turns.is_empty() {
        latest_content.len() + usize::from(latest_content.starts_with('-'))
    } else {
        header.len() + history_bytes + latest_turn.len()
    };
    // shortcut: Linux caps one argv string at 128 KiB; pass history over stdin if agents need longer context.
    while prompt_bytes >= max_bytes && start < turns.len() {
        history_bytes -= turns[start].len();
        start += 1;
        prompt_bytes = if start == turns.len() {
            latest_content.len() + usize::from(latest_content.starts_with('-'))
        } else {
            header.len() + history_bytes + latest_turn.len()
        };
    }
    let mut prompt = String::with_capacity(prompt_bytes);
    if start == turns.len() {
        prompt.push_str(&latest_content);
    } else {
        prompt.push_str(header);
        for turn in &turns[start..] {
            prompt.push_str(turn);
        }
        prompt.push_str(&latest_turn);
    }
    if prompt.starts_with('-') {
        // Keep option-like prompts from being parsed as CLI flags.
        format!(" {prompt}")
    } else {
        prompt
    }
}

fn cli_message_content(message: &ChatMessage) -> String {
    if message.images.is_empty() {
        message.content.clone()
    } else {
        format!("{}\n\nImages are not sent to CLI agents.", message.content)
    }
}

#[cfg(any(windows, test))]
fn flatten_batch_prompt(prompt: &str) -> String {
    prompt.replace("\r\n", " ").replace('\n', " ")
}

#[cfg(windows)]
fn is_batch_executable(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
        })
}

async fn run_cli_command(
    executable: &str,
    arguments: &[&str],
    prompt: &str,
    cwd: Option<&Path>,
    port: Option<u16>,
    mut on_delta: impl FnMut(String),
    api_key: Option<&str>,
) -> Result<String> {
    let executable = resolve_executable(executable).unwrap_or_else(|| PathBuf::from(executable));
    #[cfg(windows)]
    let prompt = if is_batch_executable(&executable) {
        // shortcut: flattening loses formatting; move batch presets to stdin per preset later.
        flatten_batch_prompt(prompt)
    } else {
        prompt.to_owned()
    };
    #[cfg(not(windows))]
    let prompt = prompt.to_owned();
    let mut command = Command::new(executable);
    command
        .args(arguments)
        .arg(prompt)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(directory) = cwd.filter(|directory| directory.is_dir()) {
        command.current_dir(directory);
    }
    if let Some(port) = port {
        command.env("CAPRI_PORT", port.to_string()).env("PORT", port.to_string());
    }
    #[cfg(windows)]
    command.env("PATH", crate::command_path::child_search_path(None));
    let mut child = command
        .spawn()
        .map_err(|_| Error::Upstream("Could not start the configured CLI provider.".into()))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::Upstream("Could not read CLI provider output.".into()))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| Error::Upstream("Could not read CLI provider output.".into()))?;
    let stderr_task = tokio::spawn(async move {
        let mut output = Vec::new();
        let _ = stderr.read_to_end(&mut output).await;
        output
    });

    let mut output = Vec::new();
    let mut pending = Vec::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let count = stdout.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        output.extend_from_slice(&buffer[..count]);
        pending.extend_from_slice(&buffer[..count]);
        match std::str::from_utf8(&pending) {
            Ok(text) => {
                if !text.is_empty() {
                    on_delta(text.to_owned());
                }
                pending.clear();
            }
            Err(error) => {
                let valid_length = error.valid_up_to();
                if valid_length > 0 {
                    if let Ok(text) = std::str::from_utf8(&pending[..valid_length]) {
                        on_delta(text.to_owned());
                    }
                    pending.drain(..valid_length);
                }
                if error.error_len().is_some() {
                    let replacement = String::from_utf8_lossy(&pending).into_owned();
                    if !replacement.is_empty() {
                        on_delta(replacement);
                    }
                    pending.clear();
                }
            }
        }
    }
    if !pending.is_empty() {
        on_delta(String::from_utf8_lossy(&pending).into_owned());
    }
    let status = child.wait().await?;
    let stderr = stderr_task
        .await
        .map_err(|_| Error::Upstream("Could not read CLI provider output.".into()))?;
    let output = String::from_utf8_lossy(&output).into_owned();
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr);
        let sanitized = api_key.filter(|key| !key.is_empty()).map_or_else(
            || stderr.to_string(),
            |key| stderr.replace(key, "[redacted]"),
        );
        let excerpt: String = sanitized
            .chars()
            .rev()
            .take(300)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        return Err(Error::Upstream(format!(
            "CLI provider exited with {}: {excerpt}",
            status
                .code()
                .map_or_else(|| "a signal".into(), |code| code.to_string())
        )));
    }
    Ok(output)
}

#[derive(Default)]
struct SseParser {
    buffer: Vec<u8>,
    data: Vec<String>,
}

impl SseParser {
    fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(position) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let mut line: Vec<u8> = self.buffer.drain(..=position).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.line(&line, &mut events);
        }
        events
    }

    fn finish(&mut self) -> Vec<String> {
        let mut events = Vec::new();
        if !self.buffer.is_empty() {
            let line = std::mem::take(&mut self.buffer);
            self.line(&line, &mut events);
        }
        self.flush(&mut events);
        events
    }

    fn line(&mut self, line: &[u8], events: &mut Vec<String>) {
        if line.is_empty() {
            self.flush(events);
        } else if let Some(data) = line.strip_prefix(b"data:") {
            let data = data.strip_prefix(b" ").unwrap_or(data);
            self.data.push(String::from_utf8_lossy(data).into_owned());
        }
    }

    fn flush(&mut self, events: &mut Vec<String>) {
        if !self.data.is_empty() {
            events.push(self.data.join("\n"));
            self.data.clear();
        }
    }
}

#[cfg(test)]
fn parse_sse_chunks(chunks: &[&[u8]], kind: ProviderKind) -> Result<String> {
    let mut parser = SseParser::default();
    let mut output = String::new();
    for chunk in chunks {
        for data in parser.push(chunk) {
            if let Some(text) = parse_delta(kind, &data, None)? {
                output.push_str(&text);
            }
        }
    }
    for data in parser.finish() {
        if let Some(text) = parse_delta(kind, &data, None)? {
            output.push_str(&text);
        }
    }
    Ok(output)
}

#[cfg(test)]
fn parse_openai_sse_chunks(chunks: &[&[u8]]) -> Result<String> {
    parse_sse_chunks(chunks, ProviderKind::Openai)
}

#[cfg(test)]
fn parse_anthropic_sse_chunks(chunks: &[&[u8]]) -> Result<String> {
    parse_sse_chunks(chunks, ProviderKind::Anthropic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn provider_api_keys_can_reference_environment_variables() {
        assert_eq!(
            resolve_api_key_value(Some("env:BIGGIE_API_KEY"), |name| {
                assert_eq!(name, "BIGGIE_API_KEY");
                Some("test-key".into())
            }),
            Some("test-key".into())
        );
        assert_eq!(
            resolve_api_key_value(Some("env:BAD-NAME"), |_| Some("test-key".into())),
            None
        );
        assert_eq!(
            resolve_api_key_value(Some("plain-key"), |_| None),
            Some("plain-key".into())
        );
    }

    #[test]
    fn openrouter_prices_parse_strings_missing_values_and_free_models() {
        let parsed = parse_model_price(&json!({"pricing":{"prompt":"0.000001","completion":"0.0000042"}}))
            .expect("complete pricing");
        assert!((parsed.input_per_mtok - 1.0).abs() < f64::EPSILON);
        assert!((parsed.output_per_mtok - 4.2).abs() < 1e-12);
        assert_eq!(
            parse_model_price(&json!({"pricing":{"prompt":"0","completion":"0"}})),
            Some(ModelPrice { input_per_mtok: 0.0, output_per_mtok: 0.0 })
        );
        assert_eq!(parse_model_price(&json!({"pricing":{"prompt":"0.1"}})), None);
        assert_eq!(parse_model_price(&json!({"pricing":{"prompt":0.1,"completion":"0.1"}})), None);
    }

    #[test]
    fn manual_model_price_overrides_the_fetched_price() {
        let provider = Provider {
            id: "openrouter".into(),
            kind: ProviderKind::Openai,
            name: "OpenRouter".into(),
            enabled: true,
            base_url: None,
            api_key: None,
            models: Vec::new(),
            prices: BTreeMap::from([("model".into(), ModelPrice { input_per_mtok: 4.0, output_per_mtok: 8.0 })]),
            cli: None,
            pool: None,
            limits: None,
        };
        let fetched = BTreeMap::from([("model".into(), ModelPrice { input_per_mtok: 1.0, output_per_mtok: 2.0 })]);
        assert_eq!(model_price(&provider, "model", Some(&fetched)), provider.prices.get("model").copied());
    }

    #[test]
    fn custom_endpoint_prefixes_are_preserved() {
        assert_eq!(
            endpoint("http://localhost:11434/v1/", "chat/completions").expect("url"),
            "http://localhost:11434/v1/chat/completions"
        );
        assert_eq!(
            endpoint("https://router.example/api/v1", "models").expect("url"),
            "https://router.example/api/v1/models"
        );
        assert!(endpoint("file:///tmp/key", "models").is_err());
        assert!(endpoint("https://user:pass@example.com/v1", "models").is_err());
        assert!(endpoint("https://example.com/v1?key=secret", "models").is_err());
    }

    #[test]
    fn cli_prompt_prefixes_a_flag_like_single_user_message() {
        assert_eq!(
            cli_prompt(&[ChatMessage {
                role: "user".into(),
                content: "--help".into(),
                images: Vec::new(),
            }]),
            " --help"
        );
    }

    #[test]
    fn cli_prompt_drops_old_history_under_the_argument_limit() {
        let mut messages: Vec<_> = (0..30)
            .map(|_| ChatMessage {
                role: "user".into(),
                content: "x".repeat(10_000),
                images: Vec::new(),
            })
            .collect();
        messages.push(ChatMessage {
            role: "user".into(),
            content: "latest prompt".into(),
            images: Vec::new(),
        });

        let prompt = cli_prompt(&messages);
        assert!(prompt.len() < CLI_PROMPT_MAX_BYTES);
        assert!(prompt.ends_with("latest prompt"));
    }

    #[test]
    fn cli_prompt_drops_history_under_the_windows_limit() {
        let mut messages: Vec<_> = (0..10)
            .map(|_| ChatMessage {
                role: "user".into(),
                content: "x".repeat(10_000),
                images: Vec::new(),
            })
            .collect();
        messages.push(ChatMessage {
            role: "user".into(),
            content: "latest prompt".into(),
            images: Vec::new(),
        });

        let prompt = cli_prompt_with_limit(&messages, 24_000);
        assert!(prompt.len() < 24_000);
        assert!(prompt.ends_with("latest prompt"));
    }

    #[test]
    fn batch_prompts_flatten_newlines_to_spaces() {
        assert_eq!(
            flatten_batch_prompt("first\r\nsecond\nthird"),
            "first second third"
        );
    }

    #[test]
    fn parses_openai_sse_split_mid_line() {
        let chunks: &[&[u8]] = &[
            b"data: {\"choices\":[{\"delta\":{\"con",
            b"tent\":\"Hello\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\" world\"}}]}\n\ndata: [DO",
            b"NE]\n\n",
        ];
        assert_eq!(
            parse_openai_sse_chunks(chunks).expect("OpenAI SSE"),
            "Hello world"
        );
    }

    #[test]
    fn parses_openai_message_frames_and_text_parts() {
        assert_eq!(
            parse_openai_sse_chunks(&[
                br#"data: {"choices":[{"message":{"content":"Ready"}}]}"#,
                b"\n\n",
            ])
            .expect("message frame"),
            "Ready"
        );
        assert_eq!(
            parse_openai_sse_chunks(&[
                br#"data: {"choices":[{"delta":{"content":[{"type":"text","text":"Ready"}]}}]}"#,
                b"\n\n",
            ])
            .expect("text content parts"),
            "Ready"
        );
    }

    #[test]
    fn parses_anthropic_sse_split_mid_line() {
        let chunks: &[&[u8]] = &[
            b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"Hi\"",
            b"}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\" there\"}}\n\n",
        ];
        assert_eq!(
            parse_anthropic_sse_chunks(chunks).expect("Anthropic SSE"),
            "Hi there"
        );
    }

    #[test]
    fn anthropic_stream_errors_are_redacted_upstream_errors() {
        let error = parse_delta(
            ProviderKind::Anthropic,
            r#"{"type":"error","error":{"message":"Anthropic failed with sk-private"}}"#,
            Some("sk-private"),
        )
        .expect_err("Anthropic error event");
        assert!(matches!(
            error,
            Error::Upstream(message) if message == "Anthropic failed with [redacted]"
        ));
    }

    #[test]
    fn assembles_openai_tool_call_fragments() {
        let mut assembler = ToolCallAssembler::default();
        assembler
            .push(
                ProviderKind::Openai,
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call-1","function":{"name":"list_","arguments":"{\"path\":"}}]}}]}"#,
            )
            .expect("first chunk");
        assembler
            .push(
                ProviderKind::Openai,
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"dir","arguments":"\".\"}"}}]}}]}"#,
            )
            .expect("second chunk");
        assert_eq!(
            assembler.finish().expect("assembled call"),
            [ToolCall {
                id: "call-1".into(),
                name: "list_dir".into(),
                arguments: serde_json::json!({"path":"."}),
            }]
        );
    }

    #[test]
    fn assembles_openai_tool_call_fragments_without_an_index() {
        let mut assembler = ToolCallAssembler::default();
        assembler
            .push(
                ProviderKind::Openai,
                r#"{"choices":[{"delta":{"tool_calls":[{"id":"call-1","function":{"name":"load_skill","arguments":"{\"name\":\"plugin-development\"}"}}]}}]}"#,
            )
            .expect("tool call without index");
        assert_eq!(
            assembler.finish().expect("assembled call"),
            [ToolCall {
                id: "call-1".into(),
                name: "load_skill".into(),
                arguments: serde_json::json!({"name":"plugin-development"}),
            }]
        );
    }

    #[test]
    fn preserves_gemini_thought_signature_on_openai_tool_call() {
        let mut assembler = ToolCallAssembler::default();
        assembler
            .push(
                ProviderKind::Openai,
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call-1","extra_content":{"google":{"thought_signature":"opaque-signature"}},"function":{"name":"load_skill","arguments":"{\"name\":\"plugin-development\"}"}}]}}]}"#,
            )
            .expect("tool call with Gemini metadata");
        let extras = assembler.extra_contents();
        let calls = assembler.finish().expect("assembled call");
        assert_eq!(
            extras.get("call-1"),
            Some(&serde_json::json!({"google":{"thought_signature":"opaque-signature"}}))
        );
        assert_eq!(
            calls[0].to_openai_value(extras.get(&calls[0].id)),
            serde_json::json!({
                "id":"call-1",
                "type":"function",
                "function":{
                    "name":"load_skill",
                    "arguments":"{\"name\":\"plugin-development\"}",
                },
                "extra_content":{
                    "google":{"thought_signature":"opaque-signature"},
                },
            })
        );
    }

    #[test]
    fn assembles_openai_complete_tool_calls_and_legacy_function_calls() {
        let mut assembler = ToolCallAssembler::default();
        assembler
            .push(
                ProviderKind::Openai,
                r#"{"choices":[{"message":{"tool_calls":[{"id":"call-1","function":{"name":"load_skill","arguments":{"name":"plugin-development"}}}]}}]}"#,
            )
            .expect("complete call");
        assert_eq!(
            assembler.finish().expect("assembled call"),
            [ToolCall {
                id: "call-1".into(),
                name: "load_skill".into(),
                arguments: serde_json::json!({"name":"plugin-development"}),
            }]
        );

        let mut assembler = ToolCallAssembler::default();
        assembler
            .push(
                ProviderKind::Openai,
                r#"{"choices":[{"delta":{"function_call":{"name":"load_","arguments":"{\"name\":"}}}]}"#,
            )
            .expect("first legacy fragment");
        assembler
            .push(
                ProviderKind::Openai,
                r#"{"choices":[{"delta":{"function_call":{"name":"skill","arguments":"\"plugin-development\"}"}}}]}"#,
            )
            .expect("second legacy fragment");
        assert_eq!(
            assembler.finish().expect("assembled legacy call"),
            [ToolCall {
                id: "tool-0".into(),
                name: "load_skill".into(),
                arguments: serde_json::json!({"name":"plugin-development"}),
            }]
        );
    }

    #[test]
    fn assembles_anthropic_tool_use_and_json_deltas() {
        let mut assembler = ToolCallAssembler::default();
        assembler
            .push(
                ProviderKind::Anthropic,
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"call-2","name":"list_dir","input":{}}}"#,
            )
            .expect("tool start");
        assembler
            .push(
                ProviderKind::Anthropic,
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"path\":\".\"}"}}"#,
            )
            .expect("tool input");
        assembler
            .push(
                ProviderKind::Anthropic,
                r#"{"type":"content_block_stop","index":0}"#,
            )
            .expect("tool stop");
        assert_eq!(
            assembler.finish().expect("assembled call"),
            [ToolCall {
                id: "call-2".into(),
                name: "list_dir".into(),
                arguments: serde_json::json!({"path":"."}),
            }]
        );
    }

    #[test]
    fn openai_stream_errors_are_redacted_upstream_errors() {
        let error = parse_delta(
            ProviderKind::Openai,
            r#"{"error":{"message":"OpenAI failed with sk-private"}}"#,
            Some("sk-private"),
        )
        .expect_err("OpenAI error chunk");
        assert!(matches!(
            error,
            Error::Upstream(message) if message == "OpenAI failed with [redacted]"
        ));
    }

    #[test]
    fn redacts_api_keys_split_across_stream_chunks() {
        let mut redactor = SecretRedactor::new(Some("sk-private"));
        let output = format!(
            "{}{}{}",
            redactor.push("text sk-pri"),
            redactor.push("vate answer"),
            redactor.finish()
        );
        assert_eq!(output, "text [redacted] answer");
        assert!(!output.contains("sk-private"));
    }

    #[test]
    fn empty_provider_output_is_not_a_successful_response() {
        assert!(matches!(
            ensure_nonempty_response("", &[], &BTreeSet::new()),
            Err(Error::Upstream(message)) if message == "Provider returned an empty response."
        ));
        assert!(
            ensure_nonempty_response(
                "",
                &[ToolCall {
                    id: "tool-0".into(),
                    name: "load_skill".into(),
                    arguments: serde_json::json!({"name":"plugin-development"}),
                }],
                &BTreeSet::new()
            )
            .is_ok()
        );
    }

    #[test]
    fn empty_response_diagnostics_contain_only_provider_field_shapes() {
        let shape = openai_response_shape(
            r#"{"choices":[{"delta":{"reasoning_content":"private text","content":null}}]}"#,
        )
        .expect("response shape");
        assert!(shape.contains("delta.content:null"));
        assert!(shape.contains("delta.reasoning_content:string"));
        assert!(!shape.contains("private text"));

        let tool_shape = openai_response_shape(
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"call-1","function":{"name":"load_skill","arguments":"private args"}}]}}]}"#,
        )
        .expect("tool call shape");
        assert!(tool_shape.contains("delta.tool_calls.len=1"));
        assert!(tool_shape.contains("delta.tool_calls[0].function.arguments:string"));
        assert!(!tool_shape.contains("private args"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cli_streams_stdout_and_reports_nonzero_exit() {
        use tokio::sync::mpsc::unbounded_channel;

        let (sender, mut receiver) = unbounded_channel();
        let stdout = run_cli_command(
            "sh",
            &["-c", "printf 'streamed'; printf 'failure' >&2; exit 0"],
            "prompt",
            None,
            None,
            |text| {
                let _ = sender.send(text);
            },
            None,
        )
        .await
        .expect("successful process");
        assert_eq!(stdout, "streamed");
        assert_eq!(receiver.recv().await.as_deref(), Some("streamed"));

        let error = run_cli_command(
            "sh",
            &["-c", "printf 'failed' >&2; exit 7"],
            "prompt",
            None,
            None,
            |_| {},
            None,
        )
        .await
        .expect_err("nonzero exit");
        assert!(error.to_string().contains("failed"));

        let ports = run_cli_command(
            "sh",
            &["-c", "printf '%s:%s' \"$CAPRI_PORT\" \"$PORT\""],
            "prompt",
            None,
            Some(43123),
            |_| {},
            None,
        )
        .await
        .expect("CLI provider process");
        assert_eq!(ports, "43123:43123");
    }
}
