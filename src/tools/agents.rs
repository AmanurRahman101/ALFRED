//! Delegation — Alfred as manager: dispatch coding tasks to other installed CLI
//! harnesses (claude, codex, opencode, zcode, gemini, grok, muse, aider,
//! antigravity, agy), synchronously or in the background with live line streaming,
//! worktree isolation, and process-tree termination.

use crate::config::truncate;
use serde_json::json;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::Ctx;

/// name -> candidate headless invocation patterns (tried in order).
/// The prompt is appended after the pattern's flags.
const AGENTS: &[(&str, &[&[&str]])] = &[
    ("claude", &[&["-p"], &["--print"]]),
    ("codex", &[&["exec"], &["exec", "--full-auto"]]),
    ("opencode", &[&["run"]]),
    ("zcode", &[&["-p"], &["--print"]]),
    ("gemini", &[&["-p"]]),
    ("grok", &[&["-p"]]),
    ("muse", &[&["-p"]]),
    ("antigravity", &[&["-p"]]),
    ("agy", &[&["-p"]]),
    ("aider", &[&["--yes", "--message"]]),
];

/// Extra full-auto flags per agent when `auto=true` (delegate gets full permissions).
fn auto_flags(agent: &str) -> &'static [&'static str] {
    let clean = agent.strip_prefix("cli:").unwrap_or(agent);
    match clean {
        "claude" => &["--dangerously-skip-permissions"],
        "codex" => &["--full-auto"],
        "gemini" => &["--approval-mode", "yolo"],
        "agy" | "antigravity" => &["--dangerously-skip-permissions"],
        "opencode" => &["--auto"],
        _ => &[],
    }
}

pub fn installed_agents() -> Vec<String> {
    AGENTS
        .iter()
        .filter(|(name, _)| which::which(name).is_ok())
        .map(|(name, _)| name.to_string())
        .collect()
}

pub fn find_pattern(agent: &str) -> Option<&'static [&'static [&'static str]]> {
    let clean = agent.strip_prefix("cli:").unwrap_or(agent);
    AGENTS.iter().find(|(n, _)| *n == clean).map(|(_, p)| *p)
}

