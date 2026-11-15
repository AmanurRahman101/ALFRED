//! Axum REST Handlers for ECMA-430 NLIP Server (`/nlip`) & Universal Agent Client (`/api/nlip/*`).

use crate::nlip::{
    NlipConsentPolicy, NlipMessage, NlipSubMessage,
};
use crate::server::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Debug, Deserialize)]
pub struct RegisterNlipAgentRequest {
    #[serde(default)]
    pub name: String,
    pub endpoint: String,
    #[serde(default)]
    pub harness_bridge: Option<String>,
    #[serde(default)]
    pub auth_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SendNlipRequest {
    pub agent_id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Optional raw ECMA-430 envelope; when omitted, built from format/subformat/content below.
    #[serde(default)]
    pub envelope: Option<NlipMessage>,
    #[serde(default)]
    pub control: Option<bool>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub subformat: Option<String>,
    #[serde(default)]
    pub content: Option<Value>,
    #[serde(default)]
    pub submessages: Option<Vec<NlipSubMessage>>,
    #[serde(default)]
    pub conversation_token: Option<String>,
    #[serde(default)]
    pub auth_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DelegateNlipRequest {
    #[serde(default = "default_source_agent")]
    pub source_agent_id: String,
    #[serde(default = "default_target_agent")]
    pub target_agent_id: String,
    pub task: String,
    #[serde(default)]
    pub structured_context: Option<Value>,
}

fn default_source_agent() -> String {
    "alfred-nlip-coordinator".to_string()
}

fn default_target_agent() -> String {
    "safeose-security-auditor".to_string()
}

/// POST /nlip — Standard ECMA-430 NLIP inbound endpoint.
pub async fn nlip_server_post_handler(
    State(state): State<Arc<AppState>>,
    Json(inbound): Json<NlipMessage>,
) -> impl IntoResponse {
    match state
        .nlip
        .handle_inbound_nlip(inbound, Some(state.harnesses.as_ref()))
    {
        Ok(reply) => {
            state.event_hub.broadcast(
                "nlip_inbound_exchange",
                json!({
                    "format": reply.format,
                    "subformat": reply.subformat,
                    "conversation_token": reply.conversation_token(),
                }),
            );
            (StatusCode::OK, Json(json!(reply)))
        }
        Err((status, err_env)) => (status, Json(json!(err_env))),
    }
}

/// GET /nlip/capabilities and GET /.well-known/nlip-agent.json
pub async fn nlip_capabilities_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let manifest = state
        .nlip
        .capabilities_manifest(Some(state.harnesses.as_ref()));
    (StatusCode::OK, Json(manifest))
}

/// GET /api/nlip/agents
pub async fn list_nlip_agents_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let agents = state.nlip.list_agents();
    let consents = state.nlip.list_consents();
    let manifest = state
        .nlip
        .capabilities_manifest(Some(state.harnesses.as_ref()));
    (
        StatusCode::OK,
        Json(json!({
            "agents": agents,
            "consents": consents,
            "server_capabilities": manifest,
        })),
    )
}

/// POST /api/nlip/agents
pub async fn register_nlip_agent_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RegisterNlipAgentRequest>,
) -> impl IntoResponse {
    let nlip = state.nlip.clone();
    let name = req.name;
    let endpoint = req.endpoint;
    let harness_bridge = req.harness_bridge;
    let auth_token = req.auth_token;

    let res = tokio::task::spawn_blocking(move || {
        nlip.register_agent(name, endpoint, harness_bridge, auth_token)
    })
    .await;

    match res {
        Ok(Ok(agent)) => {
            state.event_hub.broadcast(
                "nlip_agent_connected",
                json!({
                    "id": agent.id,
                    "name": agent.name,
                    "endpoint": agent.endpoint,
                    "status": agent.status,
                }),
            );
            (StatusCode::OK, Json(json!({ "agent": agent })))
        }
        Ok(Err(err)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))),
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Task failure: {}", join_err) })),
        ),
    }
}

