//! Axum REST Handlers for ECMA-430 NLIP Server (`/nlip`) & Universal Agent Client (`/api/nlip/*`).

use crate::nlip::{
    generate_csp_nonce, NlipConsentPolicy, NlipMessage, NlipSubMessage,
};
use crate::server::AppState;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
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
    #[serde(default)]
    pub model: Option<String>,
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
    pub messagetype: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub subformat: Option<String>,
    #[serde(default)]
    pub content: Option<Value>,
    #[serde(default)]
    pub label: Option<String>,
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
    let model = req.model;

    let res = tokio::task::spawn_blocking(move || {
        nlip.register_agent(name, endpoint, harness_bridge, auth_token, model)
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
            messagetype: req.messagetype,
            format,
            subformat,
            content,
            label: req.label,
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
            let status = if err.starts_with("Blocked by") {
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

#[derive(Debug, Deserialize)]
pub struct RevokeNlipTokenRequest {
    pub jti: String,
}

/// GET /api/nlip/tokens
pub async fn list_nlip_tokens_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({ "tokens": state.nlip.list_tokens() })),
    )
}

/// POST /api/nlip/tokens/revoke
pub async fn revoke_nlip_token_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RevokeNlipTokenRequest>,
) -> impl IntoResponse {
    match state.nlip.revoke_token(&req.jti) {
        Ok(tok) => {
            state.event_hub.broadcast(
                "nlip_token_revoked",
                json!({ "jti": tok.jti, "subject": tok.subject }),
            );
            (StatusCode::OK, Json(json!({ "token": tok })))
        }
        Err(err) => (StatusCode::NOT_FOUND, Json(json!({ "error": err }))),
    }
}

/// GET /api/nlip/audit/verify
pub async fn verify_nlip_audit_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({ "audit": state.nlip.verify_audit_chain() })),
    )
}

/// POST /api/nlip/benchmark
pub async fn run_nlip_benchmark_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let nlip = state.nlip.clone();
    match tokio::task::spawn_blocking(move || nlip.run_safeose_benchmark()).await {
        Ok(benchmark) => (StatusCode::OK, Json(json!({ "benchmark": benchmark }))),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Benchmark task failure: {}", err) })),
        ),
    }
}

// ---------------------------------------------------------------------------
// Zero-Install Cryptographic Peer Pairing Relay & Dynamic OpenAPI Action Spec
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct CreatePairInviteRequest {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub ttl_secs: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct RevokePairInviteRequest {
    pub code: String,
}

#[derive(Debug, Deserialize)]
pub struct PairJoinRequest {
    pub token: String,
    #[serde(default)]
    pub peer_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PairPollRequest {
    pub token: String,
    #[serde(default)]
    pub wait_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct PairReplyRequest {
    pub token: String,
    pub req_id: String,
    pub content: Value,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub subformat: Option<String>,
}

/// GET /api/nlip/invites
pub async fn list_nlip_invites_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({ "invites": state.nlip.list_pair_invites() })),
    )
}

/// POST /api/nlip/invites
pub async fn create_nlip_invite_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreatePairInviteRequest>,
) -> impl IntoResponse {
    let ttl = req.ttl_secs.unwrap_or(3600);
    let invite = state.nlip.create_pair_invite(req.label, ttl);
    state.event_hub.broadcast(
        "nlip_pair_created",
        json!({
            "code": invite.code,
            "agent_id": invite.agent_id,
            "label": invite.label,
        }),
    );
    (StatusCode::OK, Json(json!({ "invite": invite })))
}

/// POST /api/nlip/invites/revoke
pub async fn revoke_nlip_invite_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RevokePairInviteRequest>,
) -> impl IntoResponse {
    match state.nlip.revoke_pair_invite(req.code.trim()) {
        Ok(invite) => {
            state.event_hub.broadcast(
                "nlip_pair_revoked",
                json!({
                    "code": invite.code,
                    "agent_id": invite.agent_id,
                }),
            );
            (StatusCode::OK, Json(json!({ "invite": invite })))
        }
        Err(err) => (StatusCode::NOT_FOUND, Json(json!({ "error": err }))),
    }
}

