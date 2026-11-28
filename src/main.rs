//! ALFRED — your personal AI butler, living on this machine. (Rust edition)
//!
//! Usage:
//!   alfred                interactive session
//!   alfred "do this"      one-shot request
//!   alfred setup          (re)configure provider / key / model
//!   alfred --new          fresh session (forget last context)
//!   alfred --version

mod autonomy;
mod brain;
mod chat_backend;
mod config;
mod core;
mod mcp_server;
mod memory;
mod telegram;
mod tools;
mod tts_edge;
mod tui;
mod ui;
mod workspaces;

use config::Config;
use memory::Memory;
use rustyline::error::ReadlineError;
use rustyline::history::DefaultHistory;
use std::io::IsTerminal;
use std::sync::{Arc, Mutex};

const HELP_TEXT: &str = r#"
  /help     show this list          /new    fresh session (drop context)
  /memory   show stored facts       /exit   (or Ctrl+C) leave
  /voice    toggle spoken replies   /say    push-to-talk (speak to Alfred)

  Everything else you type is a request to Alfred. He can run commands,
  read/write files, use git, scaffold projects, build .pptx decks, search
  the web, open apps, screenshot, clipboard, notify, check Gmail, drive
  other CLI coding agents, speak and listen, and remember facts about you.
"#;

/// Speak a reply in the background so the REPL never blocks on audio.
fn maybe_speak(cfg: &Config, reply: &str) {
    if cfg.voice.speak_replies {
        let text = reply.to_string();
        let vc = cfg.voice.clone();
        std::thread::spawn(move || {
            if let Err(e) = tools::voice::speak_text(&text, &vc) {
                ui::warn(&format!("speech failed: {}", e));
            }
        });
    }
}

fn voice_command(cfg: &mut Config, rest: &str) {
    let arg = rest.trim().to_string();
    let mut parts = arg.split_whitespace();
    match parts.next().unwrap_or("") {
        "" => {
            cfg.voice.speak_replies = !cfg.voice.speak_replies;
        }
        "on" => cfg.voice.speak_replies = true,
        "off" => cfg.voice.speak_replies = false,
        "list" => {
            let active = if cfg.voice.voice_name.trim().is_empty() {
                tts_edge::DEFAULT_VOICE
            } else {
                cfg.voice.voice_name.as_str()
            };
            ui::info("  Neural voices (Edge, recommended):");
            for v in tts_edge::CURATED_VOICES {
                let marker = if v.id == active { "  (current)" } else { "" };
                ui::info(&format!(
                    "    • {:<38} {:<10} {}{}",
                    v.id, v.accent, v.description, marker
                ));
            }
            ui::info("  Local SAPI voices (offline fallback):");
            match tools::voice::installed_voices() {
                Ok(voices) => {
                    for v in voices {
                        ui::info(&format!("    • {}", v));
                    }
                }
                Err(e) => ui::warn(&format!("Could not list SAPI voices: {}", e)),
            }
            ui::info("  Set with /voice name en-GB-RyanNeural, or /voice rate <n>.");
        }
        "name" => {
            let name = arg.trim_start_matches("name").trim().to_string();
            if name.is_empty() {
                ui::warn("Usage: /voice name <voice id>  (see /voice list)");
                return;
            }
            if !name.starts_with("en-") && !tts_edge::is_known_voice(&name) && name != "sapi" {
                ui::warn("That does not look like a neural voice id. Falling back to SAPI for this name.");
            }
            cfg.voice.voice_name = name;
        }
        "rate" => match parts.next().unwrap_or("").parse::<i32>() {
            Ok(r) => cfg.voice.voice_rate = r.clamp(-10, 10),
            Err(_) => {
                ui::warn("Usage: /voice rate <-10..10>");
                return;
            }
        },
        _ => {
            ui::warn("Usage: /voice [on|off|list|name <n>|rate <n>]");
            return;
        }
    }
    if let Err(e) = cfg.save() {
        ui::warn(&format!("Could not save voice settings: {}", e));
        return;
    }
    ui::ok(&format!(
        "Voice: speak_replies={} · voice={} · rate={}",
        cfg.voice.speak_replies,
        if cfg.voice.voice_name.is_empty() { "(default)" } else { &cfg.voice.voice_name },
        cfg.voice.voice_rate
    ));
}

