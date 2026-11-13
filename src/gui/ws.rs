//! Real-time WebSocket connection on `/ws/fleet` (and `/ws/events`)
//! streaming live status updates, stdout/stderr ANSI log chunks, and periodic telemetry.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use chrono::Utc;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::broadcast;

use crate::server::AppState;
use crate::telemetry::SystemTelemetry;

/// Real-time multi-subscriber broadcast hub.
#[derive(Clone)]
pub struct EventHub {
    sender: broadcast::Sender<Value>,
}

impl EventHub {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self { sender }
    }

    /// Broadcast an arbitrary event envelope.
    pub fn broadcast(&self, event_type: &str, data: Value) {
        let envelope = json!({
            "type": event_type,
            "event": event_type,
            "timestamp": Utc::now().to_rfc3339(),
            "data": data,
        });
        let _ = self.sender.send(envelope);
    }

    /// Broadcast an ANSI log chunk emitted from a supervised job.
    pub fn broadcast_log_chunk(&self, job_id: &str, chunk: &str, stream: &str) {
        let envelope = json!({
            "type": "log_chunk",
            "event": "session_log_chunk",
            "job_id": job_id,
            "chunk": chunk,
            "stream": stream,
            "timestamp": Utc::now().to_rfc3339(),
            "data": {
                "id": job_id,
                "job_id": job_id,
                "chunk": chunk,
                "stream": stream,
            }
        });
        let _ = self.sender.send(envelope);
    }

    /// Broadcast a job status change transition (e.g. running -> blocked, running -> done).
    pub fn broadcast_job_status(&self, job_id: &str, status: &str, hint: Option<&str>) {
        let envelope = json!({
            "type": "job_status",
            "event": "session_status_changed",
            "job_id": job_id,
            "status": status,
            "timestamp": Utc::now().to_rfc3339(),
            "data": {
                "id": job_id,
                "job_id": job_id,
                "status": status,
                "prompt_hint": hint,
            }
        });
        let _ = self.sender.send(envelope);
    }

    /// Broadcast a persistent-pane agent state transition, plus the fleet rollup.
    pub fn broadcast_agent_status(&self, pane: &crate::agents::AgentPane, rollup: &crate::agents::AgentRollup) {
        let envelope = json!({
            "type": "agent_status",
            "event": "agent_status_changed",
            "agent_id": pane.id,
            "timestamp": Utc::now().to_rfc3339(),
            "data": {
                "agent": pane,
                "rollup": rollup,
            }
        });
        let _ = self.sender.send(envelope);
    }

    /// Broadcast raw terminal output from a persistent-pane agent.
    pub fn broadcast_agent_log(&self, agent_id: &str, chunk: &str) {
        let envelope = json!({
            "type": "agent_log",
            "event": "agent_log_chunk",
            "agent_id": agent_id,
            "chunk": chunk,
            "timestamp": Utc::now().to_rfc3339(),
            "data": {
                "agent_id": agent_id,
                "chunk": chunk,
            }
        });
        let _ = self.sender.send(envelope);
    }

    /// Broadcast periodic telemetry metrics tick.
    pub fn broadcast_telemetry(&self, telemetry: &SystemTelemetry) {
        let data = serde_json::to_value(telemetry).unwrap_or(json!({}));
        let envelope = json!({
            "type": "telemetry",
            "event": "telemetry_tick",
            "timestamp": Utc::now().to_rfc3339(),
            "data": data,
        });
        let _ = self.sender.send(envelope);
    }

    /// Broadcast a chat streaming event associated with a specific conversation thread.
    pub fn broadcast_chat_event(&self, thread_id: &str, event: &crate::chat::ChatEvent) {
        let envelope = json!({
            "type": "chat_event",
            "thread_id": thread_id,
            "timestamp": Utc::now().to_rfc3339(),
            "event": event,
        });
        let _ = self.sender.send(envelope);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Value> {
        self.sender.subscribe()
    }
}

impl Default for EventHub {
    fn default() -> Self {
        Self::new(2048)
    }
}

/// WebSocket route handler for `/ws/fleet` and `/ws/events`.
pub async fn ws_fleet_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
) -> Response {
    ws.on_upgrade(move |socket| handle_ws_socket(socket, state))
}

async fn handle_ws_socket(socket: WebSocket, state: Arc<AppState>) {
    use futures_util::{SinkExt, StreamExt};

    let (mut ws_sender, mut ws_receiver) = socket.split();
    let mut event_rx = state.event_hub.subscribe();

    // Initial greeting / heartbeat
    let initial_telemetry = state.telemetry.sample(
        state.jobs.active_count(),
        state.jobs.blocked_count(),
    );
    let initial_greeting = json!({
        "type": "connected",
        "event": "connected",
        "timestamp": Utc::now().to_rfc3339(),
        "telemetry": initial_telemetry,
    });
    let _ = ws_sender
        .send(Message::Text(initial_greeting.to_string()))
        .await;

    loop {
        tokio::select! {
            // Outbound event frames broadcast to this client
            event_res = event_rx.recv() => {
                match event_res {
                    Ok(event_val) => {
                        let text = event_val.to_string();
                        if ws_sender.send(Message::Text(text)).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // Consumer fell behind, continue reading next frame
                        continue;
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        break;
                    }
                }
            }

            // Inbound messages from the client
            inbound_opt = ws_receiver.next() => {
                match inbound_opt {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(val) = serde_json::from_str::<Value>(&text) {
                            handle_client_frame(&val, &state).await;
                        }
                    }
                    Some(Ok(Message::Ping(ping))) => {
                        if ws_sender.send(Message::Pong(ping)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn handle_client_frame(val: &Value, state: &Arc<AppState>) {
    let msg_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let action = val.get("action").and_then(|v| v.as_str()).unwrap_or("");

    // Handle interactive stdin unblocking via WebSocket:
    // Support { "type": "stdin", "job_id": "...", "data": "..." }
    // or { "action": "stdin_input", "session_id": "...", "text": "..." }
    if msg_type == "stdin" || action == "stdin_input" {
        let job_id = val.get("job_id")
            .or_else(|| val.get("session_id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let input_data = val.get("data")
            .or_else(|| val.get("text"))
            .and_then(|v| v.as_str())
            .unwrap_or("");

        if !job_id.is_empty() && !input_data.is_empty() {
            if let Ok(()) = state.jobs.write_stdin(job_id, input_data) {
                state.event_hub.broadcast_job_status(job_id, "running", None);
            }
        }
    }
}