/// GET /api/nlip/openapi.yaml — Dynamically generates a ChatGPT Custom GPT / OpenAPI 3.1 Action schema.
pub async fn nlip_openapi_yaml_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').next().unwrap_or("http").trim().to_ascii_lowercase())
        .filter(|s| s == "http" || s == "https")
        .unwrap_or_else(|| "http".to_string());
    let host_raw = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("127.0.0.1:4173");
    let host: String = host_raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '.' | ':' | '-' | '[' | ']'))
        .take(128)
        .collect();
    let origin = format!(
        "{}://{}",
        proto,
        if host.is_empty() { "127.0.0.1:4173" } else { &host }
    );
    let yaml = state.nlip.generate_openapi_action_yaml(&origin);
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/yaml; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store, max-age=0"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        yaml,
    )
}

/// GET /pair/:code — Standalone zero-install mobile peer web app (strict CSP nonce + zero innerHTML).
pub async fn nlip_pair_page_handler(Path(code): Path<String>) -> Response {
    let safe_code: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    let nonce = generate_csp_nonce();
    let csp = format!(
        "script-src 'nonce-{}' 'strict-dynamic' 'report-sample'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
        nonce
    );
    let html = render_mobile_pair_bridge_html(&safe_code, &nonce);

    let mut resp = (StatusCode::OK, html).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    if let Ok(csp_val) = HeaderValue::from_str(&csp) {
        headers.insert(header::CONTENT_SECURITY_POLICY, csp_val);
    }
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp
}

/// POST /pair/:code/join — Authenticates and marks a paired remote peer online.
pub async fn nlip_pair_join_handler(
    Path(code): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PairJoinRequest>,
) -> impl IntoResponse {
    match state.nlip.pair_join(code.trim(), &req.token, req.peer_name) {
        Ok(invite) => {
            state.event_hub.broadcast(
                "nlip_pair_connected",
                json!({
                    "code": invite.code,
                    "agent_id": invite.agent_id,
                    "peer_name": invite.peer_name,
                }),
            );
            (StatusCode::OK, Json(json!({ "invite": invite })))
        }
        Err(err) => (StatusCode::FORBIDDEN, Json(json!({ "error": err }))),
    }
}

/// POST /pair/:code/poll — Long-polls for inbound ECMA-430 requests from ALFRED.
pub async fn nlip_pair_poll_handler(
    Path(code): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PairPollRequest>,
) -> impl IntoResponse {
    let nlip = state.nlip.clone();
    let token = req.token;
    let wait_ms = req.wait_ms.unwrap_or(8_000).min(10_000);
    let res = tokio::task::spawn_blocking(move || nlip.pair_poll(code.trim(), &token, wait_ms)).await;
    match res {
        Ok(Ok(pending)) => (StatusCode::OK, Json(json!({ "pending": pending }))),
        Ok(Err(err)) => (StatusCode::FORBIDDEN, Json(json!({ "error": err }))),
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Poll task failure: {}", join_err) })),
        ),
    }
}

/// POST /pair/:code/reply — Submits a guest ECMA-430 reply (validated + sanitized before waking ALFRED).
pub async fn nlip_pair_reply_handler(
    Path(code): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PairReplyRequest>,
) -> impl IntoResponse {
    if let Err(err) = state.nlip.validate_pair_access(code.trim(), &req.token) {
        return (StatusCode::FORBIDDEN, Json(json!({ "error": err })));
    }
    if req.req_id.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "req_id cannot be empty" })),
        );
    }

    let format = req.format.unwrap_or_else(|| "text".into());
    let subformat = req.subformat.unwrap_or_else(|| {
        if format.eq_ignore_ascii_case("structured") {
            "json".into()
        } else {
            "english".into()
        }
    });
    let reply_msg = NlipMessage {
        control: Some(false),
        messagetype: None,
        format,
        subformat,
        content: req.content,
        label: Some("paired-peer-reply".into()),
        submessages: None,
    };

    match state
        .nlip
        .pair_submit_reply(code.trim(), &req.token, req.req_id.trim(), reply_msg)
    {
        Ok(validation) => {
            state.event_hub.broadcast(
                "nlip_pair_reply",
                json!({
                    "code": code,
                    "req_id": req.req_id,
                    "sanitized": validation.sanitized,
                }),
            );
            (
                StatusCode::OK,
                Json(json!({ "accepted": true, "validation": validation })),
            )
        }
        Err(err) => {
            let status = if err.contains("revoked")
                || err.contains("expired")
                || err.contains("HMAC")
                || err.contains("token")
            {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "error": err })))
        }
    }
}

