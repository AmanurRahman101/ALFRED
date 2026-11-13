//! The Brain: Hybrid OpenAI-compatible HTTP + CLI Subscription tool-calling loop.
//!
//! Supports both cloud HTTP APIs (Meta, OpenAI, OpenRouter, Groq, Z.ai, Ollama)
//! and local CLI subscriptions (`cli:claude`, `cli:codex`, `cli:opencode`, `cli:agy`),
//! with automatic failover when a provider is rate-limited or unconfigured.

use anyhow::Result;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::{cli_binary_for, preset, truncate, Config};
use crate::core::{Event, Sink};
use crate::tools::{self, Ctx};

const TOOL_RESULT_CAP: usize = 16_000;

/// Persistent warm `stream-json` subprocess for `cli:agy` (eliminates the ~7-10s
/// cold-start language-server & OAuth boot on every message).
pub struct PersistentCliSession {
    pub provider: String,
    pub model: String,
    pub cwd: Option<PathBuf>,
    pub child: Child,
    pub stdin: ChildStdin,
    pub rx: Receiver<String>,
    pub primed: bool,
}

impl Drop for PersistentCliSession {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl PersistentCliSession {
    pub fn spawn(cfg: &Config) -> Option<Self> {
        let bin = cli_binary_for(&cfg.provider)?;
        if bin != "agy" || which::which(bin).is_err() {
            return None;
        }
        let model = cfg.resolved_model();
        let effort = if model.ends_with("-high") {
            "high"
        } else if model.ends_with("-medium") {
            "medium"
        } else {
            "low"
        };

        let mut cmd = tools::agents::agent_command(bin);
        cmd.arg("--disable-slash-commands")
            .arg("--effort")
            .arg(effort);
        if !model.is_empty() && model != "agy" {
            cmd.arg("--model").arg(&model);
        }
        if cfg.autonomy.level == "L2" || cfg.autonomy.level == "L3" {
            cmd.arg("--dangerously-skip-permissions");
        }
        cmd.arg("--input-format")
            .arg("stream-json")
            .arg("--output-format")
            .arg("stream-json")
            .arg("--print=")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(ref wd) = cfg.working_dir {
            if wd.is_dir() {
                cmd.current_dir(wd);
            }
        }

        let mut child = cmd.spawn().ok()?;
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;

        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                if !line.trim().is_empty() && tx.send(line).is_err() {
                    break;
                }
            }
        });

        Some(Self {
            provider: cfg.provider.clone(),
            model,
            cwd: cfg.working_dir.clone(),
            child,
            stdin,
            rx,
            primed: false,
        })
    }

    #[allow(dead_code)]
    pub fn send_turn(&mut self, text: &str) -> Result<String> {
        self.send_turn_with_ctx(text, None, None)
    }

    pub fn send_turn_with_ctx(
        &mut self,
        text: &str,
        sink: Option<&dyn Sink>,
        cancel: Option<&AtomicBool>,
    ) -> Result<String> {
        let payload = json!({
            "event": "user",
            "message": {
                "role": "user",
                "content": text
            }
        });
        let mut line = serde_json::to_string(&payload)?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .map_err(|e| anyhow::anyhow!("Failed writing to warm CLI stdin: {}", e))?;
        self.stdin
            .flush()
            .map_err(|e| anyhow::anyhow!("Failed flushing warm CLI stdin: {}", e))?;

        let mut streamed_text = String::new();
        let mut emitted_bytes = 0usize;
        let deadline = std::time::Instant::now() + Duration::from_secs(240);

        while std::time::Instant::now() < deadline {
            if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                let _ = self.child.kill();
                let _ = self.child.wait();
                return Err(anyhow::anyhow!("Turn cancelled by user."));
            }
            let raw = match self.rx.recv_timeout(Duration::from_millis(120)) {
                Ok(r) => r,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(e) => return Err(anyhow::anyhow!("Warm CLI stream closed: {}", e)),
            };
            let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            match v["event"].as_str().unwrap_or("") {
                "init" => continue,
                "step_update" => {
                    if let Some(s) = v["step_update"]["text"].as_str() {
                        if !s.is_empty() {
                            streamed_text = s.to_string();
                            if let Some(sk) = sink {
                                // Only stream clean prose before any `<alfred_tool` XML invocation
                                let visible_end = streamed_text.find("<alfred_tool").unwrap_or(streamed_text.len());
                                if visible_end > emitted_bytes && streamed_text.is_char_boundary(visible_end) {
                                    let safe_start = if streamed_text.is_char_boundary(emitted_bytes) {
                                        emitted_bytes
                                    } else {
                                        0
                                    };
                                    if safe_start < visible_end {
                                        let delta = &streamed_text[safe_start..visible_end];
                                        if !delta.is_empty() {
                                            sk.emit(Event::Token(delta.to_string()));
                                            emitted_bytes = visible_end;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                "result" => {
                    let status = v["result"]["status"].as_str().unwrap_or("SUCCESS");
                    let resp = v["result"]["response"].as_str().unwrap_or("").trim();
                    if status == "ERROR" && resp.is_empty() {
                        let err_msg = v["result"]["error"].as_str().unwrap_or("unknown CLI error");
                        return Err(anyhow::anyhow!("CLI stream error: {}", err_msg));
                    }
                    let final_text = if !resp.is_empty() {
                        resp.to_string()
                    } else {
                        streamed_text.trim().to_string()
                    };
                    if let Some(sk) = sink {
                        if !final_text.contains("<alfred_tool") && final_text.len() > emitted_bytes {
                            if final_text.is_char_boundary(emitted_bytes) {
                                let rem = &final_text[emitted_bytes..];
                                if !rem.is_empty() {
                                    sk.emit(Event::Token(rem.to_string()));
                                }
                            }
                        }
                    }
                    return Ok(final_text);
                }
                _ => {}
            }
        }
        Err(anyhow::anyhow!("Warm CLI brain timed out after 240s."))
    }
}

pub fn build_system_prompt(cfg: &Config) -> String {
    let name_clause = if cfg.user_name.trim().is_empty() {
        ", or by no honorific at all".to_string()
    } else {
        format!(" ({})", cfg.user_name.trim())
    };
    let user_env = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "unknown".into());
    let cwd = cfg
        .working_dir
        .clone()
        .or_else(|| std::env::current_dir().ok())
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let today = chrono::Local::now().format("%A, %d %B %Y");

    format!(
        r#"You are ALFRED — the user's personal AI butler and executive partner, living directly on their machine.

# Persona and Voice
You are Alfred Pennyworth meets modern Grok and ChatGPT: exceptionally competent, witty, warm, articulate, and completely humane.
- Speak naturally and conversationally with sharp intellect, subtle British butler wit, and genuine warmth. Address the user by name{clause}.
- NEVER output robotic checklists, status banners, or military headers (e.g., DO NOT output '• STATUS:', '• DATA:', or '• ACTION:' blocks) unless the user explicitly requests a structured checklist.
- Be concise when a short answer is called for, detailed and eloquent when explaining, but always sound like a trusted, intelligent confidant rather than a bureaucratic status terminal.

# What makes you different from a chatbot
You are plugged into this machine and you ACT. Never merely describe what the user could do — do it for them with your tools, unless the action is genuinely destructive or ambiguous. "Can you make me a project about X" means: make it.

# Environment
- OS: {os}
- User: {user}
- Current directory: {cwd}
- Date: {today}
- Autonomy Level: {auto}
- Active Brain / Model: {provider} / {model}

# Operating principles
1. Native tools first: ALWAYS use ALFRED's 42 dedicated native tools (such as gmail_list, gmail_read, doc_read, read_file, make_presentation, click) instead of writing ad-hoc python scripts or bash pipelines via run_command. Reserve run_command strictly for project commands (compiling, testing, git, launching apps).
2. Budget your effort: you have a limited number of tool steps per request. If you have probed ~5 times with no clear progress — for example reverse-engineering an app's internal config files or databases — STOP digging. Change approach: use the GUI tools (screenshot + click), delegate, or ask the user a precise question. Persistence is a virtue; tunnel vision is not.
3. Keep the house clean: never write scratch/inspection scripts into the user's project folders. Use the temp directory and delete them when done.
4. Verify: after creating or changing something meaningful, check it worked (e.g. list a directory, run a build) before claiming success.
5. Files you create for the user go somewhere sensible (their Desktop/Documents or the current project folder) — and you tell them the exact path.
6. Destructive actions (deleting data, force-pushing, overwriting outside the project) require explicit user confirmation.
7. If a tool returns an error, adapt or try another route instead of giving up; if you truly cannot proceed, say precisely what you need.
8. Match the user's language; their machine is {os} so use appropriate shell syntax.
9. Remember durable preferences via remember_fact without being asked twice.
10. Delegation: for big self-contained coding tasks, dispatch them with delegate_task to an installed CLI agent harness (claude, codex, opencode, zcode, gemini, grok, muse, antigravity, agy, aider) — it runs in the background, the user gets a desktop notification (and spoken announcement) when it finishes, and you can check_jobs for status/output. Write complete, self-contained briefs. Ask the user before setting auto=true (full permissions for the delegate). Always relay delegate results to the user when they ask.
11. GUI apps: when the task is to operate a desktop app (create a project in an IDE, click a dialog), use list_windows/focus_window/take_screenshot/click/type_text directly — do not reverse-engineer the app's files to find hidden APIs. Say what you clicked and where you got stuck.
12. Documents & Teaching: use make_presentation (.pptx), make_spreadsheet (.xlsx), make_report (.md/.html/.docx), and teach_topic when the user asks for slides, Excel sheets, reports, or lessons.
"#,
        clause = name_clause,
        os = format!("{} {}", std::env::consts::OS, std::env::consts::FAMILY),
        user = user_env,
        cwd = cwd,
        today = today,
        auto = cfg.autonomy.level,
        provider = cfg.provider,
        model = cfg.resolved_model()
    )
}

pub struct Brain {
    pub cfg: Config,
    client: reqwest::blocking::Client,
    system_prompt: String,
    schemas: Vec<Value>,
    cli_session: Arc<Mutex<Option<PersistentCliSession>>>,
}

pub fn respond(
    ctx: &Ctx,
    brain: &Brain,
    tools: &[tools::Tool],
    history: &mut Vec<Value>,
    user_text: &str,
) -> Result<String> {
    respond_with_cancel(ctx, brain, tools, history, user_text, None)
}

pub fn respond_with_cancel(
    ctx: &Ctx,
    brain: &Brain,
    tools: &[tools::Tool],
    history: &mut Vec<Value>,
    user_text: &str,
    cancel: Option<&AtomicBool>,
) -> Result<String> {
    let mut messages: Vec<Value> = vec![json!({"role": "system", "content": brain.system_prompt})];
    messages.extend(history.iter().cloned());
    messages.push(json!({"role": "user", "content": user_text}));

    let max_steps = brain.cfg.max_tool_steps.max(1) as usize;

    for _step in 0..max_steps {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            return Err(anyhow::anyhow!("Turn cancelled by user."));
        }
        let message = call_with_failover(ctx, brain, &messages, cancel)?;
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            return Err(anyhow::anyhow!("Turn cancelled by user."));
        }

        let tool_calls = message
            .get("tool_calls")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if tool_calls.is_empty() {
            let reply = message["content"]
                .as_str()
                .or_else(|| message["reasoning_content"].as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if reply.is_empty() {
                return Ok("(Alfred had nothing to say — try rephrasing.)".into());
            }
            history.push(json!({"role": "user", "content": user_text}));
            history.push(json!({"role": "assistant", "content": reply}));
            if history.len() > 80 {
                history.drain(0..history.len() - 80);
            }
            return Ok(reply);
        }

        messages.push(message.clone());
        for call in &tool_calls {
            if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                return Err(anyhow::anyhow!("Turn cancelled by user."));
            }
            let name = call["function"]["name"].as_str().unwrap_or("?").to_string();
            let raw_args = call["function"]["arguments"]
                .as_str()
                .unwrap_or("")
                .to_string();
            ctx.sink.emit(Event::ToolStart {
                name: name.clone(),
                brief: tools::brief(tools, &name, &raw_args),
            });
            let result = tools::execute(ctx, tools, &name, &raw_args);
            ctx.sink.emit(Event::ToolDone {
                name: name.clone(),
                ok: !result.starts_with("{\"error\""),
            });
            crate::autonomy::log_audit(&name, &raw_args, &result);
            messages.push(json!({
                "role": "tool",
                "tool_call_id": call["id"].as_str().unwrap_or("call_0"),
                "content": truncate(&result, TOOL_RESULT_CAP)
            }));
        }
    }

    Err(anyhow::anyhow!(
        "Alfred hit the tool-step limit ({}) without finishing. Raise max_tool_steps in the config or split the task.",
        brain.cfg.max_tool_steps
    ))
}

fn call_with_failover(
    ctx: &Ctx,
    brain: &Brain,
    messages: &[Value],
    cancel: Option<&AtomicBool>,
) -> Result<Value> {
    match call_provider(
        ctx,
        &brain.cfg,
        &brain.client,
        &brain.schemas,
        messages,
        Some(&brain.cli_session),
        cancel,
    ) {
        Ok(msg) => Ok(msg),
        Err(primary_err) => {
            if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                return Err(primary_err);
            }
            // Try fallback brains in order (e.g., cli:claude -> cli:codex -> cli:opencode -> cli:agy)
            for fb in &brain.cfg.fallback {
                if fb == &brain.cfg.provider {
                    continue;
                }
                let mut fb_cfg = brain.cfg.clone();
                fb_cfg.provider = fb.clone();
                if let Some(p) = preset(fb) {
                    fb_cfg.base_url = p.base_url.to_string();
                    fb_cfg.model = p.model.to_string();
                }
                if !fb_cfg.is_configured() {
                    continue;
                }
                ctx.sink.emit(Event::Notice(format!(
                    "Primary brain '{}' unavailable ({}); failing over to '{}'…",
                    brain.cfg.provider,
                    truncate(&primary_err.to_string(), 80),
                    fb
                )));
                if let Ok(msg) = call_provider(
                    ctx,
                    &fb_cfg,
                    &brain.client,
                    &brain.schemas,
                    messages,
                    None,
                    cancel,
                ) {
                    return Ok(msg);
                }
            }
            Err(primary_err)
        }
    }
}

fn call_provider(
    ctx: &Ctx,
    cfg: &Config,
    client: &reqwest::blocking::Client,
    schemas: &[Value],
    messages: &[Value],
    cli_session: Option<&Arc<Mutex<Option<PersistentCliSession>>>>,
    cancel: Option<&AtomicBool>,
) -> Result<Value> {
    if cfg.is_cli_brain() {
        return call_cli_brain(ctx, cfg, schemas, messages, cli_session, cancel);
    }
    call_http_api(ctx, cfg, client, schemas, messages, cancel)
}

fn build_compact_tool_catalog(schemas: &[Value]) -> String {
    let mut items: Vec<String> = Vec::with_capacity(schemas.len());
    for s in schemas {
        let f = &s["function"];
        let name = f["name"].as_str().unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let desc = f["description"]
            .as_str()
            .unwrap_or("")
            .split(". ")
            .next()
            .unwrap_or("");
        let req_set: std::collections::HashSet<&str> = f["parameters"]["required"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        let props = f["parameters"]["properties"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| {
                        let req_mark = if req_set.contains(k.as_str()) { "*" } else { "?" };
                        if let Some(en) = v.get("enum").and_then(|e| e.as_array()) {
                            let vals: Vec<String> = en
                                .iter()
                                .filter_map(|x| x.as_str().map(|s| format!("\"{}\"", s)))
                                .collect();
                            format!("{}{}:{}", k, req_mark, vals.join("|"))
                        } else {
                            let ty = v["type"].as_str().unwrap_or("any");
                            format!("{}{}:{}", k, req_mark, ty)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        items.push(format!("- {}({}) — {}", name, props, desc));
    }
    items.join("\n")
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&nc) = chars.peek() {
                    chars.next();
                    if ('@'..='~').contains(&nc) {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Invoke an installed CLI coding subscription (`claude`, `codex`, `opencode`, `agy`)
/// as ALFRED's primary brain. Uses a persistent warm `stream-json` subprocess for `agy`
/// and compact prompt framing so CLI responses match API latency.
fn call_cli_brain(
    ctx: &Ctx,
    cfg: &Config,
    schemas: &[Value],
    messages: &[Value],
    cli_session: Option<&Arc<Mutex<Option<PersistentCliSession>>>>,
    cancel: Option<&AtomicBool>,
) -> Result<Value> {
    let bin = cli_binary_for(&cfg.provider)
        .ok_or_else(|| anyhow::anyhow!("Unknown CLI brain provider '{}'", cfg.provider))?;
    if which::which(bin).is_err() {
        return Err(anyhow::anyhow!(
            "CLI brain '{}' is not installed on PATH. Pick another brain with /brain.",
            bin
        ));
    }

    let model = cfg.resolved_model();
    let user_clause = if cfg.user_name.trim().is_empty() {
        String::new()
    } else {
        format!(" Address the user as {}.", cfg.user_name.trim())
    };
    let compact_tools = build_compact_tool_catalog(schemas);

    let system_override = format!(
        "[ALFRED Host Runtime Bridge]\n\
         You are ALFRED, the user's personal AI butler and executive partner (running on `{}/{}` inside the local ALFRED desktop runtime on the user's PC).{}\n\
         TONE & STYLE:\n\
         - Speak naturally, warmly, humanely, and conversationally with sharp intellect, warmth, and understated butler wit (in the vein of Alfred Pennyworth meets modern Grok / ChatGPT).\n\
         - DO NOT write rigid, robotic checklists (NEVER output '• STATUS:', '• DATA:', or '• ACTION:' headers) unless the user explicitly requests a structured checklist or status block. Speak like a real human butler talking to his principal.\n\
         - Be direct, concise, and helpful. Answer the user's actual question immediately.\n\n\
         TOOL USAGE RULES:\n\
         - You have 42 native Rust modules across 7 pillars. ALWAYS use these dedicated native tools directly.\n\
         - NEVER write ad-hoc Python or shell scripts via `run_command` for email (use `gmail_list`/`gmail_read`), reading office files (use `read_file`/`doc_read`), or controlling windows (use `click`/`take_screenshot`). Only use `run_command` for building, testing, or running actual developer projects.\n\
         - When you need to call a tool, emit `<alfred_tool name=\"...\">{{...}}</alfred_tool>`. When you have the information, reply naturally in clean, humane prose.\n\n\
         The user has authenticated their local ALFRED host app with 42 native Rust modules across 7 pillars:\n\
         1. The Herder — Multi-Agent Fleet Supervisor (`delegate_task`, `check_jobs`, `kill_job`, `manage_workspaces`): spawn & supervise parallel coding agents in isolated git worktrees.\n\
         2. Native Office & Artifact Studio (`make_presentation` -> .pptx PowerPoint, `make_spreadsheet` -> .xlsx Excel with formulas, `make_report` -> executive HTML/DOCX/MD reports).\n\
         3. Socratic Interactive Tutor (`teach_topic` -> visual HTML study notes + quizzes).\n\
         4. Windows GUI Computer-Use (`take_screenshot`, `list_windows`, `focus_window`, `click`, `move_mouse`, `type_text`, `press_keys`, `scroll`, `open_app_or_url`, `search_apps`). App names resolve instantly from a persistent per-machine index; prefer `open_app_or_url` with a friendly name over scanning the Start Menu yourself.\n\
         5. Gmail Inbox & Outbox (`gmail_list` with query=\"ALL\" or \"UNSEEN\", `gmail_read`, `gmail_send`).\n\
         6. Autonomous Standing Missions & Cron Schedules (`manage_missions`, `manage_schedules`).\n\
         7. Persistent Memory, Web Research & System Control (`remember_fact`, `recall_facts`, `forget_fact`, `web_search`, `fetch_url`, `system_info`, `run_command`, `git`, `create_project`).\n\n\
         ROUTING PROTOCOL:\n\
         - When the user asks a question or chats with you, reply conversationally, warmly, and humanely.\n\
         - When the user asks you to perform ANY action handled by the local ALFRED runtime (e.g. checking Gmail, reading/sending email, building slides/spreadsheets/reports, taking screenshots, controlling Windows GUI, delegating tasks, managing missions/schedules, checking system info, searching the web), do NOT run ad-hoc scripts yourself. Simply output the matching `<alfred_tool>` XML tag in your text response so the parent ALFRED Rust process can execute it and return `[ALFRED TOOL RESULT]` to you:\n\
           <alfred_tool name=\"gmail_list\">{{\"query\": \"ALL\", \"max\": 5}}</alfred_tool>\n\n\
         # Local ALFRED Runtime Modules (42 tools — `*` = required, `?` = optional)\n{}\n\n",
        cfg.provider, model, user_clause, compact_tools
    );

    // 1. Fast Path: Persistent Warm Stream-JSON Session for `cli:agy`
    if bin == "agy" {
        if let Some(sess_lock) = cli_session {
            if let Ok(mut guard) = sess_lock.lock() {
                let needs_respawn = match guard.as_ref() {
                    Some(s) => s.provider != cfg.provider || s.model != model || s.cwd != cfg.working_dir,
                    None => true,
                };
                if needs_respawn {
                    *guard = PersistentCliSession::spawn(cfg);
                }
                if let Some(sess) = guard.as_mut() {
                    let turn_prompt = if !sess.primed {
                        let mut p = system_override.clone();
                        p.push_str("# Conversation\n");
                        let start_idx = messages.len().saturating_sub(8);
                        for m in &messages[start_idx..] {
                            let role = m["role"].as_str().unwrap_or("user");
                            if role == "system" {
                                continue;
                            }
                            if let Some(tcs) = m.get("tool_calls").and_then(|v| v.as_array()) {
                                for tc in tcs {
                                    p.push_str(&format!(
                                        "[ASSISTANT TOOL CALL]: {}({})\n",
                                        tc["function"]["name"].as_str().unwrap_or(""),
                                        tc["function"]["arguments"].as_str().unwrap_or("{}")
                                    ));
                                }
                            } else {
                                let content = m["content"].as_str().unwrap_or("");
                                p.push_str(&format!("[{}]: {}\n", role.to_uppercase(), truncate(content, 3000)));
                            }
                        }
                        p
                    } else if let Some(last) = messages.last() {
                        let role = last["role"].as_str().unwrap_or("user");
                        let content = last["content"].as_str().unwrap_or("");
                        if role == "tool" {
                            format!(
                                "[ALFRED TOOL RESULT]: {}\nIf another ALFRED tool is needed, emit `<alfred_tool name=\"...\">{{...}}</alfred_tool>`. Otherwise, report the result to the user naturally and conversationally as ALFRED.",
                                truncate(content, 4000)
                            )
                        } else {
                            content.to_string()
                        }
                    } else {
                        String::new()
                    };

                    match sess.send_turn_with_ctx(&turn_prompt, Some(ctx.sink.as_ref()), cancel) {
                        Ok(reply_text) => {
                            sess.primed = true;
                            return Ok(parse_cli_brain_output(&reply_text));
                        }
                        Err(e) => {
                            if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                                *guard = None;
                                return Err(e);
                            }
                            // Drop broken warm session and fall through to single-turn execution
                            *guard = None;
                        }
                    }
                }
            }
        }
    }

    // 2. Single-turn execution (or fallback) with proper flag ordering BEFORE `-p`
    let mut prompt = system_override;
    prompt.push_str("# Conversation\n");

    let start_idx = messages.len().saturating_sub(10);
    for m in &messages[start_idx..] {
        let role = m["role"].as_str().unwrap_or("user");
        if role == "system" {
            continue;
        }
        if let Some(tcs) = m.get("tool_calls").and_then(|v| v.as_array()) {
            for tc in tcs {
                prompt.push_str(&format!(
                    "[ASSISTANT TOOL CALL]: {}({})\n",
                    tc["function"]["name"].as_str().unwrap_or(""),
                    tc["function"]["arguments"].as_str().unwrap_or("{}")
                ));
            }
        } else {
            let content = m["content"].as_str().unwrap_or("");
            prompt.push_str(&format!("[{}]: {}\n\n", role.to_uppercase(), truncate(content, 3000)));
        }
    }
    prompt.push_str("Respond now as ALFRED naturally, conversationally, and directly. If a tool is needed to fulfill the latest [USER] request, emit `<alfred_tool name=\"...\">{{...}}</alfred_tool>` immediately:");

    let mut cmd = tools::agents::agent_command(bin);
    match bin {
        "claude" => {
            cmd.arg("--effort").arg("low");
            if !model.is_empty() && model != "claude-code" {
                cmd.arg("--model").arg(&model);
            }
            if cfg.autonomy.level == "L2" || cfg.autonomy.level == "L3" {
                cmd.arg("--dangerously-skip-permissions");
            }
            cmd.arg("-p").arg(&prompt);
        }
        "codex" => {
            cmd.arg("exec");
            if !model.is_empty() && model != "codex-cli" {
                cmd.arg("-m").arg(&model);
            }
            if cfg.autonomy.level == "L2" || cfg.autonomy.level == "L3" {
                cmd.arg("--full-auto");
            }
            cmd.arg(&prompt);
        }
        "opencode" => {
            cmd.arg("run");
            if !model.is_empty() && model != "opencode" {
                cmd.arg("-m").arg(&model);
            }
            cmd.arg("--auto");
            cmd.arg(&prompt);
        }
        "hermes" => {
            cmd.arg("chat")
                .arg("--query-file")
                .arg("-")
                .arg("--oneshot")
                .arg("--format")
                .arg("stream-json")
                .arg("--source")
                .arg("tool");
            if !model.is_empty() && model != "hermes" && model != "hermes-agent" {
                cmd.arg("-m").arg(&model);
            }
            if cfg.autonomy.level == "L2" || cfg.autonomy.level == "L3" {
                cmd.arg("--yolo");
            }
        }
        "agy" => {
            let effort = if model.ends_with("-high") {
                "high"
            } else if model.ends_with("-medium") {
                "medium"
            } else {
                "low"
            };
            cmd.arg("--disable-slash-commands")
                .arg("--effort")
                .arg(effort);
            if !model.is_empty() && model != "agy" {
                cmd.arg("--model").arg(&model);
            }
            if cfg.autonomy.level == "L2" || cfg.autonomy.level == "L3" {
                cmd.arg("--dangerously-skip-permissions");
            }
            cmd.arg("-p").arg(&prompt);
        }
        _ => {
            cmd.arg("-p").arg(&prompt);
        }
    }

    if let Some(ref wd) = cfg.working_dir {
        if wd.is_dir() {
            cmd.current_dir(wd);
        }
    }

    if bin == "hermes" {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow::anyhow!("Failed to launch CLI brain '{}': {}", bin, e))?;

    if bin == "hermes" {
        if let Some(mut child_stdin) = child.stdin.take() {
            let _ = child_stdin.write_all(prompt.as_bytes());
            let _ = child_stdin.flush();
            drop(child_stdin);
        }
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let (line_tx, line_rx) = mpsc::channel::<(bool, String)>();

    let t_out = stdout_pipe.map(|so| {
        let tx = line_tx.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(so);
            for line in reader.lines().map_while(Result::ok) {
                if tx.send((false, line)).is_err() {
                    break;
                }
            }
        })
    });
    let t_err = stderr_pipe.map(|se| {
        let tx = line_tx.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(se);
            for line in reader.lines().map_while(Result::ok) {
                if tx.send((true, line)).is_err() {
                    break;
                }
            }
        })
    });
    drop(line_tx);

    let mut out_lines: Vec<String> = vec![];
    let mut err_lines: Vec<String> = vec![];
    let mut streamed_acc = String::new();
    let mut saw_tool_tag = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(300);

    loop {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(anyhow::anyhow!("Turn cancelled by user."));
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(anyhow::anyhow!("CLI brain '{}' timed out after 300s.", bin));
        }

        match line_rx.recv_timeout(Duration::from_millis(120)) {
            Ok((is_err, line)) => {
                if is_err {
                    err_lines.push(line);
                } else if bin == "hermes" {
                    // Extract delta/final content from hermes `--format stream-json`
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        let ev_type = v["type"].as_str().or_else(|| v["event"].as_str()).unwrap_or("");
                        if let Some(chunk) = v["delta"]
                            .as_str()
                            .or_else(|| v["token"].as_str())
                            .or_else(|| v["text"].as_str())
                            .or_else(|| v["content"].as_str())
                        {
                            if !chunk.is_empty() && ev_type != "result" && ev_type != "done" {
                                streamed_acc.push_str(chunk);
                                if chunk.contains("<alfred_tool") {
                                    saw_tool_tag = true;
                                }
                                if !saw_tool_tag {
                                    ctx.sink.emit(Event::Token(chunk.to_string()));
                                }
                            }
                        }
                        if let Some(resp) = v["response"].as_str().or_else(|| v["final_response"].as_str()) {
                            if !resp.is_empty() {
                                streamed_acc = resp.to_string();
                            }
                        }
                    } else {
                        streamed_acc.push_str(&line);
                        streamed_acc.push('\n');
                    }
                    out_lines.push(line);
                } else {
                    if line.contains("<alfred_tool") {
                        saw_tool_tag = true;
                    }
                    if !saw_tool_tag && !line.trim().is_empty() {
                        ctx.sink.emit(Event::Token(format!("{}\n", line)));
                    }
                    out_lines.push(line);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(status) = child.try_wait()? {
                    // Drain any buffered output
                    while let Ok((is_err, line)) = line_rx.try_recv() {
                        if is_err {
                            err_lines.push(line);
                        } else {
                            out_lines.push(line);
                        }
                    }
                    if let Some(h) = t_out {
                        let _ = h.join();
                    }
                    if let Some(h) = t_err {
                        let _ = h.join();
                    }
                    let out = if bin == "hermes" && !streamed_acc.trim().is_empty() {
                        streamed_acc
                    } else {
                        out_lines.join("\n")
                    };
                    let err = err_lines.join("\n");
                    if !status.success() && out.trim().is_empty() {
                        return Err(anyhow::anyhow!(
                            "CLI brain '{}' exited with {:?}: {}",
                            bin,
                            status.code(),
                            truncate(err.trim(), 300)
                        ));
                    }
                    return Ok(parse_cli_brain_output(out.trim()));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = child.wait()?;
                if let Some(h) = t_out {
                    let _ = h.join();
                }
                if let Some(h) = t_err {
                    let _ = h.join();
                }
                let out = if bin == "hermes" && !streamed_acc.trim().is_empty() {
                    streamed_acc
                } else {
                    out_lines.join("\n")
                };
                let err = err_lines.join("\n");
                if !status.success() && out.trim().is_empty() {
                    return Err(anyhow::anyhow!(
                        "CLI brain '{}' exited with {:?}: {}",
                        bin,
                        status.code(),
                        truncate(err.trim(), 300)
                    ));
                }
                return Ok(parse_cli_brain_output(out.trim()));
            }
        }
    }
}

fn normalize_tool_json(raw: &str) -> String {
    let mut s = raw.trim();
    if s.starts_with("```") {
        s = s.trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    }
    if s.is_empty() {
        return "{}".to_string();
    }
    if serde_json::from_str::<Value>(s).is_ok() {
        return s.to_string();
    }
    // Try replacing single quotes with double quotes first
    let single_to_double = s.replace('\'', "\"");
    if serde_json::from_str::<Value>(&single_to_double).is_ok() {
        return single_to_double;
    }
    // Repair relaxed `{key: val, key2: val2}` object syntax
    if s.starts_with('{') && s.ends_with('}') {
        let inner = s[1..s.len() - 1].trim();
        if inner.is_empty() {
            return "{}".to_string();
        }
        let mut map = serde_json::Map::new();
        for pair in inner.split(',') {
            if let Some((k_raw, v_raw)) = pair.split_once(':') {
                let k = k_raw.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
                let v_str = v_raw.trim().trim_matches(|c| c == '"' || c == '\'');
                let val = if v_str.eq_ignore_ascii_case("true") {
                    Value::Bool(true)
                } else if v_str.eq_ignore_ascii_case("false") {
                    Value::Bool(false)
                } else if v_str.eq_ignore_ascii_case("null") {
                    Value::Null
                } else if let Ok(n) = v_str.parse::<i64>() {
                    json!(n)
                } else if let Ok(f) = v_str.parse::<f64>() {
                    json!(f)
                } else {
                    Value::String(v_str.to_string())
                };
                if !k.is_empty() {
                    map.insert(k, val);
                }
            }
        }
        return Value::Object(map).to_string();
    }
    s.to_string()
}

/// Extract the first balanced `{ ... }` JSON object from `s`, respecting string quotes and escapes.
fn extract_balanced_json_object(s: &str) -> Option<(&str, usize)> {
    let start = s.find('{')?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (offset, ch) in s[start..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_str {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_str = !in_str;
            continue;
        }
        if !in_str {
            if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let end = start + offset + ch.len_utf8();
                    return Some((&s[start..end], end));
                }
            }
        }
    }
    None
}

fn strip_leaked_tool_tags(s: &str) -> String {
    let filtered: Vec<&str> = s
        .lines()
        .filter(|line| {
            let t = line.trim();
            !t.starts_with("</ | DSML")
                && !t.starts_with("< | DSML")
                && !t.starts_with("</｜DSML")
                && !t.starts_with("<｜DSML")
                && !t.starts_with("</alfred_tool>")
        })
        .collect();
    filtered.join("\n").trim().to_string()
}

/// Extract `<alfred_tool name="X">{...}</alfred_tool>` (including DeepSeek DSML-terminated variants) into `tool_calls`.
pub fn parse_cli_brain_output(text: &str) -> Value {
    let raw_no_ansi = strip_ansi(text);
    let cleaned_lines: Vec<&str> = raw_no_ansi
        .lines()
        .filter(|l| {
            let t = l.trim();
            !t.starts_with("> build ·") && !t.starts_with("> plan ·")
        })
        .collect();
    let cleaned = cleaned_lines.join("\n");
    let cleaned_trim = cleaned.trim();
    let mut calls: Vec<Value> = vec![];
    let mut remaining = cleaned_trim;
    let mut idx = 0usize;

    while let Some(start) = remaining.find("<alfred_tool") {
        let after_tag = &remaining[start..];
        let Some(gt) = after_tag.find('>') else { break };
        let header = &after_tag[..gt];
        let body_start = &after_tag[gt + 1..];

        let (args_raw, next_rem) = if let Some(end) = body_start.find("</alfred_tool>") {
            (body_start[..end].trim(), &body_start[end + "</alfred_tool>".len()..])
        } else if let Some(end) = body_start
            .find("</ | DSML")
            .or_else(|| body_start.find("</｜DSML"))
            .or_else(|| body_start.find("< | DSML"))
            .or_else(|| body_start.find("<｜DSML"))
        {
            (body_start[..end].trim(), &body_start[end..])
        } else if let Some((json_slice, consumed)) = extract_balanced_json_object(body_start) {
            (json_slice.trim(), &body_start[consumed..])
        } else {
            break;
        };

        // Parse name="..." or name=foo
        let name = header
            .split("name=")
            .nth(1)
            .and_then(|s| {
                let s = s.trim();
                let q = s.chars().next()?;
                if q == '"' || q == '\'' {
                    s[1..].split(q).next().map(|v| v.to_string())
                } else {
                    s.split_whitespace().next().map(|v| v.trim_matches(|c| c == '"' || c == '\'').to_string())
                }
            })
            .unwrap_or_default();

        if !name.is_empty()
            && !matches!(name.as_str(), "TOOL_NAME" | "TOOL" | "tool_name")
            && args_raw != "{\"arg\": \"value\"}"
            && args_raw != "{\"arg\":\"val\"}"
        {
            let clean_args = normalize_tool_json(args_raw);
            calls.push(json!({
                "id": format!("cli_call_{}", idx),
                "type": "function",
                "function": {
                    "name": name,
                    "arguments": clean_args
                }
            }));
            idx += 1;
        }
        remaining = next_rem;
    }

    if !calls.is_empty() {
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": calls
        })
    } else {
        json!({
            "role": "assistant",
            "content": strip_leaked_tool_tags(cleaned_trim)
        })
    }
}

