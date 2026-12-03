pub mod api;
pub mod apps;
pub mod automation;
pub mod bridge;
pub mod command_path;
pub mod checkpoint;
pub mod devin;
pub mod git;
pub mod mcp;
pub mod ollama;
pub mod plugin;
pub mod plugin_store;
pub mod provider;
pub mod review;
pub mod server;
pub mod store;
pub mod terminal_share;
pub mod team;
pub mod voice;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Invalid request: {0}")]
    Invalid(String),
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    Busy(String),
    #[error("{0}")]
    StaleFile(String),
    #[error("{0}")]
    Upstream(String),
    #[error("Capri's conversation changed — paste the new session ID in Settings > Devin.")]
    ConversationChanged,
    #[error("{message}")]
    ProviderStatus {
        status: u16,
        message: String,
        retry_after: Option<String>,
    },
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("The provider request failed.")]
    Http(#[from] reqwest::Error),
    #[error("Invalid JSON.")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
