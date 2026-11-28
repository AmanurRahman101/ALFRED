//! Embedded Tokio runtime and Axum HTTP & WebSocket server lifecycle.

use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::{delete, get, patch, post};
use axum::Router;
use std::net::TcpListener as StdTcpListener;
use std::sync::Arc;
use std::time::Instant;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::agent_api::*;
use crate::agents::Panes;
use crate::api::*;
use crate::chat::{ChatBackend, NullChatBackend, ThreadStore};
use crate::chat_api::*;
use crate::computer_api::*;
use crate::harness::HarnessManager;
use crate::nlip::NlipHub;
use crate::nlip_api::*;
use crate::telemetry::TelemetryCollector;
use crate::ws::{ws_fleet_handler, EventHub};
use crate::Jobs;

/// Embedded SPA assets compiled directly into the binary.
pub const INDEX_HTML: &str = include_str!("static/index.html");
pub const TOKENS_CSS: &str = include_str!("static/tokens.css");
pub const BASE_CSS: &str = include_str!("static/base.css");
pub const STYLE_CSS: &str = include_str!("static/style.css");
pub const APP_JS: &str = include_str!("static/app.js");
pub const FONT_MONA_SANS: &[u8] = include_bytes!("static/fonts/mona-sans-1.woff2");
pub const FONT_JETBRAINS_MONO: &[u8] = include_bytes!("static/fonts/jetbrains-mono-1.woff2");
pub const FONT_SYNE: &[u8] = include_bytes!("static/fonts/syne-1.woff2");

/// Serves the single-page application entry point.
pub async fn index_handler() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store, max-age=0"),
        ],
        INDEX_HTML,
    )
}

/// Serves the design tokens stylesheet.
pub async fn tokens_handler() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store, max-age=0"),
        ],
        TOKENS_CSS,
    )
}

/// Serves the base reset stylesheet.
pub async fn base_css_handler() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store, max-age=0"),
        ],
        BASE_CSS,
    )
}

/// Serves the compiled CSS styling.
pub async fn style_handler() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store, max-age=0"),
        ],
        STYLE_CSS,
    )
}

/// Serves the bundled Mona Sans UI typeface.
pub async fn font_mona_handler() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "font/woff2"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        FONT_MONA_SANS,
    )
}

/// Serves the bundled JetBrains Mono monospace typeface.
pub async fn font_jetbrains_handler() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "font/woff2"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        FONT_JETBRAINS_MONO,
    )
}

/// Serves the bundled Syne display typeface for the ALFRED brand mark.
pub async fn font_syne_handler() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "font/woff2"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        FONT_SYNE,
    )
}

/// Serves the compiled JavaScript ESM bundle.
pub async fn app_js_handler() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store, max-age=0"),
        ],
        APP_JS,
    )
}

/// Serves the embedded SVG favicon — Gotham Wing Bow Tie emblem.
pub async fn favicon_handler() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/svg+xml")],
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="#000000"/><rect x="1" y="1" width="62" height="62" rx="13" fill="none" stroke="#ffffff" stroke-opacity="0.16" stroke-width="1.5"/><g transform="translate(8 8) scale(2)" fill="#f0f2f5"><path d="M1.4 5.2L9.0 9.4V14.4C6.4 14.4 4.2 15.7 2.6 18.2C2.3 14.1 2.0 9.8 1.4 5.2Z"/><path d="M12 7.5L13.7 9.1V14.9L12 16.5L10.3 14.9V9.1L12 7.5Z"/><path d="M22.6 5.2L15.0 9.4V14.4C17.6 14.4 19.8 15.7 21.4 18.2C21.7 14.1 22.0 9.8 22.6 5.2Z"/></g></svg>"##,
    )
}

/// Server configuration for the ALFRED GUI Command Center.
#[derive(Debug, Clone)]
pub struct GuiConfig {
    pub bind_host: String,      // Default: "127.0.0.1"
    pub bind_port: u16,         // Default: 4173
    pub max_port: u16,          // Default: 4180
    pub open_window: bool,      // Launch desktop WebView2 window or browser
    pub auto_port_search: bool, // Try 4174, 4175... if 4173 is bound
}

impl Default for GuiConfig {
    fn default() -> Self {
        Self {
            bind_host: "127.0.0.1".to_string(),
            bind_port: 4173,
            max_port: 4180,
            open_window: false,
            auto_port_search: true,
        }
    }
}

