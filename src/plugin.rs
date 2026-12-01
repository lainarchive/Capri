use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tokio::{
    fs,
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::store::{McpServer, PluginRecord, Store};

const MANIFEST_NAME: &str = "capri-plugin.json";
const MANIFEST_LIMIT: u64 = 256 * 1024;
const TOOL_OUTPUT_LIMIT: usize = 1024 * 1024;
const TOOL_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("Plugin I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid plugin: {0}")]
    Invalid(String),
    #[error("Plugin already exists; set replace to replace it.")]
    Exists,
    #[error("Plugin was not found.")]
    NotFound,
    #[error("Plugin tool timed out after 60 seconds.")]
    TimedOut,
    #[error("Plugin tool output exceeded 1 MB.")]
    OutputLimit,
    #[error("Plugin tool was interrupted.")]
    Interrupted,
    #[error("Plugin state could not be saved: {0}")]
    State(String),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default)]
    pub tools: Vec<PluginTool>,
    #[serde(default)]
    pub skills: Vec<PluginSkill>,
    #[serde(default)]
    pub mcp: Vec<McpServer>,
    #[serde(default)]
    pub panels: Vec<PluginPanel>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginTool {
    pub name: String,
    pub description: String,
    pub command: Vec<String>,
    pub input_schema: Value,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSkill {
    pub name: String,
    pub description: String,
    pub path: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginPanel {
    pub id: String,
    pub title: String,
    pub path: String,
}

#[derive(Clone, Debug)]
pub struct LoadedPlugin {
    pub root: PathBuf,
    pub manifest: PluginManifest,
}

#[derive(Clone, Debug)]
pub struct SkillSource {
    pub name: String,
    pub description: String,
    pub root: PathBuf,
    pub path: String,
    pub body: Option<&'static str>,
}

#[derive(Serialize)]
pub struct PluginView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub tools: Vec<ToolView>,
    pub skills: Vec<PluginSkill>,
    pub mcp: Vec<McpView>,
    pub panels: Vec<PluginPanel>,
}

#[derive(Serialize)]
pub struct ToolView {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Serialize)]
pub struct McpView {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub transport: &'static str,
}

impl PluginView {
    pub fn new(manifest: PluginManifest, enabled: bool) -> Self {
        Self {
            id: manifest.id,
            name: manifest.name,
            version: manifest.version,
            description: manifest.description,
            enabled,
            tools: manifest
                .tools
                .into_iter()
                .map(|tool| ToolView {
                    name: tool.name,
                    description: tool.description,
                    input_schema: tool.input_schema,
                })
                .collect(),
            skills: manifest.skills,
            mcp: manifest
                .mcp
                .into_iter()
                .map(|server| McpView {
                    id: server.id,
                    name: server.name,
                    enabled: server.enabled,
                    transport: match server.transport {
                        crate::store::McpTransport::Stdio { .. } => "stdio",
                        crate::store::McpTransport::Http { .. } => "http",
                    },
                })
                .collect(),
            panels: manifest.panels,
        }
    }
}

pub async fn read_manifest(directory: &Path) -> Result<PluginManifest, PluginError> {
    let root = fs::canonicalize(directory).await?;
    if !root.is_dir() {
        return Err(PluginError::Invalid(
            "Plugin path must be a directory.".into(),
        ));
    }
    let path = root.join(MANIFEST_NAME);
    let metadata = fs::symlink_metadata(&path).await?;
    if !metadata.is_file() {
        return Err(PluginError::Invalid(
            "capri-plugin.json must be a regular file.".into(),
        ));
    }
    if metadata.len() > MANIFEST_LIMIT {
        return Err(PluginError::Invalid(
            "capri-plugin.json must be smaller than 256 KB.".into(),
        ));
    }
    let bytes = fs::read(path).await?;
    let manifest: PluginManifest = serde_json::from_slice(&bytes)
        .map_err(|error| PluginError::Invalid(format!("Invalid capri-plugin.json: {error}")))?;
    validate_manifest(&root, &manifest).await?;
    Ok(manifest)
}

