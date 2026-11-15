//! Harness Adapters and Session Discovery for ALFRED Universal Command Center.
//!
//! Provides a unified interface across all developer agent harnesses:
//! - ALFRED (native cognitive engine)
//! - Antigravity (`agy` CLI + IDE)
//! - Claude Code (`claude` CLI + app)
//! - Codex (CLI + app)
//! - Cursor (IDE workspace storage)
//! - OpenCode (CLI)

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::chat::ThreadStore;
use crate::Jobs;

/// Metadata describing an agent harness.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessInfo {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub installed: bool,
    pub version: Option<String>,
    pub surfaces: Vec<String>, // ["cli", "app"]
    pub description: String,
}

/// Control capabilities supported by this harness adapter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessCaps {
    pub read: bool,
    pub send: bool,
    pub resume: bool,
    pub start: bool,
    pub open_app: bool,
    pub stop: bool,
}

/// Discovered agent session across any surface (CLI terminal or desktop App).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub harness: String,
    pub surface: String, // "cli" | "app"
    pub project_path: String,
    pub project_name: String,
    pub title: String,
    pub status: String, // "running" | "blocked" | "idle" | "done"
    pub pid: Option<u32>,
    pub updated_at: u64,
}

/// Transcript turn extracted from a native or external harness session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptMessage {
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub timestamp: Option<u64>,
    #[serde(default)]
    pub tool_calls: Vec<String>,
}

/// Full session inspection payload returned by `/api/harnesses/:id/sessions/:sid`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTranscript {
    pub session_id: String,
    pub harness: String,
    pub title: String,
    pub project_path: String,
    pub project_name: String,
    pub status: String,
    pub updated_at: u64,
    #[serde(default)]
    pub resume_command: Option<String>,
    pub messages: Vec<TranscriptMessage>,
}

