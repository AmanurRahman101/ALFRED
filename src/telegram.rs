//! Telegram Bot Phone Gateway (`src/telegram.rs`).
//!
//! Allows controlling ALFRED remotely from your phone via Telegram:
//! text prompts, voice notes (transcribed via ffmpeg + STT), `/status`, `/jobs`,
//! `/kill`, `/workspaces`, `/screenshot`, `/brain`, and `/auto`.

use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::brain;
use crate::config::{truncate, Config};
use crate::core::{Event, Sink};
use crate::memory::Memory;
use crate::tools::{self, Ctx, Jobs};

struct TelegramSink {
    ui_sink: Option<Arc<dyn Sink>>,
}

impl Sink for TelegramSink {
    fn emit(&self, event: Event) {
        if let Some(s) = &self.ui_sink {
            s.emit(event);
        }
    }
    fn approve(&self, prompt: &str) -> bool {
        if let Some(s) = &self.ui_sink {
            s.approve(&format!("[Telegram request] {}", prompt))
        } else {
            false
        }
    }
}

fn tg_post(client: &reqwest::blocking::Client, token: &str, method: &str, body: &Value) -> Option<Value> {
    let url = format!("https://api.telegram.org/bot{}/{}", token, method);
    let resp = client.post(&url).json(body).send().ok()?;
    resp.json::<Value>().ok()
}

fn send_text(client: &reqwest::blocking::Client, token: &str, chat_id: i64, text: &str) {
    let _ = tg_post(
        client,
        token,
        "sendMessage",
        &json!({
            "chat_id": chat_id,
            "text": truncate(text, 3900),
        }),
    );
}

fn download_tg_file(
    client: &reqwest::blocking::Client,
    token: &str,
    file_id: &str,
) -> Option<std::path::PathBuf> {
    let info = tg_post(client, token, "getFile", &json!({"file_id": file_id}))?;
    let file_path = info["result"]["file_path"].as_str()?;
    let url = format!("https://api.telegram.org/file/bot{}/{}", token, file_path);
    let bytes = client.get(&url).send().ok()?.bytes().ok()?;
    let ext = std::path::Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("ogg");
    let local = std::env::temp_dir().join(format!(
        "alfred-tg-{}.{}",
        chrono::Utc::now().timestamp_millis(),
        ext
    ));
    std::fs::write(&local, &bytes).ok()?;
    Some(local)
}

/// Spawn the background Telegram polling loop if a bot token is configured.
pub fn spawn_background(
    cfg: Config,
    memory: Arc<Mutex<Memory>>,
    jobs: Jobs,
    ui_sink: Option<Arc<dyn Sink>>,
) {
    let token = cfg.telegram.bot_token.trim().to_string();
    if !cfg.telegram.enabled || token.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let _ = run_loop(cfg, memory, jobs, ui_sink);
    });
}