async fn validate_manifest(root: &Path, manifest: &PluginManifest) -> Result<(), PluginError> {
    if !valid_id(&manifest.id) {
        return Err(PluginError::Invalid(
            "Plugin id must match ^[a-z0-9][a-z0-9-]{0,63}$.".into(),
        ));
    }
    if manifest.name.trim().is_empty()
        || manifest.version.trim().is_empty()
        || manifest.description.trim().is_empty()
    {
        return Err(PluginError::Invalid(
            "Plugin name, version, and description are required.".into(),
        ));
    }
    let mut names = HashSet::new();
    for tool in &manifest.tools {
        if !valid_tool_name(&tool.name) {
            return Err(PluginError::Invalid(format!(
                "Invalid tool name '{}'.",
                tool.name
            )));
        }
        if !names.insert(&tool.name) {
            return Err(PluginError::Invalid(format!(
                "Duplicate tool name '{}'.",
                tool.name
            )));
        }
        if tool.command.is_empty() || tool.command.iter().any(|part| part.is_empty()) {
            return Err(PluginError::Invalid(format!(
                "Tool '{}' must have a non-empty command.",
                tool.name
            )));
        }
        if !tool.input_schema.is_object() {
            return Err(PluginError::Invalid(format!(
                "Tool '{}' input_schema must be a JSON object.",
                tool.name
            )));
        }
    }
    let mut skills = HashSet::new();
    for skill in &manifest.skills {
        if skill.name.trim().is_empty() || !skills.insert(&skill.name) {
            return Err(PluginError::Invalid(
                "Skill names must be non-empty and unique.".into(),
            ));
        }
        validate_file_path(root, &skill.path).await?;
    }
    let mut panels = HashSet::new();
    for panel in &manifest.panels {
        if panel.id.trim().is_empty() || !panels.insert(&panel.id) {
            return Err(PluginError::Invalid(
                "Panel ids must be non-empty and unique.".into(),
            ));
        }
        validate_file_path(root, &panel.path).await?;
    }
    let mut server_ids = HashSet::new();
    for server in &manifest.mcp {
        if server.id.trim().is_empty() || !server_ids.insert(&server.id) {
            return Err(PluginError::Invalid(
                "MCP server ids must be non-empty and unique.".into(),
            ));
        }
        let mut validated = server.clone();
        crate::mcp::validate_server(&mut validated)
            .map_err(|error| PluginError::Invalid(format!("Invalid MCP server: {error}")))?;
    }
    Ok(())
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && value
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

fn valid_tool_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 48
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

async fn validate_file_path(root: &Path, value: &str) -> Result<PathBuf, PluginError> {
    let path = Path::new(value);
    if value.is_empty()
        || path.is_absolute()
        || value.contains('\\')
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(PluginError::Invalid(format!(
            "Plugin path '{value}' must be relative and cannot contain '..'."
        )));
    }
    let resolved = fs::canonicalize(root.join(path))
        .await
        .map_err(|_| PluginError::Invalid(format!("Plugin path '{value}' does not exist.")))?;
    if !resolved.starts_with(root) || !resolved.is_file() {
        return Err(PluginError::Invalid(format!(
            "Plugin path '{value}' must resolve to a file inside the plugin folder."
        )));
    }
    Ok(resolved)
}

