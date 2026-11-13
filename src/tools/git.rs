//! git tool — version control without leaving the chat.

use crate::config::truncate;
use serde_json::json;
use std::process::{Command, Stdio};
use wait_timeout::ChildExt;

use super::Ctx;

const OPS: &[&str] = &[
    "status", "add", "commit", "push", "pull", "fetch", "log", "diff", "branch", "checkout", "init", "remote", "stash",
];

/// Quote-aware command-line argument splitter for git operations.
/// Preserves spaces inside single and double quotes, and handles escaped characters.
pub fn split_git_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single_quote = false;
    let mut in_double_quote = false;
    let mut escaped = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }

        match ch {
            '\\' if !in_single_quote => {
                escaped = true;
            }
            '\'' if !in_double_quote => {
                in_single_quote = !in_single_quote;
            }
            '"' if !in_single_quote => {
                in_double_quote = !in_double_quote;
            }
            c if c.is_whitespace() && !in_single_quote && !in_double_quote => {
                if !current.is_empty() {
                    args.push(current);
                    current = String::new();
                }
            }
            c => {
                current.push(c);
            }
        }
    }

    if !current.is_empty() {
        args.push(current);
    }

    args
}

pub fn git(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let op = args["operation"].as_str().unwrap_or("").trim().to_lowercase();
    if !OPS.contains(&op.as_str()) {
        return Ok(json!({"error": format!("Unsupported operation '{}'. Choose one of: {}", op, OPS.join(", "))}));
    }
    let raw_args = args["args"].as_str().unwrap_or("").trim().to_string();
    let cwd = args["cwd"].as_str().unwrap_or("");
    let timeout: u64 = args["timeout"].as_u64().unwrap_or(30).clamp(1, 300);
    let workdir = if cwd.is_empty() {
        ctx.working_dir()?
    } else {
        ctx.resolve_path(cwd)?
    };

    let extra: Vec<String> = if op == "commit" {
        if raw_args.is_empty() {
            return Ok(json!({"error": "Commit needs a message in 'args', e.g. args='Add login page'."}));
        }
        if raw_args.starts_with('-') {
            split_git_args(&raw_args)
        } else {
            vec!["-m".into(), raw_args.clone()]
        }
    } else {
        split_git_args(&raw_args)
    };

    let mut cmd = Command::new("git");
    cmd.arg(&op)
        .args(&extra)
        .current_dir(&workdir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("git not available: {}", e))?;
    let stdout_handle = child.stdout.take().map(|out| crate::tools::shell::drain_pipe(out, 128 * 1024));
    let stderr_handle = child.stderr.take().map(|err| crate::tools::shell::drain_pipe(err, 128 * 1024));

    let deadline = std::time::Duration::from_secs(timeout);
    match child.wait_timeout(deadline) {
        Ok(Some(status)) => {
            let out_bytes = stdout_handle.and_then(|h| h.join().ok()).unwrap_or_default();
            let err_bytes = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
            let stdout = String::from_utf8_lossy(&out_bytes).trim().to_string();
            let stderr = String::from_utf8_lossy(&err_bytes).trim().to_string();
            let mut result = json!({
                "command": format!("git {} {}", op, extra.join(" ")),
                "exit_code": status.code().unwrap_or(-1),
                "cwd": workdir.display().to_string(),
            });
            if !stdout.is_empty() {
                result["output"] = json!(truncate(&stdout, 6000));
            }
            if !stderr.is_empty() {
                result["error_output"] = json!(truncate(&stderr, 3000));
            }
            Ok(result)
        }
        Ok(None) => {
            crate::tools::shell::kill_process_tree(&mut child);
            if let Some(h) = stdout_handle {
                let _ = h.join();
            }
            if let Some(h) = stderr_handle {
                let _ = h.join();
            }
            Ok(json!({
                "error": format!("git command timed out after {}s.", timeout),
                "command": format!("git {} {}", op, extra.join(" ")),
                "cwd": workdir.display().to_string(),
            }))
        }
        Err(e) => {
            crate::tools::shell::kill_process_tree(&mut child);
            Err(format!("wait failed: {}", e))
        }
    }
}

pub fn schema() -> serde_json::Value {
    json!({
        "type": "function",
        "function": {
            "name": "git",
            "description": "Run a git operation in a repository: status, add, commit, push, pull, fetch, log, diff, branch, checkout, init, remote, stash. For commit, pass the message via 'args'.",
            "parameters": {
                "type": "object",
                "properties": {
                    "operation": {"type": "string", "enum": OPS},
                    "args": {"type": "string", "description": "Extra arguments, e.g. a commit message or branch name."},
                    "cwd": {"type": "string", "description": "Repository path (default: current directory)."},
                    "timeout": {"type": "integer", "description": "Timeout in seconds (default 30, max 300)."}
                },
                "required": ["operation"]
            }
        }
    })
}

pub fn brief(args: &serde_json::Value) -> String {
    format!("{} {}", args["operation"].as_str().unwrap_or(""), args["args"].as_str().unwrap_or(""))
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::core::{Event, Sink};
    use crate::memory::Memory;
    use crate::tools::Jobs;
    use std::sync::{Arc, Mutex};

    struct DummySink;
    impl Sink for DummySink {
        fn emit(&self, _event: Event) {}
        fn approve(&self, _prompt: &str) -> bool {
            true
        }
    }

    fn test_ctx() -> Ctx {
        Ctx {
            cfg: Config::default(),
            memory: Arc::new(Mutex::new(Memory { facts: vec![] })),
            jobs: Jobs::new(),
            sink: Arc::new(DummySink),
        }
    }

    #[test]
    fn test_git_schema_and_brief() {
        let s = schema();
        assert_eq!(s["function"]["name"], "git");
        let b = brief(&json!({"operation": "status", "args": "--short"}));
        assert_eq!(b, "status --short");
    }

    #[test]
    fn test_git_unsupported_operation() {
        let ctx = test_ctx();
        let res = git(&ctx, &json!({"operation": "rebase"})).unwrap();
        assert!(res["error"].as_str().unwrap().contains("Unsupported operation 'rebase'"));
    }

    #[test]
    fn test_git_commit_requires_message() {
        let ctx = test_ctx();
        let res = git(&ctx, &json!({"operation": "commit", "args": ""})).unwrap();
        assert!(res["error"].as_str().unwrap().contains("Commit needs a message"));
    }

    #[test]
    fn test_git_status_execution() {
        let ctx = test_ctx();
        let res = git(&ctx, &json!({"operation": "status", "timeout": 10})).unwrap();
        assert!(res["command"].as_str().unwrap().starts_with("git status"));
        assert!(res.get("exit_code").is_some());
    }

    #[test]
    fn test_git_timeout_handling() {
        let ctx = test_ctx();
        let res = git(&ctx, &json!({"operation": "status", "timeout": 1})).unwrap();
        assert!(res.get("exit_code").is_some() || res.get("error").is_some());
    }

    #[test]
    fn test_split_git_args_preserves_quotes() {
        let args = split_git_args(r#"checkout -b "feature branch" -m 'initial work' foo\ bar normal"#);
        assert_eq!(
            args,
            vec!["checkout", "-b", "feature branch", "-m", "initial work", "foo bar", "normal"]
        );

        let commit_args = split_git_args(r#"-m "Release v2.0.0: new features & bug fixes""#);
        assert_eq!(
            commit_args,
            vec!["-m", "Release v2.0.0: new features & bug fixes"]
        );
    }
}