fn handle_slash(cmd: &str, memory: &Arc<Mutex<Memory>>) -> anyhow::Result<bool> {
    let (name, rest) = cmd.split_once(' ').unwrap_or((cmd, ""));
    match name {
        "/exit" | "/quit" | "/q" => {
            println!("\n  Alfred: Very good, shutting down. Good night.");
            std::process::exit(0);
        }
        "/help" => ui::info(HELP_TEXT),
        "/new" => {
            return Ok(true);
        }
        "/memory" => {
            let mem = memory.lock().map_err(|_| anyhow::anyhow!("memory poisoned"))?;
            let facts = mem.recall("", 30);
            if facts.is_empty() {
                ui::info("  (no facts stored yet)");
            }
            for f in facts {
                ui::info(&format!("  • [{}] {}: {}", f.category, f.key, f.value));
            }
            let _ = rest;
        }
        _ => ui::warn(&format!("Unknown command {}. Try /help", name)),
    }
    Ok(false)
}

fn repl(mut cfg: Config, fresh: bool) -> anyhow::Result<()> {
    let memory = Arc::new(Mutex::new(Memory::load()));
    let ctx = tools::Ctx {
        cfg: cfg.clone(),
        memory: memory.clone(),
        jobs: tools::Jobs::new(),
        sink: std::sync::Arc::new(core::ConsoleSink),
    };
    let registry = tools::all_tools();
    let schemas = tools::schemas(&registry);
    let brain = brain::new_brain(&cfg, schemas);

    let mut history: Vec<serde_json::Value> = if fresh {
        vec![]
    } else {
        memory.lock().unwrap().load_last_session()
    };
    if !history.is_empty() {
        ui::info("  [resumed context from your last session — /new to start clean]");
    }

    let mut rl = rustyline::Editor::<(), DefaultHistory>::new()?;
    loop {
        // surface completed delegate jobs the moment the user comes back
        for report in ctx.jobs.drain_reports() {
            ui::info(&format!("  📬 {}", report));
        }
        let readline = rl.readline(&ui::user_prompt());
        let line = match readline {
            Ok(l) => l,
            Err(ReadlineError::Interrupted) | Err(ReadlineError::Eof) => {
                println!("\n  Alfred: Very good, shutting down. Good night.");
                break;
            }
            Err(e) => {
                ui::warn(&format!("input error: {}", e));
                continue;
            }
        };
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('/') {
            let _ = rl.add_history_entry(&line);
            let (name, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
            if name == "/voice" {
                voice_command(&mut cfg, rest);
                continue;
            }
            if name == "/say" {
                ui::info("  Listening... speak now (up to 8 seconds)");
                match tools::voice::listen(&ctx, &serde_json::json!({"max_seconds": 8})) {
                    Ok(v) => {
                        let heard = v["heard"].as_str().unwrap_or("").trim().to_string();
                        if heard.is_empty() {
                            ui::warn("Nothing heard — try again or just type instead.");
                            continue;
                        }
                                    ui::ok(&format!("You said: {}", heard));
                        ui::info("  Alfred is on it...");
                        match brain::respond(&ctx, &brain, &registry, &mut history, &heard) {
                            Ok(reply) => {
                                ui::alfred_says(&reply);
                                memory.lock().unwrap().save_session(&history);
                                maybe_speak(&cfg, &reply);
                            }
                            Err(e) => ui::warn(&e.to_string()),
                        }
                    }
                    Err(e) => ui::warn(&e),
                }
                continue;
            }
            match handle_slash(&line, &memory) {
                Ok(true) => {
                    history.clear();
                    ui::ok("Fresh session. Alfred has amnesia (the useful kind).");
                }
                Ok(false) => {}
                Err(e) => ui::warn(&e.to_string()),
            }
            continue;
        }
        let _ = rl.add_history_entry(&line);
        ui::info("  Alfred is on it...");
        match brain::respond(&ctx, &brain, &registry, &mut history, &line) {
            Ok(reply) => {
                ui::alfred_says(&reply);
                memory.lock().unwrap().save_session(&history);
                maybe_speak(&cfg, &reply);
                for report in ctx.jobs.drain_reports() {
                    ui::info(&format!("  📬 {}", report));
                }
            }
            Err(e) => ui::warn(&e.to_string()),
        }
    }
    Ok(())
}

fn oneshot(cfg: Config, prompt: &str, fresh: bool) -> anyhow::Result<()> {
    let memory = Arc::new(Mutex::new(Memory::load()));
    let ctx = tools::Ctx {
        cfg: cfg.clone(),
        memory: memory.clone(),
        jobs: tools::Jobs::new(),
        sink: std::sync::Arc::new(core::ConsoleSink),
    };
    let registry = tools::all_tools();
    let schemas = tools::schemas(&registry);
    let brain = brain::new_brain(&cfg, schemas);
    let mut history: Vec<serde_json::Value> = if fresh {
        vec![]
    } else {
        memory.lock().unwrap().load_last_session()
    };
    ui::info("  Alfred is on it...");
    match brain::respond(&ctx, &brain, &registry, &mut history, prompt) {
        Ok(reply) => {
            ui::alfred_says(&reply);
            memory.lock().unwrap().save_session(&history);
        }
        Err(e) => {
            ui::warn(&e.to_string());
            std::process::exit(1);
        }
    }
    Ok(())
}

fn setup_wizard(mut cfg: Config) -> anyhow::Result<Config> {
    ui::info("Setting up your butler. Re-run any time with `alfred setup`.\n");
    ui::info("Which cloud brain should power ALFRED?\n");
    let providers = config::providers();
    for (i, (key, p)) in providers.iter().enumerate() {
        ui::info(&format!("  {}. {}  [default model: {}] ({})", i + 1, p.label, p.model, key));
    }
    ui::info("\nChoice [1]: ");
    let mut raw = String::new();
    let _ = std::io::stdin().read_line(&mut raw);
    let raw = raw.trim();
    let idx: usize = if raw.is_empty() { 0 } else { raw.parse::<usize>().unwrap_or(1).saturating_sub(1) };
    let (key, preset) = providers
        .get(idx)
        .cloned()
        .unwrap_or_else(|| providers[0].clone());

    cfg.provider = key.to_string();
    cfg.base_url = preset.base_url.to_string();
    cfg.model = preset.model.to_string();

    if !preset.key_env.is_empty() {
        ui::info(&format!(
            "\nPaste your API key for {} (stored locally in ~/.alfred/config.toml): ",
            preset.label
        ));
        let mut key_input = String::new();
        let _ = std::io::stdin().read_line(&mut key_input);
        cfg.api_key = key_input.trim().to_string();
    } else {
        cfg.api_key.clear();
    }

    let prov_models: Vec<config::ModelOption> = config::models_for_provider(&cfg.provider)
        .into_iter()
        .filter(|m| m.provider == cfg.provider)
        .collect();
    if !prov_models.is_empty() {
        ui::info(&format!("\nAvailable models for {}:", cfg.provider));
        for (i, m) in prov_models.iter().enumerate() {
            ui::info(&format!("  {:<2}. {:<26} — {}", i + 1, m.id, m.label));
        }
        ui::info(&format!("\nSelect model number or type custom model ID [1 = {}]: ", cfg.model));
        let mut model_input = String::new();
        let _ = std::io::stdin().read_line(&mut model_input);
        let model_input = model_input.trim();
        if !model_input.is_empty() {
            if let Ok(num) = model_input.parse::<usize>() {
                if let Some(chosen) = prov_models.get(num.saturating_sub(1)) {
                    cfg.model = chosen.id.to_string();
                }
            } else {
                cfg.model = model_input.to_string();
            }
        }
    } else {
        ui::info(&format!("\nModel to use [{}] (Enter to keep): ", cfg.model));
        let mut model_input = String::new();
        let _ = std::io::stdin().read_line(&mut model_input);
        let model_input = model_input.trim().to_string();
        if !model_input.is_empty() {
            cfg.model = model_input;
        }
    }

    ui::info("\nWhat should Alfred call you? (Enter to skip): ");
    let mut name_input = String::new();
    let _ = std::io::stdin().read_line(&mut name_input);
    cfg.user_name = name_input.trim().to_string();

    ui::info("\nTesting the connection...");
    match config::check_connection(&cfg) {
        Ok(detail) => ui::ok(&detail),
        Err(e) => {
            ui::warn(&e.to_string());
            ui::info("Saved anyway — fix the key/model later and test with `alfred setup`.");
        }
    }
    cfg.save()?;
    ui::ok(&format!("Configuration saved to {}", config::config_path().display()));
    Ok(cfg)
}

fn selftest() -> anyhow::Result<()> {
    let memory = Arc::new(Mutex::new(Memory::load()));
    let cfg = Config::load().unwrap_or_else(|_| Config::default_with_provider());
    let ctx = tools::Ctx { cfg, memory, jobs: tools::Jobs::new(), sink: std::sync::Arc::new(core::ConsoleSink) };
    let registry = tools::all_tools();

    let tmp = std::env::temp_dir().join("alfred-selftest");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    std::env::set_current_dir(&tmp)?;
    std::fs::write("sample.txt", "hello world\nalfred was here\n")?;

    let mut passed = 0usize;
    let mut failed: Vec<String> = vec![];
    let mut check = |name: &str, ok: bool, detail: &str| {
        if ok {
            passed += 1;
            println!("  ✓ {}", name);
        } else {
            failed.push(name.to_string());
            println!("  ✗ {} — {}", name, detail);
        }
    };
    let run = |tool: &str, args: serde_json::Value| -> serde_json::Value {
        let raw = serde_json::to_string(&args).unwrap();
        serde_json::from_str(&tools::execute(&ctx, &registry, tool, &raw)).unwrap_or(serde_json::Value::Null)
    };

    check("registry built", registry.len() == 42, &format!("{} tools", registry.len()));

    let r = run("run_command", serde_json::json!({"command": "echo butler-online"}));
    check("run_command echoes", r["exit_code"].as_i64() == Some(0) && r["stdout"].as_str().unwrap_or("").contains("butler-online"), "");

    let r = run("write_file", serde_json::json!({"path": "notes/todo.md", "content": "# Buy milk\n- call the bank\n"}));
    check("write_file nested path", r["saved"].as_str().is_some(), "");

    let r = run("read_file", serde_json::json!({"path": "notes/todo.md"}));
    check("read_file", r["content"].as_str().unwrap_or("").contains("Buy milk"), "");

    let r = run("list_directory", serde_json::json!({"path": "."}));
    check("list_directory", r["entries"].as_array().map(|a| !a.is_empty()).unwrap_or(false), "");

    let r = run("search_files", serde_json::json!({"path": ".", "pattern": "**/*.md", "content_search": "bank"}));
    check("search_files grep", r["count"].as_i64().unwrap_or(0) >= 1, "");

    let _ = run("git", serde_json::json!({"operation": "init"}));
    let _ = run("git", serde_json::json!({"operation": "add", "args": "-A"}));
    let r = run("git", serde_json::json!({"operation": "commit", "args": "selftest commit"}));
    check("git commit", r["exit_code"].as_i64() == Some(0), &r["error_output"].as_str().unwrap_or("").chars().take(80).collect::<String>());

    let _r = run("create_project", serde_json::json!({"name": "demo-app", "template": "python", "git_init": false}));
    check("create_project", std::path::Path::new("demo-app/main.py").exists(), "");

    let r = run("make_presentation", serde_json::json!({
        "file_path": "decks/alfred-demo.pptx",
        "title": "ALFRED Rust Demo",
        "subtitle": "Forged in iron, dressed in a bow tie",
        "slides": [
            {"title": "What is ALFRED?", "bullets": ["A personal AI butler", "Written in Rust", "Acts, not chats"]},
            {"title": "Skills", "bullets": ["Shell & files", "Git & projects", "Decks, web, Gmail"]}
        ]
    }));
    check("make_presentation", std::path::Path::new("decks/alfred-demo.pptx").exists(), &r.to_string().chars().take(120).collect::<String>());

    let r = run("make_spreadsheet", serde_json::json!({
        "file_path": "sheets/q4-budget.xlsx",
        "sheet_name": "Q4 Budget",
        "headers": ["Item", "Q3", "Q4"],
        "rows": [["Compute", 1200, 1450], ["Storage", 300, 350], ["Total", "=SUM(B2:B3)", "=SUM(C2:C3)"]]
    }));
    check("make_spreadsheet (.xlsx)", std::path::Path::new("sheets/q4-budget.xlsx").exists(), &r.to_string().chars().take(120).collect::<String>());

    let r = run("make_report", serde_json::json!({
        "file_path": "reports/status.html",
        "title": "System Audit",
        "metrics": [{"label": "Tools", "value": "42"}],
        "sections": [{"heading": "Overview", "body": "All subsystems green.", "bullets": ["TUI online", "Herder online"]}]
    }));
    check("make_report (.html)", std::path::Path::new("reports/status.html").exists(), &r.to_string().chars().take(120).collect::<String>());

    let r = run("teach_topic", serde_json::json!({
        "topic": "Rust Ownership",
        "mental_model": "Each value has a single owner.",
        "steps": ["Move semantics", "Borrowing (&T and &mut T)"],
        "save_path": "notes/ownership-lesson.md"
    }));
    check("teach_topic", std::path::Path::new("notes/ownership-lesson.md").exists(), &r.to_string().chars().take(120).collect::<String>());

    let r = run("manage_workspaces", serde_json::json!({"action": "list"}));
    check("manage_workspaces", r["workspaces"].is_array(), "");

    let r = run("manage_missions", serde_json::json!({"action": "list"}));
    check("manage_missions", r["missions"].is_array(), "");

    let r = run("manage_schedules", serde_json::json!({"action": "list"}));
    check("manage_schedules", r["schedules"].is_array(), "");

    let r = run("system_info", serde_json::json!({}));
    check("system_info", r["os"].is_string(), "");

    let _ = run("remember_fact", serde_json::json!({"key": "selftest-key", "value": "rust rocks", "category": "tests"}));
    let r = run("recall_facts", serde_json::json!({"query": "selftest"}));
    check("memory remember/recall", r["count"].as_i64().unwrap_or(0) >= 1, "");
    let r = run("forget_fact", serde_json::json!({"key": "selftest-key"}));
    check("memory forget", r["found"].as_bool() == Some(true), "");

    let r = run("run_command", serde_json::json!({"command": "Remove-Item ./x -Recurse -Force"}));
    check("dangerous guard", r["refused"].as_bool() == Some(true), "");

    // network-tolerant: online → results, offline/blocked → error/note JSON. NEVER a panic.
    let r = run("web_search", serde_json::json!({"query": "rust programming language", "max_results": 3}));
    let is_valid_shape = r.get("results").is_some() || r.get("note").is_some() || r.get("error").is_some();
    check("web_search (no panic, valid JSON)", is_valid_shape, &r.to_string().chars().take(80).collect::<String>());

    match tools::voice::installed_voices() {
        Ok(voices) => check("sapi voices available", !voices.is_empty(), &format!("{} voice(s)", voices.len())),
        Err(e) => check("sapi voices available", false, &e),
    }

    let r = run("list_windows", serde_json::json!({}));
    check("list_windows (GUI available)", r["windows"].is_array(), "");

    let r = run("check_jobs", serde_json::json!({}));
    check("check_jobs", r["jobs"].is_array(), "");

    let r = run("delegate_task", serde_json::json!({"prompt": "echo test", "agent": "definitely-not-installed"}));
    check("delegate_task unknown-agent error shape", r["error"].is_string(), "");

    println!("\n  {}/{} passed {}", passed, passed + failed.len(), if failed.is_empty() { "— all tools operational.".to_string() } else { format!("— FAILED: {:?}", failed) });
    if failed.is_empty() {
        Ok(())
    } else {
        Err(anyhow::anyhow!("selftest failures"))
    }
}

const AGENT_USAGE: &str = r#"ALFRED agent panes (herdr-style persistent PTY agents)

  alfred agent list [--json] [--port N]
  alfred agent start <kind> [--name NAME] [--cwd PATH] [--prompt TEXT]
                            [--arg ARG] [--cols N] [--rows N]
  alfred agent get <pane>
  alfred agent read <pane> [--lines N] [--json]
  alfred agent prompt <pane> <text...>
  alfred agent keys <pane> <key...>          (enter, esc, ctrl+c, up, ...)
  alfred agent wait <pane> [--until idle,done,blocked] [--timeout SECS]
  alfred agent seen <pane>
  alfred agent rename <pane> <name>
  alfred agent stop <pane>
  alfred agent resume <pane>

Kinds: shell, claude, codex, opencode, agy, copilot, gemini, cursor-agent,
       grok, qwen, aider. The GUI must be running: alfred gui --open"#;

fn agent_http(port: u16, method: &str, path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    let url = format!("http://127.0.0.1:{}{}", port, path);
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(700))
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))?;
    let request = if method == "GET" {
        client.get(&url)
    } else {
        client.post(&url).json(&body.unwrap_or_else(|| serde_json::json!({})))
    };
    let response = request.send().map_err(|e| {
        format!(
            "Cannot reach the ALFRED GUI at 127.0.0.1:{} (start it with `alfred gui --open`): {}",
            port, e
        )
    })?;
    let status = response.status();
    let value: serde_json::Value = response.json().unwrap_or_else(|_| serde_json::json!({}));
    if !status.is_success() {
        let message = value
            .pointer("/error/message")
            .or_else(|| value.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("request failed");
        return Err(format!("{} (HTTP {})", message, status.as_u16()));
    }
    Ok(value)
}