/// DELETE /api/nlip/agents/:id
pub async fn delete_nlip_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    match state.nlip.remove_agent(&id) {
        Ok(true) => {
            state
                .event_hub
                .broadcast("nlip_agent_removed", json!({ "id": id }));
            (StatusCode::OK, Json(json!({ "deleted": true, "id": id })))
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("NLIP agent '{}' not found", id) })),
        ),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))),
    }
}

/// GET /api/nlip/consent
pub async fn list_nlip_consent_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({ "consents": state.nlip.list_consents() })),
    )
}

/// POST /api/nlip/consent
pub async fn update_nlip_consent_handler(
    State(state): State<Arc<AppState>>,
    Json(policy): Json<NlipConsentPolicy>,
) -> impl IntoResponse {
    let saved = state.nlip.set_consent(policy);
    state.event_hub.broadcast(
        "nlip_consent_updated",
        json!({
            "agent_id": saved.agent_id,
            "allow_location": saved.allow_location,
            "allow_auth_token_forwarding": saved.allow_auth_token_forwarding,
            "allow_delegation": saved.allow_delegation,
        }),
    );
    (StatusCode::OK, Json(json!({ "consent": saved })))
}

/// POST /api/nlip/send
pub async fn send_nlip_message_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendNlipRequest>,
) -> impl IntoResponse {
    let mut envelope = if let Some(env) = req.envelope {
        env
    } else {
        let format = req.format.unwrap_or_else(|| "text".into());
        let subformat = req.subformat.unwrap_or_else(|| {
            match format.to_ascii_lowercase().as_str() {
                "structured" => "json".into(),
                "binary" => "application/octet-stream".into(),
                "location" => "gps".into(),
                "token" => "conversation".into(),
                "generic" => "plain".into(),
                _ => "english".into(),
            }
        });
        let content = req.content.unwrap_or_else(|| Value::String(String::new()));
        NlipMessage {
            control: req.control,
            format,
            subformat,
            content,
            submessages: req.submessages,
        }
    };

    if let Some(tok) = req.conversation_token.filter(|t| !t.trim().is_empty()) {
        if envelope.conversation_token().is_none() {
            envelope = envelope.with_conversation_token(tok);
        }
    }
    if let Some(auth) = req.auth_token.filter(|t| !t.trim().is_empty()) {
        if envelope.auth_token().is_none() {
            envelope = envelope.with_auth_token(auth);
        }
    }

    let st = state.clone();
    let agent_id = req.agent_id;
    let session_id = req.session_id;

    let res = tokio::task::spawn_blocking(move || {
        st.nlip
            .send_message(&agent_id, envelope, session_id, Some(st.harnesses.as_ref()))
    })
    .await;

    match res {
        Ok(Ok(record)) => {
            state.event_hub.broadcast(
                "nlip_exchange",
                json!({
                    "id": record.id,
                    "agent_id": record.agent_id,
                    "consent_decision": record.consent_decision,
                    "latency_ms": record.latency_ms,
                }),
            );
            (StatusCode::OK, Json(json!({ "exchange": record })))
        }
        Ok(Err(err)) => {
            let status = if err.starts_with("Blocked by user consent policy") {
                StatusCode::FORBIDDEN
            } else if err.contains("not found") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "error": err })))
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Task failure: {}", join_err) })),
        ),
    }
}

/// POST /api/nlip/delegate
pub async fn delegate_nlip_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DelegateNlipRequest>,
) -> impl IntoResponse {
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        st.nlip.delegate_across_agents(
            &req.source_agent_id,
            &req.target_agent_id,
            &req.task,
            req.structured_context,
            Some(st.harnesses.as_ref()),
        )
    })
    .await;

    match res {
        Ok(Ok(result)) => {
            state.event_hub.broadcast(
                "nlip_delegation",
                json!({
                    "delegation_id": result.delegation_id,
                    "source": result.source_agent_id,
                    "target": result.target_agent_id,
                }),
            );
            (StatusCode::OK, Json(json!({ "delegation": result })))
        }
        Ok(Err(err)) => {
            let status = if err.contains("Blocked by") || err.contains("blocked by") {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "error": err })))
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Task failure: {}", join_err) })),
        ),
    }
}

/// GET /api/nlip/exchanges
pub async fn list_nlip_exchanges_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({ "exchanges": state.nlip.list_exchanges() })),
    )
}