/// Uniform adapter trait implemented by each harness backend.
pub trait HarnessAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn display(&self) -> HarnessInfo;
    fn capabilities(&self) -> HarnessCaps;
    fn discover(&self) -> Vec<SessionInfo>;
    fn open_in_app(&self, project_path: &str) -> Result<()>;
    fn start_session(&self, project_path: &str, prompt: &str) -> Result<String>;
    fn read_session(&self, session_id: &str) -> Result<SessionTranscript> {
        Err(anyhow::anyhow!(
            "Session transcript reading is not implemented for '{}' ({})",
            self.id(),
            session_id
        ))
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn normalize_win_path(path_str: &str) -> String {
    let mut s = path_str.trim().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    s.trim_end_matches(&['\\', '/'][..]).to_string()
}

fn extract_folder_name(path_str: &str) -> String {
    let norm = normalize_win_path(path_str);
    if norm.is_empty() {
        return "General".to_string();
    }
    let p = Path::new(&norm);
    p.file_name()
        .map(|f| f.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(norm)
}

fn is_noise_ping(title: &str) -> bool {
    let lower = title.trim().to_lowercase();
    lower.is_empty()
        || lower == "echo test"
        || lower == "reply with exactly: alfred online"
        || lower == "<external session imported>"
        || lower == "[alfred host runtime bridge]"
        || (lower.starts_with('/') && !lower.contains(' ') && lower.len() < 24)
}

// ---------------------------------------------------------------------------
// 1. ALFRED Native Adapter
// ---------------------------------------------------------------------------

pub struct AlfredAdapter {
    threads: Arc<ThreadStore>,
    jobs: Arc<Jobs>,
}

impl AlfredAdapter {
    pub fn new(threads: Arc<ThreadStore>, jobs: Arc<Jobs>) -> Self {
        Self { threads, jobs }
    }
}

impl HarnessAdapter for AlfredAdapter {
    fn id(&self) -> &'static str {
        "alfred"
    }

    fn display(&self) -> HarnessInfo {
        HarnessInfo {
            id: "alfred".into(),
            name: "ALFRED Native".into(),
            icon: "terminal".into(),
            installed: true,
            version: Some(env!("CARGO_PKG_VERSION").into()),
            surfaces: vec!["cli".into(), "app".into()],
            description: "Autonomous Batman-grade butler harness with cognitive chat & local tools".into(),
        }
    }

    fn capabilities(&self) -> HarnessCaps {
        HarnessCaps {
            read: true,
            send: true,
            resume: true,
            start: true,
            open_app: true,
            stop: true,
        }
    }

    fn discover(&self) -> Vec<SessionInfo> {
        let mut out = Vec::new();

        // 1. ThreadStore threads
        for t in self.threads.list(None, None) {
            let clean_ws = normalize_win_path(&t.workspace_path);
            let clean_title = summarize_prompt_title(&t.title, 60);
            let display_title = if clean_title.is_empty() {
                if t.title.trim().is_empty() { "New Chat".to_string() } else { t.title.clone() }
            } else {
                clean_title
            };
            out.push(SessionInfo {
                id: t.id.clone(),
                harness: "alfred".into(),
                surface: "app".into(),
                project_path: clean_ws.clone(),
                project_name: extract_folder_name(&clean_ws),
                title: display_title,
                status: "idle".into(),
                pid: None,
                updated_at: t.updated_at,
            });
        }

        // 2. Running fleet jobs
        for job in self.jobs.list() {
            let pid = job.pid;
            let status = match job.status.as_str() {
                "running" => "running",
                "blocked" => "blocked",
                "done" => "done",
                _ => "done",
            };
            out.push(SessionInfo {
                id: job.id.clone(),
                harness: "alfred".into(),
                surface: "cli".into(),
                project_path: job.cwd.clone(),
                project_name: extract_folder_name(&job.cwd),
                title: if job.title.is_empty() {
                    job.prompt.chars().take(40).collect::<String>()
                } else {
                    job.title.clone()
                },
                status: status.into(),
                pid,
                updated_at: now_epoch_secs(),
            });
        }

        out
    }

    fn open_in_app(&self, _project_path: &str) -> Result<()> {
        Ok(())
    }

    fn start_session(&self, project_path: &str, prompt: &str) -> Result<String> {
        let title = if prompt.is_empty() {
            "New Chat".to_string()
        } else {
            prompt.chars().take(40).collect()
        };
        let thread = self.threads.create(Some(&title), project_path, "alfred");
        Ok(thread.id)
    }

    fn read_session(&self, session_id: &str) -> Result<SessionTranscript> {
        if let Some(detail) = self.threads.get(session_id) {
            let messages = detail
                .messages
                .into_iter()
                .map(|m| TranscriptMessage {
                    role: m.role,
                    content: m.content,
                    timestamp: Some(m.timestamp),
                    tool_calls: m.tool_calls.into_iter().map(|t| t.name).collect(),
                })
                .collect();
            return Ok(SessionTranscript {
                session_id: detail.id,
                harness: "alfred".into(),
                title: detail.title,
                project_path: detail.workspace_path.clone(),
                project_name: extract_folder_name(&detail.workspace_path),
                status: "idle".into(),
                updated_at: detail.updated_at,
                resume_command: None,
                messages,
            });
        }
        if let Some(log_text) = self.jobs.read_log(session_id) {
            let jid = session_id.to_string();
            let job = self.jobs.list().into_iter().find(|j| j.id == jid);
            let (title, cwd, status, prompt) = match job {
                Some(j) => (
                    if j.title.is_empty() { j.prompt.clone() } else { j.title },
                    j.cwd,
                    j.status,
                    j.prompt,
                ),
                None => (jid.clone(), String::new(), "done".into(), String::new()),
            };
            let mut messages = Vec::new();
            if !prompt.is_empty() {
                messages.push(TranscriptMessage {
                    role: "user".into(),
                    content: prompt,
                    timestamp: None,
                    tool_calls: Vec::new(),
                });
            }
            if !log_text.trim().is_empty() {
                messages.push(TranscriptMessage {
                    role: "assistant".into(),
                    content: log_text,
                    timestamp: None,
                    tool_calls: Vec::new(),
                });
            }
            return Ok(SessionTranscript {
                session_id: jid,
                harness: "alfred".into(),
                title,
                project_path: cwd.clone(),
                project_name: extract_folder_name(&cwd),
                status,
                updated_at: now_epoch_secs(),
                resume_command: None,
                messages,
            });
        }
        Err(anyhow::anyhow!("ALFRED session '{}' not found", session_id))
    }
}

// ---------------------------------------------------------------------------
// 2. Antigravity Adapter (`agy` CLI + IDE)
// ---------------------------------------------------------------------------

pub struct AntigravityAdapter;

impl AntigravityAdapter {
    pub fn new() -> Self {
        Self
    }

    fn get_brain_dir() -> Option<PathBuf> {
        dirs::home_dir().map(|h| h.join(".gemini").join("antigravity").join("brain"))
    }

    fn get_root_dir() -> Option<PathBuf> {
        dirs::home_dir().map(|h| h.join(".gemini").join("antigravity"))
    }
}

#[derive(Default)]
struct AgySessionMeta {
    title: String,
    project_name: String,
    project_path: String,
    is_child_agent: bool,
    archived: bool,
}

fn load_antigravity_metadata() -> BTreeMap<String, AgySessionMeta> {
    let mut map: BTreeMap<String, AgySessionMeta> = BTreeMap::new();
    let Some(root) = AntigravityAdapter::get_root_dir() else {
        return map;
    };

    // 1. Read annotations/<uuid>.pbtxt (title:"Building A Herder Harness" ...)
    let ann_dir = root.join("annotations");
    if let Ok(rd) = std::fs::read_dir(&ann_dir) {
        for entry in rd.filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("pbtxt") {
                continue;
            }
            let Some(cid) = path.file_stem().map(|s| s.to_string_lossy().to_string()) else {
                continue;
            };
            if let Ok(raw) = std::fs::read_to_string(&path) {
                if let Some(title) = parse_pbtxt_title(&raw) {
                    let entry_meta = map.entry(cid).or_default();
                    if entry_meta.title.is_empty() && !title.trim().is_empty() {
                        entry_meta.title = title.trim().to_string();
                    }
                }
            }
        }
    }

    // 2. Read conversation_summaries.db (FTS human titles, projects & parent_conversation_id)
    let db_path = root.join("conversation_summaries.db");
    if db_path.exists() {
        if let Ok(conn) = rusqlite::Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT conversation_id, COALESCE(title,''), COALESCE(project,''), COALESCE(workspace,''), COALESCE(archived, 0) FROM conversations_fts WHERE chunk_index = -1",
            ) {
                if let Ok(rows) = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                }) {
                    for (cid, fts_title, project, workspace, arch) in rows.flatten() {
                        let m = map.entry(cid).or_default();
                        if m.title.is_empty() && !fts_title.trim().is_empty() {
                            m.title = fts_title.trim().to_string();
                        }
                        let clean_proj = if !project.trim().is_empty() {
                            project.trim().to_string()
                        } else {
                            clean_file_uri(&workspace)
                        };
                        if m.project_name.is_empty() && !clean_proj.is_empty() {
                            m.project_name = clean_proj;
                        }
                        if arch != 0 {
                            m.archived = true;
                        }
                    }
                }
            }

            if let Ok(mut stmt) = conn.prepare(
                "SELECT conversation_id, COALESCE(title,''), COALESCE(workspace_uris,''), COALESCE(parent_conversation_id,'') FROM conversation_summaries",
            ) {
                if let Ok(rows) = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                }) {
                    for (cid, sum_title, uris_json, parent_id) in rows.flatten() {
                        let m = map.entry(cid).or_default();
                        if m.title.is_empty() && !sum_title.trim().is_empty() {
                            m.title = sum_title.trim().to_string();
                        }
                        if !parent_id.trim().is_empty() {
                            m.is_child_agent = true;
                        }
                        if m.project_path.is_empty() && !uris_json.trim().is_empty() {
                            if let Ok(arr) = serde_json::from_str::<Vec<String>>(&uris_json) {
                                if let Some(first) = arr.first() {
                                    let decoded = normalize_win_path(&clean_file_uri(first));
                                    if !decoded.is_empty() {
                                        m.project_path = decoded;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    map
}

impl HarnessAdapter for AntigravityAdapter {
    fn id(&self) -> &'static str {
        "agy"
    }

    fn display(&self) -> HarnessInfo {
        let is_installed = which::which("agy").is_ok()
            || Self::get_brain_dir().map(|p| p.exists()).unwrap_or(false);
        HarnessInfo {
            id: "agy".into(),
            name: "Antigravity".into(),
            icon: "rocket_launch".into(),
            installed: is_installed,
            version: None,
            surfaces: vec!["cli".into(), "app".into()],
            description: "Google Antigravity agentic coding platform (CLI & IDE)".into(),
        }
    }

    fn capabilities(&self) -> HarnessCaps {
        HarnessCaps {
            read: true,
            send: false,
            resume: true,
            start: true,
            open_app: true,
            stop: false,
        }
    }

    fn discover(&self) -> Vec<SessionInfo> {
        let Some(brain_dir) = Self::get_brain_dir() else {
            return Vec::new();
        };
        let Ok(rd) = std::fs::read_dir(&brain_dir) else {
            return Vec::new();
        };

        let meta_map = load_antigravity_metadata();
        let now = SystemTime::now();
        let mut out = Vec::new();

        for entry in rd.filter_map(|e| e.ok()) {
            let conv_id = entry.file_name().to_string_lossy().to_string();
            if conv_id == "tempmediaStorage" || conv_id.starts_with('.') {
                continue;
            }

            let agy_meta = meta_map.get(&conv_id);
            if let Some(m) = agy_meta {
                if m.is_child_agent || m.archived {
                    continue;
                }
            }

            let log_path = entry
                .path()
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl");

            let Ok(meta) = std::fs::metadata(&log_path) else {
                continue;
            };

            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
            let mtime_secs = mtime
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let age_secs = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(u64::MAX);

            let mut project_path = agy_meta.map(|m| m.project_path.clone()).unwrap_or_default();
            let mut title = agy_meta.map(|m| m.title.clone()).unwrap_or_default();

            if project_path.is_empty() || title.is_empty() {
                if let Ok(file) = std::fs::File::open(&log_path) {
                    use std::io::{BufRead, BufReader};
                    let reader = BufReader::new(file);
                    for line in reader.lines().take(60).filter_map(|l| l.ok()) {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                            if project_path.is_empty() {
                                if let Some(uris) = v.get("workspaceUris").and_then(|u| u.as_array()) {
                                    if let Some(first) = uris.first().and_then(|f| f.as_str()) {
                                        project_path = normalize_win_path(&clean_file_uri(first));
                                    }
                                }
                            }
                            let step_type = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
                            if title.is_empty() && (step_type == "USER_INPUT" || step_type.is_empty()) {
                                if let Some(content) = v.get("content").and_then(|c| c.as_str()) {
                                    let cleaned = summarize_prompt_title(content, 56);
                                    if !cleaned.is_empty() && !is_noise_ping(&cleaned) {
                                        title = cleaned;
                                    }
                                }
                            }
                            if !project_path.is_empty() && !title.is_empty() {
                                break;
                            }
                        }
                    }
                }
            }

            if title.is_empty() || is_noise_ping(&title) {
                continue;
            }

            let project_name = if !project_path.is_empty() {
                extract_folder_name(&project_path)
            } else if let Some(m) = agy_meta.filter(|m| !m.project_name.is_empty()) {
                m.project_name.clone()
            } else {
                "General".to_string()
            };

            let status = if age_secs <= 600 { "running" } else { "done" };

            out.push(SessionInfo {
                id: conv_id,
                harness: "agy".into(),
                surface: "app".into(),
                project_path,
                project_name,
                title,
                status: status.into(),
                pid: None,
                updated_at: mtime_secs,
            });
        }

        out
    }

    fn open_in_app(&self, project_path: &str) -> Result<()> {
        if project_path.is_empty() {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "start", "agy"])
                .spawn();
        } else {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "start", "agy", project_path])
                .spawn();
        }
        Ok(())
    }

    fn start_session(&self, project_path: &str, prompt: &str) -> Result<String> {
        let mut cmd = std::process::Command::new("agy");
        if !project_path.is_empty() {
            cmd.current_dir(project_path);
        }
        if !prompt.is_empty() {
            cmd.arg("-p").arg(prompt);
        }
        let child = cmd.spawn()?;
        Ok(format!("agy-pid-{}", child.id()))
    }

    fn read_session(&self, session_id: &str) -> Result<SessionTranscript> {
        let brain_dir = Self::get_brain_dir()
            .ok_or_else(|| anyhow::anyhow!("Antigravity brain dir unavailable"))?;
        let log_path = brain_dir
            .join(session_id)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        if !log_path.exists() {
            return Err(anyhow::anyhow!("Antigravity session '{}' not found", session_id));
        }
        let mtime_secs = std::fs::metadata(&log_path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let meta_map = load_antigravity_metadata();
        let agy_meta = meta_map.get(session_id);
        let file = std::fs::File::open(&log_path)?;
        use std::io::{BufRead, BufReader};
        let reader = BufReader::new(file);
        let mut project_path = agy_meta.map(|m| m.project_path.clone()).unwrap_or_default();
        let mut title = agy_meta.map(|m| m.title.clone()).unwrap_or_default();
        let mut messages: Vec<TranscriptMessage> = Vec::new();

        for line in reader.lines().filter_map(|l| l.ok()) {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if project_path.is_empty() {
                if let Some(uris) = v.get("workspaceUris").and_then(|u| u.as_array()) {
                    if let Some(first) = uris.first().and_then(|f| f.as_str()) {
                        project_path = clean_file_uri(first);
                    }
                }
            }
            let step_type = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
            match step_type {
                "USER_INPUT" => {
                    let raw = v.get("content").and_then(|c| c.as_str()).unwrap_or("");
                    let cleaned = clean_prompt_text(raw);
                    if !cleaned.is_empty() {
                        if title.is_empty() {
                            title = summarize_prompt_title(&cleaned, 56);
                        }
                        messages.push(TranscriptMessage {
                            role: "user".into(),
                            content: cleaned,
                            timestamp: None,
                            tool_calls: Vec::new(),
                        });
                    }
                }
                "PLANNER_RESPONSE" => {
                    let content = v.get("content").and_then(|c| c.as_str()).unwrap_or("").trim().to_string();
                    let tcs: Vec<String> = v
                        .get("tool_calls")
                        .and_then(|a| a.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|t| t.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    if !content.is_empty() || !tcs.is_empty() {
                        messages.push(TranscriptMessage {
                            role: "assistant".into(),
                            content,
                            timestamp: None,
                            tool_calls: tcs,
                        });
                    }
                }
                _ => {}
            }
        }
        if messages.len() > 80 {
            messages.drain(0..messages.len() - 80);
        }
        if title.is_empty() {
            title = format!("Antigravity {}", session_id.chars().take(8).collect::<String>());
        }
        let norm_path = normalize_win_path(&project_path);
        let project_name = agy_meta
            .map(|m| m.project_name.clone())
            .filter(|n| !n.is_empty() && n != "General")
            .unwrap_or_else(|| extract_folder_name(&norm_path));
        Ok(SessionTranscript {
            session_id: session_id.to_string(),
            harness: "agy".into(),
            title,
            project_path: norm_path.clone(),
            project_name,
            status: "done".into(),
            updated_at: mtime_secs,
            resume_command: Some(if norm_path.is_empty() {
                "agy".to_string()
            } else {
                format!("agy \"{}\"", norm_path)
            }),
            messages,
        })
    }
}

// ---------------------------------------------------------------------------
// 3. Claude Code Adapter (`claude` CLI)
// ---------------------------------------------------------------------------

pub struct ClaudeAdapter;

impl ClaudeAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl HarnessAdapter for ClaudeAdapter {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn display(&self) -> HarnessInfo {
        let is_installed = which::which("claude").is_ok()
            || dirs::home_dir().map(|h| h.join(".claude").exists()).unwrap_or(false);
        HarnessInfo {
            id: "claude".into(),
            name: "Claude Code".into(),
            icon: "code".into(),
            installed: is_installed,
            version: None,
            surfaces: vec!["cli".into(), "app".into()],
            description: "Anthropic Claude Code agentic CLI & desktop environment".into(),
        }
    }

    fn capabilities(&self) -> HarnessCaps {
        HarnessCaps {
            read: true,
            send: false,
            resume: true,
            start: true,
            open_app: true,
            stop: false,
        }
    }

    fn discover(&self) -> Vec<SessionInfo> {
        let Some(home) = dirs::home_dir() else {
            return Vec::new();
        };
        let claude_root = home.join(".claude");
        let projects_dir = claude_root.join("projects");
        let history_file = claude_root.join("history.jsonl");

        let mut history_map: BTreeMap<String, (String, String, u64)> = BTreeMap::new();
        if let Ok(h_raw) = std::fs::read_to_string(&history_file) {
            for line in h_raw.lines() {
                let l = line.trim();
                if !l.starts_with('{') {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(l) {
                    if let Some(sid) = v["sessionId"].as_str() {
                        let proj = normalize_win_path(v["project"].as_str().unwrap_or(""));
                        let disp = v["display"].as_str().unwrap_or("").to_string();
                        let ts = v["timestamp"].as_u64().unwrap_or(0);
                        let cleaned = summarize_prompt_title(&disp, 56);
                        let prev = history_map.get(sid);
                        let prefer = prev.map(|(_, d, _)| d.trim().is_empty() || d.trim().starts_with('/')).unwrap_or(true);
                        if !cleaned.is_empty() && !is_noise_ping(&cleaned) && prefer {
                            history_map.insert(sid.to_string(), (proj, cleaned, ts));
                        } else if !proj.is_empty() && prev.map(|(p, _, _)| p.is_empty()).unwrap_or(true) {
                            history_map.insert(sid.to_string(), (proj, String::new(), ts));
                        }
                    }
                }
            }
        }

        let Ok(rd) = std::fs::read_dir(&projects_dir) else {
            return Vec::new();
        };

        let now = SystemTime::now();
        let mut out = Vec::new();

        for p_entry in rd.filter_map(|e| e.ok()) {
            let p_path = p_entry.path();
            if !p_path.is_dir() {
                continue;
            }
            let Ok(files) = std::fs::read_dir(&p_path) else {
                continue;
            };

            for f_entry in files.filter_map(|e| e.ok()) {
                let f_path = f_entry.path();
                if f_path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                    continue;
                }

                let session_id = f_path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();

                let Ok(meta) = f_entry.metadata() else {
                    continue;
                };

                let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
                let mtime_secs = mtime
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let age_secs = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(u64::MAX);

                let (mut project_path, mut title) = if let Some((proj, disp, _)) = history_map.get(&session_id) {
                    (proj.clone(), summarize_prompt_title(disp, 54))
                } else {
                    (String::new(), String::new())
                };

                if project_path.is_empty() || title.is_empty() {
                    if let Ok(file) = std::fs::File::open(&f_path) {
                        use std::io::{BufRead, BufReader};
                        let reader = BufReader::new(file);
                        for line in reader.lines().take(80).filter_map(|l| l.ok()) {
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                                if project_path.is_empty() {
                                    if let Some(c) = v.get("cwd").and_then(|x| x.as_str()) {
                                        if !c.is_empty() {
                                            project_path = normalize_win_path(c);
                                        }
                                    }
                                }
                                let is_meta = v.get("isMeta").and_then(|m| m.as_bool()).unwrap_or(false);
                                if !is_meta && title.is_empty() && v.get("type").and_then(|t| t.as_str()) == Some("user") {
                                    let txt = extract_claude_content(&v["message"]["content"]);
                                    let cand = summarize_prompt_title(&txt, 56);
                                    if !cand.is_empty() && !is_noise_ping(&cand) {
                                        title = cand;
                                    }
                                }
                                if !project_path.is_empty() && !title.is_empty() {
                                    break;
                                }
                            }
                        }
                    }
                }

                if project_path.is_empty() {
                    let folder_name = p_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    project_path = normalize_win_path(&decode_claude_project_slug(&folder_name));
                }
                if title.is_empty() || is_noise_ping(&title) {
                    continue;
                }

                let status = if age_secs <= 600 { "running" } else { "done" };

                out.push(SessionInfo {
                    id: session_id,
                    harness: "claude".into(),
                    surface: "cli".into(),
                    project_path: project_path.clone(),
                    project_name: extract_folder_name(&project_path),
                    title,
                    status: status.into(),
                    pid: None,
                    updated_at: mtime_secs,
                });
            }
        }

        out
    }

    fn open_in_app(&self, project_path: &str) -> Result<()> {
        if !project_path.is_empty() {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "start", "cmd", "/k", "claude"])
                .current_dir(project_path)
                .spawn();
        } else {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "start", "cmd", "/k", "claude"])
                .spawn();
        }
        Ok(())
    }

    fn start_session(&self, project_path: &str, prompt: &str) -> Result<String> {
        let mut cmd = std::process::Command::new("claude");
        if !project_path.is_empty() {
            cmd.current_dir(project_path);
        }
        if !prompt.is_empty() {
            cmd.arg("-p").arg(prompt);
        }
        let child = cmd.spawn()?;
        Ok(format!("claude-pid-{}", child.id()))
    }

    fn read_session(&self, session_id: &str) -> Result<SessionTranscript> {
        let projects_dir = dirs::home_dir()
            .ok_or_else(|| anyhow::anyhow!("Home dir unavailable"))?
            .join(".claude")
            .join("projects");
        let mut found: Option<PathBuf> = None;
        if let Ok(rd) = std::fs::read_dir(&projects_dir) {
            for p_entry in rd.filter_map(|e| e.ok()) {
                let cand = p_entry.path().join(format!("{}.jsonl", session_id));
                if cand.exists() {
                    found = Some(cand);
                    break;
                }
            }
        }
        let f_path = found.ok_or_else(|| anyhow::anyhow!("Claude session '{}' not found", session_id))?;
        let mtime_secs = std::fs::metadata(&f_path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let file = std::fs::File::open(&f_path)?;
        use std::io::{BufRead, BufReader};
        let reader = BufReader::new(file);
        let mut project_path = String::new();
        let mut title = String::new();
        let mut messages: Vec<TranscriptMessage> = Vec::new();

        for line in reader.lines().filter_map(|l| l.ok()) {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if project_path.is_empty() {
                if let Some(c) = v.get("cwd").and_then(|x| x.as_str()) {
                    if !c.is_empty() {
                        project_path = c.to_string();
                    }
                }
            }
            let kind = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
            if kind == "user" || kind == "assistant" {
                let raw = extract_claude_content(&v["message"]["content"]);
                let cleaned = clean_prompt_text(&raw);
                let tool_calls = extract_claude_tool_uses(&v["message"]["content"]);
                if !cleaned.is_empty() || !tool_calls.is_empty() {
                    if kind == "user" && title.is_empty() && !cleaned.is_empty() {
                        title = summarize_prompt_title(&cleaned, 54);
                    }
                    messages.push(TranscriptMessage {
                        role: kind.to_string(),
                        content: cleaned,
                        timestamp: None,
                        tool_calls,
                    });
                }
            }
        }
        if project_path.is_empty() {
            if let Some(slug) = f_path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()) {
                project_path = decode_claude_project_slug(&slug);
            }
        }
        if messages.len() > 80 {
            messages.drain(0..messages.len() - 80);
        }
        if title.is_empty() {
            title = format!("Claude {}", session_id.chars().take(8).collect::<String>());
        }
        Ok(SessionTranscript {
            session_id: session_id.to_string(),
            harness: "claude".into(),
            title,
            project_path: project_path.clone(),
            project_name: extract_folder_name(&project_path),
            status: "done".into(),
            updated_at: mtime_secs,
            resume_command: Some(format!("claude --resume {}", session_id)),
            messages,
        })
    }
}

