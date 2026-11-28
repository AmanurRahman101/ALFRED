//! Chat backend abstraction, message storage, and streaming event models
//! for the ALFRED Universal GUI Agent Harness & Common Command Center.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc::UnboundedSender;

/// Event streamed to the UI during an agent conversation turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ChatEvent {
    #[serde(rename = "token")]
    Token { text: String },
    #[serde(rename = "thinking")]
    Thinking { text: String },
    #[serde(rename = "tool_start")]
    ToolStart { id: String, name: String, brief: String },
    #[serde(rename = "tool_done")]
    ToolDone { id: String, ok: bool },
    #[serde(rename = "approval_request")]
    ApprovalRequest { id: String, prompt: String },
    #[serde(rename = "reply")]
    Reply { text: String },
    #[serde(rename = "notice")]
    Notice { text: String },
    #[serde(rename = "warn")]
    Warn { text: String },
    #[serde(rename = "done")]
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallRecord {
    pub id: String,
    pub name: String,
    pub brief: String,
    pub ok: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRecord {
    pub id: String,
    pub prompt: String,
    pub status: String, // "pending" | "approved" | "denied"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub role: String, // "user" | "assistant" | "system"
    pub content: String,
    #[serde(default)]
    pub tool_calls: Vec<ToolCallRecord>,
    #[serde(default)]
    pub approval: Option<ApprovalRecord>,
    pub timestamp: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadSummary {
    pub id: String,
    pub title: String,
    pub workspace_path: String,
    pub harness: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub message_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadDetail {
    pub id: String,
    pub title: String,
    pub workspace_path: String,
    pub harness: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub messages: Vec<ChatMessage>,
}

/// Directory path where thread JSON documents are persisted.
pub fn threads_dir() -> PathBuf {
    if let Ok(p) = std::env::var("ALFRED_HOME") {
        return PathBuf::from(p).join("threads");
    }
    dirs::home_dir()
        .map(|h| h.join(".alfred").join("threads"))
        .unwrap_or_else(|| PathBuf::from("target").join(".alfred").join("threads"))
}

static THREAD_SEQ: AtomicU64 = AtomicU64::new(1);

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn now_epoch_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

/// Thread storage manager for persistent local chat sessions.
#[derive(Clone, Default)]
pub struct ThreadStore {
    cache: Arc<Mutex<BTreeMap<String, ThreadDetail>>>,
}

impl ThreadStore {
    pub fn new() -> Self {
        let store = Self {
            cache: Arc::new(Mutex::new(BTreeMap::new())),
        };
        store.load_all();
        store
    }

    fn ensure_dir() -> PathBuf {
        let dir = threads_dir();
        let _ = fs::create_dir_all(&dir);
        dir
    }

    fn load_all(&self) {
        let dir = Self::ensure_dir();
        let mut map = BTreeMap::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().map_or(false, |ext| ext == "json") {
                    if let Ok(content) = fs::read_to_string(&path) {
                        if let Ok(thread) = serde_json::from_str::<ThreadDetail>(&content) {
                            map.insert(thread.id.clone(), thread);
                        }
                    }
                }
            }
        }
        if let Ok(mut lock) = self.cache.lock() {
            *lock = map;
        }
    }

    pub fn list(&self, workspace: Option<&str>, harness: Option<&str>) -> Vec<ThreadSummary> {
        let lock = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<ThreadSummary> = lock
            .values()
            .filter(|t| {
                if let Some(ws) = workspace {
                    if !ws.is_empty() && t.workspace_path != ws {
                        return false;
                    }
                }
                if let Some(h) = harness {
                    if !h.is_empty() && t.harness != h {
                        return false;
                    }
                }
                true
            })
            .map(|t| ThreadSummary {
                id: t.id.clone(),
                title: t.title.clone(),
                workspace_path: t.workspace_path.clone(),
                harness: t.harness.clone(),
                created_at: t.created_at,
                updated_at: t.updated_at,
                message_count: t.messages.len(),
            })
            .collect();

        // Sort descending by updated_at (most recent first)
        list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        list
    }

    pub fn get(&self, id: &str) -> Option<ThreadDetail> {
        let lock = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        lock.get(id).cloned()
    }

    pub fn create(&self, title: Option<&str>, workspace: &str, harness: &str) -> ThreadDetail {
        let now = now_epoch_secs();
        let ms = now_epoch_millis();
        let seq = THREAD_SEQ.fetch_add(1, Ordering::SeqCst);
        let id = format!("chat-{}-{:03}", ms, seq % 1000);
        let safe_title = title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or("New Chat")
            .to_string();

        let detail = ThreadDetail {
            id: id.clone(),
            title: safe_title,
            workspace_path: workspace.to_string(),
            harness: harness.to_string(),
            created_at: now,
            updated_at: now,
            messages: Vec::new(),
        };

        self.save(&detail);
        detail
    }

    pub fn save(&self, thread: &ThreadDetail) {
        if let Ok(mut lock) = self.cache.lock() {
            lock.insert(thread.id.clone(), thread.clone());
        }
        let dir = Self::ensure_dir();
        let path = dir.join(format!("{}.json", thread.id));
        if let Ok(json) = serde_json::to_string_pretty(thread) {
            let tmp = dir.join(format!("{}.json.tmp", thread.id));
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(tmp, path);
            }
        }
    }

    pub fn update_title(&self, id: &str, new_title: &str) -> Result<(), String> {
        let mut detail = self.get(id).ok_or_else(|| format!("Thread '{}' not found", id))?;
        detail.title = new_title.trim().to_string();
        detail.updated_at = now_epoch_secs();
        self.save(&detail);
        Ok(())
    }

    pub fn append_message(&self, id: &str, msg: ChatMessage) -> Result<(), String> {
        let mut detail = self.get(id).ok_or_else(|| format!("Thread '{}' not found", id))?;
        detail.messages.push(msg);
        detail.updated_at = now_epoch_secs();
        self.save(&detail);
        Ok(())
    }

    pub fn truncate_from(&self, id: &str, keep_len: usize) -> Result<ThreadDetail, String> {
        let mut detail = self.get(id).ok_or_else(|| format!("Thread '{}' not found", id))?;
        if keep_len < detail.messages.len() {
            detail.messages.truncate(keep_len);
            detail.updated_at = now_epoch_secs();
            self.save(&detail);
        }
        Ok(detail)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        if let Ok(mut lock) = self.cache.lock() {
            lock.remove(id);
        }
        let path = threads_dir().join(format!("{}.json", id));
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// Abstract bridge connecting the GUI server to ALFRED's cognitive brain runtime.
pub trait ChatBackend: Send + Sync {
    /// Launches an autonomous turn on a thread, streaming events via `tx`.
    fn run_turn(
        &self,
        thread_id: &str,
        workspace_path: &str,
        harness: &str,
        user_prompt: &str,
        tx: UnboundedSender<ChatEvent>,
    ) -> Result<(), String>;

    /// Launches a turn with persisted prior thread history replayed as context.
    fn run_turn_with_history(
        &self,
        thread_id: &str,
        workspace_path: &str,
        harness: &str,
        _history: &[ChatMessage],
        user_prompt: &str,
        tx: UnboundedSender<ChatEvent>,
    ) -> Result<(), String> {
        self.run_turn(thread_id, workspace_path, harness, user_prompt, tx)
    }

    /// Delivers an operator approval decision ("allow once" vs "deny").
    fn answer_approval(&self, approval_id: &str, allow: bool) -> Result<(), String>;

    /// Aborts an active conversation turn.
    fn stop(&self, thread_id: &str) -> Result<(), String>;

    /// Returns the active brain/model plus the selectable catalog.
    fn brain_state(&self) -> serde_json::Value {
        serde_json::json!({
            "provider": "alfred",
            "model": "not-configured",
            "provider_label": "ALFRED (standalone)",
            "model_label": "not-configured",
            "configured": false,
            "is_cli": false,
            "providers": [],
            "models": [],
        })
    }

    /// Re-scans CLI harnesses, local configs, and model APIs, then returns updated state.
    fn refresh_brain_state(&self) -> serde_json::Value {
        self.brain_state()
    }

    /// Switches the active brain and/or model, persisting the choice.
    fn switch_brain(&self, _provider: &str, _model: &str) -> Result<serde_json::Value, String> {
        Err("Brain switching is not available in this runtime".to_string())
    }

    /// Searches the persistent per-machine application index.
    fn search_apps(
        &self,
        _query: &str,
        _limit: usize,
        _refresh: bool,
    ) -> Result<serde_json::Value, String> {
        Err("App index is not available in this runtime".to_string())
    }

    /// Launches an app, file, folder, or URL from the GUI.
    fn open_app(&self, _target: &str) -> Result<serde_json::Value, String> {
        Err("App launching is not available in this runtime".to_string())
    }

    /// Captures one spoken request from the default microphone.
    fn listen(&self, _max_seconds: u64) -> Result<serde_json::Value, String> {
        Err("Voice listening is not available in this runtime".to_string())
    }

    /// Stops an in-flight microphone capture.
    fn stop_listening(&self) -> Result<(), String> {
        Ok(())
    }

    /// Returns the active autonomy policy and the available levels.
    fn autonomy(&self) -> serde_json::Value {
        serde_json::json!({
            "level": "L1",
            "label": "Supervised",
            "available": false,
            "options": autonomy_options(),
        })
    }

    /// Sets the active autonomy policy level (L0-L3).
    fn set_autonomy(&self, _level: &str) -> Result<serde_json::Value, String> {
        Err("Autonomy controls are not available in this runtime".to_string())
    }
}

/// Canonical autonomy levels shared by the TUI and GUI surfaces.
pub fn autonomy_options() -> serde_json::Value {
    serde_json::json!([
        {
            "level": "L0",
            "label": "Ask all",
            "summary": "Approve every action before ALFRED runs it."
        },
        {
            "level": "L1",
            "label": "Supervised",
            "summary": "Ask before risky or destructive actions."
        },
        {
            "level": "L2",
            "label": "Autonomous",
            "summary": "Run routine work, pause at checkpoints."
        },
        {
            "level": "L3",
            "label": "Full auto",
            "summary": "Proceed without prompts; hard denies still apply."
        },
    ])
}

/// Fallback backend that echoes responses (used for testing and standalone GUI invocation).
#[derive(Default)]
pub struct NullChatBackend;

impl ChatBackend for NullChatBackend {
    fn run_turn(
        &self,
        _thread_id: &str,
        _workspace_path: &str,
        _harness: &str,
        user_prompt: &str,
        tx: UnboundedSender<ChatEvent>,
    ) -> Result<(), String> {
        let prompt = user_prompt.to_string();
        tokio::spawn(async move {
            let _ = tx.send(ChatEvent::Thinking {
                text: "Evaluating request...".into(),
            });
            tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
            let _ = tx.send(ChatEvent::Reply {
                text: format!("I have received your instruction: \"{}\". Ready for execution.", prompt),
            });
            let _ = tx.send(ChatEvent::Done);
        });
        Ok(())
    }

    fn answer_approval(&self, _approval_id: &str, _allow: bool) -> Result<(), String> {
        Ok(())
    }

    fn stop(&self, _thread_id: &str) -> Result<(), String> {
        Ok(())
    }
}