fn agent_cli(argv: &[String]) -> Result<(), String> {
    let mut port: u16 = std::env::var("ALFRED_GUI_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(4173);
    let mut json_out = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--port" | "-p" => {
                let raw = argv.get(i + 1).ok_or("--port needs a value")?;
                port = raw.parse().map_err(|_| format!("invalid port '{}'", raw))?;
                i += 2;
                continue;
            }
            "--json" => json_out = true,
            other => positional.push(other.to_string()),
        }
        i += 1;
    }

    if positional.is_empty() {
        return Err(AGENT_USAGE.to_string());
    }
    let command = positional[0].as_str();
    let rest = &positional[1..];
    let base = "/api/agents";

    match command {
        "list" | "ls" => {
            let value = agent_http(port, "GET", base, None)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
                return Ok(());
            }
            let agents = value["agents"].as_array().cloned().unwrap_or_default();
            if agents.is_empty() {
                println!("No agent panes. Start one with: alfred agent start codex --name backend");
            } else {
                println!("{:<10} {:<9} {:<10} {:<18} {}", "PANE", "STATE", "KIND", "NAME", "LAST LINE");
                for agent in agents {
                    let text = |key: &str| agent.get(key).and_then(|v| v.as_str()).unwrap_or("");
                    let last = text("last_line").chars().take(56).collect::<String>();
                    println!(
                        "{:<10} {:<9} {:<10} {:<18} {}",
                        text("id"),
                        text("status"),
                        text("kind"),
                        text("name"),
                        last
                    );
                }
            }
            if let Some(headline) = value.pointer("/rollup/headline").and_then(|v| v.as_str()) {
                println!("\n{}", headline);
            }
            Ok(())
        }
        "start" | "spawn" => {
            let mut kind: Option<String> = None;
            let mut name: Option<String> = None;
            let mut cwd: Option<String> = None;
            let mut prompt: Option<String> = None;
            let mut extra_args: Vec<String> = Vec::new();
            let mut cols: Option<u16> = None;
            let mut rows: Option<u16> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--name" | "-n" => {
                        name = Some(rest.get(i + 1).ok_or("--name needs a value")?.clone());
                        i += 2;
                    }
                    "--cwd" | "-C" => {
                        cwd = Some(rest.get(i + 1).ok_or("--cwd needs a value")?.clone());
                        i += 2;
                    }
                    "--prompt" => {
                        prompt = Some(rest.get(i + 1).ok_or("--prompt needs a value")?.clone());
                        i += 2;
                    }
                    "--arg" => {
                        extra_args.push(rest.get(i + 1).ok_or("--arg needs a value")?.clone());
                        i += 2;
                    }
                    "--cols" => {
                        cols = Some(rest.get(i + 1).ok_or("--cols needs a value")?.parse().map_err(|_| "invalid --cols")?);
                        i += 2;
                    }
                    "--rows" => {
                        rows = Some(rest.get(i + 1).ok_or("--rows needs a value")?.parse().map_err(|_| "invalid --rows")?);
                        i += 2;
                    }
                    other if kind.is_none() => {
                        kind = Some(other.to_string());
                        i += 1;
                    }
                    other => {
                        extra_args.push(other.to_string());
                        i += 1;
                    }
                }
            }
            let kind = kind.ok_or("agent kind is required, e.g. `alfred agent start codex`")?;
            let body = serde_json::json!({
                "kind": kind,
                "name": name,
                "cwd": cwd,
                "args": extra_args,
                "cols": cols,
                "rows": rows,
                "prompt": prompt,
            });
            let value = agent_http(port, "POST", base, Some(body))?;
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            Ok(())
        }
        "get" | "show" => {
            let id = rest.first().ok_or("agent pane id is required")?;
            let value = agent_http(port, "GET", &format!("{}/{}", base, id), None)?;
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            Ok(())
        }
        "read" | "screen" => {
            let mut id: Option<String> = None;
            let mut lines: Option<usize> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--lines" | "-l" => {
                        lines = Some(rest.get(i + 1).ok_or("--lines needs a value")?.parse().map_err(|_| "invalid --lines")?);
                        i += 2;
                    }
                    other if id.is_none() => {
                        id = Some(other.to_string());
                        i += 1;
                    }
                    _ => i += 1,
                }
            }
            let id = id.ok_or("agent pane id is required")?;
            let path = match lines {
                Some(n) => format!("{}/{}/read?lines={}", base, id, n),
                None => format!("{}/{}/read", base, id),
            };
            let value = agent_http(port, "GET", &path, None)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            } else {
                println!("{}", value.get("text").and_then(|v| v.as_str()).unwrap_or(""));
            }
            Ok(())
        }
        "prompt" | "send" => {
            let id = rest.first().ok_or("agent pane id is required")?;
            let text = rest[1..].join(" ");
            if text.trim().is_empty() {
                return Err("prompt text is required".into());
            }
            let value = agent_http(
                port,
                "POST",
                &format!("{}/{}/prompt", base, id),
                Some(serde_json::json!({ "prompt": text })),
            )?;
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            Ok(())
        }
        "keys" | "key" => {
            let id = rest.first().ok_or("agent pane id is required")?;
            if rest.len() < 2 {
                return Err("at least one key is required (enter, esc, ctrl+c, up, ...)".into());
            }
            let value = agent_http(
                port,
                "POST",
                &format!("{}/{}/keys", base, id),
                Some(serde_json::json!({ "keys": rest[1..] })),
            )?;
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            Ok(())
        }
        "wait" => {
            let mut id: Option<String> = None;
            let mut until = String::new();
            let mut timeout_ms: u64 = 60_000;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--until" => {
                        until = rest.get(i + 1).ok_or("--until needs a value")?.clone();
                        i += 2;
                    }
                    "--timeout" => {
                        let raw = rest.get(i + 1).ok_or("--timeout needs a value")?;
                        let secs: u64 = raw.parse().map_err(|_| "invalid --timeout")?;
                        timeout_ms = secs.saturating_mul(1000);
                        i += 2;
                    }
                    other if id.is_none() => {
                        id = Some(other.to_string());
                        i += 1;
                    }
                    _ => i += 1,
                }
            }
            let id = id.ok_or("agent pane id is required")?;
            let states: Vec<String> = if until.trim().is_empty() {
                Vec::new()
            } else {
                until.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
            };
            let value = agent_http(
                port,
                "POST",
                &format!("{}/{}/wait", base, id),
                Some(serde_json::json!({ "until": states, "timeout_ms": timeout_ms })),
            )?;
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            Ok(())
        }
        "seen" | "ack" => {
            let id = rest.first().ok_or("agent pane id is required")?;
            let value = agent_http(port, "POST", &format!("{}/{}/seen", base, id), None)?;
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            Ok(())
        }
        "rename" => {
            let id = rest.first().ok_or("agent pane id is required")?;
            let name = rest.get(1).ok_or("new name is required")?;
            let value = agent_http(
                port,
                "POST",
                &format!("{}/{}/rename", base, id),
                Some(serde_json::json!({ "name": name })),
            )?;
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            Ok(())
        }
        "stop" | "kill" => {
            let id = rest.first().ok_or("agent pane id is required")?;
            let value = agent_http(port, "POST", &format!("{}/{}/stop", base, id), None)?;
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            Ok(())
        }
        "resume" | "restart" => {
            let id = rest.first().ok_or("agent pane id is required")?;
            let value = agent_http(port, "POST", &format!("{}/{}/resume", base, id), None)?;
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            Ok(())
        }
        "-h" | "--help" | "help" => {
            println!("{}", AGENT_USAGE);
            Ok(())
        }
        other => Err(format!("unknown agent command '{}'\n\n{}", other, AGENT_USAGE)),
    }
}

