use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{fs, sync::{Mutex, broadcast}};
use uuid::Uuid;

use crate::{Result, automation::Automation};
use crate::provider::ProviderKind;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct State {
    pub providers: Vec<Provider>,
    pub threads: Vec<Thread>,
    #[serde(default)]
    pub runs: Vec<GraphRun>,
    #[serde(default)]
    pub lanes: BTreeMap<String, Vec<RouteEntry>>,
    #[serde(default)]
    pub usage_ledger: Vec<UsageMark>,
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
    #[serde(default)]
    pub agents: Vec<Agent>,
    #[serde(default)]
    pub plugins: Vec<PluginRecord>,
    #[serde(default)]
    pub automations: Vec<Automation>,
    #[serde(default)]
    pub model_context_lengths: BTreeMap<String, BTreeMap<String, u64>>,
    #[serde(default)]
    pub model_prices: BTreeMap<String, BTreeMap<String, ModelPrice>>,
    #[serde(default)]
    pub project_scripts: BTreeMap<String, ProjectScripts>,
    #[serde(default)]
    pub voice: VoiceSettings,
    #[serde(default)]
    pub devin: Option<DevinSettings>,
    #[serde(default)]
    pub team: Option<TeamSettings>,
    #[serde(default)]
    pub sandbox: SandboxSettings,
    #[serde(default)]
    pub browser: BrowserSettings,
    #[serde(default = "default_auto_resume")]
    pub auto_resume: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            threads: Vec::new(),
            runs: Vec::new(),
            lanes: BTreeMap::new(),
            usage_ledger: Vec::new(),
            mcp_servers: Vec::new(),
            agents: Vec::new(),
            plugins: Vec::new(),
            automations: Vec::new(),
            model_context_lengths: BTreeMap::new(),
            model_prices: BTreeMap::new(),
            project_scripts: BTreeMap::new(),
            voice: VoiceSettings::default(),
            devin: None,
            team: None,
            sandbox: SandboxSettings::default(),
            browser: BrowserSettings::default(),
            auto_resume: true,
        }
    }
}