pub fn run_loop(
    mut cfg: Config,
    memory: Arc<Mutex<Memory>>,
    jobs: Jobs,
    ui_sink: Option<Arc<dyn Sink>>,
) -> anyhow::Result<()> {
    let token = cfg.telegram.bot_token.trim().to_string();
    if token.is_empty() {
        return Err(anyhow::anyhow!(
            "Telegram bot_token is empty. Set it with `/telegram token <BOT_TOKEN>` or in ~/.alfred/config.toml."
        ));
    }

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(45))
        .build()?;

    let sink: Arc<dyn Sink> = Arc::new(TelegramSink {
        ui_sink: ui_sink.clone(),
    });
    let registry = tools::all_tools();
    let schemas = tools::schemas(&registry);
    let mut history: Vec<Value> = vec![];
    let mut offset: i64 = 0;

    if let Some(s) = &ui_sink {
        s.emit(Event::Notice("📱 Telegram phone gateway online.".into()));
    }

    loop {
        let updates = tg_post(
            &client,
            &token,
            "getUpdates",
            &json!({
                "offset": offset,
                "timeout": 25,
            }),
        );

        let Some(resp) = updates else {
            std::thread::sleep(Duration::from_secs(5));
            continue;
        };

        let Some(items) = resp["result"].as_array() else {
            std::thread::sleep(Duration::from_secs(3));
            continue;
        };

        for upd in items {
            if let Some(uid) = upd["update_id"].as_i64() {
                offset = uid + 1;
            }
            let msg = &upd["message"];
            let Some(chat_id) = msg["chat"]["id"].as_i64() else {
                continue;
            };

            // Auto-pair first user if allowed_chat_ids is empty
            if cfg.telegram.allowed_chat_ids.is_empty() {
                cfg.telegram.allowed_chat_ids.push(chat_id);
                let _ = cfg.save();
                if let Some(s) = &ui_sink {
                    s.emit(Event::Notice(format!(
                        "📱 Paired Telegram chat ID {} to ~/.alfred/config.toml",
                        chat_id
                    )));
                }
            } else if !cfg.telegram.allowed_chat_ids.contains(&chat_id) {
                send_text(&client, &token, chat_id, "Unauthorized chat ID.");
                continue;
            }

            // Check for voice note
            let incoming_text = if let Some(file_id) = msg["voice"]["file_id"].as_str() {
                if let Some(audio_file) = download_tg_file(&client, &token, file_id) {
                    let heard = tools::voice::transcribe_audio_file(&audio_file).unwrap_or_default();
                    let _ = std::fs::remove_file(&audio_file);
                    if heard.is_empty() {
                        send_text(&client, &token, chat_id, "Could not transcribe voice note.");
                        continue;
                    }
                    send_text(&client, &token, chat_id, &format!("🎙 Heard: \"{}\"", heard));
                    heard
                } else {
                    continue;
                }
            } else if let Some(t) = msg["text"].as_str() {
                t.trim().to_string()
            } else {
                continue;
            };

            if incoming_text.is_empty() {
                continue;
            }

            if let Some(s) = &ui_sink {
                s.emit(Event::Notice(format!("📱 Telegram › {}", incoming_text)));
            }

            if incoming_text.starts_with('/') {
                let (cmd, rest) = incoming_text.split_once(' ').unwrap_or((&incoming_text, ""));
                match cmd {
                    "/start" | "/help" => {
                        send_text(
                            &client,
                            &token,
                            chat_id,
                            "ALFRED at your service.\n\nCommands:\n/status — brain & system status\n/jobs — Herder agent fleet\n/kill <id|all> — stop running job\n/workspaces — tracked project folders\n/brain <name> — switch brain\n/auto <L0|L1|L2|L3> — set autonomy\n/screenshot — capture laptop screen\n\nOr send any message / voice note.",
                        );
                        continue;
                    }
                    "/status" => {
                        let cwd = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
                        let active_jobs = jobs.list().iter().filter(|j| j.status == "running").count();
                        send_text(
                            &client,
                            &token,
                            chat_id,
                            &format!(
                                "ALFRED Status:\n• Brain: {} ({})\n• Autonomy: {}\n• Workspace: {}\n• Active Herd Jobs: {}",
                                cfg.provider,
                                cfg.resolved_model(),
                                cfg.autonomy.level,
                                cwd,
                                active_jobs
                            ),
                        );
                        continue;
                    }
                    "/jobs" => {
                        let list = jobs.list();
                        if list.is_empty() {
                            send_text(&client, &token, chat_id, "No agent jobs recorded.");
                        } else {
                            let mut out = String::from("Herder Fleet:\n");
                            for j in list.iter().rev().take(10) {
                                out.push_str(&format!(
                                    "• {} [{}] ({}) — {}\n",
                                    j.id,
                                    j.status.to_uppercase(),
                                    j.agent,
                                    truncate(&j.prompt, 60)
                                ));
                            }
                            send_text(&client, &token, chat_id, &out);
                        }
                        continue;
                    }
                    "/kill" | "/stop" => {
                        let target = if rest.trim().is_empty() { "all" } else { rest.trim() };
                        tools::voice::stop_speaking();
                        let killed = jobs.kill(target).unwrap_or_default();
                        send_text(
                            &client,
                            &token,
                            chat_id,
                            &format!("Stopped {} job(s): {:?}", killed.len(), killed),
                        );
                        continue;
                    }
                    "/workspaces" => {
                        let ws = crate::workspaces::load_workspaces();
                        let mut out = String::from("Workspaces:\n");
                        for w in ws.iter().take(10) {
                            out.push_str(&format!("• {} ({}) [{}]\n", w.name, w.branch, w.path));
                        }
                        send_text(&client, &token, chat_id, &out);
                        continue;
                    }
                    "/brain" => {
                        let target = rest.trim();
                        if target.is_empty() {
                            send_text(&client, &token, chat_id, &format!("Current brain: {}", cfg.provider));
                        } else {
                            cfg.provider = target.to_string();
                            if let Some(p) = crate::config::preset(target) {
                                cfg.base_url = p.base_url.to_string();
                                cfg.model = p.model.to_string();
                            }
                            let _ = cfg.save();
                            send_text(&client, &token, chat_id, &format!("Switched brain to {}", cfg.provider));
                        }
                        continue;
                    }
                    "/auto" => {
                        let lvl = rest.trim().to_uppercase();
                        if matches!(lvl.as_str(), "L0" | "L1" | "L2" | "L3") {
                            cfg.autonomy.level = lvl.clone();
                            let _ = cfg.save();
                            send_text(&client, &token, chat_id, &format!("Autonomy level set to {}", lvl));
                        } else {
                            send_text(&client, &token, chat_id, &format!("Current autonomy: {} (Use L0, L1, L2, L3)", cfg.autonomy.level));
                        }
                        continue;
                    }
                    "/screenshot" => {
                        let ctx = Ctx {
                            cfg: cfg.clone(),
                            memory: memory.clone(),
                            jobs: jobs.clone(),
                            sink: sink.clone(),
                        };
                        match tools::system::take_screenshot(&ctx, &json!({})) {
                            Ok(v) => {
                                let p = v["saved"].as_str().unwrap_or("");
                                send_text(&client, &token, chat_id, &format!("📸 Screenshot saved on laptop: {}", p));
                            }
                            Err(e) => send_text(&client, &token, chat_id, &format!("Screenshot failed: {}", e)),
                        }
                        continue;
                    }
                    _ => {}
                }
            }

            let ctx = Ctx {
                cfg: cfg.clone(),
                memory: memory.clone(),
                jobs: jobs.clone(),
                sink: sink.clone(),
            };
            let the_brain = brain::new_brain(&cfg, schemas.clone());
            match brain::respond(&ctx, &the_brain, &registry, &mut history, &incoming_text) {
                Ok(reply) => {
                    send_text(&client, &token, chat_id, &reply);
                    if let Some(s) = &ui_sink {
                        s.emit(Event::Reply(format!("[📱 Telegram] {}", reply)));
                    }
                }
                Err(e) => {
                    send_text(&client, &token, chat_id, &format!("Error: {}", e));
                }
            }
        }
    }
}