// ---------------------------------------------------------------------------
// 4. Codex Adapter (OpenAI Codex CLI + Sessions)
// ---------------------------------------------------------------------------

pub struct CodexAdapter;

impl CodexAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl HarnessAdapter for CodexAdapter {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn display(&self) -> HarnessInfo {
        let is_installed = which::which("codex").is_ok()
            || dirs::home_dir().map(|h| h.join(".codex").exists()).unwrap_or(false);
        HarnessInfo {
            id: "codex".into(),
            name: "Codex".into(),
            icon: "psychology".into(),
            installed: is_installed,
            version: None,
            surfaces: vec!["cli".into(), "app".into()],
            description: "OpenAI Codex CLI and harness environment".into(),
        }
    }

    fn capabilities(&self) -> HarnessCaps {
        HarnessCaps {
            read: true,
            send: false,
            resume: true,
            start: true,
            open_app: true,
            stop: false,
        }
    }

    fn discover(&self) -> Vec<SessionInfo> {
        let Some(home) = dirs::home_dir() else {
            return Vec::new();
        };
        let codex_root = home.join(".codex");
        let sessions_dir = codex_root.join("sessions");
        let meta_map = load_codex_metadata(&codex_root);

        let mut out = Vec::new();
        let now = SystemTime::now();

        if sessions_dir.exists() {
            scan_codex_dir(&sessions_dir, now, &meta_map, &mut out);
        }

        out
    }

