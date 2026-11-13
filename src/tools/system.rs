//! System tools: open apps/URLs, machine introspection, clipboard, screenshot,
//! desktop notifications, process management. "Use the computer fully" means ALL of it.

use crate::config::truncate;
use serde_json::json;
use std::process::Command;

use super::Ctx;

/// Parse CLIXML error records emitted by PowerShell over stderr.
pub fn parse_clixml_errors(err_trim: &str) -> Vec<String> {
    if !err_trim.contains("schemas.microsoft.com/powershell") {
        return Vec::new();
    }
    let Ok(err_re) = regex::Regex::new(r#"<S S="Error">(.*?)</S>"#) else {
        return Vec::new();
    };
    err_re
        .captures_iter(err_trim)
        .map(|c| {
            c[1].replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&amp;", "&")
                .replace("_x000D__x000A_", " ")
                .trim()
                .to_string()
        })
        .filter(|m| !m.is_empty())
        .collect()
}

/// Base64(UTF-16LE) encoded PowerShell — the robust way to run tricky scripts.
/// PowerShell serialises non-output streams as CLIXML when redirected, so
/// progress noise is silenced and CLIXML is filtered/decoded here.
pub fn run_ps(script: &str, timeout_secs: u64) -> Result<String, String> {
    let guarded = format!("$ProgressPreference='SilentlyContinue'\n{}", script);
    let mut utf16: Vec<u8> = vec![];
    for unit in guarded.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&utf16);
    let mut cmd = Command::new("powershell");
    cmd.arg("-NoProfile").arg("-EncodedCommand").arg(&encoded);
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("powershell spawn failed: {}", e))?;
    use wait_timeout::ChildExt;
    match child.wait_timeout(std::time::Duration::from_secs(timeout_secs)) {
        Ok(Some(status)) => {
            let mut out = String::new();
            let mut err = String::new();
            if let Some(mut so) = child.stdout.take() {
                use std::io::Read;
                let _ = so.read_to_string(&mut out);
            }
            if let Some(mut se) = child.stderr.take() {
                use std::io::Read;
                let _ = se.read_to_string(&mut err);
            }
            let out = out.trim().to_string();
            let err_trim = err.trim();

            // Check for CLIXML error records first — these are fatal runtime exceptions
            // even if earlier/later statements wrote something to stdout.
            let clixml_errors = parse_clixml_errors(err_trim);
            if !clixml_errors.is_empty() {
                return Err(truncate(&clixml_errors.join(" | "), 400));
            }

            // Check if PowerShell process failed with non-zero exit code
            if !status.success() {
                if !err_trim.is_empty() && !err_trim.contains("schemas.microsoft.com/powershell") {
                    return Err(truncate(err_trim, 400));
                }
                if !out.is_empty() {
                    return Err(format!("PowerShell error ({}): {}", status, truncate(&out, 300)));
                }
                return Err(format!("PowerShell exited with status {}", status));
            }

            // Non-CLIXML stderr when stdout is empty is also considered an error
            if out.is_empty() && !err_trim.is_empty() && !err_trim.contains("schemas.microsoft.com/powershell") {
                return Err(truncate(err_trim, 400));
            }

            Ok(out)
        }
        Ok(None) => {
            crate::tools::kill_process_tree(child.id());
            let _ = child.kill();
            let _ = child.wait();
            Err("PowerShell timed out.".into())
        }
        Err(e) => Err(e.to_string()),
    }
}


pub fn open_app_or_url(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let target = args["target"].as_str().unwrap_or("").trim().to_string();
    if target.is_empty() {
        return Err("Provide an app path, executable name, or URL.".into());
    }
    // Friendly names resolve against the persistent app index first; URLs and
    // real paths bypass it. Misses trigger one fresh scan, not a scan per call.
    super::apps::open_target(&target)
}

pub fn system_info(_ctx: &Ctx, _args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let mut free_gb = 0.0f64;
    let mut total_gb = 0.0f64;
    for disk in disks.list() {
        let mount = disk.mount_point().to_string_lossy().to_string();
        if mount == "C:\\" || mount == "/" {
            free_gb = disk.available_space() as f64 / 1e9;
            total_gb = disk.total_space() as f64 / 1e9;
            break;
        }
    }
    if total_gb == 0.0 && disks.list().len() > 0 {
        let d = &disks.list()[0];
        free_gb = d.available_space() as f64 / 1e9;
        total_gb = d.total_space() as f64 / 1e9;
    }
    Ok(json!({
        "os": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        "os_family": std::env::consts::FAMILY,
        "hostname": sysinfo::System::host_name().unwrap_or_else(|| "unknown".into()),
        "user": std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_else(|_| "unknown".into()),
        "cpu_cores": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        "home_disk_free_gb": (free_gb * 10.0).round() / 10.0,
        "home_disk_total_gb": (total_gb * 10.0).round() / 10.0,
        "cwd": std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default(),
    }))
}

