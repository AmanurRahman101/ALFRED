//! REST surface for the persistent agent panes.
//!
//! Mirrors herdr's agent control surface (`agent.list`, `agent.get`,
//! `agent.read`, `agent.prompt`, `agent.send_keys`, `agent.wait`,
//! `agent.rename`, `agent.start`) over ALFRED's local HTTP API so the CLI,
//! the GUI, and other agents all drive the same panes.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

use crate::agents::{AgentPane, AgentStatus, SpawnRequest};
use crate::server::AppState;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AgentListQuery {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub live: Option<bool>,
    #[serde(default)]
    pub format: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AgentReadQuery {
    #[serde(default)]
    pub lines: Option<usize>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct PromptRequest {
    #[serde(default, alias = "text", alias = "message")]
    pub prompt: String,
    /// `false` leaves the text in the agent's input box without submitting.
    #[serde(default = "default_true")]
    pub enter: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct KeysRequest {
    #[serde(default)]
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct WaitRequest {
    #[serde(default)]
    pub until: Vec<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RenameRequest {
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ResizeRequest {
    pub cols: u16,
    pub rows: u16,
}

fn error(status: StatusCode, code: &str, message: impl Into<String>) -> (StatusCode, Json<Value>) {
    (
        status,
        Json(json!({
            "error": {
                "code": code,
                "message": message.into(),
            }
        })),
    )
}

fn not_found(id: &str) -> (StatusCode, Json<Value>) {
    error(
        StatusCode::NOT_FOUND,
        "agent_not_found",
        format!("agent '{}' not found", id),
    )
}

fn bad_request(message: impl Into<String>) -> (StatusCode, Json<Value>) {
    error(StatusCode::BAD_REQUEST, "invalid_request", message)
}

fn conflict(message: impl Into<String>) -> (StatusCode, Json<Value>) {
    error(StatusCode::CONFLICT, "agent_blocked", message)
}

fn pane_result(pane: AgentPane) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "agent": pane,
        "pane_id": pane.id,
    }))
}

/// GET /api/agents
pub async fn list_agents_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AgentListQuery>,
) -> impl IntoResponse {
    let mut agents = state.panes.list();

    if let Some(filter) = query.status.as_deref() {
        let filter = filter.to_lowercase();
        if filter != "all" {
            agents.retain(|a| a.status.as_str() == filter);
        }
    }
    if let Some(live) = query.live {
        agents.retain(|a| a.live == live);
    }

    let rollup = state.panes.rollup();
    let body = if query.format.as_deref() == Some("array") {
        json!(agents)
    } else {
        json!({
            "agents": agents,
            "panes": agents,
            "rollup": rollup,
            "count": agents.len(),
        })
    };
    Json(body)
}

/// GET /api/agents/rollup
pub async fn agent_rollup_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "rollup": state.panes.rollup(),
    }))
}

/// POST /api/agents
pub async fn spawn_agent_handler(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SpawnRequest>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    if payload.kind.trim().is_empty() {
        return Err(bad_request("kind is required (claude, codex, opencode, ...)"));
    }
    match state.panes.spawn(&payload) {
        Ok(result) => Ok((
            StatusCode::CREATED,
            Json(json!({
                "status": "ok",
                "agent": result.agent,
                "pane_id": result.agent.id,
                "pid": result.pid,
                "warning": result.warning,
            })),
        )),
        Err(err) => Err(bad_request(err)),
    }
}

/// GET /api/agents/:id
pub async fn get_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match state.panes.get(&id) {
        Some(pane) => Ok(pane_result(pane)),
        None => Err(not_found(&id)),
    }
}

/// GET /api/agents/:id/read
pub async fn read_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Query(query): Query<AgentReadQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match state.panes.read_with_ansi(&id, query.lines) {
        Ok((pane, text, ansi_text)) => Ok(Json(json!({
            "status": "ok",
            "agent": pane,
            "pane_id": pane.id,
            "text": text,
            "ansi_text": ansi_text,
            "lines": text.lines().count(),
        }))),
        Err(err) if err.contains("not found") => Err(not_found(&id)),
        Err(err) => Err(conflict(err)),
    }
}