pub async fn install(
    store: &Store,
    source: &Path,
    replace: bool,
) -> Result<PluginView, PluginError> {
    let source = fs::canonicalize(source).await?;
    let manifest = read_manifest(&source).await?;
    let data_dir = fs::canonicalize(store.data_dir()).await?;
    let plugins_root = store.data_dir().join("plugins");
    fs::create_dir_all(&plugins_root).await?;
    if fs::symlink_metadata(&plugins_root)
        .await?
        .file_type()
        .is_symlink()
    {
        return Err(PluginError::Invalid(
            "Plugin storage cannot be a symlink.".into(),
        ));
    }
    let plugins_root = fs::canonicalize(plugins_root).await?;
    if !plugins_root.starts_with(&data_dir) {
        return Err(PluginError::Invalid(
            "Plugin storage must remain inside the Capri data directory.".into(),
        ));
    }
    let destination = plugins_root.join(&manifest.id);
    let existing = fs::symlink_metadata(&destination).await;
    if existing.is_ok() && !replace {
        return Err(PluginError::Exists);
    }
    if existing
        .as_ref()
        .is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        return Err(PluginError::Invalid(
            "Existing plugin path cannot be a symlink.".into(),
        ));
    }
    if let Err(error) = &existing
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(std::io::Error::new(error.kind(), error.to_string()).into());
    }

    let temporary = plugins_root.join(format!(".{}.{}.tmp", manifest.id, Uuid::new_v4()));
    if let Err(error) = copy_tree(&source, &temporary).await {
        let _ = fs::remove_dir_all(&temporary).await;
        return Err(error);
    }
    if let Err(error) = read_manifest(&temporary).await {
        let _ = fs::remove_dir_all(&temporary).await;
        return Err(error);
    }
    let backup = plugins_root.join(format!(".{}.{}.old", manifest.id, Uuid::new_v4()));
    if existing.is_ok() {
        fs::rename(&destination, &backup).await?;
    }
    if let Err(error) = fs::rename(&temporary, &destination).await {
        if existing.is_ok() {
            let _ = fs::rename(&backup, &destination).await;
        }
        let _ = fs::remove_dir_all(&temporary).await;
        return Err(error.into());
    }
    if existing.is_ok() {
        fs::remove_dir_all(backup).await?;
    }

    let mut state = store.state.lock().await;
    let enabled = state
        .plugins
        .iter()
        .find(|plugin| plugin.id == manifest.id)
        .is_some_and(|plugin| plugin.enabled);
    state.plugins.retain(|plugin| plugin.id != manifest.id);
    state.plugins.push(PluginRecord {
        id: manifest.id.clone(),
        enabled,
    });
    store
        .save(&state)
        .await
        .map_err(|error| PluginError::State(error.to_string()))?;
    Ok(PluginView::new(manifest, enabled))
}

async fn copy_tree(source: &Path, destination: &Path) -> Result<(), PluginError> {
    fs::create_dir(destination).await?;
    let mut entries = fs::read_dir(source).await?;
    while let Some(entry) = entries.next_entry().await? {
        let source_path = entry.path();
        let target_path = destination.join(entry.file_name());
        let metadata = fs::symlink_metadata(&source_path).await?;
        if metadata.file_type().is_symlink() {
            return Err(PluginError::Invalid(
                "Plugin folders cannot contain symlinks.".into(),
            ));
        }
        if metadata.is_dir() {
            Box::pin(copy_tree(&source_path, &target_path)).await?;
        } else if metadata.is_file() {
            fs::copy(source_path, target_path).await?;
        }
    }
    Ok(())
}

pub async fn list(store: &Store) -> Result<Vec<PluginView>, PluginError> {
    let records = store.state.lock().await.plugins.clone();
    let mut views = Vec::new();
    for record in records {
        let directory = installed_plugin_dir(store, &record.id).await?;
        let manifest = read_manifest(&directory).await?;
        views.push(PluginView::new(manifest, record.enabled));
    }
    Ok(views)
}