    fn open_in_app(&self, project_path: &str) -> Result<()> {
        if !project_path.is_empty() {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "start", "cmd", "/k", "codex"])
                .current_dir(project_path)
                .spawn();
        } else {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "start", "cmd", "/k", "codex"])
                .spawn();
        }
        Ok(())
    }

    fn start_session(&self, project_path: &str, prompt: &str) -> Result<String> {
        let mut cmd = std::process::Command::new("codex");
        if !project_path.is_empty() {
            cmd.current_dir(project_path);
        }
        if !prompt.is_empty() {
            cmd.arg("exec").arg(prompt);
        }
        let child = cmd.spawn()?;
        Ok(format!("codex-pid-{}", child.id()))
    }

    fn read_session(&self, session_id: &str) -> Result<SessionTranscript> {
        let codex_root = dirs::home_dir()
            .ok_or_else(|| anyhow::anyhow!("Home dir unavailable"))?
            .join(".codex");
        let meta_map = load_codex_metadata(&codex_root);
        let path = find_codex_file(&codex_root.join("sessions"), session_id)
            .or_else(|| find_codex_file(&codex_root.join("archived_sessions"), session_id))
            .ok_or_else(|| anyhow::anyhow!("Codex session '{}' not found", session_id))?;

        let mtime_secs = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let uuid_key = extract_codex_uuid(session_id);
        let meta_hit = meta_map.get(session_id).or_else(|| meta_map.get(&uuid_key));

        let file = std::fs::File::open(&path)?;
        use std::io::{BufRead, BufReader};
        let reader = BufReader::new(file);
        let mut project_path = meta_hit
            .map(|m| normalize_win_path(&m.cwd))
            .unwrap_or_default();
        let mut resume_uuid = uuid_key;
        let mut title = meta_hit
            .map(|m| summarize_prompt_title(&m.title, 60))
            .filter(|t| !t.is_empty() && !is_noise_ping(t))
            .unwrap_or_default();
        let mut messages: Vec<TranscriptMessage> = Vec::new();

        for line in reader.lines().filter_map(|l| l.ok()) {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            let kind = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
            match kind {
                "session_meta" => {
                    if project_path.is_empty() {
                        if let Some(cwd) = v["payload"]["cwd"].as_str() {
                            project_path = normalize_win_path(cwd);
                        }
                    }
                    if resume_uuid.is_empty() {
                        if let Some(sid) = v["payload"]["id"]
                            .as_str()
                            .or_else(|| v["payload"]["session_id"].as_str())
                        {
                            resume_uuid = sid.to_string();
                        }
                    }
                }
                "event_msg" => {
                    let ev = v["payload"]["type"].as_str().unwrap_or("");
                    if ev == "user_message" {
                        let raw = v["payload"]["message"].as_str().unwrap_or("");
                        let cleaned = clean_prompt_text(raw);
                        if !cleaned.is_empty() {
                            if title.is_empty() && !is_noise_ping(&cleaned) {
                                title = summarize_prompt_title(&cleaned, 54);
                            }
                            messages.push(TranscriptMessage {
                                role: "user".into(),
                                content: cleaned,
                                timestamp: None,
                                tool_calls: Vec::new(),
                            });
                        }
                    } else if ev == "agent_message" {
                        let msg = v["payload"]["message"].as_str().unwrap_or("").trim().to_string();
                        if !msg.is_empty() && msg != "<EXTERNAL SESSION IMPORTED>" {
                            messages.push(TranscriptMessage {
                                role: "assistant".into(),
                                content: msg,
                                timestamp: None,
                                tool_calls: Vec::new(),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        if messages.len() > 80 {
            messages.drain(0..messages.len() - 80);
        }
        if title.is_empty() {
            title = format!("Codex {}", session_id.chars().take(18).collect::<String>());
        }
        let resume_cmd = if !resume_uuid.is_empty() {
            Some(format!("codex resume {}", resume_uuid))
        } else {
            Some("codex".into())
        };
        Ok(SessionTranscript {
            session_id: session_id.to_string(),
            harness: "codex".into(),
            title,
            project_path: project_path.clone(),
            project_name: extract_folder_name(&project_path),
            status: "done".into(),
            updated_at: mtime_secs,
            resume_command: resume_cmd,
            messages,
        })
    }
}

fn find_codex_file(dir: &Path, session_id: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            if let Some(hit) = find_codex_file(&path, session_id) {
                return Some(hit);
            }
            continue;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with("rollout-") && name.ends_with(".jsonl") {
            let stem = name.trim_end_matches(".jsonl");
            if stem == session_id {
                return Some(path);
            }
        }
    }
    None
}

#[derive(Default)]
struct CodexSessionMeta {
    title: String,
    cwd: String,
    archived: bool,
}

fn extract_codex_uuid(session_id: &str) -> String {
    // Handles both `rollout-2026-10-28T15-59-52-01a181f3-acf1-7cb3-8e1c-1758d3fc2d9b`
    // and multi-segment `<parent>_<uuid>` filenames by extracting the trailing 36-char UUID if present.
    if session_id.len() >= 36 {
        let tail = &session_id[session_id.len() - 36..];
        if tail.bytes().filter(|&b| b == b'-').count() == 4 {
            return tail.to_string();
        }
    }
    session_id.to_string()
}

fn load_codex_metadata(codex_root: &Path) -> BTreeMap<String, CodexSessionMeta> {
    let mut map: BTreeMap<String, CodexSessionMeta> = BTreeMap::new();

    // 1. User-curated / AI-generated titles in session_index.jsonl
    let idx_path = codex_root.join("session_index.jsonl");
    if let Ok(raw) = std::fs::read_to_string(&idx_path) {
        for line in raw.lines() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                if let (Some(id), Some(name)) = (
                    v.get("id").and_then(|s| s.as_str()),
                    v.get("thread_name").and_then(|s| s.as_str()),
                ) {
                    let clean = summarize_prompt_title(name, 60);
                    if !clean.is_empty() && !is_noise_ping(&clean) {
                        map.entry(id.to_string()).or_default().title = clean;
                    }
                }
            }
        }
    }

    // 2. Codex Desktop SQLite threads index (`state_5.sqlite`)
    let db_path = codex_root.join("state_5.sqlite");
    if db_path.exists() {
        if let Ok(conn) = rusqlite::Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, COALESCE(NULLIF(name,''), NULLIF(title,''), ''), COALESCE(first_user_message,''), COALESCE(cwd,''), COALESCE(archived, 0) FROM threads",
            ) {
                if let Ok(rows) = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                }) {
                    for (id, db_title, first_msg, cwd, archived) in rows.flatten() {
                        let m = map.entry(id).or_default();
                        if archived != 0 {
                            m.archived = true;
                        }
                        if m.cwd.is_empty() && !cwd.trim().is_empty() {
                            m.cwd = normalize_win_path(&cwd);
                        }
                        if m.title.is_empty() {
                            let cand_raw = if !db_title.trim().is_empty() { &db_title } else { &first_msg };
                            let cand = summarize_prompt_title(cand_raw, 60);
                            if !cand.is_empty() && !is_noise_ping(&cand) {
                                m.title = cand;
                            } else if !first_msg.trim().is_empty() && is_noise_ping(&summarize_prompt_title(&first_msg, 60)) {
                                // Explicitly mark synthetic smoke pings archived so they don't clutter chats
                                m.archived = true;
                            }
                        }
                    }
                }
            }
        }
    }

    map
}

fn scan_codex_dir(
    dir: &Path,
    now: SystemTime,
    meta_map: &BTreeMap<String, CodexSessionMeta>,
    out: &mut Vec<SessionInfo>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            scan_codex_dir(&path, now, meta_map, out);
            continue;
        }

        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !name.starts_with("rollout-") || name.ends_with(".zst") {
            continue;
        }

        let Ok(meta) = entry.metadata() else {
            continue;
        };

        let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
        let mtime_secs = mtime
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let age_secs = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(u64::MAX);

        let session_id = name.trim_end_matches(".zst").trim_end_matches(".jsonl").to_string();
        let uuid_key = extract_codex_uuid(&session_id);
        let meta_hit = meta_map.get(&session_id).or_else(|| meta_map.get(&uuid_key));
        if let Some(m) = meta_hit {
            if m.archived {
                continue;
            }
        }

        let status = if age_secs <= 600 { "running" } else { "done" };
        let mut project_path = meta_hit.map(|m| m.cwd.clone()).unwrap_or_default();
        let mut title = meta_hit.map(|m| m.title.clone()).unwrap_or_default();

        if project_path.is_empty() || title.is_empty() {
            if let Ok(file) = std::fs::File::open(&path) {
                use std::io::{BufRead, BufReader};
                let reader = BufReader::new(file);
                for line in reader.lines().take(150).filter_map(|l| l.ok()) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                        let kind = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
                        if kind == "session_meta" && project_path.is_empty() {
                            if let Some(c) = v["payload"]["cwd"].as_str() {
                                project_path = normalize_win_path(c);
                            }
                        } else if kind == "event_msg" && v["payload"]["type"].as_str() == Some("user_message") && title.is_empty() {
                            if let Some(m) = v["payload"]["message"].as_str() {
                                let cand = summarize_prompt_title(m, 58);
                                if !cand.is_empty() && !is_noise_ping(&cand) {
                                    title = cand;
                                }
                            }
                        }
                        if !project_path.is_empty() && !title.is_empty() {
                            break;
                        }
                    }
                }
            }
        }

        if title.is_empty() || is_noise_ping(&title) {
            continue;
        }
        let project_name = extract_folder_name(&project_path);

        out.push(SessionInfo {
            id: session_id,
            harness: "codex".into(),
            surface: "cli".into(),
            project_path,
            project_name,
            title,
            status: status.into(),
            pid: None,
            updated_at: mtime_secs,
        });
    }
}

// ---------------------------------------------------------------------------
// 5. Cursor Adapter (IDE workspace storage scanner)
// ---------------------------------------------------------------------------

pub struct CursorAdapter;

impl CursorAdapter {
    pub fn new() -> Self {
        Self
    }

    fn get_storage_dir() -> Option<PathBuf> {
        #[cfg(windows)]
        {
            if let Ok(appdata) = std::env::var("APPDATA") {
                return Some(PathBuf::from(appdata).join("Cursor").join("User").join("workspaceStorage"));
            }
        }
        dirs::config_dir().map(|c| c.join("Cursor").join("User").join("workspaceStorage"))
    }
}