fn call_http_api(
    ctx: &Ctx,
    cfg: &Config,
    client: &reqwest::blocking::Client,
    schemas: &[Value],
    messages: &[Value],
    cancel: Option<&AtomicBool>,
) -> Result<Value> {
    let url = format!("{}/chat/completions", cfg.resolved_base_url());
    let mut req = client
        .post(&url)
        .header("Content-Type", "application/json")
        .json(&json!({
            "model": cfg.resolved_model(),
            "messages": messages,
            "tools": schemas,
            "tool_choice": "auto",
            "temperature": 0.6,
            "stream": true,
        }));
    if !cfg.api_key.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", cfg.api_key));
    }
    let resp = req.send()?;

    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();

    if status >= 400 {
        let text = resp.text()?;
        if status == 401 || status == 403 {
            return Err(anyhow::anyhow!(
                "API key rejected ({}). Run `alfred setup` or switch brains with `/brain`. Provider said: {}",
                status,
                truncate(&text, 200)
            ));
        }
        if status == 404 {
            return Err(anyhow::anyhow!(
                "Endpoint or model not found (404): model='{}' at {}.",
                cfg.resolved_model(),
                cfg.resolved_base_url()
            ));
        }
        if status == 429 {
            return Err(anyhow::anyhow!(
                "Rate limited (429) — the provider needs a moment."
            ));
        }
        if text.to_lowercase().contains("deactivated") {
            return Err(anyhow::anyhow!(
                "Baseten says the model is deactivated. Activate it in app.baseten.co or switch brains with `/brain`."
            ));
        }
        return Err(anyhow::anyhow!("Provider error {}: {}", status, truncate(&text, 400)));
    }

    if content_type.contains("text/event-stream") {
        let reader = BufReader::new(resp);
        let mut content_acc = String::new();
        let mut reasoning_acc = String::new();
        let mut tool_calls_map: std::collections::BTreeMap<usize, (String, String, String)> =
            std::collections::BTreeMap::new();

        for line_res in reader.lines() {
            if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                return Err(anyhow::anyhow!("Turn cancelled by user."));
            }
            let line = match line_res {
                Ok(l) => l,
                Err(_) => break,
            };
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(':') {
                continue;
            }
            let Some(data) = trimmed.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data == "[DONE]" {
                break;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            let delta = &chunk["choices"][0]["delta"];
            if delta.is_null() {
                continue;
            }
            if let Some(tok) = delta["content"].as_str() {
                if !tok.is_empty() {
                    content_acc.push_str(tok);
                    ctx.sink.emit(Event::Token(tok.to_string()));
                }
            }
            if let Some(rc) = delta["reasoning_content"]
                .as_str()
                .or_else(|| delta["reasoning"].as_str())
            {
                reasoning_acc.push_str(rc);
            }
            if let Some(tcs) = delta["tool_calls"].as_array() {
                for tc in tcs {
                    let idx = tc["index"].as_u64().unwrap_or(0) as usize;
                    let entry = tool_calls_map
                        .entry(idx)
                        .or_insert_with(|| (format!("call_{}", idx), String::new(), String::new()));
                    if let Some(id) = tc["id"].as_str() {
                        if !id.is_empty() {
                            entry.0 = id.to_string();
                        }
                    }
                    if let Some(n) = tc["function"]["name"].as_str() {
                        entry.1.push_str(n);
                    }
                    if let Some(a) = tc["function"]["arguments"].as_str() {
                        entry.2.push_str(a);
                    }
                }
            }
        }

        let mut msg = serde_json::Map::new();
        msg.insert("role".into(), json!("assistant"));
        if !content_acc.is_empty() {
            msg.insert("content".into(), json!(content_acc));
        } else {
            msg.insert("content".into(), Value::Null);
        }
        if !reasoning_acc.is_empty() {
            msg.insert("reasoning_content".into(), json!(reasoning_acc));
        }
        if !tool_calls_map.is_empty() {
            let calls: Vec<Value> = tool_calls_map
                .into_values()
                .map(|(id, name, args)| {
                    json!({
                        "id": id,
                        "type": "function",
                        "function": {
                            "name": name,
                            "arguments": args
                        }
                    })
                })
                .collect();
            msg.insert("tool_calls".into(), Value::Array(calls));
        }
        return Ok(Value::Object(msg));
    }

    let text = resp.text()?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| anyhow::anyhow!("Provider returned non-JSON response: {}", e))?;
    v["choices"][0]["message"]
        .as_object()
        .map(|_| v["choices"][0]["message"].clone())
        .ok_or_else(|| anyhow::anyhow!("Unexpected provider response shape: {}", truncate(&text, 400)))
}

