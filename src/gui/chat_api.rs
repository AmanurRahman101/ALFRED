//! REST and WebSocket API endpoints for Chat, Threads, Workspaces, and Context Detection.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path as StdPath, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc::unbounded_channel;

static MSG_SEQ: AtomicU64 = AtomicU64::new(1);

use crate::chat::ChatMessage;
use crate::server::AppState;

#[derive(Debug, Clone, Deserialize)]
pub struct SwitchBrainRequest {
    pub provider: String,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ThreadListQuery {
    pub workspace: Option<String>,
    pub harness: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateThreadRequest {
    pub title: Option<String>,
    pub workspace: Option<String>,
    pub harness: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateThreadRequest {
    pub title: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SendMessageRequest {
    pub text: String,
    pub harness: Option<String>,
    pub model: Option<String>,
    #[serde(default)]
    pub replace_from: Option<usize>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApprovalActionRequest {
    pub allow: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AppSearchQuery {
    /// Accepts both `?q=` and `?query=`.
    pub q: Option<String>,
    pub query: Option<String>,
    pub limit: Option<usize>,
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OpenAppRequest {
    pub target: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct VoiceListenRequest {
    #[serde(default)]
    pub max_seconds: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VoiceTtsRequest {
    pub text: String,
    #[serde(default)]
    pub voice: Option<String>,
    #[serde(default)]
    pub rate: Option<i32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SwitchWorkspaceRequest {
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AutonomyRequest {
    pub level: String,
}

/// Run a git command in `dir`, returning trimmed stdout when it succeeds.
fn git_output(dir: &StdPath, args: &[&str]) -> Option<String> {
    let mut command = std::process::Command::new("git");
    command.arg("-C").arg(dir).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Read one untracked text file as a synthetic unified-diff hunk.
fn untracked_patch(dir: &StdPath, rel_path: &str, budget: &mut usize) -> Option<String> {
    if *budget == 0 {
        return None;
    }
    let full = dir.join(rel_path);
    let meta = std::fs::metadata(&full).ok()?;
    if !meta.is_file() || meta.len() > 48 * 1024 || *budget < 512 {
        return None;
    }
    let raw = std::fs::read(&full).ok()?;
    let text = String::from_utf8(raw).ok()?;
    let mut lines: Vec<&str> = text.lines().take(160).collect();
    if lines.is_empty() {
        lines.push("");
    }
    if lines.len() >= 160 {
        lines.push("… (truncated)");
    }
    let body = lines
        .iter()
        .map(|l| format!("+{}", l))
        .collect::<Vec<_>>()
        .join("\n");
    let patch = format!(
        "diff --git a/{p} b/{p}\nnew file mode 100644\n--- /dev/null\n+++ b/{p}\n@@ -0,0 +1,{n} @@\n{body}\n",
        p = rel_path,
        n = lines.len(),
        body = body
    );
    *budget = budget.saturating_sub(patch.len());
    Some(patch)
}

/// GET /api/workspace/diff
/// Returns the working-tree status, per-file totals, and a unified patch.
pub async fn workspace_diff_handler() -> impl IntoResponse {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let branch = fast_git_branch(&cwd);
    let Some(root) = git_output(&cwd, &["rev-parse", "--show-toplevel"]) else {
        return (
            StatusCode::OK,
            Json(json!({
                "branch": branch,
                "repo": cwd.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "path": cwd.to_string_lossy(),
                "files": [],
                "patch": "",
                "clean": true,
                "is_repo": false,
                "note": "This workspace is not a git repository.",
            })),
        );
    };
    let root_path = PathBuf::from(&root);

    let status_raw = git_output(&root_path, &["status", "--porcelain=v1", "--untracked-files=all"])
        .unwrap_or_default();

    // path -> (status code, additions, deletions, staged, unstaged)
    let mut files: std::collections::BTreeMap<String, (String, u64, u64, u64, u64)> =
        std::collections::BTreeMap::new();

    for line in status_raw.lines() {
        if line.len() < 4 {
            continue;
        }
        let code = line[..2].to_string();
        let mut path = line[3..].trim().to_string();
        if let Some((_, next)) = path.split_once(" -> ") {
            path = next.trim().to_string();
        }
        path = path.trim_matches('"').to_string();
        let status = if code.trim() == "??" {
            "U".to_string()
        } else {
            let letter = code.chars().find(|c| *c != ' ' && *c != '?').unwrap_or('M');
            letter.to_string()
        };
        let staged = if code.chars().next().map(|c| c != ' ' && c != '?').unwrap_or(false) { 1 } else { 0 };
        let unstaged = if code.chars().nth(1).map(|c| c != ' ' && c != '?').unwrap_or(false) { 1 } else { 0 };
        files.insert(path, (status, 0, 0, staged, unstaged));
    }

    for args in [
        vec!["diff", "--numstat", "--no-color"],
        vec!["diff", "--cached", "--numstat", "--no-color"],
    ] {
        if let Some(out) = git_output(&root_path, &args) {
            for line in out.lines() {
                let mut parts = line.split('\t');
                let add = parts.next().unwrap_or("0");
                let del = parts.next().unwrap_or("0");
                let path = parts.next().unwrap_or("").trim_matches('"').to_string();
                if path.is_empty() {
                    continue;
                }
                let entry = files
                    .entry(path)
                    .or_insert_with(|| ("M".to_string(), 0, 0, 0, 0));
                entry.1 += add.parse::<u64>().unwrap_or(0);
                entry.2 += del.parse::<u64>().unwrap_or(0);
            }
        }
    }

    let mut file_list = Vec::new();
    let mut patch_budget = 420_000usize;
    let mut patch = String::new();

    if let Some(out) = git_output(&root_path, &["diff", "--no-color", "--no-ext-diff"]) {
        patch.push_str(&out);
        if !patch.ends_with('\n') && !patch.is_empty() {
            patch.push('\n');
        }
    }
    if let Some(out) = git_output(
        &root_path,
        &["diff", "--cached", "--no-color", "--no-ext-diff"],
    ) {
        patch.push_str(&out);
        if !patch.ends_with('\n') && !patch.is_empty() {
            patch.push('\n');
        }
    }

    for (path, (status, additions, deletions, staged, unstaged)) in &files {
        if status == "U" {
            if let Some(extra) = untracked_patch(&root_path, path, &mut patch_budget) {
                patch.push_str(&extra);
            }
        }
        file_list.push(json!({
            "path": path,
            "status": status,
            "additions": additions,
            "deletions": deletions,
            "staged": *staged > 0,
            "unstaged": *unstaged > 0,
            "untracked": status == "U",
        }));
    }

    let truncated = patch.len() > patch_budget;
    if truncated {
        patch = patch.chars().take(patch_budget).collect();
        patch.push_str("\n… patch truncated by ALFRED …\n");
    }

    let additions: u64 = file_list
        .iter()
        .map(|f| f["additions"].as_u64().unwrap_or(0))
        .sum();
    let deletions: u64 = file_list
        .iter()
        .map(|f| f["deletions"].as_u64().unwrap_or(0))
        .sum();

    (
        StatusCode::OK,
        Json(json!({
            "branch": branch,
            "repo": root_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "path": root,
            "files": file_list,
            "patch": patch,
            "clean": files.is_empty(),
            "is_repo": true,
            "additions": additions,
            "deletions": deletions,
            "truncated": truncated,
        })),
    )
}

/// GET /api/autonomy
pub async fn get_autonomy_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    (StatusCode::OK, Json(state.chat_backend.autonomy()))
}

/// POST /api/autonomy
pub async fn set_autonomy_handler(
    State(state): State<Arc<AppState>>,
    Json(body): Json<AutonomyRequest>,
) -> Response {
    match state.chat_backend.set_autonomy(&body.level) {
        Ok(payload) => {
            state.event_hub.broadcast("autonomy_changed", payload.clone());
            (StatusCode::OK, Json(payload)).into_response()
        }
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": error })),
        )
            .into_response(),
    }
}

/// Helper to fast-read current git branch from .git/HEAD
pub fn fast_git_branch(dir: &StdPath) -> String {
    let git_path = dir.join(".git");
    let head_path = if git_path.is_file() {
        if let Ok(content) = std::fs::read_to_string(&git_path) {
            if let Some(gitdir) = content.trim().strip_prefix("gitdir:") {
                let p = PathBuf::from(gitdir.trim());
                if p.is_absolute() {
                    p.join("HEAD")
                } else {
                    dir.join(p).join("HEAD")
                }
            } else {
                git_path.join("HEAD")
            }
        } else {
            git_path.join("HEAD")
        }
    } else {
        git_path.join("HEAD")
    };

    if let Ok(content) = std::fs::read_to_string(head_path) {
        let trimmed = content.trim();
        if let Some(branch) = trimmed.strip_prefix("ref: refs/heads/") {
            return branch.to_string();
        }
        if trimmed.len() >= 7 {
            return trimmed[..7].to_string();
        }
    }
    "main".to_string()
}

/// Helper to read active project name, path, and git branch.
pub fn current_project_info() -> (String, String, String) {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let path_str = cwd.to_string_lossy().to_string();
    let name = cwd
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "Workspace".to_string());
    let branch = fast_git_branch(&cwd);
    (name, path_str, branch)
}

/// Helper to read workspaces file
fn workspaces_file_path() -> PathBuf {
    if let Ok(p) = std::env::var("ALFRED_HOME") {
        return PathBuf::from(p).join("workspaces.json");
    }
    dirs::home_dir()
        .map(|h| h.join(".alfred").join("workspaces.json"))
        .unwrap_or_else(|| PathBuf::from("target").join(".alfred").join("workspaces.json"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WorkspaceEntry {
    name: String,
    path: String,
    #[serde(default)]
    branch: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct WorkspaceFile {
    #[serde(default)]
    workspaces: Vec<WorkspaceEntry>,
}

fn load_workspaces_list() -> Vec<WorkspaceEntry> {
    let p = workspaces_file_path();
    std::fs::read_to_string(p)
        .ok()
        .and_then(|raw| serde_json::from_str::<WorkspaceFile>(&raw).ok())
        .map(|f| f.workspaces)
        .unwrap_or_default()
}

fn save_workspaces_list(list: &[WorkspaceEntry]) {
    let p = workspaces_file_path();
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = WorkspaceFile {
        workspaces: list.to_vec(),
    };
    if let Ok(json) = serde_json::to_string_pretty(&file) {
        let _ = std::fs::write(p, json);
    }
}

pub fn register_workspace(dir: &StdPath) {
    let path_str = dir.to_string_lossy().to_string();
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "Workspace".to_string());
    let branch = fast_git_branch(dir);

    let mut list = load_workspaces_list();
    if let Some(pos) = list.iter().position(|w| w.path == path_str) {
        list[pos].branch = branch;
    } else {
        list.push(WorkspaceEntry {
            name,
            path: path_str,
            branch,
        });
    }
    save_workspaces_list(&list);
}

/// GET /api/context
/// Returns the unified detected harness, project name, path, branch, and active chat info.
pub async fn get_context_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let (project_name, project_path, branch) = current_project_info();

    // Determine default harness based on local workspace hints
    let cwd = StdPath::new(&project_path);
    let harness = if cwd.join(".gemini").exists() || cwd.join(".agy").exists() {
        "agy"
    } else if cwd.join(".claude").exists() {
        "claude"
    } else if cwd.join(".codex").exists() {
        "codex"
    } else if cwd.join(".cursor").exists() {
        "cursor"
    } else {
        "alfred"
    };

    let threads = state.threads.list(Some(&project_path), None);
    let active_title = threads.first().map(|t| t.title.as_str()).unwrap_or("New Chat");

    (
        StatusCode::OK,
        Json(json!({
            "harness": harness,
            "project_name": project_name,
            "project_path": project_path,
            "branch": branch,
            "chat_title": active_title,
            "active_threads": threads.len(),
            "fleet_active_count": state.jobs.active_count(),
            "fleet_blocked_count": state.jobs.blocked_count(),
            "autonomy": state.chat_backend.autonomy(),
        })),
    )
}

/// GET /api/workspaces
pub async fn list_workspaces_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let (_, current_path, _) = current_project_info();
    let mut raw_list = load_workspaces_list();

    // Ensure current directory is included
    if !raw_list.iter().any(|w| w.path == current_path) {
        register_workspace(StdPath::new(&current_path));
        raw_list = load_workspaces_list();
    }

    let mut response_list = Vec::new();
    for entry in raw_list {
        let p = StdPath::new(&entry.path);
        let branch = if entry.branch.is_empty() {
            fast_git_branch(p)
        } else {
            entry.branch.clone()
        };
        let thread_count = state.threads.list(Some(&entry.path), None).len();
        let is_active = entry.path == current_path;

        response_list.push(json!({
            "name": entry.name,
            "path": entry.path,
            "branch": branch,
            "thread_count": thread_count,
            "is_active": is_active,
        }));
    }

    (StatusCode::OK, Json(response_list))
}

/// POST /api/workspaces/switch
pub async fn switch_workspace_handler(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SwitchWorkspaceRequest>,
) -> impl IntoResponse {
    let target = StdPath::new(&body.path);
    if !target.exists() || !target.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("Directory '{}' does not exist", body.path) })),
        );
    }

    if let Err(e) = std::env::set_current_dir(target) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Failed to set working directory: {}", e) })),
        );
    }

    register_workspace(target);
    let (name, path, branch) = current_project_info();

    // Broadcast workspace change event to GUI clients
    state.event_hub.broadcast(
        "workspace_changed",
        json!({
            "name": name,
            "path": path,
            "branch": branch,
        }),
    );

    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "name": name,
            "path": path,
            "branch": branch,
        })),
    )
}