pub fn clipboard_get(_ctx: &Ctx, _args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let text = cb.get_text().map_err(|e| format!("No text on clipboard: {}", e))?;
    Ok(json!({"clipboard": truncate(&text, 4000), "length": text.len()}))
}

pub fn clipboard_set(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let text = args["text"].as_str().unwrap_or("");
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    cb.set_text(text.to_string()).map_err(|e| e.to_string())?;
    Ok(json!({"copied": true, "length": text.len()}))
}

pub fn take_screenshot(_ctx: &Ctx, _args: &serde_json::Value) -> Result<serde_json::Value, String> {
    super::computer::take_screenshot(_ctx, _args)
}


pub fn notify(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let title = args["title"].as_str().unwrap_or("ALFRED").replace('\'', "''");
    let message = args["message"].as_str().unwrap_or("").replace('\'', "''");
    std::thread::spawn(move || {
        let script = format!(
            "$ProgressPreference='SilentlyContinue'\n\
             Add-Type -AssemblyName System.Windows.Forms\n\
             $n=New-Object System.Windows.Forms.NotifyIcon\n\
             $n.Icon=[System.Drawing.SystemIcons]::Information\n\
             $n.Visible=$true\n\
             $n.ShowBalloonTip(5000,'{}','{}',[System.Windows.Forms.ToolTipIcon]::Info)",
            title, message
        );
        let _ = run_ps(&script, 10);
    });
    Ok(json!({"notified": true}))
}

pub fn list_processes(_ctx: &Ctx, _args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All);
    let mut procs: Vec<(String, f32, u64)> = sys
        .processes()
        .iter()
        .map(|(pid, p)| {
            (
                p.name().to_string_lossy().to_string(),
                p.memory() as f32,
                pid.as_u32() as u64,
            )
        })
        .collect();
    procs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let list: Vec<serde_json::Value> = procs
        .iter()
        .take(25)
        .map(|(name, mem, pid)| {
            json!({"pid": pid, "name": name, "memory_mb": (mem / 1024.0 / 1024.0 * 10.0).round() / 10.0})
        })
        .collect();
    Ok(json!({"top_by_memory": list, "total_processes": procs.len()}))
}

pub fn kill_process(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let pid = args["pid"].as_u64().unwrap_or(0);
    if pid == 0 {
        return Err("pid is required".into());
    }
    if !crate::autonomy::should_auto_approve(&ctx.cfg.autonomy.level)
        && !ctx.sink.approve(&format!("Kill process {} (this force-terminates it)?", pid))
    {
        return Ok(json!({"refused": true}));
    }
    #[cfg(windows)]
    let out = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .output()
        .map_err(|e| e.to_string())?;

    #[cfg(not(windows))]
    let out = Command::new("kill")
        .args(["-9", &pid.to_string()])
        .output()
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Ok(json!({
        "exit_code": out.status.code().unwrap_or(-1),
        "output": truncate(&stdout, 500),
        "error": truncate(&stderr, 500)
    }))
}

pub fn schemas() -> Vec<serde_json::Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "open_app_or_url",
                "description": "Open an application, file, folder, or URL on the user's machine (like double-clicking it). Friendly app names are resolved against a persistent per-machine index, so 'chrome', 'vs code', or 'calc' work without searching the Start Menu each time. Misses trigger one fresh scan.",
                "parameters": {"type": "object", "properties": {"target": {"type": "string", "description": "URL, file/folder path, or app name (fuzzy names welcome)."}}, "required": ["target"]}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "system_info",
                "description": "Report OS, CPU, disk space, user, hostname and current directory of this machine.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "clipboard_get",
                "description": "Read the current text content of the Windows clipboard.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "clipboard_set",
                "description": "Put text onto the Windows clipboard.",
                "parameters": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "take_screenshot",
                "description": "Capture the full screen and save it as a PNG on the Desktop; returns the file path.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "notify",
                "description": "Show a Windows desktop notification (balloon) so the user sees a heads-up even while away.",
                "parameters": {
                    "type": "object",
                    "properties": {"title": {"type": "string"}, "message": {"type": "string"}},
                    "required": ["message"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_processes",
                "description": "List running processes (top 25 by memory) with PIDs.",
                "parameters": {"type": "object", "properties": {}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "kill_process",
                "description": "Force-kill a process by PID (asks the user first).",
                "parameters": {"type": "object", "properties": {"pid": {"type": "integer"}}, "required": ["pid"]}
            }
        }),
    ]
}