fn main() {
    ui::init_console();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|s| s.as_str()) == Some("agent") {
        if let Err(e) = agent_cli(&args[1..]) {
            ui::warn(&e);
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("ALFRED v2.0.0 (rust)");
        return;
    }
    if args.first().map(|s| s.as_str()) == Some("mcp") {
        if let Err(e) = mcp_server::run_stdio() {
            eprintln!("mcp error: {}", e);
            std::process::exit(1);
        }
        return;
    }
    if args.first().map(|s| s.as_str()) == Some("telegram") {
        let cfg = Config::load().unwrap_or_else(|_| Config::default_with_provider());
        let memory = Arc::new(Mutex::new(Memory::load()));
        let jobs = tools::Jobs::new();
        if let Err(e) = telegram::run_loop(cfg, memory, jobs, Some(Arc::new(core::ConsoleSink))) {
            ui::warn(&e.to_string());
            std::process::exit(1);
        }
        return;
    }
    if args.first().map(|s| s.as_str()) == Some("gui") {
        let mut port: u16 = 4173;
        for i in 1..args.len() {
            if (args[i] == "--port" || args[i] == "-p") && i + 1 < args.len() {
                if let Ok(p) = args[i + 1].parse::<u16>() {
                    port = p;
                }
            }
        }
        let open_window = if args.iter().any(|a| a == "--no-browser" || a == "--no-open") {
            false
        } else {
            args.iter().any(|a| a == "--open") || !args.iter().any(|a| a.starts_with("--no-"))
        };

        let gui_cfg = alfred_gui::GuiConfig {
            bind_host: "127.0.0.1".to_string(),
            bind_port: port,
            max_port: port + 10,
            open_window,
            auto_port_search: true,
        };

        let jobs = std::sync::Arc::new(alfred_gui::Jobs::new());
        let backend_jobs = tools::Jobs::new();
        {
            let gui_jobs = jobs.clone();
            backend_jobs.set_observer(std::sync::Arc::new(move |j, line| {
                let gj = alfred_gui::Job {
                    id: j.id.clone(),
                    agent: j.agent.clone(),
                    prompt: j.prompt.clone(),
                    title: j.title.clone(),
                    cwd: j.cwd.clone(),
                    status: j.status.clone(),
                    pid: j.pid,
                    exit_code: j.exit_code,
                    started: j.started.clone(),
                    finished: j.finished.clone(),
                    output_tail: j.output_tail.clone(),
                    reported: j.reported,
                };
                gui_jobs.ingest_external(gj, line);
            }));
            let bj_stdin = backend_jobs.clone();
            let bj_kill = backend_jobs.clone();
            jobs.set_forwarders(
                std::sync::Arc::new(move |id, text| bj_stdin.write_stdin(id, text)),
                std::sync::Arc::new(move |id| bj_kill.kill(id)),
            );
        }
        let memory_arc = std::sync::Arc::new(std::sync::Mutex::new(memory::Memory::load()));
        let cfg_val = config::Config::load().unwrap_or_default();
        let chat_backend = std::sync::Arc::new(chat_backend::AlfredChatBackend::new(
            cfg_val,
            memory_arc,
            backend_jobs,
        ));

        // Build the app index once per machine in the background so the first
        // "open chrome" resolves instantly instead of scanning the Start Menu.
        std::thread::spawn(|| {
            let _ = tools::apps::ensure_index();
        });

        ui::banner("Command Center");
        println!("  ALFRED // Universal GUI Command Center");
        println!("  Starting embedded server on port {}...", port);

        let handle = match alfred_gui::start_gui_server_with_chat(jobs, gui_cfg, chat_backend) {
            Ok(h) => {
                h.enable_nlip_persistence(config::alfred_home().join("nlip_state.json"));
                h
            }
            Err(e) => {
                eprintln!("Failed to start GUI server: {}", e);
                std::process::exit(1);
            }
        };

        println!("  • Web Dashboard : {}", handle.url());
        println!("  • WebSocket Hub : {}", handle.ws_url());
        if open_window {
            println!("  • Desktop Window: Launched");
        } else {
            println!("  • Headless Mode : Active (run with --open to launch browser)");
        }
        println!("  Press Ctrl+C or type 'exit' to shutdown.");

        if std::io::stdin().is_terminal() {
            let mut input = String::new();
            while std::io::stdin().read_line(&mut input).is_ok() {
                let trimmed = input.trim();
                if trimmed == "q" || trimmed == "exit" || trimmed == "quit" {
                    break;
                }
                input.clear();
            }
        } else {
            // Headless / non-terminal daemon mode: sleep until terminated by OS signal
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            }
        }

        println!("\n  Shutting down GUI server...");
        handle.shutdown();
        println!("  ALFRED GUI server stopped cleanly. Good day, sir.");
        return;
    }
    let setup_flag = args.iter().any(|a| a == "--setup" || a == "setup");
    let fresh = args.iter().any(|a| a == "--new");
    let selftest_flag = args.iter().any(|a| a == "--selftest");
    if selftest_flag {
        std::process::exit(match selftest() {
            Ok(_) => 0,
            Err(_) => 1,
        });
    }
    let prompt_words: Vec<&String> = args
        .iter()
        .filter(|a| !a.starts_with("--") && a.as_str() != "setup")
        .collect();

    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            ui::warn(&format!("Config problem: {}", e));
            Config::default_with_provider()
        }
    };

    if setup_flag {
        match setup_wizard(cfg.clone()) {
            Ok(_) => {}
            Err(e) => ui::warn(&format!("Setup failed: {}", e)),
        }
        return;
    }

    if !cfg.is_configured() {
        ui::warn("Alfred's brain is not connected yet (no provider/key configured).");
        if !prompt_words.is_empty() || !std::io::stdin().is_terminal() {
            ui::info("  Run the setup wizard first:  alfred setup");
            std::process::exit(1);
        }
        match setup_wizard(cfg.clone()) {
            Ok(_) => {}
            Err(e) => {
                ui::warn(&format!("Setup failed: {}", e));
                std::process::exit(1);
            }
        }
        return;
    }

    // Persist a key supplied via the environment so later runs need nothing.
    if !cfg.api_key.is_empty() {
        let raw = std::fs::read_to_string(config::config_path()).unwrap_or_default();
        if raw.is_empty() || raw.contains("api_key = \"\"") {
            let _ = cfg.save();
        }
    }

    let classic = args.iter().any(|a| a == "--classic");
    // Build the app index once per machine in the background so the first
    // "open <app>" resolves instantly instead of scanning the Start Menu.
    std::thread::spawn(|| {
        let _ = tools::apps::ensure_index();
    });
    if prompt_words.is_empty() && !classic && std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        if let Err(e) = tui::run(cfg, fresh) {
            ui::warn(&format!("TUI failed: {}", e));
            std::process::exit(1);
        }
        return;
    }

    ui::banner(&cfg.user_name);
    ui::status_bar(&cfg.provider, &cfg.resolved_model());

    if !prompt_words.is_empty() {
        let prompt = prompt_words
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if oneshot(cfg, &prompt, fresh).is_err() {
            std::process::exit(1);
        }
        return;
    }

    if let Err(e) = repl(cfg, fresh) {
        ui::warn(&format!("Alfred stumbled: {}", e));
        std::process::exit(1);
    }
}
