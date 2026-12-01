use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    Error, Result,
    mcp::{self, McpServerView},
    plugin,
    store::{McpServer, McpTransport, Store},
};

#[derive(Clone, Debug, Deserialize)]
pub struct InstallInput {
    pub preset: Option<String>,
    pub name: Option<String>,
    pub folder: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub server: Option<McpServer>,
}

#[derive(Serialize)]
pub struct AppServerView {
    #[serde(flatten)]
    pub server: McpServerView,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppSkillView {
    pub name: String,
    pub description: String,
    pub source: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
}

pub fn presets() -> Value {
    json!([
        {"id":"filesystem","name":"Filesystem","required":["folder"]},
        {"id":"github","name":"GitHub","required":["GITHUB_PERSONAL_ACCESS_TOKEN"]},
        {"id":"playwright","name":"Playwright","required":[]},
        {"id":"context7","name":"Context7","required":[]},
        {"id":"memory","name":"Memory","required":[]},
        {"id":"sequential-thinking","name":"Sequential thinking","required":[]},
        {"id":"custom","name":"Custom","required":[]}
    ])
}

pub fn expand_preset(input: InstallInput) -> Result<McpServer> {
    if let Some(server) = input.server {
        if input.preset.as_deref() != Some("custom") {
            return Err(Error::Invalid("A custom server config is only allowed with the Custom preset.".into()));
        }
        let mut server = server;
        if server.id.is_empty() {
            server.id = format!("mcp-{}", Uuid::new_v4().simple());
        }
        mcp::validate_server(&mut server)?;
        return Ok(server);
    }

    let preset = input
        .preset
        .as_deref()
        .ok_or_else(|| Error::Invalid("Choose an MCP preset.".into()))?;
    let id = format!("mcp-{}", Uuid::new_v4().simple());
    let (default_name, package, package_args, required_env) = match preset {
        "filesystem" => {
            let folder = input
                .folder
                .as_deref()
                .map(str::trim)
                .filter(|folder| !folder.is_empty())
                .ok_or_else(|| Error::Invalid("Choose a project folder for Filesystem.".into()))?;
            let folder = std::fs::canonicalize(folder)
                .map_err(|_| Error::Invalid("Filesystem folder was not found.".into()))?;
            if !folder.is_dir() {
                return Err(Error::Invalid("Filesystem path must be a folder.".into()));
            }
            (
                "Filesystem",
                "@modelcontextprotocol/server-filesystem",
                vec![folder.to_string_lossy().into_owned()],
                None,
            )
        }
        "github" => (
            "GitHub",
            "@modelcontextprotocol/server-github",
            Vec::new(),
            Some("GITHUB_PERSONAL_ACCESS_TOKEN"),
        ),
        "playwright" => ("Playwright", "@playwright/mcp@latest", Vec::new(), None),
        "context7" => ("Context7", "@upstash/context7-mcp", Vec::new(), None),
        "memory" => ("Memory", "@modelcontextprotocol/server-memory", Vec::new(), None),
        "sequential-thinking" => (
            "Sequential thinking",
            "@modelcontextprotocol/server-sequential-thinking",
            Vec::new(),
            None,
        ),
        _ => return Err(Error::Invalid("Unknown MCP preset.".into())),
    };
    if let Some(required) = required_env
        && input.env.get(required).is_none_or(|value| value.trim().is_empty())
    {
        return Err(Error::Invalid(format!("{required} is required.")));
    }
    let mut args = vec!["-y".into(), package.into()];
    args.extend(package_args);
    let mut server = McpServer {
        id,
        name: input.name.filter(|name| !name.trim().is_empty()).unwrap_or_else(|| default_name.into()),
        enabled: true,
        transport: McpTransport::Stdio {
            command: "npx".into(),
            args,
            env: input.env,
        },
    };
    mcp::validate_server(&mut server)?;
    Ok(server)
}

pub async fn install(store: &Store, input: InstallInput) -> Result<McpServer> {
    let server = expand_preset(input)?;
    let mut state = store.state.lock().await;
    if state.mcp_servers.iter().any(|current| current.id == server.id) {
        return Err(Error::Invalid("An MCP server with that ID already exists.".into()));
    }
    state.mcp_servers.push(server.clone());
    if let Err(error) = store.save(&state).await {
        state.mcp_servers.retain(|current| current.id != server.id);
        return Err(error);
    }
    Ok(server)
}

pub async fn toggle(store: &Store, id: &str, enabled: bool) -> Result<()> {
    let mut state = store.state.lock().await;
    let server = state
        .mcp_servers
        .iter_mut()
        .find(|server| server.id == id)
        .ok_or_else(|| Error::NotFound("MCP server not found.".into()))?;
    let previous = server.enabled;
    server.enabled = enabled;
    if let Err(error) = store.save(&state).await {
        if let Some(server) = state.mcp_servers.iter_mut().find(|server| server.id == id) {
            server.enabled = previous;
        }
        return Err(error);
    }
    Ok(())
}

pub async fn remove(store: &Store, id: &str) -> Result<()> {
    let mut state = store.state.lock().await;
    let index = state
        .mcp_servers
        .iter()
        .position(|server| server.id == id)
        .ok_or_else(|| Error::NotFound("MCP server not found.".into()))?;
    let removed = state.mcp_servers.remove(index);
    if let Err(error) = store.save(&state).await {
        state.mcp_servers.insert(index, removed);
        return Err(error);
    }
    Ok(())
}

pub async fn list(store: &Store) -> Result<(Vec<AppServerView>, Vec<AppSkillView>)> {
    let configured = store.state.lock().await.mcp_servers.clone();
    let mut servers = configured
        .iter()
        .map(|server| AppServerView {
            server: server.view(),
            source: "Capri".into(),
            plugin_id: None,
        })
        .collect::<Vec<_>>();
    let plugins = plugin::list(store)
        .await
        .map_err(|error| Error::Invalid(error.to_string()))?;
    for plugin in &plugins {
        servers.extend(plugin.mcp.iter().map(|server| AppServerView {
            server: McpServerView {
                id: server.id.clone(),
                name: server.name.clone(),
                enabled: plugin.enabled && server.enabled,
                transport: match server.transport {
                    "stdio" => mcp::McpTransportView::Stdio {
                        command: String::new(),
                        args: Vec::new(),
                        env_keys: Vec::new(),
                    },
                    _ => mcp::McpTransportView::Http {
                        url: String::new(),
                        header_keys: Vec::new(),
                    },
                },
            },
            source: format!("Plugin · {}", plugin.id),
            plugin_id: Some(plugin.id.clone()),
        }));
    }
    let mut notes = Vec::new();
    let plugin_root = store.data_dir().join("plugins");
    let skills = plugin::skill_sources(store, &mut notes)
        .await
        .into_iter()
        .filter(|skill| !skill.root.starts_with(&plugin_root))
        .map(|skill| AppSkillView {
            name: skill.name,
            description: skill.description,
            source: "Built-in".into(),
            enabled: true,
            plugin_id: None,
        })
        .chain(plugins.into_iter().flat_map(|plugin| {
            let plugin_id = plugin.id;
            let enabled = plugin.enabled;
            plugin.skills.into_iter().map(move |skill| AppSkillView {
                name: skill.name,
                description: skill.description,
                source: format!("Plugin · {plugin_id}"),
                enabled,
                plugin_id: Some(plugin_id.clone()),
            })
        }))
        .collect();
    Ok((servers, skills))
}

pub async fn tools(store: &Store, id: &str) -> Result<Vec<Value>> {
    let server = store
        .state
        .lock()
        .await
        .mcp_servers
        .iter()
        .find(|server| server.id == id)
        .cloned()
        .ok_or_else(|| Error::NotFound("MCP server not found.".into()))?;
    let connection = mcp::connect(&server).await?;
    let tools = mcp::list_tools(&connection).await?;
    Ok(tools
        .into_iter()
        .map(|tool| {
            json!({
                "name":tool.name,
                "description":tool.description.unwrap_or_default()
            })
        })
        .collect())
}

pub fn missing_required_env(preset: &str, env: &BTreeMap<String, String>) -> Option<&'static str> {
    match preset {
        "github" if env.get("GITHUB_PERSONAL_ACCESS_TOKEN").is_none_or(|value| value.trim().is_empty()) => {
            Some("GITHUB_PERSONAL_ACCESS_TOKEN")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::McpTransport;

    #[test]
    fn preset_commands_use_npx_and_expected_arguments() {
        let server = expand_preset(InstallInput {
            preset: Some("memory".into()),
            name: None,
            folder: None,
            env: BTreeMap::new(),
            server: None,
        })
        .expect("memory preset");
        let McpTransport::Stdio { command, args, .. } = server.transport else {
            panic!("stdio preset");
        };
        assert_eq!(command, "npx");
        assert_eq!(args, ["-y", "@modelcontextprotocol/server-memory"]);

        let server = expand_preset(InstallInput {
            preset: Some("playwright".into()),
            name: None,
            folder: None,
            env: BTreeMap::new(),
            server: None,
        })
        .expect("playwright preset");
        let McpTransport::Stdio { args, .. } = server.transport else {
            panic!("stdio preset");
        };
        assert_eq!(args, ["-y", "@playwright/mcp@latest"]);
    }

    #[test]
    fn github_requires_its_token_and_custom_uses_the_mcp_shape() {
        let missing = expand_preset(InstallInput {
            preset: Some("github".into()),
            name: None,
            folder: None,
            env: BTreeMap::new(),
            server: None,
        });
        assert!(missing.is_err());
        assert_eq!(
            missing_required_env("github", &BTreeMap::new()),
            Some("GITHUB_PERSONAL_ACCESS_TOKEN")
        );

        let custom = expand_preset(InstallInput {
            preset: Some("custom".into()),
            name: None,
            folder: None,
            env: BTreeMap::new(),
            server: Some(McpServer {
                id: String::new(),
                name: "Custom".into(),
                enabled: true,
                transport: McpTransport::Http {
                    url: "https://example.test/mcp".into(),
                    headers: BTreeMap::new(),
                },
            }),
        })
        .expect("custom config");
        assert!(custom.id.starts_with("mcp-"));
    }

    #[tokio::test]
    async fn install_list_and_remove_never_echo_environment_values() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let mut env = BTreeMap::new();
        env.insert("GITHUB_PERSONAL_ACCESS_TOKEN".into(), "sensitive-value".into());
        let server = install(
            &store,
            InstallInput {
                preset: Some("github".into()),
                name: None,
                folder: None,
                env,
                server: None,
            },
        )
        .await
        .expect("install");
        let (servers, _) = list(&store).await.expect("apps list");
        let value = serde_json::to_string(&servers).expect("serialize views");
        assert!(!value.contains("sensitive-value"));
        assert!(value.contains("GITHUB_PERSONAL_ACCESS_TOKEN"));
        remove(&store, &server.id).await.expect("remove");
        assert!(store.state.lock().await.mcp_servers.is_empty());
    }
}