/// GET /api/brain
/// Returns the active brain/model plus the full selectable catalog.
#[derive(Debug, Default, serde::Deserialize)]
pub struct BrainQuery {
    pub refresh: Option<String>,
}

pub async fn get_brain_handler(
    State(state): State<Arc<AppState>>,
    axum::extract::Query(query): axum::extract::Query<BrainQuery>,
) -> impl IntoResponse {
    let backend = Arc::clone(&state.chat_backend);
    let do_refresh = matches!(
        query.refresh.as_deref().map(str::trim),
        Some("1" | "true" | "TRUE" | "yes" | "YES")
    );
    let payload = tokio::task::spawn_blocking(move || {
        if do_refresh {
            backend.refresh_brain_state()
        } else {
            backend.brain_state()
        }
    })
    .await
    .unwrap_or_else(|_| state.chat_backend.brain_state());
    (StatusCode::OK, Json(payload))
}

/// POST /api/brain — switch provider and/or model, persisting the choice.
pub async fn switch_brain_handler(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SwitchBrainRequest>,
) -> Response {
    let provider = body.provider.trim().to_string();
    if provider.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "provider is required" })),
        )
            .into_response();
    }
    let model = body.model.unwrap_or_default();

    match state.chat_backend.switch_brain(&provider, &model) {
        Ok(state_json) => {
            state.event_hub.broadcast("brain_changed", state_json.clone());
            (StatusCode::OK, Json(state_json)).into_response()
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

/// GET /api/threads
pub async fn list_threads_handler(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ThreadListQuery>,
) -> impl IntoResponse {
    let threads = state.threads.list(q.workspace.as_deref(), q.harness.as_deref());
    (StatusCode::OK, Json(threads))
}

/// POST /api/threads
pub async fn create_thread_handler(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CreateThreadRequest>,
) -> impl IntoResponse {
    let (_, current_path, _) = current_project_info();
    let workspace = body.workspace.unwrap_or(current_path);
    let harness = body.harness.unwrap_or_else(|| "alfred".to_string());

    let thread = state
        .threads
        .create(body.title.as_deref(), &workspace, &harness);

    (StatusCode::CREATED, Json(thread))
}

/// GET /api/threads/:id
pub async fn get_thread_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.threads.get(&id) {
        Some(detail) => (StatusCode::OK, Json(json!(detail))),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Thread '{}' not found", id) })),
        ),
    }
}