impl HarnessAdapter for CursorAdapter {
    fn id(&self) -> &'static str {
        "cursor"
    }

    fn display(&self) -> HarnessInfo {
        let is_installed = which::which("cursor").is_ok()
            || Self::get_storage_dir().map(|p| p.exists()).unwrap_or(false);
        HarnessInfo {
            id: "cursor".into(),
            name: "Cursor".into(),
            icon: "near_me".into(),
            installed: is_installed,
            version: None,
            surfaces: vec!["app".into(), "cli".into()],
            description: "Cursor AI Code Editor & Agent environment".into(),
        }
    }

    fn capabilities(&self) -> HarnessCaps {
        HarnessCaps {
            read: true,
            send: false,
            resume: false,
            start: false,
            open_app: true,
            stop: false,
        }
    }

    fn discover(&self) -> Vec<SessionInfo> {
        let Some(storage_dir) = Self::get_storage_dir() else {
            return Vec::new();
        };
        let Ok(rd) = std::fs::read_dir(&storage_dir) else {
            return Vec::new();
        };

        let now = SystemTime::now();
        let mut out = Vec::new();

        for entry in rd.filter_map(|e| e.ok()) {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }

            let ws_json = path.join("workspace.json");
            let Ok(content) = std::fs::read_to_string(&ws_json) else {
                continue;
            };

            let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) else {
                continue;
            };

            let folder_uri = val.get("folder").and_then(|f| f.as_str()).unwrap_or_default();
            if folder_uri.is_empty() {
                continue;
            }

            let project_path = clean_file_uri(folder_uri);
            let project_name = extract_folder_name(&project_path);

            let vscdb = path.join("state.vscdb");
            let mtime = std::fs::metadata(&vscdb)
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);

            let mtime_secs = mtime
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let age_secs = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(u64::MAX);

            let status = if age_secs <= 900 { "running" } else { "idle" };

            let session_id = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();

            out.push(SessionInfo {
                id: session_id,
                harness: "cursor".into(),
                surface: "app".into(),
                project_path,
                project_name: project_name.clone(),
                title: format!("{} Editor Workspace", project_name),
                status: status.into(),
                pid: None,
                updated_at: mtime_secs,
            });
        }

        out
    }

    fn open_in_app(&self, project_path: &str) -> Result<()> {
        if !project_path.is_empty() {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "cursor", project_path])
                .spawn();
        } else {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "cursor"])
                .spawn();
        }
        Ok(())
    }

    fn start_session(&self, project_path: &str, _prompt: &str) -> Result<String> {
        self.open_in_app(project_path)?;
        Ok("cursor-workspace".into())
    }

    fn read_session(&self, session_id: &str) -> Result<SessionTranscript> {
        let storage_dir = Self::get_storage_dir()
            .ok_or_else(|| anyhow::anyhow!("Cursor workspaceStorage unavailable"))?;
        let ws_dir = storage_dir.join(session_id);
        let ws_json = ws_dir.join("workspace.json");
        if !ws_dir.exists() {
            return Err(anyhow::anyhow!("Cursor workspace '{}' not found", session_id));
        }

        let project_path = std::fs::read_to_string(&ws_json)
            .ok()
            .and_then(|c| serde_json::from_str::<serde_json::Value>(&c).ok())
            .and_then(|v| v.get("folder").and_then(|f| f.as_str()).map(clean_file_uri))
            .unwrap_or_default();
        let project_name = extract_folder_name(&project_path);

        let vscdb = ws_dir.join("state.vscdb");
        let mtime_secs = std::fs::metadata(&vscdb)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let mut messages: Vec<TranscriptMessage> = Vec::new();
        if vscdb.exists() {
            if let Ok(conn) = rusqlite::Connection::open_with_flags(
                &vscdb,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            ) {
                let mut stmt = conn.prepare(
                    "SELECT key, value FROM ItemTable WHERE key IN ('composer.composerData', 'workbench.panel.aichat.view.aichat.chatdata')",
                ).ok();
                if let Some(ref mut st) = stmt {
                    if let Ok(rows) = st.query_map([], |row| {
                        let k: String = row.get(0)?;
                        let v: String = row.get(1)?;
                        Ok((k, v))
                    }) {
                        for item in rows.flatten() {
                            if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(&item.1) {
                                extract_cursor_messages(&json_val, &mut messages);
                            }
                        }
                    }
                }
            }
        }
        if messages.is_empty() {
            messages.push(TranscriptMessage {
                role: "assistant".into(),
                content: format!(
                    "Cursor IDE workspace `{}` ({}). Open in Cursor or launch an interactive agent pane in this directory.",
                    project_name, project_path
                ),
                timestamp: None,
                tool_calls: Vec::new(),
            });
        }
        if messages.len() > 80 {
            messages.drain(0..messages.len() - 80);
        }

        Ok(SessionTranscript {
            session_id: session_id.to_string(),
            harness: "cursor".into(),
            title: format!("{} Editor Workspace", project_name),
            project_path,
            project_name,
            status: "idle".into(),
            updated_at: mtime_secs,
            resume_command: None,
            messages,
        })
    }
}

// ---------------------------------------------------------------------------
// 6. OpenCode Adapter (`~/.local/share/opencode/opencode.db` + tabs.json fallback)
// ---------------------------------------------------------------------------

pub struct OpenCodeAdapter;

impl OpenCodeAdapter {
    pub fn new() -> Self {
        Self
    }

    fn db_path() -> Option<PathBuf> {
        let p = dirs::home_dir()?
            .join(".local")
            .join("share")
            .join("opencode")
            .join("opencode.db");
        if p.exists() {
            Some(p)
        } else {
            None
        }
    }
}