pub async fn enabled(store: &Store, notes: &mut Vec<String>) -> Vec<LoadedPlugin> {
    let records = store.state.lock().await.plugins.clone();
    let mut plugins = Vec::new();
    for record in records.into_iter().filter(|record| record.enabled) {
        let root = match installed_plugin_dir(store, &record.id).await {
            Ok(root) => root,
            Err(error) => {
                notes.push(format!("Plugin {}: {error}", record.id));
                continue;
            }
        };
        match read_manifest(&root).await {
            Ok(manifest) if manifest.id == record.id => {
                plugins.push(LoadedPlugin { root, manifest })
            }
            Ok(_) => notes.push(format!(
                "Plugin {}: manifest id does not match its folder.",
                record.id
            )),
            Err(error) => notes.push(format!("Plugin {}: {error}", record.id)),
        }
    }
    plugins
}

pub async fn skill_sources(store: &Store, notes: &mut Vec<String>) -> Vec<SkillSource> {
    let mut skills = vec![SkillSource {
        name: "plugin-development".into(),
        description: "Create Capri plugins with tools, skills, MCP servers, and panels.".into(),
        root: PathBuf::new(),
        path: String::new(),
        body: Some(include_str!("../skills/plugin-development/SKILL.md")),
    }];
    for plugin in enabled(store, notes).await {
        for skill in plugin.manifest.skills {
            skills.push(SkillSource {
                name: skill.name,
                description: skill.description,
                root: plugin.root.clone(),
                path: skill.path,
                body: None,
            });
        }
    }
    let root = std::env::var_os("CAPRI_SKILLS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("skills"));
    let Ok(mut entries) = fs::read_dir(&root).await else {
        return skills;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("md") {
            continue;
        }
        let Ok(contents) = fs::read_to_string(&path).await else {
            continue;
        };
        if contents.len() > 256 * 1024 {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
            continue;
        };
        let description = contents
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or(name)
            .trim()
            .trim_start_matches('#')
            .trim()
            .to_owned();
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        skills.push(SkillSource {
            name: name.to_owned(),
            description,
            root: root.clone(),
            path: file_name.to_owned(),
            body: None,
        });
    }
    skills
}

pub async fn resolve_project_plugin_path(
    project_dir: &Path,
    relative: &str,
) -> Result<PathBuf, PluginError> {
    let relative_path = Path::new(relative);
    if relative_path.is_absolute()
        || relative_path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(PluginError::Invalid(
            "Plugin path must be a project-relative folder.".into(),
        ));
    }
    let project_dir = fs::canonicalize(project_dir).await?;
    let resolved = fs::canonicalize(project_dir.join(relative_path)).await?;
    if !resolved.starts_with(&project_dir) || !resolved.is_dir() {
        return Err(PluginError::Invalid(
            "Plugin path must resolve to a folder inside the project.".into(),
        ));
    }
    Ok(resolved)
}

pub async fn installed_manifest(
    store: &Store,
    id: &str,
) -> Result<(PathBuf, PluginManifest), PluginError> {
    let directory = installed_plugin_dir(store, id).await?;
    let manifest = read_manifest(&directory).await?;
    Ok((directory, manifest))
}

pub async fn inspect(store: &Store, id: &str) -> Result<PluginView, PluginError> {
    let record = store
        .state
        .lock()
        .await
        .plugins
        .iter()
        .find(|plugin| plugin.id == id)
        .cloned()
        .ok_or(PluginError::NotFound)?;
    let manifest = read_manifest(&installed_plugin_dir(store, id).await?).await?;
    Ok(PluginView::new(manifest, record.enabled))
}

async fn installed_plugin_dir(store: &Store, id: &str) -> Result<PathBuf, PluginError> {
    if !valid_id(id) {
        return Err(PluginError::NotFound);
    }
    let data_dir = fs::canonicalize(store.data_dir()).await?;
    let plugins = store.data_dir().join("plugins");
    let metadata = fs::symlink_metadata(&plugins).await?;
    if metadata.file_type().is_symlink() {
        return Err(PluginError::Invalid(
            "Plugin storage cannot be a symlink.".into(),
        ));
    }
    let plugins = fs::canonicalize(plugins).await?;
    if !plugins.starts_with(&data_dir) {
        return Err(PluginError::Invalid(
            "Plugin storage must remain inside the Capri data directory.".into(),
        ));
    }
    let path = plugins.join(id);
    let metadata = fs::symlink_metadata(&path).await?;
    if metadata.file_type().is_symlink() {
        return Err(PluginError::Invalid(
            "Plugin folder cannot be a symlink.".into(),
        ));
    }
    let path = fs::canonicalize(path).await?;
    if !path.starts_with(&plugins) || !path.is_dir() {
        return Err(PluginError::Invalid(
            "Plugin folder must remain inside plugin storage.".into(),
        ));
    }
    Ok(path)
}