fn default_auto_resume() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Autonomy {
    Off,
    #[default]
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct SandboxSettings {
    pub enabled: bool,
    pub runtime: String,
    pub image: String,
    pub network: bool,
}

impl Default for SandboxSettings {
    fn default() -> Self {
        let path = std::env::var_os("PATH");
        let runtime = ["docker", "podman"]
            .into_iter()
            .find(|name| {
                path.as_ref().is_some_and(|path| {
                    std::env::split_paths(path).any(|directory| directory.join(name).is_file())
                })
            })
            .unwrap_or("docker");
        Self {
            enabled: false,
            runtime: runtime.into(),
            image: "node:22-bookworm".into(),
            network: false,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BrowserSettings {
    pub engine: BrowserEngine,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserEngine {
    #[default]
    Chrome,
    Lightpanda,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ProviderLimits {
    pub five_hour_tokens: Option<u64>,
    pub weekly_tokens: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct UsageMark {
    pub provider_id: String,
    pub at_ms: u64,
    pub tokens: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunMark {
    pub started_at: u64,
    pub status: String,
    pub reason: Option<String>,
    pub resumes: u32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct DevinSettings {
    pub api_key: String,
    pub org_id: String,
    pub bot_id: String,
    pub session_id: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct TeamSettings {
    pub server_url: String,
    pub token: String,
    pub display_name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct VoiceSettings {
    pub provider_id: Option<String>,
    pub model: String,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            provider_id: None,
            model: "whisper-1".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    #[default]
    Pending,
    InProgress,
    Done,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TodoItem {
    pub text: String,
    pub status: TodoStatus,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PluginRecord {
    pub id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Agent {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub avatar_rev: Option<u64>,
    pub system_prompt: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Build,
    Plan,
    Creator,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct ModelPrice {
    pub input_per_mtok: f64,
    pub output_per_mtok: f64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    #[serde(default)]
    pub cost: Option<f64>,
    #[serde(skip)]
    pub billed_input: Option<std::num::NonZeroU64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Image {
    pub media_type: String,
    pub data: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FileChange {
    pub path: String,
    pub before: Option<String>,
    pub after: String,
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
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub models: Vec<String>,
    #[serde(default)]
    pub prices: BTreeMap<String, ModelPrice>,
    pub cli: Option<String>,
    #[serde(default)]
    pub pool: Option<String>,
    #[serde(default)]
    pub limits: Option<ProviderLimits>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ThreadWorktree {
    pub repo: String,
    pub branch: String,
    pub path: String,
    pub base: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ProjectScripts {
    pub setup: String,
    pub run: String,
    #[serde(default)]
    pub check: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SetupNotice {
    pub status: String,
    pub output: String,
}

fn enabled_by_default() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RouteEntry {
    pub provider_id: String,
    pub model: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct GraphRun {
    pub id: String,
    pub agent_id: String,
    pub thread_id: String,
    pub title: String,
    pub goal: String,
    pub cwd: Option<String>,
    pub check: Option<String>,
    pub state: String,
    pub nodes: Vec<GraphNode>,
    pub started: u64,
    pub updated: u64,
    pub ended: Option<u64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    pub prompt: String,
    pub deps: Vec<String>,
    pub lane: Option<String>,
    pub role: String,
    pub repair_of: Option<String>,
    pub state: String,
    pub attempts: Vec<GraphAttempt>,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub child_thread_id: Option<String>,
    pub summary: Option<String>,
    pub comments: Vec<GraphComment>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct GraphAttempt {
    pub n: u32,
    pub outcome: String,
    pub reason: Option<String>,
    pub started: Option<u64>,
    pub ended: Option<u64>,
    pub lane: Option<String>,
    pub model: Option<String>,
    pub turn_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GraphComment {
    pub author: String,
    pub text: String,
    pub at: u64,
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
    #[serde(default)]
    pub auto: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Image>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<FileChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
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
    #[serde(default)]
    pub autonomy: Autonomy,
    #[serde(default)]
    pub shared: bool,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<ThreadWorktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_notice: Option<SetupNotice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunMark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<Goal>,
    #[serde(default = "default_true")]
    pub check_loop: bool,
    #[serde(default)]
    pub check_rounds: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare_group: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub todos: Vec<TodoItem>,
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
            autonomy: Autonomy::Low,
            shared: false,
            mode: Mode::Build,
            effort: None,
            agent_id: None,
            automation_id: None,
            parent_thread_id: None,
            worktree: None,
            port: None,
            setup_notice: None,
            run: None,
            goal: None,
            check_loop: true,
            check_rounds: 0,
            compare_group: None,
            todos: Vec::new(),
            route,
            messages: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GoalStatus {
    #[default]
    Active,
    Met,
    Stopped,
    Exhausted,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Goal {
    pub objective: String,
    #[serde(default)]
    pub check: Option<String>,
    #[serde(default = "default_goal_max_turns")]
    pub max_turns: u32,
    #[serde(default)]
    pub turns: u32,
    #[serde(default)]
    pub status: GoalStatus,
    #[serde(default)]
    pub last_check: Option<String>,
}

fn default_goal_max_turns() -> u32 {
    20
}

fn default_true() -> bool {
    true
}

#[derive(Clone)]
pub struct Store {
    pub state: Arc<Mutex<State>>,
    state_path: PathBuf,
    data_dir: PathBuf,
    events: broadcast::Sender<Value>,
}

impl Store {
    pub async fn open(data_dir: &Path) -> Result<Self> {
        fs::create_dir_all(data_dir).await?;
        let state_path = data_dir.join("state.json");
        let mut state: State = match fs::read(&state_path).await {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(error) => return Err(error.into()),
        };
        normalize_legacy_thread_access(&mut state);
        let now = now_seconds();
        state.runs.sort_by(|left, right| {
            right.started.cmp(&left.started).then_with(|| right.updated.cmp(&left.updated))
        });
        let runs_before_truncate = state.runs.len();
        state.runs.truncate(100);
        let mut runs_changed = state.runs.len() != runs_before_truncate;
        for run in &mut state.runs {
            if run.state != "running" {
                continue;
            }
            run.state = "cancelled".into();
            run.ended = Some(now);
            run.updated = now;
            for node in &mut run.nodes {
                if node.state == "running" || node.state == "waiting" {
                    node.state = "cancelled".into();
                    node.summary = Some("Capri restarted".into());
                }
            }
            runs_changed = true;
        }
        let (events, _) = broadcast::channel(256);
        let store = Self {
            state: Arc::new(Mutex::new(state)),
            state_path,
            data_dir: data_dir.to_path_buf(),
            events,
        };
        if runs_changed {
            let stored = store.state.lock().await;
            store.save(&stored).await?;
        }
        Ok(store)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn publish_event(&self, event: Value) {
        let _ = self.events.send(event);
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<Value> {
        self.events.subscribe()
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

fn normalize_legacy_thread_access(state: &mut State) {
    for thread in &mut state.threads {
        if thread.auto_approve {
            thread.autonomy = Autonomy::High;
        }
        thread.auto_approve = thread.autonomy == Autonomy::High;
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().min(u128::from(u64::MAX)) as u64
        })
}

pub fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod graph_run_recovery_tests {
    use super::*;

    #[tokio::test]
    async fn startup_cancels_running_graphs_and_open_nodes() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("open store");
        {
            let mut state = store.state.lock().await;
            state.runs.push(GraphRun {
                id: "run".into(),
                state: "running".into(),
                nodes: vec![
                    GraphNode { id: "open".into(), state: "waiting".into(), ..GraphNode::default() },
                    GraphNode { id: "active".into(), state: "running".into(), ..GraphNode::default() },
                    GraphNode { id: "done".into(), state: "done".into(), ..GraphNode::default() },
                ],
                ..GraphRun::default()
            });
            store.save(&state).await.expect("save state");
        }
        let reopened = Store::open(directory.path()).await.expect("reopen store");
        let state = reopened.state.lock().await;
        assert_eq!(state.runs[0].state, "cancelled");
        assert_eq!(state.runs[0].nodes[0].state, "cancelled");
        assert_eq!(state.runs[0].nodes[0].summary.as_deref(), Some("Capri restarted"));
        assert_eq!(state.runs[0].nodes[1].state, "cancelled");
        assert_eq!(state.runs[0].nodes[1].summary.as_deref(), Some("Capri restarted"));
        assert_eq!(state.runs[0].nodes[2].state, "done");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ProviderView;

    #[test]
    fn older_state_files_default_to_no_devin_settings() {
        let state: State = serde_json::from_value(serde_json::json!({}))
            .expect("load a state file without Devin settings");
        assert!(state.devin.is_none());
    }

    #[test]
    fn providers_without_enabled_state_default_to_enabled() {
        let provider: Provider = serde_json::from_value(serde_json::json!({
            "id": "provider-id",
            "kind": "openai",
            "name": "Local",
            "base_url": null,
            "api_key": null,
            "models": [],
            "cli": null
        }))
        .expect("load an older provider");
        assert!(provider.enabled);
    }

    #[test]
    fn old_auto_approve_threads_migrate_to_high_autonomy() {
        let mut state: State = serde_json::from_value(serde_json::json!({
            "threads": [{
                "id": "old-thread",
                "title": "Old",
                "project_dir": null,
                "auto_approve": true,
                "route": [],
                "messages": [],
                "created_at": 1,
                "updated_at": 1
            }]
        }))
        .expect("old state");
        normalize_legacy_thread_access(&mut state);
        assert_eq!(state.threads[0].autonomy, Autonomy::High);
        assert!(state.threads[0].auto_approve);
    }

    #[tokio::test]
    async fn provider_state_round_trips_without_exposing_api_key() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("open store");
        let provider = Provider {
            id: "provider-id".into(),
            kind: ProviderKind::Openai,
            name: "Local".into(),
            enabled: true,
            base_url: Some("https://example.test/v1".into()),
            api_key: Some("private-key".into()),
            models: vec!["model-a".into()],
            prices: Default::default(),
            cli: None,
            pool: None,
            limits: None,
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

    #[tokio::test]
    async fn thread_port_and_project_scripts_persist() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("open store");
        let mut thread = Thread::new("worktree".into(), Some("/project/worktree".into()), Vec::new());
        thread.port = Some(43123);
        {
            let mut state = store.state.lock().await;
            state.project_scripts.insert(
                "/project".into(),
                ProjectScripts {
                    setup: "npm install".into(),
                    run: "npm run dev".into(),
                    check: None,
                },
            );
            state.threads.push(thread);
            store.save(&state).await.expect("save state");
        }
        let reopened = Store::open(directory.path()).await.expect("reopen store");
        let state = reopened.state.lock().await;
        assert_eq!(state.threads[0].port, Some(43123));
        assert_eq!(state.project_scripts["/project"].setup, "npm install");
        assert_eq!(state.project_scripts["/project"].run, "npm run dev");
    }

    #[test]
    fn old_state_defaults_new_thread_and_message_fields() {
        let state: State = serde_json::from_str(
            r#"{
                "providers": [],
                "threads": [{
                    "id": "thread",
                    "title": "",
                    "project_dir": null,
                    "auto_approve": false,
                    "route": [],
                    "messages": [{
                        "id": "message",
                        "role": "assistant",
                        "content": "old",
                        "provider_id": null,
                        "provider_name": null,
                        "model": null,
                        "duration_ms": null,
                        "notes": [],
                        "tools": [],
                        "created_at": 1
                    }],
                    "created_at": 1,
                    "updated_at": 1
                }],
                "mcp_servers": []
            }"#,
        )
        .expect("old state");
        let value = serde_json::to_value(state).expect("state JSON");
        assert_eq!(value["agents"], serde_json::json!([]));
        assert!(value["team"].is_null());
        assert_eq!(value["threads"][0]["mode"], "build");
        assert_eq!(value["threads"][0]["shared"], false);
        assert!(value["threads"][0].get("effort").is_none());
        assert!(value["threads"][0].get("agent_id").is_none());
        assert!(
            value["threads"][0]["messages"][0]
                .get("attachments")
                .is_none()
        );
        assert!(value["threads"][0]["messages"][0].get("images").is_none());
        assert!(value["threads"][0]["messages"][0].get("changes").is_none());
        assert!(value["threads"][0]["messages"][0].get("kind").is_none());
        assert!(value["threads"][0]["messages"][0].get("usage").is_none());
    }
}