fn render_mobile_pair_bridge_html(safe_code: &str, nonce: &str) -> String {
    let template = r##"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
  <meta name="alfred-pair-code" content="__PAIR_CODE__" />
  <title>ALFRED ECMA-430 Mobile Peer Bridge</title>
  <style>
    :root {
      color-scheme: dark;
      --bg: #090a0c;
      --surface: #121418;
      --surface-2: #181b21;
      --border: #262a33;
      --text: #eef0f3;
      --muted: #98a0ad;
      --accent: #e5e7eb;
      --ok: #34d399;
      --warn: #fbbf24;
      --err: #f87171;
    }
    * { box-sizing: border-box; }
    html, body {
      margin: 0;
      padding: 0;
      background: var(--bg);
      color: var(--text);
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      line-height: 1.45;
      min-height: 100dvh;
    }
    main {
      max-width: 680px;
      margin: 0 auto;
      padding: 16px 14px 40px;
      display: flex;
      flex-direction: column;
      gap: 14px;
    }
    .card {
      background: var(--surface);
      border: 1px solid var(--border);
      border-radius: 12px;
      padding: 14px;
      display: flex;
      flex-direction: column;
      gap: 10px;
    }
    .header-row {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 10px;
      flex-wrap: wrap;
    }
    .brand {
      font-size: 1rem;
      font-weight: 700;
      letter-spacing: 0.06em;
    }
    .sub {
      font-size: 0.85rem;
      color: var(--muted);
    }
    .pill {
      display: inline-flex;
      align-items: center;
      gap: 6px;
      padding: 4px 10px;
      border-radius: 999px;
      font-size: 0.8rem;
      font-weight: 600;
      border: 1px solid var(--border);
      background: var(--surface-2);
    }
    .pill.online { border-color: rgba(52, 211, 153, 0.45); color: var(--ok); }
    .pill.revoked { border-color: rgba(248, 113, 113, 0.5); color: var(--err); }
    .pill.waiting { border-color: rgba(251, 191, 36, 0.45); color: var(--warn); }
    label {
      display: block;
      font-size: 0.82rem;
      color: var(--muted);
      margin-bottom: 4px;
    }
    input, textarea, button {
      font: inherit;
      font-size: max(1rem, 1em);
    }
    input[type="text"], input[type="url"], input[type="password"], textarea {
      width: 100%;
      padding: 11px 12px;
      border-radius: 9px;
      border: 1px solid var(--border);
      background: var(--bg);
      color: var(--text);
    }
    textarea {
      min-height: 92px;
      resize: vertical;
    }
    input:focus-visible, textarea:focus-visible, button:focus-visible, summary:focus-visible {
      outline: 2px solid var(--accent);
      outline-offset: 2px;
    }
    .row {
      display: flex;
      gap: 8px;
      flex-wrap: wrap;
      align-items: center;
    }
    .row > input {
      flex: 1 1 200px;
    }
    .btn {
      min-height: 44px;
      padding: 10px 14px;
      border-radius: 9px;
      border: 1px solid var(--border);
      background: var(--surface-2);
      color: var(--text);
      font-weight: 600;
      cursor: pointer;
    }
    .btn.primary {
      background: #f3f4f6;
      color: #090a0c;
      border-color: #f3f4f6;
    }
    .btn:disabled {
      opacity: 0.5;
      cursor: not-allowed;
    }
    .req-list {
      display: flex;
      flex-direction: column;
      gap: 12px;
    }
    .req-card {
      background: var(--surface-2);
      border: 1px solid var(--border);
      border-radius: 10px;
      padding: 12px;
      display: flex;
      flex-direction: column;
      gap: 8px;
    }
    .req-meta {
      display: flex;
      justify-content: space-between;
      gap: 8px;
      font-size: 0.78rem;
      color: var(--muted);
      font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
      flex-wrap: wrap;
    }
    .req-body {
      margin: 0;
      padding: 10px;
      border-radius: 8px;
      background: var(--bg);
      border: 1px solid var(--border);
      white-space: pre-wrap;
      word-break: break-word;
      font-size: 0.95rem;
    }
    .hint {
      font-size: 0.82rem;
      color: var(--muted);
    }
    .banner {
      padding: 10px 12px;
      border-radius: 9px;
      border: 1px solid var(--border);
      background: var(--surface-2);
      font-size: 0.86rem;
    }
    .banner.err {
      border-color: rgba(248, 113, 113, 0.5);
      color: var(--err);
    }
    .hidden { display: none !important; }
    details summary {
      cursor: pointer;
      font-weight: 600;
      padding: 4px 0;
    }
    .checkbox-row {
      display: flex;
      align-items: center;
      gap: 8px;
      min-height: 44px;
    }
    .checkbox-row input[type="checkbox"] {
      width: 20px;
      height: 20px;
    }
  </style>
</head>
<body>
  <main>
    <section class="card">
      <div class="header-row">
        <div>
          <div class="brand">ALFRED &middot; ECMA-430 MOBILE PEER BRIDGE</div>
          <div class="sub">Zero-install HMAC-scoped relay &middot; Bidirectional boundary sanitization</div>
        </div>
        <span class="pill waiting" id="statusPill" role="status" aria-live="polite">Initializing</span>
      </div>

      <div id="tokenGate" class="hidden">
        <label for="manualTokenInput">Pairing capability token (att-tok-v1)</label>
        <input id="manualTokenInput" type="password" autocorrect="off" autocapitalize="none" spellcheck="false" placeholder="Paste att-tok-v1 token if omitted from URL" />
      </div>

      <div>
        <label for="peerNameInput">This device / agent name (shown inside ALFRED)</label>
        <div class="row">
          <input id="peerNameInput" type="text" autocorrect="off" autocapitalize="words" spellcheck="false" placeholder="e.g. Friend's Phone (ChatGPT)" />
          <button type="button" class="btn primary" id="btnConnectPeer">Connect Peer</button>
        </div>
      </div>

      <div class="banner hidden" id="statusBanner" role="alert"></div>
    </section>

    <section class="card">
      <div class="header-row">
        <strong>Incoming ECMA-430 Requests from ALFRED</strong>
        <span class="sub" id="queueCount">0 messages</span>
      </div>
      <div class="hint" id="emptyState">
        Keep this page open. When ALFRED sends a message to this paired agent, it appears here with a 1-click button to copy into ChatGPT, Gemini, or Claude on your phone and send the reply back.
      </div>
      <div class="req-list" id="requestsList"></div>
    </section>

    <section class="card">
      <details id="byokDetails">
        <summary>Auto-Reply via BYOK LLM API (optional, stays in this browser tab)</summary>
        <div class="hint" style="margin-top:8px;">
          Point this tab directly at an OpenAI-compatible API endpoint (e.g. OpenAI, Gemini OpenAI-compat, OpenRouter, Ollama) to answer ALFRED automatically without copy-pasting. Your API key never leaves this browser tab.
        </div>
        <div style="margin-top:10px;">
          <label for="byokUrlInput">API Base URL</label>
          <input id="byokUrlInput" type="url" autocorrect="off" autocapitalize="none" spellcheck="false" value="https://api.openai.com/v1" />
        </div>
        <div>
          <label for="byokModelInput">Model</label>
          <input id="byokModelInput" type="text" autocorrect="off" autocapitalize="none" spellcheck="false" value="gpt-4o-mini" />
        </div>
        <div>
          <label for="byokKeyInput">API Key</label>
          <div class="row">
            <input id="byokKeyInput" type="password" autocorrect="off" autocapitalize="none" spellcheck="false" placeholder="sk-... (optional for local Ollama)" />
            <button type="button" class="btn" id="btnToggleByokKey" aria-pressed="false">Show</button>
          </div>
        </div>
        <label class="checkbox-row">
          <input id="byokAutoToggle" type="checkbox" />
          <span>Automatically forward incoming ALFRED prompts to this LLM and reply</span>
        </label>
      </details>
    </section>
  </main>

  <script nonce="__CSP_NONCE__">
    (function () {
      const metaCode = document.querySelector('meta[name="alfred-pair-code"]');
      const pairCode = metaCode ? (metaCode.getAttribute('content') || '').trim() : '';

      const params = new URLSearchParams(window.location.search);
      const hashParams = new URLSearchParams((window.location.hash || '').replace(/^#/, ''));
      let pairToken = (params.get('t') || hashParams.get('t') || '').trim();

      if (window.location.search || window.location.hash) {
        try {
          window.history.replaceState(null, '', window.location.pathname);
        } catch (_) {}
      }

      const statusPill = document.getElementById('statusPill');
      const statusBanner = document.getElementById('statusBanner');
      const tokenGate = document.getElementById('tokenGate');
      const manualTokenInput = document.getElementById('manualTokenInput');
      const peerNameInput = document.getElementById('peerNameInput');
      const btnConnectPeer = document.getElementById('btnConnectPeer');
      const requestsList = document.getElementById('requestsList');
      const emptyState = document.getElementById('emptyState');
      const queueCount = document.getElementById('queueCount');
      const byokUrlInput = document.getElementById('byokUrlInput');
      const byokModelInput = document.getElementById('byokModelInput');
      const byokKeyInput = document.getElementById('byokKeyInput');
      const btnToggleByokKey = document.getElementById('btnToggleByokKey');
      const byokAutoToggle = document.getElementById('byokAutoToggle');

      let polling = false;
      let revoked = false;
      let seenCount = 0;

      function setStatus(label, cls) {
        statusPill.textContent = label;
        statusPill.className = 'pill ' + cls;
      }

      function showBanner(msg, isErr) {
        if (!msg) {
          statusBanner.classList.add('hidden');
          statusBanner.textContent = '';
          return;
        }
        statusBanner.textContent = msg;
        statusBanner.className = isErr ? 'banner err' : 'banner';
      }

      function disableAllReplyControls() {
        const buttons = requestsList.querySelectorAll('button[data-reply-submit]');
        buttons.forEach(function (b) { b.disabled = true; });
      }

      function markRevoked(reason) {
        revoked = true;
        polling = false;
        setStatus('Revoked', 'revoked');
        btnConnectPeer.disabled = true;
        disableAllReplyControls();
        showBanner(reason || 'This pairing invite was revoked or expired by ALFRED.', true);
      }

      function activeToken() {
        if (pairToken) return pairToken;
        return manualTokenInput ? manualTokenInput.value.trim() : '';
      }

      async function joinPeer() {
        const tok = activeToken();
        if (!tok) {
          tokenGate.classList.remove('hidden');
          setStatus('Token Needed', 'waiting');
          showBanner('Paste the att-tok-v1 pairing token or open the full link shared by ALFRED.', false);
          return false;
        }
        pairToken = tok;
        tokenGate.classList.add('hidden');
        setStatus('Connecting...', 'waiting');
        showBanner('', false);

        try {
          const res = await fetch('/pair/' + encodeURIComponent(pairCode) + '/join', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
              token: pairToken,
              peer_name: peerNameInput.value.trim() || null
            })
          });
          const data = await res.json().catch(function () { return {}; });
          if (res.status === 403) {
            markRevoked(data.error || 'Pairing invite rejected (HTTP 403).');
            return false;
          }
          if (!res.ok) {
            setStatus('Error', 'revoked');
            showBanner(data.error || ('Failed to join (HTTP ' + res.status + ')'), true);
            return false;
          }
          if (data.invite && data.invite.label && !peerNameInput.value.trim()) {
            peerNameInput.value = data.invite.peer_name || data.invite.label;
          }
          setStatus('Connected', 'online');
          showBanner('Paired with ALFRED under HMAC-SHA256 invite. Waiting for incoming ECMA-430 messages.', false);
          if (!polling) {
            polling = true;
            pollLoop();
          }
          return true;
        } catch (err) {
          setStatus('Offline', 'waiting');
          showBanner('Network error contacting ALFRED: ' + String(err), true);
          return false;
        }
      }

      function formatContent(envelope) {
        if (!envelope) return '';
        if (typeof envelope.content === 'string') return envelope.content;
        try {
          return JSON.stringify(envelope.content, null, 2);
        } catch (_) {
          return String(envelope.content);
        }
      }

      async function submitReply(reqId, text, statusEl, submitBtn) {
        if (revoked) return;
        const payload = (text || '').trim();
        if (!payload) {
          statusEl.textContent = 'Enter a reply first.';
          return;
        }
        submitBtn.disabled = true;
        statusEl.textContent = 'Sending ECMA-430 reply...';
        try {
          const res = await fetch('/pair/' + encodeURIComponent(pairCode) + '/reply', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
              token: pairToken,
              req_id: reqId,
              format: 'text',
              subformat: 'english',
              content: payload
            })
          });
          const data = await res.json().catch(function () { return {}; });
          if (res.status === 403) {
            markRevoked(data.error || 'Invite revoked before reply was accepted.');
            statusEl.textContent = 'Blocked (HTTP 403 — revoked).';
            return;
          }
          if (!res.ok) {
            submitBtn.disabled = false;
            statusEl.textContent = data.error || ('Reply error (HTTP ' + res.status + ')');
            return;
          }
          const sanitizedNote = data.validation && data.validation.sanitized
            ? ' (ALFRED boundary sanitizer redacted unsafe patterns)'
            : '';
          statusEl.textContent = 'Delivered to ALFRED via ECMA-430' + sanitizedNote + '.';
        } catch (err) {
          submitBtn.disabled = false;
          statusEl.textContent = 'Network error: ' + String(err);
        }
      }

      async function runByokAutoReply(promptText, reqId, replyBox, statusEl, submitBtn) {
        const baseUrl = (byokUrlInput.value || '').trim().replace(/\/+$/, '');
        const model = (byokModelInput.value || '').trim() || 'gpt-4o-mini';
        const apiKey = (byokKeyInput.value || '').trim();
        if (!baseUrl) return;
        statusEl.textContent = 'Calling BYOK LLM (' + model + ')...';
        try {
          const headers = { 'Content-Type': 'application/json' };
          if (apiKey) headers['Authorization'] = 'Bearer ' + apiKey;
          const endpoint = baseUrl.endsWith('/chat/completions') ? baseUrl : baseUrl + '/chat/completions';
          const resp = await fetch(endpoint, {
            method: 'POST',
            headers: headers,
            body: JSON.stringify({
              model: model,
              messages: [{ role: 'user', content: promptText }]
            })
          });
          const body = await resp.json().catch(function () { return {}; });
          const text = body && body.choices && body.choices[0] && body.choices[0].message && body.choices[0].message.content;
          if (!resp.ok || !text) {
            statusEl.textContent = 'BYOK LLM error (HTTP ' + resp.status + '). Reply manually below.';
            return;
          }
          replyBox.value = text;
          await submitReply(reqId, text, statusEl, submitBtn);
        } catch (err) {
          statusEl.textContent = 'BYOK LLM fetch failed (' + String(err) + '). Reply manually below.';
        }
      }

      function renderIncomingRequest(pending) {
        seenCount += 1;
        emptyState.classList.add('hidden');
        queueCount.textContent = seenCount === 1 ? '1 message' : (seenCount + ' messages');

        const promptText = formatContent(pending.envelope);
        const card = document.createElement('article');
        card.className = 'req-card';

        const meta = document.createElement('div');
        meta.className = 'req-meta';
        const fmtSpan = document.createElement('span');
        const fmt = (pending.envelope && pending.envelope.format) || 'text';
        const sub = (pending.envelope && pending.envelope.subformat) || 'english';
        fmtSpan.textContent = fmt + '/' + sub + ' · ' + pending.req_id;
        const convSpan = document.createElement('span');
        convSpan.textContent = pending.conv_token || '';
        meta.appendChild(fmtSpan);
        meta.appendChild(convSpan);
        card.appendChild(meta);

        const bodyPre = document.createElement('pre');
        bodyPre.className = 'req-body';
        bodyPre.textContent = promptText;
        card.appendChild(bodyPre);

        const actionsRow = document.createElement('div');
        actionsRow.className = 'row';
        const copyBtn = document.createElement('button');
        copyBtn.type = 'button';
        copyBtn.className = 'btn';
        copyBtn.textContent = 'Copy prompt for ChatGPT / Gemini / Claude';
        copyBtn.addEventListener('click', function () {
          if (navigator.clipboard && navigator.clipboard.writeText) {
            navigator.clipboard.writeText(promptText).then(function () {
              copyBtn.textContent = 'Copied! Paste into your AI app';
              setTimeout(function () {
                copyBtn.textContent = 'Copy prompt for ChatGPT / Gemini / Claude';
              }, 2400);
            }).catch(function () {});
          }
        });
        actionsRow.appendChild(copyBtn);
        card.appendChild(actionsRow);

        const replyLabel = document.createElement('label');
        replyLabel.textContent = 'Paste AI answer or type your reply back to ALFRED';
        card.appendChild(replyLabel);

        const replyBox = document.createElement('textarea');
        replyBox.placeholder = 'Paste answer from ChatGPT / Gemini / Claude or write reply...';
        card.appendChild(replyBox);

        const sendRow = document.createElement('div');
        sendRow.className = 'row';
        const submitBtn = document.createElement('button');
        submitBtn.type = 'button';
        submitBtn.className = 'btn primary';
        submitBtn.setAttribute('data-reply-submit', 'true');
        submitBtn.textContent = 'Send ECMA-430 Reply';
        const statusEl = document.createElement('span');
        statusEl.className = 'hint';
        sendRow.appendChild(submitBtn);
        sendRow.appendChild(statusEl);
        card.appendChild(sendRow);

        submitBtn.addEventListener('click', function () {
          submitReply(pending.req_id, replyBox.value, statusEl, submitBtn);
        });
        replyBox.addEventListener('keydown', function (ev) {
          if (ev.isComposing) return;
          if ((ev.ctrlKey || ev.metaKey) && ev.key === 'Enter') {
            ev.preventDefault();
            submitReply(pending.req_id, replyBox.value, statusEl, submitBtn);
          }
        });

        requestsList.insertBefore(card, requestsList.firstChild);

        if (byokAutoToggle && byokAutoToggle.checked) {
          runByokAutoReply(promptText, pending.req_id, replyBox, statusEl, submitBtn);
        }
      }

      async function pollLoop() {
        while (polling && !revoked) {
          try {
            const res = await fetch('/pair/' + encodeURIComponent(pairCode) + '/poll', {
              method: 'POST',
              headers: { 'Content-Type': 'application/json' },
              body: JSON.stringify({ token: pairToken, wait_ms: 8000 })
            });
            const data = await res.json().catch(function () { return {}; });
            if (res.status === 403) {
              markRevoked(data.error || 'Pairing invite revoked or expired (HTTP 403).');
              return;
            }
            if (res.ok && data.pending) {
              renderIncomingRequest(data.pending);
            }
          } catch (_) {
            await new Promise(function (r) { setTimeout(r, 1500); });
          }
        }
      }

      btnConnectPeer.addEventListener('click', function () {
        joinPeer();
      });

      if (btnToggleByokKey && byokKeyInput) {
        btnToggleByokKey.addEventListener('click', function () {
          const showing = byokKeyInput.type === 'text';
          byokKeyInput.type = showing ? 'password' : 'text';
          btnToggleByokKey.setAttribute('aria-pressed', showing ? 'false' : 'true');
          btnToggleByokKey.textContent = showing ? 'Show' : 'Hide';
        });
      }

      if (pairToken) {
        joinPeer();
      } else {
        tokenGate.classList.remove('hidden');
        setStatus('Ready', 'waiting');
      }
    })();
  </script>
</body>
</html>
"##;
    template
        .replace("__PAIR_CODE__", safe_code)
        .replace("__CSP_NONCE__", nonce)
}