/// PATCH /api/threads/:id
pub async fn update_thread_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<UpdateThreadRequest>,
) -> impl IntoResponse {
    match state.threads.update_title(&id, &body.title) {
        Ok(_) => (StatusCode::OK, Json(json!({ "status": "ok" }))),
        Err(e) => (StatusCode::NOT_FOUND, Json(json!({ "error": e }))),
    }
}

/// DELETE /api/threads/:id
pub async fn delete_thread_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.threads.delete(&id) {
        Ok(_) => (StatusCode::OK, Json(json!({ "status": "ok" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))),
    }
}

/// GET /api/apps?q=chrome
/// Searches the persistent per-machine app index (built once, cached on disk).
pub async fn search_apps_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AppSearchQuery>,
) -> impl IntoResponse {
    let q = query.q.or(query.query).unwrap_or_default();
    let limit = query.limit.unwrap_or(12);
    let backend = state.chat_backend.clone();
    let result = tokio::task::spawn_blocking(move || backend.search_apps(&q, limit, query.refresh))
        .await;
    match result {
        Ok(Ok(value)) => (StatusCode::OK, Json(value)),
        Ok(Err(e)) => (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": e }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

/// POST /api/apps/open — launch an app, file, folder, or URL.
pub async fn open_app_handler(
    State(state): State<Arc<AppState>>,
    Json(body): Json<OpenAppRequest>,
) -> impl IntoResponse {
    let target = body.target.trim().to_string();
    if target.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "target is required" })),
        );
    }
    let backend = state.chat_backend.clone();
    let result =
        tokio::task::spawn_blocking(move || backend.open_app(&target)).await;
    match result {
        Ok(Ok(value)) => (StatusCode::OK, Json(value)),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "error": e }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

