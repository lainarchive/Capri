use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::Response,
};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    api::AppState,
    store::{Agent, RouteEntry, Store, Thread},
};

pub(crate) async fn upgrade(State(state): State<AppState>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| run(state, socket))
}

async fn run(state: AppState, mut socket: WebSocket) {
    while let Some(Ok(Message::Text(text))) = socket.recv().await {
        let request: Value = match serde_json::from_str(&text) {
            Ok(request) => request,
            Err(_) => {
                if socket
                    .send(Message::Text(
                        json!({"error":{"code":"bad_request","message":"Invalid JSON request."}})
                            .to_string()
                            .into(),
                    ))
                    .await
                    .is_err()
                {
                    break;
                }
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let op = request.get("op").and_then(Value::as_str).unwrap_or("");
        let result = dispatch(&state, op, &request).await;
        let frame = match result {
            Ok(result) => json!({"id":id,"result":result}),
            Err((code, message)) => json!({"id":id,"error":{"code":code,"message":message}}),
        };
        if socket
            .send(Message::Text(frame.to_string().into()))
            .await
            .is_err()
        {
            break;
        }
    }
}

async fn dispatch(
    state: &AppState,
    op: &str,
    request: &Value,
) -> Result<Value, (&'static str, String)> {
    match op {
        "hello" => Ok(json!({
            "bridge":"real",
            "version":env!("CARGO_PKG_VERSION"),
            "hermes":{"home":"","version":"Capri"}
        })),
        "bots.list" => bots_list(&state.store).await,
        "bots.info" => {
            let agent = find_agent(&state.store, bot_param(request)?).await?;
            Ok(json!({
                "places":{},"first_active":null,"last_active":null,
                "skills":0,"routines":0,"description":agent.system_prompt,"sessions":0
            }))
        }
        "bots.create" => {
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .ok_or(("bad_request", "A bot name is required.".into()))?;
            let mut stored = state.store.state.lock().await;
            let agent = Agent {
                id: Uuid::new_v4().to_string(),
                name: name.trim().to_owned(),
                system_prompt: request
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
            };
            stored.agents.push(agent.clone());
            state
                .store
                .save(&stored)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
            Ok(json!({"outcome":"ok","bot":agent.id}))
        }
        "bots.rename" => {
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .ok_or(("bad_request", "A bot name is required.".into()))?;
            let bot = bot_param(request)?;
            let mut stored = state.store.state.lock().await;
            let agent = stored
                .agents
                .iter_mut()
                .find(|agent| agent.id == bot || agent.name == bot)
                .ok_or(("not_found", "Bot not found.".into()))?;
            agent.name = name.trim().to_owned();
            let display_name = agent.name.clone();
            state
                .store
                .save(&stored)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
            Ok(json!({"display_name":display_name}))
        }
        "bots.delete" => {
            let bot = bot_param(request)?;
            if request.get("confirm").and_then(Value::as_str) != Some(bot.as_str()) {
                return Err((
                    "bad_request",
                    "Bot deletion confirmation did not match.".into(),
                ));
            }
            let mut stored = state.store.state.lock().await;
            let old_len = stored.agents.len();
            let agent_id = stored
                .agents
                .iter()
                .find(|agent| agent.id == bot || agent.name == bot)
                .map(|agent| agent.id.clone())
                .ok_or(("not_found", "Bot not found.".into()))?;
            stored.agents.retain(|agent| agent.id != agent_id);
            if old_len == 1 {
                stored.agents.push(default_agent());
            }
            state
                .store
                .save(&stored)
                .await
                .map_err(|error| ("internal", error.to_string()))?;
            Ok(json!({"outcome":"ok","bot":bot}))
        }
        "bots.ready" => {
            let agent = find_agent(&state.store, bot_param(request)?).await?;
            let model = main_route(&state.store, &agent.id).await;
            let provider = model
                .as_ref()
                .and_then(|route| route.first())
                .map(|route| route.provider_id.clone())
                .unwrap_or_default();
            let model_name = model
                .as_ref()
                .and_then(|route| route.first())
                .map(|route| route.model.clone())
                .unwrap_or_default();
            Ok(json!({"ok":!provider.is_empty(),"provider":provider,"model":model_name,"error":""}))
        }
        "models.options" => models_options(state, bot_param(request)?).await,
        "fallback.get" => fallback_get(state, bot_param(request)?).await,
        "fallback.set" => fallback_set(state, request).await,
        "usage.read" => Ok(json!({"providers":[]})),
        "commands.list" => Ok(json!({"commands":[
            {"name":"new","description":"Start a new chat","prefix":"/"},
            {"name":"model","description":"Change the model","prefix":"/"},
            {"name":"plan","description":"Switch to Plan mode","prefix":"/"},
            {"name":"build","description":"Switch to Build mode","prefix":"/"},
            {"name":"compact","description":"Compact the conversation","prefix":"/"},
            {"name":"rewind","description":"Rewind the last turn","prefix":"/"}
        ]})),
        "chat.open" => chat_open(state, request).await,
        _ => not_available(op),
    }
}

fn not_available(op: &str) -> Result<Value, (&'static str, String)> {
    Err((
        "not_available",
        format!("{op} is not available in Capri yet."),
    ))
}

async fn bots_list(store: &Store) -> Result<Value, (&'static str, String)> {
    let mut stored = store.state.lock().await;
    if stored.agents.is_empty() {
        stored.agents.push(default_agent());
        store
            .save(&stored)
            .await
            .map_err(|error| ("internal", error.to_string()))?;
    }
    let provider = stored.providers.iter().find(|provider| provider.enabled);
    let bots: Vec<_> = stored
        .agents
        .iter()
        .enumerate()
        .map(|(index, agent)| {
            let route = stored
                .threads
                .iter()
                .find(|thread| {
                    thread.agent_id.as_deref() == Some(agent.id.as_str())
                        && thread.title == "Bot Chat"
                })
                .and_then(|thread| thread.route.first());
            json!({
                "name":agent.id,
                "display_name":agent.name,
                "is_default":index == 0,
                "model":route.map(|route|route.model.as_str()).unwrap_or(""),
                "provider":route.map(|route|route.provider_id.as_str()).unwrap_or_else(||provider.map(|provider|provider.id.as_str()).unwrap_or("")),
                "description":agent.system_prompt,
                "status":if provider.is_some() {"online"} else {"offline"},
                "running":false
            })
        })
        .collect();
    Ok(json!({"bots":bots}))
}

async fn find_agent(store: &Store, bot: String) -> Result<Agent, (&'static str, String)> {
    let stored = store.state.lock().await;
    stored
        .agents
        .iter()
        .find(|agent| agent.id == bot || agent.name == bot)
        .cloned()
        .ok_or(("not_found", "Bot not found.".into()))
}

async fn main_route(store: &Store, agent_id: &str) -> Option<Vec<RouteEntry>> {
    let stored = store.state.lock().await;
    stored
        .threads
        .iter()
        .find(|thread| thread.agent_id.as_deref() == Some(agent_id) && thread.title == "Bot Chat")
        .map(|thread| thread.route.clone())
        .or_else(|| {
            stored
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| {
                    vec![RouteEntry {
                        provider_id: provider.id.clone(),
                        model: provider.models.first().cloned().unwrap_or_default(),
                    }]
                })
        })
}

async fn models_options(state: &AppState, bot: String) -> Result<Value, (&'static str, String)> {
    let agent = find_agent(&state.store, bot).await?;
    let stored = state.store.state.lock().await;
    let providers: Vec<_> = stored
        .providers
        .iter()
        .filter(|provider| provider.enabled)
        .map(|provider| {
            json!({
                "id":provider.id,
                "slug":provider.id,
                "name":provider.name,
                "models":provider.models
            })
        })
        .collect();
    let route = stored
        .threads
        .iter()
        .find(|thread| {
            thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
        })
        .and_then(|thread| thread.route.first());
    let current_provider = route
        .map(|route| route.provider_id.clone())
        .or_else(|| {
            stored
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| provider.id.clone())
        })
        .unwrap_or_default();
    let current_model = route
        .map(|route| route.model.clone())
        .or_else(|| {
            stored
                .providers
                .iter()
                .find(|provider| provider.id == current_provider)
                .and_then(|provider| provider.models.first().cloned())
        })
        .unwrap_or_default();
    Ok(json!({
        "providers":providers,
        "current":{"model":current_model,"provider":current_provider,"reasoning":"","reasoning_wire":""},
        "reasoning_levels":[]
    }))
}