pub fn brief_open(args: &serde_json::Value) -> String {
    args["target"].as_str().unwrap_or("").to_string()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_clixml_errors_empty_on_progress() {
        let progress_xml = "#< CLIXML\r\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\"><S S=\"Progress\">Preparing..._x000D__x000A_</S></Objs>";
        let errors = parse_clixml_errors(progress_xml);
        assert!(errors.is_empty());
    }

    #[test]
    fn test_parse_clixml_errors_extracts_and_unescapes() {
        let error_xml = "#< CLIXML\r\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\"><S S=\"Error\">Cannot convert value &quot;-360&quot; to type &quot;System.UInt32&quot;._x000D__x000A_</S></Objs>";
        let errors = parse_clixml_errors(error_xml);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0], "Cannot convert value \"-360\" to type \"System.UInt32\".");
    }

    #[test]
    fn test_parse_clixml_errors_multiple_records() {
        let multi_xml = "#< CLIXML\r\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\"><S S=\"Error\">Error 1&lt;test&gt;_x000D__x000A_</S><S S=\"Error\">Error 2&amp;next_x000D__x000A_</S></Objs>";
        let errors = parse_clixml_errors(multi_xml);
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0], "Error 1<test>");
        assert_eq!(errors[1], "Error 2&next");
    }

    #[test]
    fn test_parse_clixml_errors_ignores_non_clixml() {
        let plain = "Some raw error on stderr";
        let errors = parse_clixml_errors(plain);
        assert!(errors.is_empty());
    }

    struct TestSink {
        approved: std::sync::atomic::AtomicBool,
        approval_calls: std::sync::atomic::AtomicUsize,
    }

    impl crate::core::Sink for TestSink {
        fn emit(&self, _event: crate::core::Event) {}
        fn approve(&self, _prompt: &str) -> bool {
            self.approval_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.approved.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    fn test_ctx(autonomy_level: &str, user_approved: bool) -> (Ctx, std::sync::Arc<TestSink>) {
        let mut cfg = crate::config::Config::default();
        cfg.autonomy.level = autonomy_level.to_string();
        let sink = std::sync::Arc::new(TestSink {
            approved: std::sync::atomic::AtomicBool::new(user_approved),
            approval_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        (
            Ctx {
                cfg,
                memory: std::sync::Arc::new(std::sync::Mutex::new(crate::memory::Memory { facts: vec![] })),
                jobs: crate::tools::Jobs::new(),
                sink: sink.clone(),
            },
            sink,
        )
    }

    #[test]
    fn test_kill_process_autonomy_approval() {
        // Under L1 with user declining -> refused without executing taskkill
        let (ctx_l1_declined, sink1) = test_ctx("L1", false);
        let res = kill_process(&ctx_l1_declined, &serde_json::json!({"pid": 999999})).unwrap();
        assert_eq!(res["refused"], true);
        assert_eq!(sink1.approval_calls.load(std::sync::atomic::Ordering::SeqCst), 1);

        // Under L3 (Full Auto) with dummy PID -> should NOT prompt user
        let (ctx_l3, sink3) = test_ctx("L3", false);
        let res_l3 = kill_process(&ctx_l3, &serde_json::json!({"pid": 999999})).unwrap();
        assert_eq!(sink3.approval_calls.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(res_l3.get("refused").is_none());
    }

    #[test]
    fn test_system_info_structure() {
        let (ctx, _) = test_ctx("L1", true);
        let res = system_info(&ctx, &serde_json::json!({})).expect("system_info should succeed");
        assert!(res["os"].as_str().unwrap().contains(std::env::consts::OS));
        assert!(res["cpu_cores"].as_u64().unwrap_or(0) >= 1);
        assert!(!res["cwd"].as_str().unwrap().is_empty());
    }

    #[test]
    fn test_open_app_or_url_validation() {
        let (ctx, _) = test_ctx("L1", true);
        let res = open_app_or_url(&ctx, &serde_json::json!({"target": ""}));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("Provide an app path"));
    }

    #[test]
    fn test_system_schemas_and_brief() {
        let s = schemas();
        assert_eq!(s.len(), 8);
        let names: Vec<&str> = s.iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"open_app_or_url"));
        assert!(names.contains(&"system_info"));
        assert!(names.contains(&"clipboard_get"));
        assert!(names.contains(&"clipboard_set"));
        assert!(names.contains(&"take_screenshot"));
        assert!(names.contains(&"notify"));
        assert!(names.contains(&"list_processes"));
        assert!(names.contains(&"kill_process"));

        let b = brief_open(&json!({"target": "notepad.exe"}));
        assert_eq!(b, "notepad.exe");
    }

    #[test]
    fn test_list_processes_structure() {
        let (ctx, _) = test_ctx("L1", true);
        let res = list_processes(&ctx, &serde_json::json!({})).expect("list_processes should succeed");
        let procs = res["top_by_memory"].as_array().expect("top_by_memory array");
        assert!(!procs.is_empty(), "expected active processes");
        assert!(procs[0]["name"].is_string());
        assert!(procs[0]["pid"].as_u64().unwrap_or(0) > 0);
    }
}