/// Build a Command for an agent binary. On Windows many CLIs (`opencode`, npm
/// globals) have `.cmd`/`.ps1` shims in `%APPDATA%\npm`. Critically, `cmd.exe /C`
/// truncates multiline arguments at the first `\n`! So we first unwrap npm `.cmd`
/// shims directly to their underlying native `.exe` (or `node.exe <script.js>`)
/// so `CreateProcessW` passes multiline prompts intact without `cmd.exe`.
pub fn agent_command(agent: &str) -> Command {
    let clean = agent.strip_prefix("cli:").unwrap_or(agent);
    let resolved = which::which(clean).ok();
    if let Some(path) = resolved {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        if matches!(ext.as_str(), "cmd" | "bat" | "ps1") {
            if let Some(dir) = path.parent() {
                // 1. Direct fast-path for known npm native binaries (e.g. @opencode/cli)
                if agent.eq_ignore_ascii_case("opencode") {
                    let native = dir
                        .join("node_modules")
                        .join("@opencode")
                        .join("cli")
                        .join("bin")
                        .join("opencode.exe");
                    if native.exists() {
                        return Command::new(native);
                    }
                }
                // 2. Parse `.cmd` shim for any `node_modules\...\.exe` or `.js` target
                let cmd_shim = dir.join(format!("{}.cmd", agent));
                let shim_to_read = if cmd_shim.exists() { &cmd_shim } else { &path };
                if let Ok(contents) = std::fs::read_to_string(shim_to_read) {
                    for token in contents.split('"') {
                        if let Some(idx) = token.find("node_modules") {
                            let rel = token[idx..].replace('/', "\\");
                            let candidate = dir.join(&rel);
                            if candidate.exists() {
                                let c_ext = candidate
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .unwrap_or("")
                                    .to_lowercase();
                                if c_ext == "exe" {
                                    return Command::new(candidate);
                                } else if matches!(c_ext.as_str(), "js" | "mjs" | "cjs") {
                                    if let Ok(node) = which::which("node") {
                                        let mut c = Command::new(node);
                                        c.arg(candidate);
                                        return c;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        match ext.as_str() {
            "cmd" | "bat" => {
                let mut c = Command::new("cmd");
                c.arg("/C").arg(path);
                return c;
            }
            "ps1" => {
                let mut c = Command::new("powershell");
                c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(path);
                return c;
            }
            _ => return Command::new(path),
        }
    }
    Command::new(agent)
}

fn spawn_agent(
    agent: &str,
    pattern: &[&str],
    prompt: &str,
    cwd: &str,
    auto: bool,
) -> Result<std::process::Child, String> {
    let mut cmd = agent_command(agent);
    cmd.args(pattern);
    if auto {
        cmd.args(auto_flags(agent));
    }
    cmd.arg(prompt);
    if !cwd.is_empty() {
        cmd.current_dir(cwd);
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.spawn().map_err(|e| format!("Failed to launch {}: {}", agent, e))
}

fn collect(child: &mut std::process::Child) -> (String, String, Option<i32>) {
    let mut out = String::new();
    let mut err = String::new();
    if let Some(mut so) = child.stdout.take() {
        let _ = so.read_to_string(&mut out);
    }
    if let Some(mut se) = child.stderr.take() {
        let _ = se.read_to_string(&mut err);
    }
    let code = child.try_wait().ok().flatten().and_then(|s| s.code());
    (out, err, code)
}

pub fn delegate_task(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let prompt = args["prompt"].as_str().unwrap_or("").trim().to_string();
    if prompt.is_empty() {
        return Err("prompt is required".into());
    }
    let raw_wanted = args["agent"].as_str().unwrap_or("").trim().to_lowercase();
    let wanted = raw_wanted.strip_prefix("cli:").unwrap_or(&raw_wanted).to_string();
    let cwd = args["cwd"].as_str().unwrap_or("").trim().to_string();
    let auto = args["auto"].as_bool().unwrap_or(ctx.cfg.autonomy.level == "L3");
    let isolate = args["isolate"].as_bool().unwrap_or(false);
    let wait_seconds = args["wait_seconds"].as_u64().unwrap_or(0).min(900);
    let max_seconds = args["max_seconds"].as_u64().unwrap_or(1800).clamp(30, 7200);

    let installed = installed_agents();
    let (agent, pattern): (String, &[&str]) = if wanted.is_empty() || wanted == "auto" {
        match installed.first() {
            Some(name) => (
                name.clone(),
                find_pattern(name).and_then(|ps| ps.first()).copied().unwrap_or(&["-p"]),
            ),
            None => {
                return Ok(json!({
                    "error": "No supported CLI agents found on PATH.",
                    "supported": AGENTS.iter().map(|a| a.0).collect::<Vec<_>>(),
                    "hint": "Install one (claude, codex, opencode, agy, gemini...) or use run_command."
                }));
            }
        }
    } else {
        let patterns = match find_pattern(&wanted) {
            Some(p) => p,
            None => {
                return Ok(json!({
                    "error": format!("Unknown agent '{}'.", wanted),
                    "supported": AGENTS.iter().map(|a| a.0).collect::<Vec<_>>(),
                    "installed": installed,
                }));
            }
        };
        if !installed.iter().any(|n| n == &wanted) {
            return Ok(json!({"error": format!("'{}' is not installed (not on PATH).", wanted), "installed": installed}));
        }
        (wanted.clone(), patterns.first().copied().unwrap_or(&["-p"]))
    };

    // Determine working directory (with optional git worktree isolation)
    let mut effective_cwd = if cwd.is_empty() {
        ctx.working_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    } else {
        ctx.resolve_path(&cwd)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| cwd.clone())
    };

    if isolate {
        let slug = format!(
            "{}-{}",
            agent,
            chrono::Local::now().format("%H%M%S")
        );
        if let Ok(wt) = crate::workspaces::create_worktree(&PathBuf::from(&effective_cwd), &slug) {
            effective_cwd = wt.display().to_string();
        }
    } else if !effective_cwd.is_empty() {
        crate::workspaces::register_workspace(&PathBuf::from(&effective_cwd));
    }

    // ---- synchronous path ----
    if wait_seconds > 0 {
        let mut child = spawn_agent(&agent, pattern, &prompt, &effective_cwd, auto)?;
        use wait_timeout::ChildExt;
        match child.wait_timeout(std::time::Duration::from_secs(wait_seconds)) {
            Ok(Some(_)) => {
                let (out, err, code) = collect(&mut child);
                let code = code.unwrap_or(-1);
                let mut result = json!({
                    "mode": "synchronous",
                    "agent": agent,
                    "cwd": effective_cwd,
                    "exit_code": code,
                    "output": truncate(out.trim(), 8000),
                });
                if !err.trim().is_empty() {
                    result["stderr"] = json!(truncate(err.trim(), 2000));
                }
                Ok(result)
            }
            Ok(None) => {
                super::kill_process_tree(child.id());
                let _ = child.kill();
                let _ = child.wait();
                Ok(json!({"error": format!("{} did not finish within {}s — use background mode (wait_seconds=0) for long tasks.", agent, wait_seconds)}))
            }
            Err(e) => Err(e.to_string()),
        }
    } else {
        // ---- background path with live stdout/stderr streaming ----
        let mut child = spawn_agent(&agent, pattern, &prompt, &effective_cwd, auto)?;
        let pid = Some(child.id());
        let job_id = ctx.jobs.start(&agent, &prompt, &effective_cwd, pid);

        if let Some(cin) = child.stdin.take() {
            ctx.jobs.register_stdin(&job_id, cin);
        }

        if let Some(so) = child.stdout.take() {
            let jobs_out = ctx.jobs.clone();
            let id_out = job_id.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(so).lines().map_while(Result::ok) {
                    jobs_out.append_line(&id_out, &line);
                }
            });
        }
        if let Some(se) = child.stderr.take() {
            let jobs_err = ctx.jobs.clone();
            let id_err = job_id.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(se).lines().map_while(Result::ok) {
                    jobs_err.append_line(&id_err, &format!("[stderr] {}", line));
                }
            });
        }

        let jobs = ctx.jobs.clone();
        let agent_name = agent.clone();
        let job_id_thread = job_id.clone();
        let voice = ctx.cfg.voice.clone();
        let max = max_seconds;
        std::thread::spawn(move || {
            use wait_timeout::ChildExt;
            let status: String = match child.wait_timeout(std::time::Duration::from_secs(max)) {
                Ok(Some(st)) => {
                    let code = st.code().unwrap_or(-1);
                    let status = if code == 0 { "done" } else { "failed" };
                    jobs.finish(&job_id_thread, status, Some(code), "");
                    status.to_string()
                }
                Ok(None) => {
                    super::kill_process_tree(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    jobs.mark(&job_id_thread, "timeout");
                    "timeout".to_string()
                }
                Err(e) => {
                    jobs.mark(&job_id_thread, &format!("error: {}", e));
                    "failed".to_string()
                }
            };
            let msg = match status.as_str() {
                "done" => format!("Delegate job {} ({}) finished successfully.", job_id_thread, agent_name),
                "failed" => format!("Delegate job {} ({}) FAILED — details in the job log.", job_id_thread, agent_name),
                _ => format!("Delegate job {} ({}) ended: {}.", job_id_thread, agent_name, status),
            };
            let _ = super::system::run_ps(
                &format!(
                    "$ProgressPreference='SilentlyContinue'\nAdd-Type -AssemblyName System.Windows.Forms\n$n=New-Object System.Windows.Forms.NotifyIcon\n$n.Icon=[System.Drawing.SystemIcons]::Information\n$n.Visible=$true\n$n.ShowBalloonTip(5000,'ALFRED','{}',[System.Windows.Forms.ToolTipIcon]::Info)",
                    msg.replace('\'', "''")
                ),
                10,
            );
            if voice.speak_replies {
                let _ = super::voice::speak_text(&msg, &voice);
            }
        });
        Ok(json!({
            "mode": "background",
            "job_id": job_id,
            "agent": agent,
            "cwd": effective_cwd,
            "isolated_worktree": isolate,
            "status": "running",
            "auto": auto,
            "note": "Dispatched. Live output streams to the Herder panel and ~/.alfred/jobs/<id>.log."
        }))
    }
}

pub fn check_jobs(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let input = args
        .get("input")
        .and_then(|v| v.as_str())
        .or_else(|| args.get("stdin").and_then(|v| v.as_str()));
    let job_id = args
        .get("job_id")
        .and_then(|v| v.as_str())
        .or_else(|| args.get("id").and_then(|v| v.as_str()));

    if let Some(text) = input {
        let id = job_id.unwrap_or("").trim();
        if id.is_empty() {
            return Err("job_id is required when sending input/stdin".to_string());
        }
        ctx.jobs.write_stdin(id, text)?;
        let mut snap = ctx.jobs.snapshot();
        snap["input_sent"] = json!(true);
        snap["target_job"] = json!(id);
        return Ok(snap);
    }

    let mut snap = ctx.jobs.snapshot();
    if let Some(id) = job_id {
        if let Some(job) = ctx.jobs.list().into_iter().find(|j| j.id == id || j.id.ends_with(id)) {
            snap["job"] = json!(job);
        }
    }
    Ok(snap)
}

pub fn kill_job(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let all_flag = args.get("all").and_then(|v| v.as_bool()).unwrap_or(false);
    let pid_opt = args.get("pid").and_then(|v| v.as_u64());
    let target_str = if all_flag {
        "all".to_string()
    } else if let Some(pid) = pid_opt {
        pid.to_string()
    } else {
        args.get("job_id")
            .or_else(|| args.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("all")
            .trim()
            .to_string()
    };

    let killed = ctx.jobs.kill(&target_str)?;
    Ok(json!({
        "stopped": killed.clone(),
        "killed": killed.clone(),
        "count": killed.len()
    }))
}

pub fn schema_delegate() -> serde_json::Value {
    json!({
        "type": "function",
        "function": {
            "name": "delegate_task",
            "description": "Dispatch a coding task to an installed CLI agent harness (claude, codex, opencode, agy, gemini, aider) and let it work in the background or synchronously. Set isolate=true to run it in an isolated Git worktree so parallel agents do not conflict.",
            "parameters": {
                "type": "object",
                "properties": {
                    "prompt": {"type": "string", "description": "The complete, self-contained task brief for the delegate agent."},
                    "agent": {"type": "string", "description": "Which agent (claude, codex, opencode, agy, auto)."},
                    "cwd": {"type": "string", "description": "Working directory / repo for the task."},
                    "isolate": {"type": "boolean", "description": "Create an isolated Git worktree (.alfred-wt/<job>) for this agent."},
                    "auto": {"type": "boolean", "description": "Give the delegate full permissions (no approval prompts)."},
                    "wait_seconds": {"type": "integer", "description": "0 = background (default); >0 = block up to that long and return output directly."},
                    "max_seconds": {"type": "integer", "description": "Background time limit (default 1800, max 7200)."}
                },
                "required": ["prompt"]
            }
        }
    })
}

pub fn schema_check() -> serde_json::Value {
    json!({
        "type": "function",
        "function": {
            "name": "check_jobs",
            "description": "Check status and live streaming output tail of delegated background jobs (running/blocked/done/failed/stopped/killed). Send interactive approval or input via 'input' or 'stdin' to unblock a blocked job.",
            "parameters": {
                "type": "object",
                "properties": {
                    "job_id": {"type": "string", "description": "Optional: Job ID to inspect or send stdin to."},
                    "input": {"type": "string", "description": "Optional: Text or approval response (e.g. 'y', 'yes') to send to the child process's stdin."},
                    "stdin": {"type": "string", "description": "Alias for 'input'."}
                }
            }
        }
    })
}

pub fn schema_kill() -> serde_json::Value {
    json!({
        "type": "function",
        "function": {
            "name": "kill_job",
            "description": "Terminate a running background agent job by job_id, PID, or pass 'all=true' / 'all' to stop all running jobs. Forcefully terminates process trees via taskkill /T /F.",
            "parameters": {
                "type": "object",
                "properties": {
                    "job_id": {"type": "string", "description": "Job ID (e.g. 'job-20261108-...') or 'all'."},
                    "pid": {"type": "integer", "description": "Optional process ID to terminate directly."},
                    "all": {"type": "boolean", "description": "Optional boolean flag to terminate all active jobs."}
                }
            }
        }
    })
}

pub fn brief_delegate(args: &serde_json::Value) -> String {
    format!(
        "{}→ {}",
        args["agent"].as_str().unwrap_or("auto"),
        truncate(args["prompt"].as_str().unwrap_or(""), 80)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Jobs;
    use std::sync::{Arc, Mutex};

    fn test_ctx() -> Ctx {
        Ctx {
            cfg: crate::config::Config::default_with_provider(),
            memory: Arc::new(Mutex::new(crate::memory::Memory::load())),
            jobs: Jobs::new(),
            sink: Arc::new(crate::core::ConsoleSink),
        }
    }

    #[test]
    fn test_check_jobs_empty_and_filter() {
        let ctx = test_ctx();
        let j_id = ctx.jobs.start("test_cli", "Unit test prompt", "", None);

        // Check snapshot
        let res = check_jobs(&ctx, &json!({})).unwrap();
        assert!(res["jobs"].is_array());
        assert!(res["count"].as_u64().unwrap() >= 1);

        // Check with job_id filter
        let filtered = check_jobs(&ctx, &json!({"job_id": j_id})).unwrap();
        assert!(filtered["job"].is_object());
        assert_eq!(filtered["job"]["id"], j_id);

        let _ = ctx.jobs.kill(&j_id);
    }

    #[test]
    fn test_kill_job_all_and_pid_flags() {
        let ctx = test_ctx();
        let j1 = ctx.jobs.start("test_cli", "Job 1", "", Some(111222));

        // Kill by PID
        let res_pid = kill_job(&ctx, &json!({"pid": 111222})).unwrap();
        assert_eq!(res_pid["count"], 1);
        assert!(res_pid["stopped"].as_array().unwrap().contains(&json!(j1)));

        // Kill with all: true
        let j2 = ctx.jobs.start("test_cli", "Job 2", "", None);
        let res_all = kill_job(&ctx, &json!({"all": true})).unwrap();
        assert!(res_all["stopped"].as_array().unwrap().contains(&json!(j2)));
    }
}