async fn fallback_get(state: &AppState, bot: String) -> Result<Value, (&'static str, String)> {
    let agent = find_agent(&state.store, bot).await?;
    let route = main_route(&state.store, &agent.id)
        .await
        .unwrap_or_default();
    let chain: Vec<_> = route
        .iter()
        .skip(1)
        .map(|entry| json!({"provider":entry.provider_id,"model":entry.model}))
        .collect();
    Ok(json!({"chain":chain,"editable":true}))
}

async fn fallback_set(state: &AppState, request: &Value) -> Result<Value, (&'static str, String)> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let base = request
        .get("base")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let chain = request
        .get("chain")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut stored = state.store.state.lock().await;
    let thread_index = stored
        .threads
        .iter()
        .position(|thread| {
            thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
        })
        .ok_or(("not_found", "Main chat has not been created.".into()))?;
    let current: Vec<_> = stored.threads[thread_index]
        .route
        .iter()
        .skip(1)
        .map(|entry| json!({"provider":entry.provider_id,"model":entry.model}))
        .collect();
    if current != base {
        return Err((
            "changed",
            "Fallback list changed; reload it before editing.".into(),
        ));
    }
    let mut next = stored.threads[thread_index]
        .route
        .first()
        .cloned()
        .into_iter()
        .collect::<Vec<_>>();
    for entry in &chain {
        let provider = entry.get("provider").and_then(Value::as_str).unwrap_or("");
        let model = entry.get("model").and_then(Value::as_str).unwrap_or("");
        if !stored.providers.iter().any(|candidate| {
            candidate.id == provider
                && candidate.enabled
                && candidate.models.iter().any(|item| item == model)
        }) {
            return Err(("bad_request", "Fallback model is not configured.".into()));
        }
        next.push(RouteEntry {
            provider_id: provider.to_owned(),
            model: model.to_owned(),
        });
    }
    stored.threads[thread_index].route = next;
    let response = json!({"chain":chain,"editable":true,"outcome":"ok"});
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(response)
}