/// Shared application state passed to Axum route handlers.
#[derive(Clone)]
pub struct AppState {
    pub jobs: Arc<Jobs>,
    pub event_hub: Arc<EventHub>,
    pub telemetry: Arc<TelemetryCollector>,
    pub config: GuiConfig,
    pub start_time: Instant,
    pub chat_backend: Arc<dyn ChatBackend>,
    pub threads: Arc<ThreadStore>,
    pub harnesses: Arc<HarnessManager>,
    /// Persistent PTY-backed agent panes (herdr-style runtime).
    pub panes: Arc<Panes>,
    /// ECMA-430 NLIP Universal Agent Client & Gateway Hub.
    pub nlip: Arc<NlipHub>,
}

/// Handle to the background Tokio server thread with graceful shutdown capability.
pub struct GuiServerHandle {
    pub host: String,
    pub port: u16,
    pub shutdown_tx: Option<oneshot::Sender<()>>,
    pub join_handle: Option<std::thread::JoinHandle<()>>,
    pub nlip: Arc<NlipHub>,
}

impl GuiServerHandle {
    pub fn url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    pub fn ws_url(&self) -> String {
        format!("ws://{}:{}/ws/fleet", self.host, self.port)
    }

    pub fn enable_nlip_persistence(&self, path: std::path::PathBuf) {
        self.nlip.enable_persistence(path);
    }