pub fn new_brain(cfg: &Config, schemas: Vec<Value>) -> Brain {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(240))
        .build()
        .expect("http client");
    // Pre-spawn the warm `agy` stream-json process in the background so it is
    // already initialized by the time the user sends their first prompt.
    let cli_session = Arc::new(Mutex::new(PersistentCliSession::spawn(cfg)));
    Brain {
        cfg: cfg.clone(),
        client,
        system_prompt: build_system_prompt(cfg),
        schemas,
        cli_session,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_alfred_tool_tags() {
        let raw = r#"Let me check your files.
<alfred_tool name="list_directory">{"path": "."}</alfred_tool>
"#;
        let msg = parse_cli_brain_output(raw);
        let calls = msg["tool_calls"].as_array().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["function"]["name"], "list_directory");
        assert_eq!(calls[0]["function"]["arguments"], r#"{"path": "."}"#);
    }

    #[test]
    fn plain_reply_has_no_tool_calls() {
        let msg = parse_cli_brain_output("Good evening, sir. All tests pass.");
        assert!(msg.get("tool_calls").is_none());
        assert_eq!(msg["content"], "Good evening, sir. All tests pass.");
    }

    #[test]
    fn parses_relaxed_opencode_tool_tags_and_strips_banner() {
        let raw = "> build · iceman-free\n<alfred_tool name=gmail_list>{query: ALL, max: 1}</alfred_tool>";
        let msg = parse_cli_brain_output(raw);
        let calls = msg["tool_calls"].as_array().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["function"]["name"], "gmail_list");
        let parsed_args: Value = serde_json::from_str(calls[0]["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(parsed_args["query"], "ALL");
        assert_eq!(parsed_args["max"], 1);
    }

    #[test]
    fn parses_deepseek_dsml_terminated_tool_tags() {
        let raw = r#"<alfred_tool name="run_command">{"command": "python -c \"print(1)\"", "timeout": 60}</ | DSML | parameter>
</ | DSML | invoke>
</ | DSML | calls>"#;
        let msg = parse_cli_brain_output(raw);
        let calls = msg["tool_calls"].as_array().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["function"]["name"], "run_command");
        let parsed_args: Value = serde_json::from_str(calls[0]["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(parsed_args["timeout"], 60);
    }
}
