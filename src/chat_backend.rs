//! Cognitive Brain ChatBackend implementation connecting ALFRED runtime to GUI threads.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender as StdSender;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;

use alfred_gui::chat::{ChatBackend, ChatEvent, ChatMessage};
use crate::brain;
use crate::config::Config;
use crate::core::{ChannelSink, Event};
use crate::memory::Memory;
use crate::tools::{self, Ctx, Jobs};

static APPROVAL_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Concise display name and CLI flag for a provider key (mirrors the TUI brain list).
fn short_provider(provider: &str) -> (&'static str, bool) {
    match provider {
        "cli:claude" => ("Claude Code", true),
        "cli:codex" => ("Codex", true),
        "cli:hermes" => ("Hermes", true),
        "cli:opencode" => ("OpenCode", true),
        "cli:agy" | "cli:antigravity" => ("Antigravity", true),
        "meta" => ("Meta Muse", false),
        "baseten" => ("Baseten", false),
        "zai" => ("Z.ai", false),
        "openai" => ("OpenAI", false),
        "openrouter" => ("OpenRouter", false),
        "groq" => ("Groq", false),
        "ollama" => ("Ollama", false),
        _ => ("Custom", false),
    }
}

/// Cognitive chat backend implementation for the GUI Command Center.
pub struct AlfredChatBackend {
    pub config: Arc<Mutex<Config>>,
    pub memory: Arc<Mutex<Memory>>,
    pub jobs: Jobs,
    pub approvals: Arc<Mutex<HashMap<String, StdSender<bool>>>>,
    pub cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl AlfredChatBackend {
    pub fn new(config: Config, memory: Arc<Mutex<Memory>>, jobs: Jobs) -> Self {
        crate::config::warm_model_catalog_async();
        Self {
            config: Arc::new(Mutex::new(config)),
            memory,
            jobs,
            approvals: Arc::new(Mutex::new(HashMap::new())),
            cancels: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl ChatBackend for AlfredChatBackend {
    fn run_turn(
        &self,
        thread_id: &str,
        workspace_path: &str,
        harness: &str,
        user_prompt: &str,
        tx: UnboundedSender<ChatEvent>,
    ) -> Result<(), String> {
        self.run_turn_with_history(thread_id, workspace_path, harness, &[], user_prompt, tx)
    }

    fn run_turn_with_history(
        &self,
        thread_id: &str,
        workspace_path: &str,
        _harness: &str,
        prior_history: &[ChatMessage],
        user_prompt: &str,
        tx: UnboundedSender<ChatEvent>,
    ) -> Result<(), String> {
        let prompt = user_prompt.to_string();
        let mut cfg = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        let ws_path = workspace_path.to_string();
        if !ws_path.is_empty() {
            let p = PathBuf::from(&ws_path);
            if p.is_dir() {
                cfg.working_dir = Some(p);
            }
        }
        let memory = self.memory.clone();
        let jobs = self.jobs.clone();
        let approvals_map = self.approvals.clone();
        let cancels_map = self.cancels.clone();
        let tid = thread_id.to_string();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = cancels_map.lock() {
            // If there was a lingering previous turn on this thread, cancel it too
            if let Some(prev) = map.insert(tid.clone(), cancel_flag.clone()) {
                prev.store(true, Ordering::Relaxed);
            }
        }

        // Convert prior GUI messages into brain history
        let mut seeded_history: Vec<serde_json::Value> = prior_history
            .iter()
            .filter(|m| !m.content.trim().is_empty() && matches!(m.role.as_str(), "user" | "assistant"))
            .map(|m| serde_json::json!({ "role": m.role, "content": m.content }))
            .collect();
        if seeded_history.len() > 80 {
            let drain_end = seeded_history.len() - 80;
            seeded_history.drain(0..drain_end);
        }

        // 1. Create ChannelSink to intercept brain events and approval queries
        let (sink, event_rx, approval_rx) = ChannelSink::new();

        let ctx = Ctx {
            cfg: cfg.clone(),
            memory: memory.clone(),
            jobs,
            sink: sink.clone(),
        };

        // 2. Spawn dedicated execution thread for the turn
        std::thread::spawn(move || {
            let registry = tools::all_tools();
            let schemas = tools::schemas(&registry);
            let the_brain = brain::new_brain(&cfg, schemas);

            // Forward approval requests to GUI event stream
            let approvals_fwd = approvals_map.clone();
            let tx_approval_fwd = tx.clone();
            std::thread::spawn(move || {
                while let Ok(req) = approval_rx.recv() {
                    let aid = format!("apr-{}", APPROVAL_COUNTER.fetch_add(1, Ordering::SeqCst));
                    let prompt_text = req.prompt.clone();
                    if let Ok(mut map) = approvals_fwd.lock() {
                        map.insert(aid.clone(), req.reply);
                    }
                    let _ = tx_approval_fwd.send(ChatEvent::ApprovalRequest {
                        id: aid,
                        prompt: prompt_text,
                    });
                }
            });

            // Forward sink events to GUI client stream
            let tx_event_fwd = tx.clone();
            std::thread::spawn(move || {
                let mut tool_counter: u64 = 0;
                // ToolDone events carry only the tool name; remember the id issued at start
                // so the frontend can close the exact row. Stack ids for repeated names.
                let mut tool_ids: HashMap<String, Vec<String>> = HashMap::new();
                while let Ok(event) = event_rx.recv() {
                    match event {
                        Event::ToolStart { name, brief } => {
                            tool_counter += 1;
                            let id = format!("tool-{}", tool_counter);
                            tool_ids.entry(name.clone()).or_default().push(id.clone());
                            let _ = tx_event_fwd.send(ChatEvent::ToolStart {
                                id,
                                name,
                                brief,
                            });
                        }
                        Event::ToolDone { name, ok } => {
                            let id = tool_ids
                                .get_mut(&name)
                                .and_then(|ids| ids.pop())
                                .unwrap_or_else(|| name.clone());
                            let _ = tx_event_fwd.send(ChatEvent::ToolDone {
                                id,
                                ok,
                            });
                        }
                        Event::Thinking(t) => {
                            let _ = tx_event_fwd.send(ChatEvent::Thinking { text: t });
                        }
                        Event::Token(tok) => {
                            let _ = tx_event_fwd.send(ChatEvent::Token { text: tok });
                        }
                        Event::Reply(r) => {
                            let _ = tx_event_fwd.send(ChatEvent::Reply { text: r });
                        }
                        Event::Notice(n) => {
                            let _ = tx_event_fwd.send(ChatEvent::Notice { text: n });
                        }
                        Event::Warn(w) => {
                            let _ = tx_event_fwd.send(ChatEvent::Warn { text: w });
                        }
                        Event::Done => {
                            let _ = tx_event_fwd.send(ChatEvent::Done);
                            break;
                        }
                    }
                }
            });

            let mut history = seeded_history;
            match brain::respond_with_cancel(
                &ctx,
                &the_brain,
                &registry,
                &mut history,
                &prompt,
                Some(&cancel_flag),
            ) {
                Ok(reply) => {
                    if let Ok(m) = memory.lock() {
                        m.save_session(&history);
                    }
                    ctx.sink.emit(Event::Reply(reply));
                }
                Err(err) => {
                    if cancel_flag.load(Ordering::Relaxed) {
                        ctx.sink.emit(Event::Notice("Generation stopped.".into()));
                    } else {
                        ctx.sink.emit(Event::Warn(err.to_string()));
                    }
                }
            }
            if let Ok(mut map) = cancels_map.lock() {
                if map.get(&tid).map(|f| Arc::ptr_eq(f, &cancel_flag)).unwrap_or(false) {
                    map.remove(&tid);
                }
            }
            ctx.sink.emit(Event::Done);
        });

        Ok(())
    }

    fn answer_approval(&self, approval_id: &str, allow: bool) -> Result<(), String> {
        let sender = self
            .approvals
            .lock()
            .map_err(|e| e.to_string())?
            .remove(approval_id)
            .ok_or_else(|| format!("Approval request '{}' not found or already answered", approval_id))?;

        let _ = sender.send(allow);
        Ok(())
    }

    fn stop(&self, thread_id: &str) -> Result<(), String> {
        if let Ok(map) = self.cancels.lock() {
            if let Some(flag) = map.get(thread_id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
        Ok(())
    }

    /// Returns the active brain/model plus the selectable catalog (mirrors the TUI pickers).
    fn brain_state(&self) -> serde_json::Value {
        use crate::config::{cli_binary_for, models_for_provider, preset, providers};

        let cfg = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        let active_provider = cfg.provider.clone();
        let active_model = cfg.resolved_model();

        let provider_list: Vec<serde_json::Value> = providers()
            .into_iter()
            .map(|(id, pr)| {
                let (short, is_cli) = short_provider(id);
                let available = if let Some(bin) = cli_binary_for(id) {
                    which::which(bin).is_ok()
                } else if id == "ollama" {
                    true
                } else {
                    let env_key = !pr.key_env.is_empty()
                        && std::env::var(pr.key_env)
                            .map(|v| !v.trim().is_empty())
                            .unwrap_or(false);
                    env_key || (id == active_provider && !cfg.api_key.is_empty())
                };
                serde_json::json!({
                    "id": id,
                    "short": short,
                    "label": pr.label,
                    "default_model": pr.model,
                    "key_env": pr.key_env,
                    "available": available,
                    "is_cli": is_cli,
                    "is_active": id == active_provider,
                })
            })
            .collect();

        let models: Vec<serde_json::Value> = models_for_provider(&active_provider)
            .into_iter()
            .map(|m| {
                serde_json::json!({
                    "provider": m.provider,
                    "provider_short": short_provider(&m.provider).0,
                    "id": m.id,
                    "label": m.label,
                    "active": m.id == active_model && m.provider == active_provider,
                })
            })
            .collect();

        let model_label = models
            .iter()
            .find(|m| m["active"].as_bool().unwrap_or(false))
            .and_then(|m| m["label"].as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| active_model.clone());

        serde_json::json!({
            "provider": active_provider,
            "short": short_provider(&active_provider).0,
            "model": active_model,
            "provider_label": preset(&active_provider)
                .map(|p| p.label.to_string())
                .unwrap_or_else(|| active_provider.clone()),
            "model_label": model_label,
            "configured": cfg.is_configured(),
            "is_cli": cfg.is_cli_brain(),
            "providers": provider_list,
            "models": models,
        })
    }

    fn refresh_brain_state(&self) -> serde_json::Value {
        let _ = crate::config::refresh_models_catalog();
        self.brain_state()
    }

    /// Switches the active brain and/or model, persisting to ~/.alfred/config.toml.
    fn switch_brain(&self, provider: &str, model: &str) -> Result<serde_json::Value, String> {
        use crate::config::{cli_binary_for, preset, providers};

        let Some(pr) = preset(provider) else {
            let options = providers()
                .into_iter()
                .map(|(k, _)| k)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "Unknown brain '{}'. Choose one of: {}",
                provider, options
            ));
        };

        let requested_model = model.trim().to_string();

        // Mutate a clone first: a validation or save failure must never corrupt the
        // in-memory brain that the running session is using.
        let mut next = self
            .config
            .lock()
            .map_err(|e| e.to_string())?
            .clone();

        next.provider = provider.to_string();
        next.base_url = pr.base_url.to_string();
        next.model = if requested_model.is_empty() {
            pr.model.to_string()
        } else {
            requested_model
        };

        // API providers can pick their key up from the environment at switch time.
        if next.api_key.is_empty() && !pr.key_env.is_empty() {
            if let Ok(v) = std::env::var(pr.key_env) {
                if !v.trim().is_empty() {
                    next.api_key = v;
                }
            }
        }

        if !next.is_configured() {
            return Err(if let Some(bin) = cli_binary_for(provider) {
                format!(
                    "The `{}` CLI is not on PATH. Install it, or choose another brain.",
                    bin
                )
            } else if !pr.key_env.is_empty() {
                format!(
                    "No API key found for {}. Set {} and retry, or run `alfred setup`.",
                    pr.label, pr.key_env
                )
            } else {
                format!("{} is not reachable yet. Start the local endpoint and retry.", pr.label)
            });
        }

        next.save()
            .map_err(|e| format!("Could not persist config: {}", e))?;

        *self.config.lock().map_err(|e| e.to_string())? = next;

        Ok(self.brain_state())
    }

    fn search_apps(
        &self,
        query: &str,
        limit: usize,
        refresh: bool,
    ) -> Result<serde_json::Value, String> {
        crate::tools::apps::search_json(query, limit, refresh)
    }

    fn open_app(&self, target: &str) -> Result<serde_json::Value, String> {
        crate::tools::apps::open_target(target)
    }

    fn listen(&self, max_seconds: u64) -> Result<serde_json::Value, String> {
        let cfg = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        let memory = self.memory.clone();
        let jobs = self.jobs.clone();
        // Voice capture emits live level events for the console/TUI. The GUI
        // only needs the final transcript, so the receiver is dropped.
        let (sink, _event_rx, _approval_rx) = ChannelSink::new();
        let ctx = Ctx {
            cfg,
            memory,
            jobs,
            sink,
        };
        crate::tools::voice::listen(&ctx, &serde_json::json!({ "max_seconds": max_seconds }))
    }

    fn stop_listening(&self) -> Result<(), String> {
        crate::tools::voice::stop_speaking();
        Ok(())
    }

    fn autonomy(&self) -> serde_json::Value {
        let cfg = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        autonomy_state(&cfg)
    }

    fn set_autonomy(&self, level: &str) -> Result<serde_json::Value, String> {
        let next_level = level.trim().to_uppercase();
        if !matches!(next_level.as_str(), "L0" | "L1" | "L2" | "L3") {
            return Err("Autonomy level must be one of L0, L1, L2, or L3".to_string());
        }

        let mut next = self
            .config
            .lock()
            .map_err(|e| e.to_string())?
            .clone();
        next.autonomy.level = next_level;
        next.save()
            .map_err(|e| format!("Could not persist autonomy policy: {}", e))?;
        *self.config.lock().map_err(|e| e.to_string())? = next.clone();
        Ok(autonomy_state(&next))
    }
}

/// Serialize the autonomy policy into the shared GUI/TUI shape.
fn autonomy_state(cfg: &Config) -> serde_json::Value {
    let level = cfg.autonomy.level.trim().to_uppercase();
    let (label, summary) = match level.as_str() {
        "L0" => ("Ask all", "Approve every action before ALFRED runs it."),
        "L2" => ("Autonomous", "Run routine work, pause at checkpoints."),
        "L3" => ("Full auto", "Proceed without prompts; hard denies still apply."),
        _ => ("Supervised", "Ask before risky or destructive actions."),
    };

    serde_json::json!({
        "level": if level.is_empty() { "L1" } else { level.as_str() },
        "label": label,
        "summary": summary,
        "available": true,
        "options": alfred_gui::chat::autonomy_options(),
    })
}
