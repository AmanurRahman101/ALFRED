//! run_command — execute anything on the user's machine (the butler's core skill).

use crate::config::truncate;
use serde_json::json;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use super::Ctx;

const MAX_OUTPUT: usize = 8000;

fn dangerous() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(rm\s+-[rf]{1,2}\b|format\s+[a-z]:|del\s+/[sq]|rd\s+/s|remove-item\s+.*-recurse|shutdown|restart-computer|reg\s+(delete|add)\b|diskpart|mkfs|dd\s+if=|git\s+push\s+.*--force)").unwrap()
    })
}

pub fn run(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let command = args["command"].as_str().unwrap_or("").trim().to_string();
    if command.is_empty() {
        return Err("Empty command.".into());
    }
    let cwd = args["cwd"].as_str().unwrap_or("");
    let timeout: u64 = args["timeout"].as_u64().unwrap_or(120).clamp(1, 600);
    let workdir = if cwd.is_empty() { ctx.working_dir()? } else { ctx.resolve_path(cwd)? };

    if crate::autonomy::is_hard_denied(&command) {
        return Ok(json!({"refused": true, "detail": "Blocked by ALFRED hard-deny safety rail (disk format / partition / system registry destruction)."}));
    }

    if dangerous().is_match(&command) && !crate::autonomy::should_auto_approve(&ctx.cfg.autonomy.level) {
        if !ctx.sink.approve(&format!(
            "About to run a potentially destructive command:\n    {}\n  Proceed?",
            command
        )) {
            return Ok(json!({"refused": true, "detail": "User declined this command."}));
        }
    }

    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("powershell");
        // silence progress-stream noise that pollutes redirected stderr (CLIXML)
        let guarded = format!("$ProgressPreference='SilentlyContinue'; {}", command);
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &guarded]);
        c
    } else {
        let mut c = Command::new("bash");
        c.arg("-lc").arg(&command);
        c
    };
    cmd.current_dir(&workdir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("Failed to spawn shell: {}", e))?;
    let stdout_handle = child.stdout.take().map(|out| drain_pipe(out, 128 * 1024));
    let stderr_handle = child.stderr.take().map(|err| drain_pipe(err, 128 * 1024));

    use wait_timeout::ChildExt;
    let deadline = std::time::Duration::from_secs(timeout);
    match child.wait_timeout(deadline) {
        Ok(Some(status)) => {
            let out_bytes = stdout_handle.and_then(|h| h.join().ok()).unwrap_or_default();
            let err_bytes = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
            let out = String::from_utf8_lossy(&out_bytes);
            let err = String::from_utf8_lossy(&err_bytes);
            Ok(json!({
                "command": command,
                "cwd": workdir.display().to_string(),
                "exit_code": status.code().unwrap_or(-1),
                "stdout": truncate(out.trim(), MAX_OUTPUT),
                "stderr": truncate(err.trim(), MAX_OUTPUT),
            }))
        }
        Ok(None) => {
            kill_process_tree(&mut child);
            if let Some(h) = stdout_handle {
                let _ = h.join();
            }
            if let Some(h) = stderr_handle {
                let _ = h.join();
            }
            Ok(json!({"error": format!("Command timed out after {}s.", timeout), "command": command}))
        }
        Err(e) => {
            kill_process_tree(&mut child);
            Err(format!("wait failed: {}", e))
        }
    }
}

pub fn schema() -> serde_json::Value {
    json!({
        "type": "function",
        "function": {
            "name": "run_command",
            "description": "Execute a shell command on the user's machine and return its output. Use PowerShell syntax on Windows. Use for installing packages, running builds/tests, inspecting the system, and any other direct action.",
            "parameters": {
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "The shell command to run."},
                    "cwd": {"type": "string", "description": "Working directory (default: current)."},
                    "timeout": {"type": "integer", "description": "Timeout in seconds (default 120, max 600)."}
                },
                "required": ["command"]
            }
        }
    })
}

pub fn brief(args: &serde_json::Value) -> String {
    args["command"].as_str().unwrap_or("").to_string()
}