async fn chat_open(state: &AppState, request: &Value) -> Result<Value, (&'static str, String)> {
    let bot = bot_param(request)?;
    let agent = find_agent(&state.store, bot).await?;
    let mut stored = state.store.state.lock().await;
    let index = stored.threads.iter().position(|thread| {
        thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
    });
    let index = match index {
        Some(index) => index,
        None if request.get("existing_only").and_then(Value::as_bool) == Some(true) => {
            return Err(("not_found", "Main chat does not exist.".into()))
        }
        None => {
            let route = stored
                .providers
                .iter()
                .find(|provider| provider.enabled)
                .map(|provider| {
                    vec![RouteEntry {
                        provider_id: provider.id.clone(),
                        model: provider.models.first().cloned().unwrap_or_default(),
                    }]
                })
                .unwrap_or_default();
            let mut thread = Thread::new("Bot Chat".into(), None, route);
            thread.agent_id = Some(agent.id);
            stored.threads.push(thread);
            stored.threads.len() - 1
        }
    };
    let thread = &stored.threads[index];
    let messages: Vec<_> = thread
        .messages
        .iter()
        .map(|message| {
            json!({"id":message.id,"role":message.role,"text":message.content,"ts":message.created_at as f64 / 1000.0})
        })
        .collect();
    let route = thread.route.first();
    let provider = route
        .map(|route| route.provider_id.clone())
        .unwrap_or_default();
    let model = route.map(|route| route.model.clone()).unwrap_or_default();
    let session = thread.id.clone();
    let result = json!({
        "session_id":session,"messages":messages,"running":false,
        "model":model,"provider":provider,"reasoning":"","reasoning_wire":""
    });
    state
        .store
        .save(&stored)
        .await
        .map_err(|error| ("internal", error.to_string()))?;
    Ok(result)
}

fn default_agent() -> Agent {
    Agent {
        id: Uuid::new_v4().to_string(),
        name: "Capri".into(),
        system_prompt: "You are Capri, a helpful coding assistant.".into(),
    }
}

fn bot_param(request: &Value) -> Result<String, (&'static str, String)> {
    request
        .get("bot")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(("bad_request", "A bot is required.".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn first_bot_is_capri() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let store = Store::open(directory.path()).await.expect("store opens");
        let result = bots_list(&store).await.expect("bots list");
        assert_eq!(result["bots"][0]["display_name"], "Capri");
        assert_eq!(result["bots"][0]["is_default"], true);
        let stored = store.state.lock().await;
        assert_eq!(stored.agents.len(), 1);
        assert_eq!(stored.agents[0].name, "Capri");
    }

    #[test]
    fn unimplemented_methods_have_a_capri_error() {
        let error = not_available("plugins.list").expect_err("unsupported method");
        assert_eq!(error.0, "not_available");
        assert!(error.1.contains("not available in Capri"));
    }
}