pub async fn toggle(store: &Store, id: &str, enabled: bool) -> Result<(), PluginError> {
    let mut state = store.state.lock().await;
    let record = state
        .plugins
        .iter_mut()
        .find(|plugin| plugin.id == id)
        .ok_or(PluginError::NotFound)?;
    record.enabled = enabled;
    store
        .save(&state)
        .await
        .map_err(|error| PluginError::State(error.to_string()))
}

pub async fn remove(store: &Store, id: &str) -> Result<(), PluginError> {
    let mut state = store.state.lock().await;
    if !state.plugins.iter().any(|plugin| plugin.id == id) {
        return Err(PluginError::NotFound);
    }
    let directory = installed_plugin_dir(store, id).await?;
    fs::remove_dir_all(directory).await?;
    let old_len = state.plugins.len();
    state.plugins.retain(|plugin| plugin.id != id);
    if old_len == state.plugins.len() {
        return Err(PluginError::NotFound);
    }
    store
        .save(&state)
        .await
        .map_err(|error| PluginError::State(error.to_string()))
}

pub async fn reload(store: &Store) -> Result<Vec<PluginView>, PluginError> {
    list(store).await
}

pub async fn panel_html(store: &Store, id: &str, panel_id: &str) -> Result<String, PluginError> {
    let view = inspect(store, id).await?;
    let panel = view
        .panels
        .into_iter()
        .find(|panel| panel.id == panel_id)
        .ok_or(PluginError::NotFound)?;
    let directory = installed_plugin_dir(store, id).await?;
    let path = validate_file_path(&directory, &panel.path).await?;
    let metadata = fs::metadata(&path).await?;
    if metadata.len() > 1024 * 1024 {
        return Err(PluginError::Invalid(
            "Plugin panel HTML must be smaller than 1 MB.".into(),
        ));
    }
    Ok(fs::read_to_string(path).await?)
}

pub async fn skill_body(root: &Path, path: &str) -> Result<String, PluginError> {
    let root = fs::canonicalize(root).await?;
    let path = validate_file_path(&root, path).await?;
    let metadata = fs::metadata(&path).await?;
    if metadata.len() > 256 * 1024 {
        return Err(PluginError::Invalid(
            "Skill markdown must be smaller than 256 KB.".into(),
        ));
    }
    Ok(fs::read_to_string(path).await?)
}

pub async fn run_tool(
    plugin_dir: &Path,
    tool: &PluginTool,
    project_dir: &Path,
    args: &Value,
    cancellation: &CancellationToken,
) -> Result<String, PluginError> {
    run_tool_with_limits(
        plugin_dir,
        tool,
        project_dir,
        args,
        cancellation,
        TOOL_TIMEOUT,
        TOOL_OUTPUT_LIMIT,
    )
    .await
}