/// POST /api/agents/:id/prompt
pub async fn prompt_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PromptRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if payload.prompt.trim().is_empty() {
        return Err(bad_request("prompt is required"));
    }
    match state.panes.write_text(&id, &payload.prompt, payload.enter) {
        Ok(pane) => Ok(pane_result(pane)),
        Err(err) if err.contains("not found") => Err(not_found(&id)),
        Err(err) if err.starts_with("agent_blocked") => Err(conflict(err)),
        Err(err) => Err(bad_request(err)),
    }
}

/// POST /api/agents/:id/keys
pub async fn keys_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<KeysRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if payload.keys.is_empty() {
        return Err(bad_request("keys is required, e.g. [\"enter\"] or [\"ctrl+c\"]"));
    }
    match state.panes.send_keys(&id, &payload.keys) {
        Ok(pane) => Ok(pane_result(pane)),
        Err(err) if err.contains("not found") => Err(not_found(&id)),
        Err(err) => Err(bad_request(err)),
    }
}

/// POST /api/agents/:id/resize
pub async fn resize_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ResizeRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match state.panes.resize(&id, payload.cols, payload.rows) {
        Ok(pane) => Ok(pane_result(pane)),
        Err(err) if err.contains("not found") => Err(not_found(&id)),
        Err(err) => Err(bad_request(err)),
    }
}

/// POST /api/agents/:id/wait
pub async fn wait_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<WaitRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let until: Vec<AgentStatus> = if payload.until.is_empty() {
        vec![AgentStatus::Idle, AgentStatus::Done, AgentStatus::Blocked]
    } else {
        let mut out = Vec::new();
        for raw in &payload.until {
            match AgentStatus::parse(raw) {
                Some(status) => out.push(status),
                None => {
                    return Err(bad_request(format!(
                        "unknown state '{}' (use idle, working, blocked, done, exited)",
                        raw
                    )))
                }
            }
        }
        out
    };

    let timeout = Duration::from_millis(payload.timeout_ms.unwrap_or(60_000).min(600_000));
    let panes = state.panes.clone();
    let target = id.clone();
    let until_for_task = until.clone();
    match tokio::task::spawn_blocking(move || {
        panes.wait_blocking(&target, &until_for_task, timeout)
    })
    .await
    {
        Ok(Ok(pane)) => Ok(pane_result(pane)),
        Ok(Err(err)) if err.contains("not found") => Err(not_found(&id)),
        Ok(Err(err)) if err.starts_with("timeout") => Err(error(
            StatusCode::GATEWAY_TIMEOUT,
            "timeout",
            err,
        )),
        Ok(Err(err)) => Err(conflict(err)),
        Err(_) => Err(error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "wait task failed",
        )),
    }
}

/// POST /api/agents/:id/seen
pub async fn seen_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match state.panes.mark_seen(&id) {
        Ok(pane) => Ok(pane_result(pane)),
        Err(err) if err.contains("not found") => Err(not_found(&id)),
        Err(err) => Err(bad_request(err)),
    }
}

/// POST /api/agents/:id/rename
pub async fn rename_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<RenameRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match state.panes.rename(&id, &payload.name) {
        Ok(pane) => Ok(pane_result(pane)),
        Err(err) if err.contains("not found") => Err(not_found(&id)),
        Err(err) => Err(bad_request(err)),
    }
}

/// POST /api/agents/:id/stop
pub async fn stop_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match state.panes.stop(&id) {
        Ok(pane) => Ok(pane_result(pane)),
        Err(err) if err.contains("not found") => Err(not_found(&id)),
        Err(err) => Err(bad_request(err)),
    }
}

/// POST /api/agents/:id/resume
pub async fn resume_agent_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    match state.panes.resume(&id) {
        Ok(result) => Ok((
            StatusCode::CREATED,
            Json(json!({
                "status": "ok",
                "agent": result.agent,
                "pane_id": result.agent.id,
                "resumed_from": id,
                "pid": result.pid,
                "warning": result.warning,
            })),
        )),
        Err(err) if err.contains("not found") => Err(not_found(&id)),
        Err(err) => Err(bad_request(err)),
    }
}