impl HarnessAdapter for OpenCodeAdapter {
    fn id(&self) -> &'static str {
        "opencode"
    }

    fn display(&self) -> HarnessInfo {
        let is_installed = which::which("opencode").is_ok()
            || Self::db_path().is_some()
            || dirs::home_dir()
                .map(|h| h.join(".local").join("state").join("opencode").exists())
                .unwrap_or(false);
        HarnessInfo {
            id: "opencode".into(),
            name: "OpenCode".into(),
            icon: "integration_instructions".into(),
            installed: is_installed,
            version: None,
            surfaces: vec!["cli".into(), "app".into()],
            description: "Open-source terminal coding harness".into(),
        }
    }

    fn capabilities(&self) -> HarnessCaps {
        HarnessCaps {
            read: true,
            send: false,
            resume: true,
            start: true,
            open_app: false,
            stop: false,
        }
    }

    fn discover(&self) -> Vec<SessionInfo> {
        let now_secs = now_epoch_secs();
        if let Some(db_path) = Self::db_path() {
            if let Ok(conn) = rusqlite::Connection::open_with_flags(
                &db_path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            ) {
                let mut out = Vec::new();
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT s.id, COALESCE(NULLIF(s.title,''), s.slug), COALESCE(NULLIF(s.directory,''), p.worktree, ''), COALESCE(s.time_updated, s.time_created, 0), s.time_idle FROM session_v2 s LEFT JOIN project p ON s.project_id = p.id WHERE s.time_archived IS NULL ORDER BY COALESCE(s.time_updated, s.time_created) DESC LIMIT 60",
                ) {
                    if let Ok(rows) = stmt.query_map([], |row| {
                        let id: String = row.get(0)?;
                        let title: String = row.get(1)?;
                        let dir: String = row.get(2)?;
                        let updated_raw: i64 = row.get(3)?;
                        let time_idle: Option<i64> = row.get(4)?;
                        Ok((id, title, dir, updated_raw, time_idle))
                    }) {
                        for r in rows.flatten() {
                            let (id, title, dir, updated_raw, time_idle) = r;
                            let updated_secs = if updated_raw > 10_000_000_000 {
                                (updated_raw / 1000) as u64
                            } else {
                                updated_raw.max(0) as u64
                            };
                            let age = now_secs.saturating_sub(updated_secs);
                            let status = if time_idle.unwrap_or(1) == 0 || age <= 300 {
                                "running"
                            } else {
                                "done"
                            };
                            let norm_dir = normalize_win_path(&dir);
                            let clean_title = summarize_prompt_title(&title, 60);
                            if clean_title.is_empty() || is_noise_ping(&clean_title) {
                                continue;
                            }
                            out.push(SessionInfo {
                                id,
                                harness: "opencode".into(),
                                surface: "cli".into(),
                                project_path: norm_dir.clone(),
                                project_name: extract_folder_name(&norm_dir),
                                title: clean_title,
                                status: status.into(),
                                pid: None,
                                updated_at: updated_secs,
                            });
                        }
                    }
                }
                if !out.is_empty() {
                    return out;
                }
            }
        }

        // Fallback: tabs.json
        let Some(home) = dirs::home_dir() else {
            return Vec::new();
        };
        let state_dir = home.join(".local").join("state").join("opencode");
        let candidate_paths = [
            state_dir.join("latest").join("tui").join("tabs.json"),
            state_dir.join("tui").join("tabs.json"),
        ];

        let mut tabs_file = None;
        for p in candidate_paths {
            if p.exists() {
                tabs_file = Some(p);
                break;
            }
        }

        let Some(tf) = tabs_file else {
            return Vec::new();
        };

        let Ok(content) = std::fs::read_to_string(&tf) else {
            return Vec::new();
        };

        let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) else {
            return Vec::new();
        };

        let now = SystemTime::now();
        let mtime = std::fs::metadata(&tf)
            .and_then(|m| m.modified())
            .unwrap_or(UNIX_EPOCH);
        let mtime_secs = mtime
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let age_secs = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(u64::MAX);

        let status = if age_secs <= 600 { "running" } else { "done" };

        let mut out = Vec::new();
        if let Some(arr) = v.as_array() {
            for (idx, item) in arr.iter().enumerate() {
                let raw_title = item.get("title").and_then(|t| t.as_str()).unwrap_or("Session");
                let cwd = item.get("cwd").and_then(|c| c.as_str()).unwrap_or("");
                let norm_cwd = normalize_win_path(cwd);
                let clean_title = summarize_prompt_title(raw_title, 56);
                if clean_title.is_empty() || is_noise_ping(&clean_title) {
                    continue;
                }
                out.push(SessionInfo {
                    id: format!("opencode-tab-{}", idx),
                    harness: "opencode".into(),
                    surface: "cli".into(),
                    project_path: norm_cwd.clone(),
                    project_name: extract_folder_name(&norm_cwd),
                    title: clean_title,
                    status: status.into(),
                    pid: None,
                    updated_at: mtime_secs,
                });
            }
        }

        out
    }

    fn open_in_app(&self, _project_path: &str) -> Result<()> {
        Ok(())
    }

    fn start_session(&self, project_path: &str, prompt: &str) -> Result<String> {
        let mut cmd = std::process::Command::new("opencode");
        if !project_path.is_empty() {
            cmd.current_dir(project_path);
        }
        if !prompt.is_empty() {
            cmd.arg("run").arg(prompt);
        }
        let child = cmd.spawn()?;
        Ok(format!("opencode-pid-{}", child.id()))
    }

    fn read_session(&self, session_id: &str) -> Result<SessionTranscript> {
        let db_path = Self::db_path()
            .ok_or_else(|| anyhow::anyhow!("OpenCode database not found"))?;
        let conn = rusqlite::Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;

        let (title, project_path, updated_raw): (String, String, i64) = conn.query_row(
            "SELECT COALESCE(NULLIF(s.title,''), s.slug), COALESCE(NULLIF(s.directory,''), p.worktree, ''), COALESCE(s.time_updated, s.time_created, 0) FROM session_v2 s LEFT JOIN project p ON s.project_id = p.id WHERE s.id = ?1",
            [session_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).map_err(|_| anyhow::anyhow!("OpenCode session '{}' not found", session_id))?;

        let updated_at = if updated_raw > 10_000_000_000 {
            (updated_raw / 1000) as u64
        } else {
            updated_raw.max(0) as u64
        };

        // Preload session_part grouped by message_id as fallback/supplement
        let mut parts_by_msg: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
        if let Ok(mut pstmt) = conn.prepare(
            "SELECT message_id, type, data FROM session_part WHERE session_id = ?1 ORDER BY ordinal ASC",
        ) {
            if let Ok(rows) = pstmt.query_map([session_id], |row| {
                let mid: String = row.get(0)?;
                let ptype: String = row.get(1)?;
                let pdata: String = row.get(2)?;
                Ok((mid, ptype, pdata))
            }) {
                for (mid, ptype, pdata) in rows.flatten() {
                    if ptype == "text" {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&pdata) {
                            if let Some(txt) = v.get("text").and_then(|t| t.as_str()) {
                                if !txt.trim().is_empty() {
                                    parts_by_msg.entry(mid).or_default().push(txt.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut messages: Vec<TranscriptMessage> = Vec::new();
        let mut stmt = conn.prepare(
            "SELECT id, type, data, time_created FROM session_message WHERE session_id = ?1 AND type IN ('user', 'assistant') ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([session_id], |row| {
            let mid: String = row.get(0)?;
            let mtype: String = row.get(1)?;
            let data: String = row.get(2)?;
            let ts: i64 = row.get(3)?;
            Ok((mid, mtype, data, ts))
        })?;

        for row in rows.flatten() {
            let (mid, role, data_str, ts) = row;
            let mut text = String::new();
            let mut tools = Vec::new();
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&data_str) {
                if let Some(s) = v.get("content").and_then(|c| c.as_str()) {
                    text.push_str(s);
                } else if let Some(arr) = v.get("content").and_then(|c| c.as_array()) {
                    for part in arr {
                        let ptype = part.get("type").and_then(|t| t.as_str()).unwrap_or("");
                        match ptype {
                            "text" => {
                                if let Some(t) = part.get("text").and_then(|x| x.as_str()) {
                                    if !text.is_empty() {
                                        text.push('\n');
                                    }
                                    text.push_str(t);
                                }
                            }
                            "tool" | "tool-invocation" | "tool_use" => {
                                if let Some(n) = part
                                    .get("tool")
                                    .or_else(|| part.get("name"))
                                    .or_else(|| part.get("toolName"))
                                    .and_then(|x| x.as_str())
                                {
                                    tools.push(n.to_string());
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            if text.trim().is_empty() {
                if let Some(extra_parts) = parts_by_msg.get(&mid) {
                    text = extra_parts.join("\n");
                }
            }
            let cleaned = if role == "user" { clean_prompt_text(&text) } else { text.trim().to_string() };
            if !cleaned.is_empty() || !tools.is_empty() {
                let ts_sec = if ts > 10_000_000_000 { (ts / 1000) as u64 } else { ts.max(0) as u64 };
                messages.push(TranscriptMessage {
                    role,
                    content: cleaned,
                    timestamp: Some(ts_sec),
                    tool_calls: tools,
                });
            }
        }
        if messages.len() > 80 {
            messages.drain(0..messages.len() - 80);
        }

        Ok(SessionTranscript {
            session_id: session_id.to_string(),
            harness: "opencode".into(),
            title,
            project_path: project_path.clone(),
            project_name: extract_folder_name(&project_path),
            status: "done".into(),
            updated_at,
            resume_command: Some(format!("opencode -s {}", session_id)),
            messages,
        })
    }
}

// ---------------------------------------------------------------------------
// 7. Hermes Agent Adapter (`%LOCALAPPDATA%\hermes\state.db` / `~/.hermes`)
// ---------------------------------------------------------------------------

pub struct HermesAdapter;

impl HermesAdapter {
    pub fn new() -> Self {
        Self
    }

    fn db_path() -> Option<PathBuf> {
        let local_candidate = dirs::data_local_dir().map(|d| d.join("hermes").join("state.db"));
        if let Some(ref p) = local_candidate {
            if p.exists() {
                return Some(p.clone());
            }
        }
        let home_candidate = dirs::home_dir().map(|h| h.join(".hermes").join("state.db"));
        if let Some(ref p) = home_candidate {
            if p.exists() {
                return Some(p.clone());
            }
        }
        None
    }
}

impl HarnessAdapter for HermesAdapter {
    fn id(&self) -> &'static str {
        "hermes"
    }

    fn display(&self) -> HarnessInfo {
        let is_installed = which::which("hermes").is_ok() || Self::db_path().is_some();
        HarnessInfo {
            id: "hermes".into(),
            name: "Hermes Agent".into(),
            icon: "auto_awesome".into(),
            installed: is_installed,
            version: None,
            surfaces: vec!["cli".into(), "app".into()],
            description: "Nous Research Hermes CLI & Desktop agent sessions".into(),
        }
    }

    fn capabilities(&self) -> HarnessCaps {
        HarnessCaps {
            read: true,
            send: false,
            resume: true,
            start: true,
            open_app: true,
            stop: false,
        }
    }

    fn discover(&self) -> Vec<SessionInfo> {
        let Some(db_path) = Self::db_path() else {
            return Vec::new();
        };
        let Ok(conn) = rusqlite::Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            return Vec::new();
        };

        let now_secs = now_epoch_secs();
        let mut out = Vec::new();
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, COALESCE(source,'cli'), COALESCE(title,''), COALESCE(cwd,''), COALESCE(last_activity_at, started_at, 0), ended_at FROM sessions WHERE COALESCE(source,'') != 'tool' AND COALESCE(archived, 0) = 0 AND COALESCE(hidden, 0) = 0 ORDER BY COALESCE(last_activity_at, started_at) DESC LIMIT 60",
        ) else {
            return Vec::new();
        };

        let Ok(rows) = stmt.query_map([], |row| {
            let id: String = row.get(0)?;
            let source: String = row.get(1)?;
            let title: String = row.get(2)?;
            let cwd: String = row.get(3)?;
            let ts: f64 = row.get(4)?;
            let ended: Option<f64> = row.get(5)?;
            Ok((id, source, title, cwd, ts, ended))
        }) else {
            return Vec::new();
        };

        for r in rows.flatten() {
            let (id, source, raw_title, cwd, ts, ended) = r;
            let updated_at = ts.max(0.0) as u64;
            let age = now_secs.saturating_sub(updated_at);
            let surface = if source == "desktop" { "app" } else { "cli" };
            let status = if ended.is_none() && age <= 300 {
                "running"
            } else {
                "done"
            };
            let norm_cwd = normalize_win_path(&cwd);
            if is_noise_ping(&raw_title) {
                continue;
            }
            let title = if raw_title.trim().is_empty() {
                format!("Hermes {}", id.chars().take(12).collect::<String>())
            } else {
                let cleaned = summarize_prompt_title(&raw_title, 56);
                if cleaned.is_empty() || is_noise_ping(&cleaned) {
                    continue;
                }
                cleaned
            };
            out.push(SessionInfo {
                id,
                harness: "hermes".into(),
                surface: surface.into(),
                project_path: norm_cwd.clone(),
                project_name: extract_folder_name(&norm_cwd),
                title,
                status: status.into(),
                pid: None,
                updated_at,
            });
        }
        out
    }

    fn open_in_app(&self, project_path: &str) -> Result<()> {
        if !project_path.is_empty() {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "start", "cmd", "/k", "hermes", "chat"])
                .current_dir(project_path)
                .spawn();
        } else {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "start", "cmd", "/k", "hermes", "chat"])
                .spawn();
        }
        Ok(())
    }

    fn start_session(&self, project_path: &str, prompt: &str) -> Result<String> {
        let mut cmd = std::process::Command::new("hermes");
        cmd.arg("chat");
        if !project_path.is_empty() {
            cmd.current_dir(project_path);
        }
        if !prompt.is_empty() {
            cmd.arg("-q").arg(prompt).arg("--oneshot");
        }
        let child = cmd.spawn()?;
        Ok(format!("hermes-pid-{}", child.id()))
    }

    fn read_session(&self, session_id: &str) -> Result<SessionTranscript> {
        let db_path = Self::db_path()
            .ok_or_else(|| anyhow::anyhow!("Hermes state.db unavailable"))?;
        let conn = rusqlite::Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;

        let (raw_title, cwd, ts): (String, String, f64) = conn.query_row(
            "SELECT COALESCE(title,''), COALESCE(cwd,''), COALESCE(last_activity_at, started_at, 0) FROM sessions WHERE id = ?1",
            [session_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).map_err(|_| anyhow::anyhow!("Hermes session '{}' not found", session_id))?;

        let mut messages = Vec::new();
        let mut stmt = conn.prepare(
            "SELECT role, COALESCE(content,''), COALESCE(tool_name,''), timestamp FROM messages WHERE session_id = ?1 AND role IN ('user', 'assistant') ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([session_id], |row| {
            let role: String = row.get(0)?;
            let content: String = row.get(1)?;
            let tool_name: String = row.get(2)?;
            let mts: f64 = row.get(3)?;
            Ok((role, content, tool_name, mts))
        })?;
        for r in rows.flatten() {
            let (role, content, tool_name, mts) = r;
            let cleaned = if role == "user" {
                clean_prompt_text(&content)
            } else {
                content.trim().to_string()
            };
            let tools = if tool_name.is_empty() {
                Vec::new()
            } else {
                vec![tool_name]
            };
            if !cleaned.is_empty() || !tools.is_empty() {
                messages.push(TranscriptMessage {
                    role,
                    content: cleaned,
                    timestamp: Some(mts.max(0.0) as u64),
                    tool_calls: tools,
                });
            }
        }
        if messages.len() > 80 {
            messages.drain(0..messages.len() - 80);
        }
        let title = if raw_title.trim().is_empty() {
            format!("Hermes {}", session_id.chars().take(12).collect::<String>())
        } else {
            summarize_prompt_title(&raw_title, 56)
        };

        Ok(SessionTranscript {
            session_id: session_id.to_string(),
            harness: "hermes".into(),
            title,
            project_path: cwd.clone(),
            project_name: extract_folder_name(&cwd),
            status: "done".into(),
            updated_at: ts.max(0.0) as u64,
            resume_command: Some(format!("hermes chat --resume {}", session_id)),
            messages,
        })
    }
}

// ---------------------------------------------------------------------------
// Harness Manager / Registry
// ---------------------------------------------------------------------------

pub struct HarnessManager {
    adapters: Vec<Box<dyn HarnessAdapter>>,
}

impl HarnessManager {
    pub fn new(threads: Arc<ThreadStore>, jobs: Arc<Jobs>) -> Self {
        let nlip = Arc::new(crate::nlip::NlipHub::new());
        Self::new_with_nlip(threads, jobs, nlip)
    }

    pub fn new_with_nlip(
        threads: Arc<ThreadStore>,
        jobs: Arc<Jobs>,
        nlip: Arc<crate::nlip::NlipHub>,
    ) -> Self {
        Self {
            adapters: vec![
                Box::new(AlfredAdapter::new(threads, jobs)),
                Box::new(crate::nlip::NlipAdapter::new(nlip)),
                Box::new(AntigravityAdapter::new()),
                Box::new(ClaudeAdapter::new()),
                Box::new(CodexAdapter::new()),
                Box::new(HermesAdapter::new()),
                Box::new(CursorAdapter::new()),
                Box::new(OpenCodeAdapter::new()),
            ],
        }
    }

    pub fn list_harnesses(&self) -> Vec<HarnessInfo> {
        self.adapters.iter().map(|a| a.display()).collect()
    }

    pub fn get_capabilities(&self, harness_id: &str) -> Option<HarnessCaps> {
        let key = if harness_id == "antigravity" { "agy" } else { harness_id };
        self.adapters.iter().find(|a| a.id() == key).map(|a| a.capabilities())
    }

    pub fn discover_sessions(&self, harness_id: &str) -> Vec<SessionInfo> {
        if harness_id == "all" || harness_id.is_empty() {
            let mut all = Vec::new();
            for a in &self.adapters {
                all.extend(a.discover());
            }
            all.sort_by(|x, y| y.updated_at.cmp(&x.updated_at));
            return all;
        }

        let key = if harness_id == "antigravity" { "agy" } else { harness_id };
        if let Some(adapter) = self.adapters.iter().find(|a| a.id() == key) {
            let mut list = adapter.discover();
            list.sort_by(|x, y| y.updated_at.cmp(&x.updated_at));
            list
        } else {
            Vec::new()
        }
    }

    pub fn open_app(&self, harness_id: &str, project_path: &str) -> Result<()> {
        let key = if harness_id == "antigravity" { "agy" } else { harness_id };
        if let Some(adapter) = self.adapters.iter().find(|a| a.id() == key) {
            adapter.open_in_app(project_path)
        } else {
            Err(anyhow::anyhow!("Unknown harness: {}", harness_id))
        }
    }

    pub fn start_session(&self, harness_id: &str, project_path: &str, prompt: &str) -> Result<String> {
        let key = if harness_id == "antigravity" { "agy" } else { harness_id };
        if let Some(adapter) = self.adapters.iter().find(|a| a.id() == key) {
            adapter.start_session(project_path, prompt)
        } else {
            Err(anyhow::anyhow!("Unknown harness: {}", harness_id))
        }
    }

    pub fn read_session(&self, harness_id: &str, session_id: &str) -> Result<SessionTranscript> {
        let key = if harness_id == "antigravity" { "agy" } else { harness_id };
        if let Some(adapter) = self.adapters.iter().find(|a| a.id() == key) {
            adapter.read_session(session_id)
        } else {
            Err(anyhow::anyhow!("Unknown harness: {}", harness_id))
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Parses a `title: "..."` field from Antigravity `.pbtxt` annotation metadata,
/// handling adjacent string literals and backslash/hex/octal UTF-8 escapes.
pub fn parse_pbtxt_title(pbtxt: &str) -> Option<String> {
    let mut remainder = pbtxt;
    while let Some(idx) = remainder.find("title") {
        let after_title = &remainder[idx + 5..];
        let prefix_ok = idx == 0
            || remainder[..idx]
                .chars()
                .last()
                .map(|c| c.is_whitespace() || c == '{' || c == ';')
                .unwrap_or(true);
        if !prefix_ok {
            remainder = after_title;
            continue;
        }
        let trimmed_after = after_title.trim_start();
        if let Some(rest) = trimmed_after.strip_prefix(':') {
            let val_part = rest.trim_start();
            if val_part.starts_with('"') {
                return parse_pbtxt_string_literal(val_part);
            }
        }
        remainder = after_title;
    }
    None
}

fn parse_pbtxt_string_literal(input: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut chars = input.chars().peekable();
    let mut in_string = false;

    while let Some(c) = chars.next() {
        if !in_string {
            if c == '"' {
                in_string = true;
            } else if c.is_whitespace() {
                continue;
            } else {
                break;
            }
        } else if c == '"' {
            in_string = false;
            let mut temp = chars.clone();
            let mut has_next_str = false;
            for nc in temp.by_ref() {
                if nc.is_whitespace() {
                    continue;
                }
                if nc == '"' {
                    has_next_str = true;
                }
                break;
            }
            if !has_next_str {
                break;
            }
        } else if c == '\\' {
            if let Some(esc) = chars.next() {
                match esc {
                    '"' => bytes.push(b'"'),
                    '\'' => bytes.push(b'\''),
                    '\\' => bytes.push(b'\\'),
                    'n' => bytes.push(b'\n'),
                    'r' => bytes.push(b'\r'),
                    't' => bytes.push(b'\t'),
                    'x' | 'X' => {
                        let mut hex = String::new();
                        for _ in 0..2 {
                            if let Some(&h) = chars.peek() {
                                if h.is_ascii_hexdigit() {
                                    hex.push(chars.next().unwrap());
                                } else {
                                    break;
                                }
                            }
                        }
                        if let Ok(b) = u8::from_str_radix(&hex, 16) {
                            bytes.push(b);
                        }
                    }
                    '0'..='7' => {
                        let mut oct = String::new();
                        oct.push(esc);
                        for _ in 0..2 {
                            if let Some(&o) = chars.peek() {
                                if ('0'..='7').contains(&o) {
                                    oct.push(chars.next().unwrap());
                                } else {
                                    break;
                                }
                            }
                        }
                        if let Ok(b) = u8::from_str_radix(&oct, 8) {
                            bytes.push(b);
                        }
                    }
                    other => {
                        let mut buf = [0u8; 4];
                        bytes.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
                    }
                }
            }
        } else {
            let mut buf = [0u8; 4];
            bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }

    let result = String::from_utf8_lossy(&bytes).trim().to_string();
    if result.is_empty() {
        None
    } else {
        Some(result)
    }
}

fn strip_xml_block(mut s: String, tag: &str) -> String {
    let open = format!("<{}", tag);
    let close = format!("</{}>", tag);
    while let Some(start) = s.find(&open) {
        if let Some(end_rel) = s[start..].find(&close) {
            let end = start + end_rel + close.len();
            s.replace_range(start..end, "");
        } else {
            break;
        }
    }
    s
}

fn extract_alfred_bridge_user_text(raw: &str) -> Option<String> {
    if !raw.contains("[ALFRED Host Runtime Bridge]") && !raw.trim_start().starts_with("You are ALFRED, the user's") {
        return None;
    }
    let mut best = String::new();
    for segment in raw.split("[USER]:").skip(1) {
        let end = segment
            .find("[ASSISTANT]:")
            .or_else(|| segment.find("Respond now as ALFRED"))
            .unwrap_or(segment.len());
        let cand = segment[..end].trim();
        if !cand.is_empty() && !is_noise_ping(cand) {
            best = cand.to_string();
            break;
        }
    }
    if !best.is_empty() {
        return Some(best);
    }
    if let Some(idx) = raw.find("USER REQUEST:") {
        let after = raw[idx + "USER REQUEST:".len()..].trim();
        if !after.is_empty() {
            return Some(after.to_string());
        }
    }
    Some(String::new())
}

/// Removes XML context/system wrappers (`<USER_REQUEST>`, `<CONTEXT_SUMMARY>`,
/// `<local-command-caveat>`, `[ALFRED Host Runtime Bridge]`, etc.) so external session titles & previews are human-readable.
pub fn clean_prompt_text(raw: &str) -> String {
    if let (Some(a), Some(b)) = (raw.find("<USER_REQUEST>"), raw.find("</USER_REQUEST>")) {
        let inner_start = a + "<USER_REQUEST>".len();
        if b > inner_start {
            return raw[inner_start..b].trim().to_string();
        }
    }
    if let Some(bridge_user) = extract_alfred_bridge_user_text(raw) {
        return bridge_user;
    }
    let mut s = raw.to_string();
    for tag in [
        "CONTEXT_SUMMARY",
        "SYSTEM_INSTRUCTION",
        "ADDITIONAL_METADATA",
        "voice_instructions",
        "identity",
        "user_information",
        "skills",
        "featured_plugins",
        "guidelines",
        "communication_style",
        "artifacts",
        "conversation_transcript",
        "slash_commands",
        "messaging",
        "mcp_servers",
        "subagents",
        "environment_context",
        "permissions instructions",
        "INSTRUCTIONS",
        "user_instructions",
        "local-command-caveat",
        "local-command-stdout",
        "command-name",
        "command-message",
        "command-args",
        "system-reminder",
    ] {
        s = strip_xml_block(s, tag);
    }
    // Strip isolated wrapper lines like `<USER_REQUEST>` or `</CONTEXT_SUMMARY>`
    let lines: Vec<&str> = s
        .lines()
        .map(|l| l.trim())
        .filter(|l| {
            !(l.starts_with('<')
                && l.ends_with('>')
                && !l.contains(' ')
                && l.len() > 2)
        })
        .collect();
    let joined = lines.join("\n").trim().to_string();
    if joined == "<EXTERNAL SESSION IMPORTED>" {
        return String::new();
    }
    joined
}

pub fn summarize_prompt_title(raw: &str, max_chars: usize) -> String {
    let cleaned = clean_prompt_text(raw);
    if cleaned.is_empty() {
        return String::new();
    }
    let line = cleaned
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty() && !l.starts_with("```"))
        .unwrap_or("")
        .trim_start_matches('#')
        .trim();

    // Strip leading bare URLs when followed by descriptive instructions
    let without_url = if line.starts_with("http://") || line.starts_with("https://") {
        let mut tokens = line.split_whitespace();
        let first_url = tokens.next().unwrap_or("");
        let rest: String = tokens.collect::<Vec<_>>().join(" ");
        if !rest.is_empty() {
            rest
        } else {
            first_url
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .split(['/', '?'])
                .next()
                .unwrap_or(first_url)
                .to_string()
        }
    } else {
        line.to_string()
    };

    let collapsed = without_url.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = collapsed.chars().take(max_chars).collect();
    if collapsed.chars().count() > max_chars && max_chars > 3 {
        out = collapsed.chars().take(max_chars - 1).collect();
        out.push('…');
    }
    out
}

fn extract_claude_content(val: &serde_json::Value) -> String {
    if let Some(s) = val.as_str() {
        return s.to_string();
    }
    if let Some(arr) = val.as_array() {
        let mut parts = Vec::new();
        for item in arr {
            if item.get("type").and_then(|t| t.as_str()) == Some("text") {
                if let Some(t) = item.get("text").and_then(|x| x.as_str()) {
                    if !t.trim().is_empty() {
                        parts.push(t.to_string());
                    }
                }
            }
        }
        return parts.join("\n");
    }
    String::new()
}

fn extract_claude_tool_uses(val: &serde_json::Value) -> Vec<String> {
    let mut tools = Vec::new();
    if let Some(arr) = val.as_array() {
        for item in arr {
            if item.get("type").and_then(|t| t.as_str()) == Some("tool_use") {
                if let Some(n) = item.get("name").and_then(|x| x.as_str()) {
                    tools.push(n.to_string());
                }
            }
        }
    }
    tools
}

fn extract_cursor_messages(val: &serde_json::Value, out: &mut Vec<TranscriptMessage>) {
    if let Some(tabs) = val.get("tabs").and_then(|t| t.as_array()) {
        for tab in tabs.iter().take(6) {
            if let Some(bubbles) = tab.get("bubbles").and_then(|b| b.as_array()) {
                for b in bubbles {
                    let btype = b.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    let role = if btype == "user" { "user" } else { "assistant" };
                    if let Some(txt) = b.get("text").or_else(|| b.get("rawText")).and_then(|t| t.as_str()) {
                        if !txt.trim().is_empty() {
                            out.push(TranscriptMessage {
                                role: role.into(),
                                content: txt.trim().to_string(),
                                timestamp: None,
                                tool_calls: Vec::new(),
                            });
                        }
                    }
                }
            }
        }
    }
    if let Some(composers) = val.get("allComposers").and_then(|c| c.as_array()) {
        for comp in composers.iter().take(10) {
            if let Some(name) = comp.get("name").and_then(|n| n.as_str()) {
                if !name.trim().is_empty() {
                    out.push(TranscriptMessage {
                        role: "user".into(),
                        content: name.trim().to_string(),
                        timestamp: None,
                        tool_calls: Vec::new(),
                    });
                }
            }
        }
    }
}

/// Decodes file:/// URIs (e.g. `file:///c%3A/Users/rahma/Projects/foo%20bar` -> `C:/Users/rahma/Projects/foo bar`)
pub fn clean_file_uri(uri: &str) -> String {
    let mut s = uri.trim();
    if let Some(stripped) = s.strip_prefix("file:///") {
        s = stripped;
    } else if let Some(stripped) = s.strip_prefix("file://") {
        s = stripped;
    }

    let decoded = s.replace("%3A", ":").replace("%3a", ":").replace("%20", " ");
    #[cfg(windows)]
    {
        if decoded.len() >= 2 && decoded.as_bytes()[1] == b':' {
            let drive = decoded[..1].to_uppercase();
            return format!("{}{}", drive, &decoded[1..]);
        }
    }
    decoded
}

/// Decodes Claude project directory slug (e.g. `C--Users-rahma-OneDrive-Documents-Projects-ALFRED` -> `C:\Users\rahma\...`)
fn decode_claude_project_slug(slug: &str) -> String {
    if slug.starts_with("C--") {
        let rest = &slug[3..];
        let parts: Vec<&str> = rest.split('-').collect();
        return format!("C:\\{}", parts.join("\\"));
    }
    slug.replace('-', "/")
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_prompt_text_strips_ide_xml_wrappers() {
        let wrapped = "<CONTEXT_SUMMARY>old context</CONTEXT_SUMMARY>\n<USER_REQUEST>\nFix the login bug\n</USER_REQUEST>\n<system-reminder>ignore</system-reminder>";
        assert_eq!(clean_prompt_text(wrapped), "Fix the login bug");

        let noisy = "<local-command-caveat>ignore this</local-command-caveat>\n<local-command-stdout>ignore stdout</local-command-stdout>\nActual prompt line";
        assert_eq!(clean_prompt_text(noisy), "Actual prompt line");
    }

    #[test]
    fn summarize_prompt_title_truncates_cleanly() {
        let long = "<system-reminder>skip</system-reminder>\nImplement multi-harness session transcript inspection across Codex and Hermes adapters cleanly";
        let title = summarize_prompt_title(long, 32);
        assert!(title.starts_with("Implement multi-harness"));
        assert!(title.chars().count() <= 35);
    }

    #[test]
    fn clean_prompt_text_extracts_alfred_bridge_user_request() {
        let bridge = "[ALFRED Host Runtime Bridge]\nYou are ALFRED, the user's loyal butler.\n[USER]: echo test\n[ASSISTANT]: test\nRespond now as ALFRED";
        assert_eq!(clean_prompt_text(bridge), "");

        let bridge_real = "[ALFRED Host Runtime Bridge]\nYou are ALFRED, the user's loyal butler.\n[USER]: Fix sidebar session grouping\nRespond now as ALFRED";
        assert_eq!(clean_prompt_text(bridge_real), "Fix sidebar session grouping");
        assert_eq!(summarize_prompt_title(bridge_real, 56), "Fix sidebar session grouping");
    }

    #[test]
    fn clean_prompt_text_strips_voice_instructions_and_leading_urls() {
        let voice = "<voice_instructions>Do not speak markdown.</voice_instructions>\nCheck deploy logs for backend service";
        assert_eq!(clean_prompt_text(voice), "Check deploy logs for backend service");

        let with_url = "https://youtu.be/abc123?t=10 use this tutorial to build pipeline";
        assert_eq!(
            summarize_prompt_title(with_url, 60),
            "use this tutorial to build pipeline"
        );

        let only_url = "https://github.com/openai/codex/issues/1";
        assert_eq!(summarize_prompt_title(only_url, 60), "github.com");
    }

    #[test]
    fn normalize_win_path_and_extract_folder_work_cleanly() {
        assert_eq!(
            normalize_win_path(r"\\?\C:\Users\rahma\Projects\ALFRED\"),
            r"C:\Users\rahma\Projects\ALFRED"
        );
        assert_eq!(
            extract_folder_name(r"\\?\C:\Users\rahma\Projects\ALFRED"),
            "ALFRED"
        );
        assert_eq!(extract_folder_name(""), "General");
        assert!(is_noise_ping("echo test"));
        assert!(is_noise_ping("[ALFRED Host Runtime Bridge]"));
        assert!(is_noise_ping("/clear"));
        assert!(!is_noise_ping("Build video clipper"));
    }
}
