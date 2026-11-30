use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{fs, sync::Mutex};
use uuid::Uuid;

use crate::Result;
use crate::provider::ProviderKind;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct State {
    pub providers: Vec<Provider>,
    pub threads: Vec<Thread>,
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub transport: McpTransport,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum McpTransport {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Provider {
    pub id: String,
    pub kind: ProviderKind,
    pub name: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub models: Vec<String>,
    pub cli: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RouteEntry {
    pub provider_id: String,
    pub model: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChatMessage {
    pub id: String,
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolRun>,
    pub created_at: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ToolRun {
    pub id: String,
    pub name: String,
    pub args: Value,
    pub ok: bool,
    pub output: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Thread {
    pub id: String,
    pub title: String,
    pub project_dir: Option<String>,
    #[serde(default)]
    pub auto_approve: bool,
    pub route: Vec<RouteEntry>,
    pub messages: Vec<ChatMessage>,
    pub created_at: u64,
    pub updated_at: u64,
}

impl Thread {
    pub fn new(title: String, project_dir: Option<String>, route: Vec<RouteEntry>) -> Self {
        let now = now_ms();
        Self {
            id: Uuid::new_v4().to_string(),
            title,
            project_dir,
            auto_approve: false,
            route,
            messages: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Clone)]
pub struct Store {
    pub state: Arc<Mutex<State>>,
    state_path: PathBuf,
}

impl Store {
    pub async fn open(data_dir: &Path) -> Result<Self> {
        fs::create_dir_all(data_dir).await?;
        let state_path = data_dir.join("state.json");
        let state = match fs::read(&state_path).await {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            state: Arc::new(Mutex::new(state)),
            state_path,
        })
    }

    pub async fn save(&self, state: &State) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(state)?;
        let temporary_path = self.state_path.with_extension("json.tmp");
        let mut options = fs::OpenOptions::new();
        options.create(true).truncate(true).write(true);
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
        tokio::io::AsyncWriteExt::write_all(&mut file, &bytes).await?;
        file.sync_all().await?;
        drop(file);
        fs::rename(temporary_path, &self.state_path).await?;
        Ok(())
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().min(u128::from(u64::MAX)) as u64
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ProviderView;

    #[tokio::test]
    async fn provider_state_round_trips_without_exposing_api_key() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("open store");
        let provider = Provider {
            id: "provider-id".into(),
            kind: ProviderKind::Openai,
            name: "Local".into(),
            base_url: Some("https://example.test/v1".into()),
            api_key: Some("private-key".into()),
            models: vec!["model-a".into()],
            cli: None,
        };
        {
            let mut state = store.state.lock().await;
            state.providers.push(provider);
            store.save(&state).await.expect("save state");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let permissions = std::fs::metadata(directory.path().join("state.json"))
                .expect("state metadata")
                .permissions();
            assert_eq!(permissions.mode() & 0o777, 0o600);
        }

        let reopened = Store::open(directory.path()).await.expect("reopen store");
        let state = reopened.state.lock().await;
        assert_eq!(state.providers[0].api_key.as_deref(), Some("private-key"));
        let view = ProviderView::from_provider(&state.providers[0], true);
        let json = serde_json::to_value(view).expect("serialize provider view");
        assert_eq!(json["has_key"], true);
        assert!(json.get("api_key").is_none());
    }
}