/// POST /api/voice/listen — capture one spoken request and return its transcript.
pub async fn voice_listen_handler(
    State(state): State<Arc<AppState>>,
    body: Option<Json<VoiceListenRequest>>,
) -> impl IntoResponse {
    let max_seconds = body
        .as_ref()
        .and_then(|b| b.0.max_seconds)
        .unwrap_or(10)
        .clamp(3, 25);
    let backend = state.chat_backend.clone();
    let result = tokio::task::spawn_blocking(move || backend.listen(max_seconds)).await;
    match result {
        Ok(Ok(value)) => (StatusCode::OK, Json(value)),
        Ok(Err(e)) => (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": e }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

/// POST /api/voice/stop — release the microphone immediately.
pub async fn voice_stop_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    match state.chat_backend.stop_listening() {
        Ok(_) => (StatusCode::OK, Json(json!({ "status": "ok" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))),
    }
}

// ---------------------------------------------------------------------------
// Neural text-to-speech
// ---------------------------------------------------------------------------
// The Edge Read Aloud service is fast, but repeated stock phrases ("On it,
// Sir.") should not cross the network twice. A tiny bounded memory cache keeps
// the conversation overlay immediate while staying invisible on the wire.

struct TtsCacheEntry {
    key: String,
    audio: Arc<Vec<u8>>,
    stamp: AtomicU64,
}

static TTS_CACHE: std::sync::OnceLock<std::sync::Mutex<Vec<TtsCacheEntry>>> =
    std::sync::OnceLock::new();
static TTS_STAMP: AtomicU64 = AtomicU64::new(1);
const TTS_CACHE_MAX: usize = 48;

fn tts_cache_get(key: &str) -> Option<Arc<Vec<u8>>> {
    let cache = TTS_CACHE.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    let mut guard = cache.lock().ok()?;
    let entry = guard.iter_mut().find(|entry| entry.key == key)?;
    entry.stamp.store(TTS_STAMP.fetch_add(1, Ordering::Relaxed), Ordering::Relaxed);
    Some(entry.audio.clone())
}

fn tts_cache_put(key: String, audio: Arc<Vec<u8>>) {
    let cache = TTS_CACHE.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    let Ok(mut guard) = cache.lock() else { return };
    if guard.iter().any(|entry| entry.key == key) {
        return;
    }
    if guard.len() >= TTS_CACHE_MAX {
        if let Some((oldest, _)) = guard
            .iter()
            .enumerate()
            .min_by_key(|(_, entry)| entry.stamp.load(Ordering::Relaxed))
        {
            guard.remove(oldest);
        }
    }
    guard.push(TtsCacheEntry {
        key,
        audio,
        stamp: AtomicU64::new(TTS_STAMP.fetch_add(1, Ordering::Relaxed)),
    });
}

/// POST /api/voice/tts — synthesize speech with a premium Edge neural voice.
pub async fn voice_tts_handler(Json(body): Json<VoiceTtsRequest>) -> Response {
    use axum::http::header;

    let text = body.text.trim();
    if text.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "text is required" })))
            .into_response();
    }
    let voice = body
        .voice
        .as_deref()
        .filter(|voice| !voice.trim().is_empty())
        .unwrap_or(super::tts_edge::DEFAULT_VOICE)
        .to_string();
    let rate = body.rate.unwrap_or(0).clamp(-60, 90);
    let key = format!("{voice}|{rate}|{text}");

    if let Some(audio) = tts_cache_get(&key) {
        let mut response = (StatusCode::OK, (*audio).clone()).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, "audio/mpeg".parse().unwrap());
        headers.insert(header::CACHE_CONTROL, "private, max-age=86400".parse().unwrap());
        headers.insert("x-tts-cache", "hit".parse().unwrap());
        return response;
    }

    let started = std::time::Instant::now();
    match super::tts_edge::synthesize_mp3(text, &voice, rate).await {
        Ok(audio) => {
            let elapsed = started.elapsed().as_millis();
            let audio = Arc::new(audio);
            tts_cache_put(key, audio.clone());
            let mut response = (StatusCode::OK, (*audio).clone()).into_response();
            let headers = response.headers_mut();
            headers.insert(header::CONTENT_TYPE, "audio/mpeg".parse().unwrap());
            headers.insert(header::CACHE_CONTROL, "private, max-age=86400".parse().unwrap());
            headers.insert("x-tts-cache", "miss".parse().unwrap());
            headers.insert(
                "x-tts-ms",
                elapsed.to_string().parse().unwrap_or_else(|_| "0".parse().unwrap()),
            );
            response
        }
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": error, "fallback": "browser" })),
        )
            .into_response(),
    }
}

