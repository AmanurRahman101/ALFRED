//! REST endpoint handlers for the ALFRED GUI Command Center.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::server::AppState;
use crate::Job;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FleetQuery {
    pub status: Option<String>,
    pub harness: Option<String>,
    pub format: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskDispatchRequest {
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub harness: Option<String>,
    pub prompt: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub auto_approve: bool,
    #[serde(default)]
    pub isolate_worktree: bool,
    #[serde(default)]
    pub max_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StdinWriteRequest {
    #[serde(default)]
    pub input: Option<String>,
    #[serde(default)]
    pub data: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
}

/// GET /api/health
pub async fn health_handler() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "service": "alfred-gui-command-center"
    }))
}

/// GET /api/fleet
/// Returns JSON array of all active and historical jobs with full status, PID, cwd, prompt, output_tail.
pub async fn list_fleet_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<FleetQuery>,
) -> impl IntoResponse {
    let mut jobs = state.jobs.list();

    if let Some(status_filter) = &query.status {
        let filter_lower = status_filter.to_lowercase();
        if filter_lower != "all" {
            jobs.retain(|j| j.status.to_lowercase() == filter_lower);
        }
    }

    if let Some(harness_filter) = &query.harness {
        let filter_lower = harness_filter.to_lowercase();
        if filter_lower != "all" {
            jobs.retain(|j| j.agent.to_lowercase() == filter_lower);
        }
    }

    if query.format.as_deref() == Some("object") {
        Json(json!({
            "sessions": jobs,
            "jobs": jobs,
            "count": jobs.len()
        }))
    } else {
        Json(json!(jobs))
    }
}

/// GET /api/fleet/:id
pub async fn get_job_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Job>, (StatusCode, Json<Value>)> {
    if let Some(job) = state.jobs.get(&id) {
        Ok(Json(job))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Job '{}' not found", id) })),
        ))
    }
}

/// GET /api/fleet/:id/logs
pub async fn get_job_logs_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if let Some(log) = state.jobs.read_log(&id) {
        let byte_count = log.len();
        Ok(Json(json!({
            "id": id,
            "logs": log,
            "bytes": byte_count
        })))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Job '{}' not found", id) })),
        ))
    }
}

/// POST /api/fleet/dispatch
/// Dispatches a new job via Jobs process spawner.
pub async fn dispatch_job_handler(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<TaskDispatchRequest>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    if payload.prompt.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "prompt is required" })),
        ));
    }

    match state.jobs.dispatch(&payload) {
        Ok((job_id, agent_name, effective_cwd, pid)) => {
            Ok((
                StatusCode::CREATED,
                Json(json!({
                    "status": "ok",
                    "id": job_id,
                    "job_id": job_id,
                    "agent": agent_name,
                    "harness": agent_name,
                    "cwd": effective_cwd,
                    "pid": pid,
                    "status_text": "running"
                })),
            ))
        }
        Err(err) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err })),
        )),
    }
}

/// POST /api/fleet/:id/stdin
/// Injects stdin into the target child process via Jobs::write_stdin(&id, &input)
/// and transitions status back to "running".
pub async fn write_stdin_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<StdinWriteRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let input = payload
        .input
        .or(payload.data)
        .or(payload.text)
        .unwrap_or_default();

    match state.jobs.write_stdin(&id, &input) {
        Ok(()) => {
            state.event_hub.broadcast_job_status(&id, "running", None);
            Ok(Json(json!({
                "status": "ok",
                "job_id": id,
                "bytes_written": input.len(),
                "new_status": "running"
            })))
        }
        Err(err) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err })),
        )),
    }
}

/// POST /api/fleet/:id/kill
/// Terminates process tree via Jobs::kill(&id).
pub async fn kill_job_handler(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match state.jobs.kill(&id) {
        Ok(killed) => {
            Ok(Json(json!({
                "status": "ok",
                "killed": killed,
                "count": killed.len()
            })))
        }
        Err(err) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )),
    }
}

/// POST /api/fleet/prune
/// Removes all finished, failed, and killed jobs from persistence.
pub async fn prune_fleet_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let pruned = state.jobs.prune();
    (StatusCode::OK, Json(json!({ "status": "ok", "pruned": pruned })))
}

/// GET /api/telemetry
/// Queries telemetry collector for live CPU, memory, uptime, and active job metrics.
pub async fn telemetry_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let active = state.jobs.active_count();
    let blocked = state.jobs.blocked_count();
    let metrics = state.telemetry.sample(active, blocked);
    Json(metrics)
}