    /// Triggers graceful shutdown and awaits completion of the server background thread.
    pub fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

/// Constructs the Axum application router with all REST and WebSocket routes.
pub fn create_router(state: Arc<AppState>) -> Router {
    Router::new()
        // Embedded Static SPA
        .route("/", get(index_handler))
        .route("/index.html", get(index_handler))
        .route("/tokens.css", get(tokens_handler))
        .route("/base.css", get(base_css_handler))
        .route("/style.css", get(style_handler))
        .route("/fonts/mona-sans-1.woff2", get(font_mona_handler))
        .route("/fonts/jetbrains-mono-1.woff2", get(font_jetbrains_handler))
        .route("/fonts/syne-1.woff2", get(font_syne_handler))
        .route("/app.js", get(app_js_handler))
        .route("/favicon.ico", get(favicon_handler))
        // Health & Telemetry
        .route("/api/health", get(health_handler))
        .route("/api/telemetry", get(telemetry_handler))
        // Fleet Management REST API
        .route("/api/fleet", get(list_fleet_handler))
        .route("/api/fleet/prune", post(prune_fleet_handler))
        .route("/api/fleet/:id", get(get_job_handler))
        .route("/api/fleet/:id/logs", get(get_job_logs_handler))
        .route("/api/fleet/dispatch", post(dispatch_job_handler))
        .route("/api/fleet/:id/stdin", post(write_stdin_handler))
        .route("/api/fleet/:id/kill", post(kill_job_handler))
        // Persistent agent panes (herdr-style PTY runtime)
        .route("/api/agents", get(list_agents_handler).post(spawn_agent_handler))
        .route("/api/agents/rollup", get(agent_rollup_handler))
        .route("/api/agents/:id", get(get_agent_handler))
        .route("/api/agents/:id/read", get(read_agent_handler))
        .route("/api/agents/:id/prompt", post(prompt_agent_handler))
        .route("/api/agents/:id/keys", post(keys_agent_handler))
        .route("/api/agents/:id/wait", post(wait_agent_handler))
        .route("/api/agents/:id/seen", post(seen_agent_handler))
        .route("/api/agents/:id/rename", post(rename_agent_handler))
        .route("/api/agents/:id/resize", post(resize_agent_handler))
        .route("/api/agents/:id/stop", post(stop_agent_handler))
        .route("/api/agents/:id/resume", post(resume_agent_handler))
        // Unified Context & Workspaces
        .route("/api/context", get(get_context_handler))
        .route("/api/brain", get(get_brain_handler).post(switch_brain_handler))
        .route("/api/workspaces", get(list_workspaces_handler))
        .route("/api/workspaces/switch", post(switch_workspace_handler))
        .route("/api/workspace/diff", get(workspace_diff_handler))
        .route("/api/workspace/files", get(workspace_files_handler))
        .route("/api/workspace/git", post(workspace_git_handler))
        .route("/api/autonomy", get(get_autonomy_handler).post(set_autonomy_handler))
        // Harness Adapters & Unified Surface Discovery
        .route("/api/harnesses", get(list_harnesses_handler))
        .route("/api/harnesses/:id/sessions", get(list_harness_sessions_handler))
        .route("/api/harnesses/:id/sessions/:sid", get(read_harness_session_handler))
        .route("/api/harnesses/:id/sessions/:sid/fork", post(fork_harness_session_handler))
        .route("/api/harnesses/:id/open", post(open_harness_app_handler))
        .route("/api/harnesses/:id/start", post(start_harness_session_handler))
        // Chat & Threads REST API
        .route("/api/threads", get(list_threads_handler))
        .route("/api/threads", post(create_thread_handler))
        .route("/api/threads/:id", get(get_thread_handler))
        .route("/api/threads/:id", patch(update_thread_handler))
        .route("/api/threads/:id", delete(delete_thread_handler))
        .route("/api/threads/:id/messages", post(send_message_handler))
        .route("/api/threads/:id/stop", post(stop_thread_handler))
        .route("/api/approvals/:id", post(approval_handler))
        // Persistent per-machine app index
        .route("/api/apps", get(search_apps_handler))
        .route("/api/apps/open", post(open_app_handler))
        // Hands-free voice capture
        .route("/api/voice/listen", post(voice_listen_handler))
        .route("/api/voice/stop", post(voice_stop_handler))
        .route("/api/voice/tts", post(voice_tts_handler))
        .route("/api/voice/voices", get(voice_voices_handler))
        // WebSocket Event Bus & Chat Streams
        .route("/ws/fleet", get(ws_fleet_handler))
        .route("/ws/events", get(ws_fleet_handler))
        .route("/ws/chat/:id", get(ws_chat_handler))
        // Windows Computer Use REST API (Milestone M4)
        .route("/api/computer/screenshot", get(screenshot_handler))
        .route("/api/computer/windows", get(list_windows_handler))
        .route("/api/computer/focus", post(focus_window_handler))
        .route("/api/computer/action", post(action_handler))
        .route("/api/computer/emergency-stop", post(emergency_stop_handler))
        .route("/api/computer/status", get(status_handler))
        // ECMA-430 NLIP Server & Universal Agent Client REST API (SafeOSE Area 01)
        .route("/nlip", post(nlip_server_post_handler))
        .route("/nlip/", post(nlip_server_post_handler))
        .route("/nlip/capabilities", get(nlip_capabilities_handler))
        .route("/.well-known/nlip-agent.json", get(nlip_capabilities_handler))
        .route("/api/nlip/agents", get(list_nlip_agents_handler).post(register_nlip_agent_handler))
        .route("/api/nlip/agents/:id", delete(delete_nlip_agent_handler))
        .route("/api/nlip/consent", get(list_nlip_consent_handler).post(update_nlip_consent_handler))
        .route("/api/nlip/send", post(send_nlip_message_handler))
        .route("/api/nlip/delegate", post(delegate_nlip_handler))
        .route("/api/nlip/exchanges", get(list_nlip_exchanges_handler))
        .route("/api/nlip/tokens", get(list_nlip_tokens_handler))
        .route("/api/nlip/tokens/revoke", post(revoke_nlip_token_handler))
        .route("/api/nlip/audit/verify", get(verify_nlip_audit_handler))
        .route("/api/nlip/benchmark", post(run_nlip_benchmark_handler))
        // Zero-Install Cryptographic Peer Pairing Relay & Dynamic OpenAPI 3.1 Action Spec
        .route("/api/nlip/invites", get(list_nlip_invites_handler).post(create_nlip_invite_handler))
        .route("/api/nlip/invites/revoke", post(revoke_nlip_invite_handler))
        .route("/api/nlip/openapi.yaml", get(nlip_openapi_yaml_handler))
        .route("/pair/:code", get(nlip_pair_page_handler))
        .route("/pair/:code/join", post(nlip_pair_join_handler))
        .route("/pair/:code/poll", post(nlip_pair_poll_handler))
        .route("/pair/:code/reply", post(nlip_pair_reply_handler))
        .with_state(state)
}

/// Spawns the embedded Axum HTTP & WebSocket Command Center on a dedicated background thread.
/// Connects the real cognitive chat backend to allow dialogue from the GUI.
pub fn start_gui_server_with_chat(
    jobs: Arc<Jobs>,
    gui_cfg: GuiConfig,
    chat_backend: Arc<dyn ChatBackend>,
) -> anyhow::Result<GuiServerHandle> {
    let host = gui_cfg.bind_host.clone();
    let mut selected_port = gui_cfg.bind_port;
    let mut bound_listener: Option<StdTcpListener> = None;

    if gui_cfg.auto_port_search {
        for port_candidate in gui_cfg.bind_port..=gui_cfg.max_port {
            let addr = format!("{}:{}", host, port_candidate);
            match StdTcpListener::bind(&addr) {
                Ok(l) => {
                    selected_port = port_candidate;
                    bound_listener = Some(l);
                    break;
                }
                Err(_) => {
                    // Port is in use, continue search
                    continue;
                }
            }
        }
    } else {
        let addr = format!("{}:{}", host, gui_cfg.bind_port);
        let l = StdTcpListener::bind(&addr)?;
        bound_listener = Some(l);
    }

    let std_listener = match bound_listener {
        Some(l) => l,
        None => {
            return Err(anyhow::anyhow!(
                "Failed to bind GUI server: all ports in range {}..={} on {} are occupied",
                gui_cfg.bind_port,
                gui_cfg.max_port,
                host
            ));
        }
    };

    // Configure non-blocking for Tokio TcpListener conversion
    std_listener.set_nonblocking(true)?;

    let event_hub = Arc::new(EventHub::new(2048));
    jobs.set_event_hub(event_hub.clone());

    let telemetry = Arc::new(TelemetryCollector::new());
    let threads = Arc::new(ThreadStore::new());
    let nlip = Arc::new(NlipHub::new());
    let harnesses = Arc::new(HarnessManager::new(threads.clone(), jobs.clone()));
    let panes = Arc::new(Panes::new());
    panes.set_event_hub(event_hub.clone());
    let gui_host = if host == "0.0.0.0" { "127.0.0.1" } else { &host };
    panes.set_gui_url(format!("http://{}:{}", gui_host, selected_port));

    let state = Arc::new(AppState {
        jobs,
        event_hub: event_hub.clone(),
        telemetry: telemetry.clone(),
        config: gui_cfg.clone(),
        start_time: Instant::now(),
        chat_backend,
        threads,
        harnesses,
        panes,
        nlip: nlip.clone(),
    });

    let router = create_router(state.clone());
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let thread_name = format!("alfred-gui-server-{}", selected_port);
    let join_handle = std::thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("Failed to initialize Tokio runtime for GUI server: {}", e);
                    return;
                }
            };

            rt.block_on(async move {
                let listener = match TcpListener::from_std(std_listener) {
                    Ok(l) => l,
                    Err(e) => {
                        eprintln!("Failed to create Tokio TcpListener: {}", e);
                        return;
                    }
                };

                // Background telemetry tick task (emits once per second)
                let tel_state = state.clone();
                let tel_hub = event_hub.clone();
                let tel_task = tokio::spawn(async move {
                    let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(1));
                    loop {
                        interval.tick().await;
                        let active = tel_state.jobs.active_count();
                        let blocked = tel_state.jobs.blocked_count();
                        let metric = tel_state.telemetry.sample(active, blocked);
                        tel_hub.broadcast_telemetry(&metric);
                    }
                });

                // Server execution with graceful shutdown
                let serve_future = axum::serve(listener, router).with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                });

                if let Err(e) = serve_future.await {
                    eprintln!("ALFRED GUI server error: {}", e);
                }

                tel_task.abort();
            });
        })?;

    let handle = GuiServerHandle {
        host,
        port: selected_port,
        shutdown_tx: Some(shutdown_tx),
        join_handle: Some(join_handle),
        nlip,
    };

    if gui_cfg.open_window {
        let url = handle.url();
        let _ = crate::window::launch_desktop_window(&url);
    }

    Ok(handle)
}

/// Spawns the embedded Axum HTTP & WebSocket Command Center with a default NullChatBackend.
pub fn start_gui_server(
    jobs: Arc<Jobs>,
    gui_cfg: GuiConfig,
) -> anyhow::Result<GuiServerHandle> {
    start_gui_server_with_chat(jobs, gui_cfg, Arc::new(NullChatBackend))
}