/// GET /api/voice/voices — curated neural voices for the settings surface.
pub async fn voice_voices_handler() -> impl IntoResponse {
    let voices: Vec<_> = super::tts_edge::CURATED_VOICES
        .iter()
        .map(|voice| {
            json!({
                "id": voice.id,
                "label": voice.label,
                "accent": voice.accent,
                "gender": voice.gender,
                "description": voice.description,
            })
        })
        .collect();
    Json(json!({
        "engine": "edge-neural",
        "default": super::tts_edge::DEFAULT_VOICE,
        "voices": voices,
    }))
}

/// POST /api/threads/:id/messages
pub async fn send_message_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<SendMessageRequest>,
) -> impl IntoResponse {
    let detail = match state.threads.get(&id) {
        Some(d) => d,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": format!("Thread '{}' not found", id) })),
            );
        }
    };

    let prompt = body.text.trim().to_string();
    if prompt.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Message text cannot be empty" })),
        );
    }

    let detail = if let Some(keep_len) = body.replace_from {
        state
            .threads
            .truncate_from(&id, keep_len)
            .unwrap_or(detail)
    } else {
        detail
    };

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let seq_u = MSG_SEQ.fetch_add(1, Ordering::SeqCst);
    let prior_history = detail.messages.clone();

    // 1. Record user message in thread store
    let user_msg = ChatMessage {
        id: format!("msg-{}-{:03}-u", now, seq_u % 1000),
        role: "user".to_string(),
        content: prompt.clone(),
        tool_calls: Vec::new(),
        approval: None,
        timestamp: now,
    };
    let _ = state.threads.append_message(&id, user_msg);

    // 2. Set thread title if it's the first message or titled "New Chat" / "New Conversation"
    if detail.messages.is_empty()
        || detail.title == "New Chat"
        || detail.title == "New Conversation"
    {
        let short_title = crate::harness::summarize_prompt_title(&prompt, 56);
        if !short_title.is_empty() {
            let _ = state.threads.update_title(&id, &short_title);
        }
    }

    // 3. Create channel to receive streaming events from ChatBackend
    let (tx, mut rx) = unbounded_channel();
    let harness = body.harness.unwrap_or(detail.harness);
    let ws_path = detail.workspace_path.clone();
    let thread_id_for_bg = id.clone();
    let hub_for_bg = state.event_hub.clone();
    let threads_for_bg = state.threads.clone();

    // Launch background turn on ChatBackend
    if let Err(e) = state.chat_backend.run_turn_with_history(
        &id,
        &ws_path,
        &harness,
        &prior_history,
        &prompt,
        tx,
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Failed to start chat turn: {}", e) })),
        );
    }

    // Spawn an event forwarder task to pipe events to EventHub and persist final reply
    tokio::spawn(async move {
        let mut accumulated_reply = String::new();
        let mut accumulated_tools = Vec::new();
        let mut pending_approval = None;
        let mut saved = false;

        while let Some(event) = rx.recv().await {
            // Broadcast event to WebSocket subscribers
            hub_for_bg.broadcast_chat_event(&thread_id_for_bg, &event);

            match event {
                crate::chat::ChatEvent::Reply { text } => {
                    accumulated_reply = text;
                }
                crate::chat::ChatEvent::Token { text } => {
                    accumulated_reply.push_str(&text);
                }
                crate::chat::ChatEvent::ToolStart { id, name, brief } => {
                    accumulated_tools.push(crate::chat::ToolCallRecord {
                        id,
                        name,
                        brief,
                        ok: None,
                    });
                }
                crate::chat::ChatEvent::ToolDone { id, ok } => {
                    if let Some(t) = accumulated_tools.iter_mut().find(|t| t.id == id) {
                        t.ok = Some(ok);
                    }
                }
                crate::chat::ChatEvent::ApprovalRequest { id, prompt } => {
                    pending_approval = Some(crate::chat::ApprovalRecord {
                        id,
                        prompt,
                        status: "pending".to_string(),
                    });
                }
                crate::chat::ChatEvent::Done => {
                    let ts = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();

                    if !accumulated_reply.is_empty() || !accumulated_tools.is_empty() {
                        let seq_a = MSG_SEQ.fetch_add(1, Ordering::SeqCst);
                        let asst_msg = ChatMessage {
                            id: format!("msg-{}-{:03}-a", ts, seq_a % 1000),
                            role: "assistant".to_string(),
                            content: accumulated_reply.clone(),
                            tool_calls: accumulated_tools.clone(),
                            approval: pending_approval.clone(),
                            timestamp: ts,
                        };
                        let _ = threads_for_bg.append_message(&thread_id_for_bg, asst_msg);
                    }
                    saved = true;
                    break;
                }
                _ => {}
            }
        }
        if !saved && (!accumulated_reply.is_empty() || !accumulated_tools.is_empty()) {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let seq_a = MSG_SEQ.fetch_add(1, Ordering::SeqCst);
            let asst_msg = ChatMessage {
                id: format!("msg-{}-{:03}-a", ts, seq_a % 1000),
                role: "assistant".to_string(),
                content: accumulated_reply,
                tool_calls: accumulated_tools,
                approval: pending_approval,
                timestamp: ts,
            };
            let _ = threads_for_bg.append_message(&thread_id_for_bg, asst_msg);
        }
    });

    (
        StatusCode::ACCEPTED,
        Json(json!({
            "status": "accepted",
            "thread_id": id,
            "timestamp": now,
        })),
    )
}