async fn run_tool_with_limits(
    plugin_dir: &Path,
    tool: &PluginTool,
    project_dir: &Path,
    args: &Value,
    cancellation: &CancellationToken,
    timeout: Duration,
    output_limit: usize,
) -> Result<String, PluginError> {
    let plugin_dir = fs::canonicalize(plugin_dir).await?;
    let program = tool
        .command
        .first()
        .ok_or_else(|| PluginError::Invalid("Tool command is empty.".into()))?;
    let program_path = Path::new(program);
    let executable =
        if program_path.components().count() > 1 || program.contains('/') || program.contains('\\')
        {
            validate_file_path(&plugin_dir, program).await?
        } else {
            PathBuf::from(program)
        };
    let mut command_args = Vec::with_capacity(tool.command.len().saturating_sub(1));
    for argument in tool.command.iter().skip(1) {
        if let Some(relative) = argument.strip_prefix("${PLUGIN_DIR}/") {
            let path = validate_file_path(&plugin_dir, relative).await?;
            command_args.push(path.to_string_lossy().into_owned());
        } else {
            command_args.push(argument.clone());
        }
    }
    let mut command = Command::new(executable);
    command
        .args(command_args)
        .current_dir(project_dir)
        .env("PLUGIN_DIR", &plugin_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| PluginError::Invalid("Tool stdin is unavailable.".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| PluginError::Invalid("Tool stdout is unavailable.".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| PluginError::Invalid("Tool stderr is unavailable.".into()))?;
    let input = serde_json::to_vec(args)
        .map_err(|error| PluginError::Invalid(format!("Tool arguments are invalid: {error}")))?;
    let output = async move {
        let write = async move {
            stdin.write_all(&input).await?;
            stdin.shutdown().await?;
            Ok::<(), PluginError>(())
        };
        let read = async move {
            let (stdout, stderr) = tokio::try_join!(
                read_capped(stdout, output_limit),
                read_capped(stderr, output_limit)
            )?;
            let status = child.wait().await?;
            Ok::<_, PluginError>((status, stdout, stderr))
        };
        tokio::try_join!(write, read).map(|(_, result)| result)
    };
    let (status, stdout, stderr) = tokio::select! {
        _ = cancellation.cancelled() => return Err(PluginError::Interrupted),
        _ = tokio::time::sleep(timeout) => return Err(PluginError::TimedOut),
        result = output => result?,
    };
    if stdout.len().saturating_add(stderr.len()) > output_limit {
        return Err(PluginError::OutputLimit);
    }
    let mut output = String::from_utf8_lossy(&stdout).into_owned();
    if !status.success() {
        let error = String::from_utf8_lossy(&stderr);
        if !error.is_empty() {
            if !output.is_empty() {
                output.push('\n');
            }
            output.push_str(&error);
        }
        return Err(PluginError::Invalid(if output.is_empty() {
            format!("Plugin tool exited with {status}.")
        } else {
            output
        }));
    }
    let text = match serde_json::from_slice::<Value>(&stdout) {
        Ok(value) => value.to_string(),
        Err(_) => output,
    };
    Ok(text)
}

async fn read_capped<R: AsyncRead + Unpin>(
    mut reader: R,
    output_limit: usize,
) -> Result<Vec<u8>, PluginError> {
    let mut output = Vec::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let count = reader.read(&mut buffer).await?;
        if count == 0 {
            return Ok(output);
        }
        if output.len().saturating_add(count) > output_limit {
            return Err(PluginError::OutputLimit);
        }
        output.extend_from_slice(&buffer[..count]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    async fn make_plugin(root: &Path, manifest: Value) {
        fs::create_dir_all(root).await.expect("plugin directory");
        fs::write(root.join("capri-plugin.json"), manifest.to_string())
            .await
            .expect("plugin manifest");
        fs::write(root.join("SKILL.md"), "Count words carefully.")
            .await
            .expect("skill");
        fs::write(root.join("panel.html"), "<p>Words</p>")
            .await
            .expect("panel");
    }

    fn manifest() -> Value {
        json!({
            "id":"word-count",
            "name":"Word Count",
            "version":"1.0.0",
            "description":"Counts words in a project file.",
            "tools":[{"name":"count_words","description":"Count words in a file.","command":["node","${PLUGIN_DIR}/count.mjs"],"input_schema":{"type":"object"}}],
            "skills":[{"name":"word-count-guide","description":"Use the word counter.","path":"SKILL.md"}],
            "mcp":[],
            "panels":[{"id":"summary","title":"Summary","path":"panel.html"}]
        })
    }

    #[tokio::test]
    async fn validates_manifest_and_path_boundaries() {
        let directory = tempdir().expect("temporary directory");
        let root = directory.path().join("plugin");
        make_plugin(&root, manifest()).await;
        assert_eq!(
            read_manifest(&root).await.expect("manifest").id,
            "word-count"
        );

        let mut value = manifest();
        value["id"] = json!("../escape");
        make_plugin(&root, value).await;
        assert!(
            read_manifest(&root)
                .await
                .unwrap_err()
                .to_string()
                .contains("id")
        );

        let mut value = manifest();
        value["skills"][0]["path"] = json!("../outside.md");
        make_plugin(&root, value).await;
        assert!(
            read_manifest(&root)
                .await
                .unwrap_err()
                .to_string()
                .contains("relative")
        );
    }

    #[tokio::test]
    async fn rejects_unknown_fields_and_accepts_the_shipped_example() {
        let directory = tempdir().expect("temporary directory");
        let root = directory.path().join("plugin");
        let mut value = manifest();
        value["unexpected"] = json!(true);
        make_plugin(&root, value).await;
        assert!(
            read_manifest(&root)
                .await
                .unwrap_err()
                .to_string()
                .contains("unknown field")
        );

        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins/word-count");
        assert_eq!(
            read_manifest(&example).await.expect("example plugin").id,
            "word-count"
        );
    }

    #[tokio::test]
    async fn rejects_duplicate_tool_names_and_oversized_manifest() {
        let directory = tempdir().expect("temporary directory");
        let root = directory.path().join("plugin");
        let mut value = manifest();
        let duplicate = value["tools"][0].clone();
        value["tools"]
            .as_array_mut()
            .expect("tools")
            .push(duplicate);
        make_plugin(&root, value).await;
        assert!(
            read_manifest(&root)
                .await
                .unwrap_err()
                .to_string()
                .contains("Duplicate")
        );

        let huge = format!(
            "{{\"id\":\"word-count\",\"name\":\"{}\"}}",
            "x".repeat(300_000)
        );
        fs::write(root.join("capri-plugin.json"), huge)
            .await
            .expect("large manifest");
        assert!(
            read_manifest(&root)
                .await
                .unwrap_err()
                .to_string()
                .contains("256 KB")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_symlink_escape() {
        let directory = tempdir().expect("temporary directory");
        let root = directory.path().join("plugin");
        make_plugin(&root, manifest()).await;
        let outside = directory.path().join("outside.md");
        fs::write(&outside, "outside").await.expect("outside file");
        std::os::unix::fs::symlink(&outside, root.join("escape.md")).expect("symlink");
        let mut value = manifest();
        value["skills"][0]["path"] = json!("escape.md");
        make_plugin(&root, value).await;
        assert!(
            read_manifest(&root)
                .await
                .unwrap_err()
                .to_string()
                .contains("inside")
        );
    }

    #[tokio::test]
    async fn installs_toggles_lists_reloads_and_removes_plugins() {
        let directory = tempdir().expect("temporary directory");
        let data = directory.path().join("data");
        let source = directory.path().join("source");
        make_plugin(&source, manifest()).await;
        let store = Store::open(&data).await.expect("store");
        let installed = install(&store, &source, false).await.expect("install");
        assert!(!installed.enabled);
        assert_eq!(list(&store).await.expect("list").len(), 1);
        assert!(install(&store, &source, false).await.is_err());
        toggle(&store, "word-count", true).await.expect("enable");
        let mut replacement = manifest();
        replacement["name"] = json!("Updated Word Count");
        make_plugin(&source, replacement).await;
        assert!(
            install(&store, &source, true)
                .await
                .expect("replace")
                .enabled
        );
        assert_eq!(
            inspect(&store, "word-count")
                .await
                .expect("updated plugin")
                .name,
            "Updated Word Count"
        );
        toggle(&store, "word-count", false).await.expect("disable");
        assert!(
            !inspect(&store, "word-count")
                .await
                .expect("inspect")
                .enabled
        );
        assert!(reload(&store).await.is_ok());
        remove(&store, "word-count").await.expect("remove");
        assert!(list(&store).await.expect("empty").is_empty());
    }

    #[tokio::test]
    async fn reads_skill_and_panel_bodies() {
        let directory = tempdir().expect("temporary directory");
        let source = directory.path().join("plugin");
        make_plugin(&source, manifest()).await;
        let store = Store::open(&directory.path().join("data"))
            .await
            .expect("store");
        install(&store, &source, false).await.expect("install");
        assert_eq!(
            skill_body(&store.data_dir().join("plugins/word-count"), "SKILL.md")
                .await
                .expect("skill body"),
            "Count words carefully."
        );
        assert_eq!(
            panel_html(&store, "word-count", "summary")
                .await
                .expect("panel"),
            "<p>Words</p>"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_tool_with_json_input_and_handles_failures_limits_and_interrupts() {
        let directory = tempdir().expect("temporary directory");
        let root = directory.path().to_path_buf();
        let project = root.join("project");
        fs::create_dir(&project).await.expect("project");
        let token = CancellationToken::new();
        let tool = PluginTool {
            name: "test".into(),
            description: String::new(),
            command: vec![
                "node".into(),
                "-e".into(),
                "let s='';process.stdin.setEncoding('utf8');process.stdin.on('data',x=>s+=x);process.stdin.on('end',()=>process.stdout.write(JSON.stringify({got:JSON.parse(s).value})))".into(),
            ],
            input_schema: json!({"type":"object"}),
        };
        assert_eq!(
            run_tool_with_limits(
                &root,
                &tool,
                &project,
                &json!({"value":7}),
                &token,
                TOOL_TIMEOUT,
                1024
            )
            .await
            .expect("tool result"),
            r#"{"got":7}"#
        );

        let nonzero = PluginTool {
            command: vec!["sh".into(), "-c".into(), "echo failed >&2; exit 2".into()],
            ..tool.clone()
        };
        assert!(
            run_tool_with_limits(
                &root,
                &nonzero,
                &project,
                &json!({}),
                &token,
                TOOL_TIMEOUT,
                1024
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("failed")
        );

        let timeout = PluginTool {
            command: vec!["sh".into(), "-c".into(), "sleep 1".into()],
            ..tool.clone()
        };
        assert!(matches!(
            run_tool_with_limits(
                &root,
                &timeout,
                &project,
                &json!({}),
                &token,
                Duration::from_millis(20),
                1024
            )
            .await,
            Err(PluginError::TimedOut)
        ));

        let large = PluginTool {
            command: vec!["sh".into(), "-c".into(), "head -c 2048 /dev/zero".into()],
            ..tool.clone()
        };
        let oversized = run_tool_with_limits(
            &root,
            &large,
            &project,
            &json!({}),
            &token,
            TOOL_TIMEOUT,
            1024,
        )
        .await;
        assert!(
            matches!(oversized, Err(PluginError::OutputLimit)),
            "{oversized:?}"
        );

        let interrupted = PluginTool {
            command: vec!["sh".into(), "-c".into(), "sleep 1".into()],
            ..tool
        };
        let cancel = token.child_token();
        let task_root = root.clone();
        let task_project = project.clone();
        let task_cancel = cancel.clone();
        let input = json!({});
        let task = tokio::spawn(async move {
            run_tool_with_limits(
                &task_root,
                &interrupted,
                &task_project,
                &input,
                &task_cancel,
                TOOL_TIMEOUT,
                1024,
            )
            .await
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel.cancel();
        assert!(matches!(
            task.await.expect("tool task"),
            Err(PluginError::Interrupted)
        ));
    }
}