/// Continuously drain a reader in a background thread to prevent pipe buffer deadlock.
/// Retains up to `max_capture` bytes in memory and discards the rest to bound RAM usage.
pub fn drain_pipe<R: std::io::Read + Send + 'static>(
    mut reader: R,
    max_capture: usize,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut captured = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break, // EOF reached
                Ok(n) => {
                    if captured.len() < max_capture {
                        let to_take = (max_capture - captured.len()).min(n);
                        captured.extend_from_slice(&buf[..to_take]);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        captured
    })
}

/// Terminate a process and its children.
pub fn kill_process_tree(child: &mut std::process::Child) {
    let pid = child.id();
    if cfg!(windows) {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output();
    } else {
        let _ = child.kill();
    }
    let _ = child.wait();
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::core::{Event, Sink};
    use crate::memory::Memory;
    use crate::tools::Jobs;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    struct TestSink {
        approved: AtomicBool,
    }

    impl Sink for TestSink {
        fn emit(&self, _event: Event) {}
        fn approve(&self, _prompt: &str) -> bool {
            self.approved.load(Ordering::SeqCst)
        }
    }

    fn test_ctx(autonomy_level: &str, approve_user: bool) -> Ctx {
        let mut cfg = Config::default();
        cfg.autonomy.level = autonomy_level.to_string();
        Ctx {
            cfg,
            memory: Arc::new(Mutex::new(Memory { facts: vec![] })),
            jobs: Jobs::new(),
            sink: Arc::new(TestSink {
                approved: AtomicBool::new(approve_user),
            }),
        }
    }

    #[test]
    fn test_shell_basic_execution() {
        let ctx = test_ctx("L1", true);
        let cmd = if cfg!(windows) { "Write-Output 'HelloShell'" } else { "echo HelloShell" };
        let res = run(&ctx, &json!({"command": cmd})).expect("run command failed");
        assert_eq!(res["exit_code"], 0);
        assert!(res["stdout"].as_str().unwrap().contains("HelloShell"));
    }

    #[test]
    fn test_shell_large_output_no_deadlock() {
        // Generating >100KB of output would deadlock if pipes are not drained concurrently
        let ctx = test_ctx("L1", true);
        let cmd = if cfg!(windows) {
            "[string]::new('A', 100000)"
        } else {
            "python3 -c \"print('A' * 100000)\" 2>/dev/null || printf '%0.sA' $(seq 1 100000)"
        };
        let res = run(&ctx, &json!({"command": cmd, "timeout": 15})).expect("large output failed");
        assert_eq!(res["exit_code"], 0);
        let stdout = res["stdout"].as_str().unwrap();
        assert!(!stdout.is_empty());
        assert!(stdout.contains("AAA"));
    }

    #[test]
    fn test_shell_timeout_aborts_cleanly() {
        let ctx = test_ctx("L1", true);
        let cmd = if cfg!(windows) { "Start-Sleep -Seconds 10" } else { "sleep 10" };
        let res = run(&ctx, &json!({"command": cmd, "timeout": 1})).expect("timeout failed");
        assert!(res["error"].as_str().unwrap().contains("timed out"));
    }

    #[test]
    fn test_shell_hard_denied_rail() {
        let ctx = test_ctx("L3", true);
        let res = run(&ctx, &json!({"command": "format c: /fs:ntfs"})).expect("hard deny failed");
        assert_eq!(res["refused"], true);
        assert!(res["detail"].as_str().unwrap().contains("hard-deny safety rail"));
    }

    #[test]
    fn test_shell_dangerous_approval_logic() {
        // L1 + declined -> refused
        let ctx_declined = test_ctx("L1", false);
        let res = run(&ctx_declined, &json!({"command": "del /q important_file.txt"})).unwrap();
        assert_eq!(res["refused"], true);

        // L3 -> auto-approved without user prompt
        let ctx_l3 = test_ctx("L3", false);
        let res_l3 = run(&ctx_l3, &json!({"command": "del /s non_existent_dummy_file_for_alfred_test_123.tmp"})).unwrap();
        assert!(res_l3.get("refused").is_none());
    }
}