/// POST /api/threads/:id/stop
pub async fn stop_thread_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.chat_backend.stop(&id) {
        Ok(_) => (StatusCode::OK, Json(json!({ "status": "stopped" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))),
    }
}

// ---------------------------------------------------------------------------
// Harness Adapters REST Handlers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct OpenHarnessPayload {
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StartHarnessPayload {
    #[serde(default)]
    pub project_path: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
}

/// GET /api/harnesses
pub async fn list_harnesses_handler(
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    (StatusCode::OK, Json(state.harnesses.list_harnesses()))
}

/// GET /api/harnesses/:id/sessions
pub async fn list_harness_sessions_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let sessions = state.harnesses.discover_sessions(&id);
    (StatusCode::OK, Json(sessions))
}

/// POST /api/harnesses/:id/open
pub async fn open_harness_app_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<OpenHarnessPayload>,
) -> impl IntoResponse {
    let path = payload.project_path.unwrap_or_default();
    match state.harnesses.open_app(&id, &path) {
        Ok(_) => (StatusCode::OK, Json(json!({ "status": "opened", "harness": id }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}

/// POST /api/harnesses/:id/start
pub async fn start_harness_session_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(payload): Json<StartHarnessPayload>,
) -> impl IntoResponse {
    let path = payload.project_path.unwrap_or_default();
    let prompt = payload.prompt.unwrap_or_default();
    match state.harnesses.start_session(&id, &path, &prompt) {
        Ok(session_id) => (StatusCode::OK, Json(json!({ "status": "started", "session_id": session_id }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}

/// GET /api/harnesses/:id/sessions/:sid
pub async fn read_harness_session_handler(
    State(state): State<Arc<AppState>>,
    Path((id, sid)): Path<(String, String)>,
) -> impl IntoResponse {
    match state.harnesses.read_session(&id, &sid) {
        Ok(transcript) => (StatusCode::OK, Json(json!(transcript))),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

/// POST /api/harnesses/:id/sessions/:sid/fork
pub async fn fork_harness_session_handler(
    State(state): State<Arc<AppState>>,
    Path((id, sid)): Path<(String, String)>,
) -> impl IntoResponse {
    let transcript = match state.harnesses.read_session(&id, &sid) {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": e.to_string() })),
            );
        }
    };

    let (_, current_path, _) = current_project_info();
    let ws = if !transcript.project_path.is_empty() && StdPath::new(&transcript.project_path).is_dir() {
        transcript.project_path.clone()
    } else {
        current_path
    };
    let title = if transcript.title.is_empty() {
        format!("Forked {} Session", id)
    } else {
        format!("Fork: {}", transcript.title)
    };
    let thread = state.threads.create(Some(&title), &ws, "alfred");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let take_from = transcript.messages.len().saturating_sub(40);
    for (idx, m) in transcript.messages[take_from..].iter().enumerate() {
        let seq = MSG_SEQ.fetch_add(1, Ordering::SeqCst);
        let msg = ChatMessage {
            id: format!("msg-fork-{}-{:03}", idx, seq % 1000),
            role: if m.role == "user" { "user".into() } else { "assistant".into() },
            content: m.content.clone(),
            tool_calls: Vec::new(),
            approval: None,
            timestamp: m.timestamp.unwrap_or(now),
        };
        let _ = state.threads.append_message(&thread.id, msg);
    }
    let updated = state.threads.get(&thread.id).unwrap_or(thread);
    (StatusCode::CREATED, Json(json!(updated)))
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct WorkspaceFilesQuery {
    pub q: Option<String>,
    pub path: Option<String>,
}

fn collect_workspace_files(root: &StdPath, dir: &StdPath, depth: usize, needle: &str, out: &mut Vec<String>) {
    if depth > 6 || out.len() >= 250 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if out.len() >= 250 {
            break;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            ".git" | "node_modules" | "target" | ".venv" | "__pycache__" | "dist" | "build"
        ) || name.starts_with('.')
        {
            continue;
        }
        if path.is_dir() {
            collect_workspace_files(root, &path, depth + 1, needle, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if needle.is_empty() || rel_str.to_lowercase().contains(needle) {
                out.push(rel_str);
            }
        }
    }
}

/// GET /api/workspace/files
pub async fn workspace_files_handler(Query(query): Query<WorkspaceFilesQuery>) -> impl IntoResponse {
    let root = query
        .path
        .filter(|p| !p.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let needle = query.q.unwrap_or_default().trim().to_lowercase();
    let mut files = Vec::new();
    collect_workspace_files(&root, &root, 0, &needle, &mut files);
    files.sort();
    (
        StatusCode::OK,
        Json(json!({
            "root": root.to_string_lossy(),
            "files": files,
        })),
    )
}

#[derive(Debug, Clone, Deserialize)]
pub struct WorkspaceGitRequest {
    pub action: String, // "stage" | "unstage" | "discard"
    pub path: Option<String>,
}

/// POST /api/workspace/git
pub async fn workspace_git_handler(
    State(state): State<Arc<AppState>>,
    Json(body): Json<WorkspaceGitRequest>,
) -> impl IntoResponse {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Some(root) = git_output(&cwd, &["rev-parse", "--show-toplevel"]) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Not a git repository" })),
        );
    };
    let root_path = PathBuf::from(&root);
    let action = body.action.trim().to_lowercase();
    let rel_path = body.path.unwrap_or_default().trim().replace('\\', "/");
    if rel_path.is_empty() || rel_path.contains("..") || rel_path.starts_with('/') {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid relative path" })),
        );
    }

    let res = match action.as_str() {
        "stage" => std::process::Command::new("git")
            .args(["add", "--", &rel_path])
            .current_dir(&root_path)
            .output(),
        "unstage" => std::process::Command::new("git")
            .args(["reset", "HEAD", "--", &rel_path])
            .current_dir(&root_path)
            .output(),
        "discard" => {
            // Untracked files need `git clean -f`, tracked files use `git checkout --`
            let untracked = git_output(&root_path, &["ls-files", "--others", "--exclude-standard", "--", &rel_path])
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if untracked {
                std::process::Command::new("git")
                    .args(["clean", "-fd", "--", &rel_path])
                    .current_dir(&root_path)
                    .output()
            } else {
                std::process::Command::new("git")
                    .args(["checkout", "--", &rel_path])
                    .current_dir(&root_path)
                    .output()
            }
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Unsupported git action '{}'", action) })),
            );
        }
    };

    match res {
        Ok(out) if out.status.success() => {
            let _ = state.event_hub;
            (
                StatusCode::OK,
                Json(json!({ "status": "ok", "action": action, "path": rel_path })),
            )
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": if err.is_empty() { "git command failed".into() } else { err } })),
            )
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

/// POST /api/approvals/:id
pub async fn approval_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<ApprovalActionRequest>,
) -> impl IntoResponse {
    match state.chat_backend.answer_approval(&id, body.allow) {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "status": "ok", "approval_id": id, "allowed": body.allow })),
        ),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))),
    }
}

/// GET /ws/chat/:id
/// Dedicated WebSocket upgrade route for streaming a specific thread's events.
pub async fn ws_chat_handler(
    ws: WebSocketUpgrade,
    Path(thread_id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Response {
    ws.on_upgrade(move |socket| handle_chat_ws_socket(socket, thread_id, state))
}

async fn handle_chat_ws_socket(socket: WebSocket, thread_id: String, state: Arc<AppState>) {
    use futures_util::{SinkExt, StreamExt};

    let (mut ws_sender, mut ws_receiver) = socket.split();
    let mut event_rx = state.event_hub.subscribe();

    // Initial greeting for this chat thread
    let initial_greeting = json!({
        "type": "chat_connected",
        "thread_id": thread_id,
        "timestamp": Utc::now().to_rfc3339(),
    });
    let _ = ws_sender
        .send(Message::Text(initial_greeting.to_string()))
        .await;

    loop {
        tokio::select! {
            event_res = event_rx.recv() => {
                match event_res {
                    Ok(val) => {
                        // Forward events belonging to this thread or global events
                        let belongs_to_thread = val.get("thread_id")
                            .and_then(|t| t.as_str())
                            .map_or(false, |t| t == thread_id);

                        let is_global = val.get("type")
                            .and_then(|t| t.as_str())
                            .map_or(false, |t| t == "telemetry" || t == "workspace_changed");

                        if belongs_to_thread || is_global {
                            let text = val.to_string();
                            if ws_sender.send(Message::Text(text)).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        continue;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        break;
                    }
                }
            }

            inbound_opt = ws_receiver.next() => {
                match inbound_opt {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                            if let Some(msg_type) = val.get("type").and_then(|t| t.as_str()) {
                                if msg_type == "approval" {
                                    if let (Some(aid), Some(allow)) = (
                                        val.get("approval_id").and_then(|a| a.as_str()),
                                        val.get("allow").and_then(|a| a.as_bool()),
                                    ) {
                                        let _ = state.chat_backend.answer_approval(aid, allow);
                                    }
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Ping(ping))) => {
                        if ws_sender.send(Message::Pong(ping)).await.is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        }
    }
}
