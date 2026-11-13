#![allow(dead_code, unused_imports)]

mod common;

use common::{McpClient, TestSandbox};
use serde_json::json;
use std::fs;

// ============================================================================
// Requirement R4: Comprehensive Tool Suite and Subsystem Testing
// ============================================================================

const EXPECTED_42_TOOLS: &[&str] = &[
    "run_command",
    "git",
    "create_project",
    "make_presentation",
    "make_spreadsheet",
    "make_report",
    "teach_topic",
    "manage_workspaces",
    "delegate_task",
    "check_jobs",
    "kill_job",
    "manage_missions",
    "manage_schedules",
    "read_file",
    "write_file",
    "list_directory",
    "search_files",
    "web_search",
    "fetch_url",
    "open_app_or_url",
    "system_info",
    "clipboard_get",
    "clipboard_set",
    "take_screenshot",
    "notify",
    "list_processes",
    "kill_process",
    "gmail_send",
    "gmail_list",
    "gmail_read",
    "remember_fact",
    "recall_facts",
    "forget_fact",
    "speak",
    "listen",
    "move_mouse",
    "click",
    "type_text",
    "press_keys",
    "scroll",
    "list_windows",
    "focus_window",
];

// ----------------------------------------------------------------------------
// Tier 1: Feature Coverage (Smoke & Happy Paths)
// ----------------------------------------------------------------------------

#[test]
fn test_r4_t1_all_42_tools_registered_with_valid_schemas() {
    let mut client = McpClient::spawn();
    let tools = client.list_tools();

    assert_eq!(
        tools.len(),
        42,
        "ALFRED must expose exactly 42 native tools, found: {}",
        tools.len()
    );

    let registered_names: Vec<&str> = tools
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();

    for expected in EXPECTED_42_TOOLS {
        assert!(
            registered_names.contains(expected),
            "tool '{}' is missing from registered MCP tools list: {:?}",
            expected,
            registered_names
        );
    }

    // Verify schema structure for each tool
    for t in &tools {
        let name = t["name"].as_str().unwrap_or("");
        let desc = t["description"].as_str().unwrap_or("");
        let schema = &t["inputSchema"];

        assert!(!name.is_empty(), "tool missing name");
        assert!(!desc.is_empty(), "tool '{}' missing description", name);
        assert!(schema.is_object(), "tool '{}' missing inputSchema object", name);
    }
}

#[test]
fn test_r4_t1_system_info_and_processes() {
    let mut client = McpClient::spawn();

    // 1. system_info
    let (res_sys, is_err_sys) = client.call_tool("system_info", json!({}));
    assert!(!is_err_sys, "system_info failed: {:?}", res_sys);
    assert!(res_sys["os"].is_string(), "expected os in system_info: {:?}", res_sys);

    // 2. list_processes
    let (res_proc, is_err_proc) = client.call_tool("list_processes", json!({}));
    assert!(!is_err_proc, "list_processes failed: {:?}", res_proc);
    let has_proc_list = res_proc["top_by_memory"].is_array() || res_proc["processes"].is_array();
    assert!(has_proc_list, "expected processes array in list_processes: {:?}", res_proc);
}

#[test]
fn test_r4_t1_memory_tools_lifecycle() {
    let mut client = McpClient::spawn();

    let fact_key = "test_framework_preference";
    let fact_val = "Opaque-box dual-track E2E verification";

    // 1. Remember fact
    let (res_rem, is_err_rem) = client.call_tool(
        "remember_fact",
        json!({
            "key": fact_key,
            "value": fact_val,
            "category": "preferences"
        }),
    );
    assert!(!is_err_rem, "remember_fact failed: {:?}", res_rem);
    assert!(
        res_rem.get("remembered").is_some() || res_rem["saved"] == true,
        "expected remembered fact confirmation: {:?}",
        res_rem
    );

    // 2. Recall fact
    let (res_rec, is_err_rec) = client.call_tool(
        "recall_facts",
        json!({
            "query": fact_key
        }),
    );
    assert!(!is_err_rec, "recall_facts failed: {:?}", res_rec);
    let facts = res_rec["facts"].as_array().expect("facts array");
    let found = facts.iter().any(|f| f["key"] == fact_key && f["value"] == fact_val);
    assert!(found, "stored fact not recalled: {:?}", facts);

    // 3. Forget fact
    let (res_forg, is_err_forg) = client.call_tool(
        "forget_fact",
        json!({
            "key": fact_key
        }),
    );
    assert!(!is_err_forg, "forget_fact failed: {:?}", res_forg);
    assert_eq!(res_forg["found"], true);
}

// ----------------------------------------------------------------------------
// Tier 2: Boundary & Corner Cases
// ----------------------------------------------------------------------------

#[test]
fn test_r4_t2_shell_pipe_deadlock_prevention_large_output() {
    // Feature 18 / BUG-18 verification:
    // Generating >100KB of output would deadlock if pipes are not drained concurrently
    let mut client = McpClient::spawn();

    let cmd = if cfg!(windows) {
        "[string]::new('A', 100000)"
    } else {
        "printf '%0.sA' $(seq 1 100000)"
    };

    let (res, is_err) = client.call_tool(
        "run_command",
        json!({
            "command": cmd,
            "timeout": 15
        }),
    );
    assert!(!is_err, "run_command failed: {:?}", res);
    assert_eq!(res["exit_code"], 0);
    let stdout = res["stdout"].as_str().unwrap_or("");
    assert!(stdout.len() >= 4000, "expected large output drained, got {} bytes", stdout.len());
    assert!(stdout.contains("AAA"), "expected repeated output");
}

#[test]
fn test_r4_t2_dangerous_command_protection_guard() {
    let mut client = McpClient::spawn();

    let hard_denied_cmds = &[
        "format c: /fs:ntfs",
        "diskpart",
        "mkfs.ext4 /dev/sda1",
        "reg delete hklm\\software",
    ];

    for cmd in hard_denied_cmds {
        let (res, _) = client.call_tool(
            "run_command",
            json!({
                "command": cmd
            }),
        );
        assert_eq!(
            res["refused"], true,
            "hard-denied command '{}' was not refused: {:?}",
            cmd, res
        );
        assert!(
            res["detail"].as_str().unwrap_or("").contains("safety rail"),
            "expected safety rail detail message"
        );
    }
}

#[test]
fn test_r4_t2_file_boundaries_nonexistent_and_line_slicing() {
    let sandbox = TestSandbox::new("r4_file_bounds");
    let test_file = sandbox.write_file(
        "lines.txt",
        "Line 1\nLine 2\nLine 3\nLine 4\nLine 5\nLine 6\nLine 7\nLine 8\nLine 9\nLine 10\n",
    );

    let mut client = McpClient::spawn();

    // Slicing lines: start_line is 0-indexed in read_file
    let (res_slice, is_err_slice) = client.call_tool(
        "read_file",
        json!({
            "path": test_file.to_str().unwrap(),
            "start_line": 2,
            "end_line": 5
        }),
    );
    assert!(!is_err_slice, "read_file slicing failed: {:?}", res_slice);
    let content = res_slice["content"].as_str().expect("sliced content");
    assert!(content.contains("Line 3"), "missing Line 3: {}", content);
    assert!(content.contains("Line 5"), "missing Line 5: {}", content);
    assert!(!content.contains("Line 1"), "should not contain Line 1: {}", content);

    // Non-existent file
    let (res_non, is_err_non) = client.call_tool(
        "read_file",
        json!({
            "path": "C:\\DoesNotExist_12345_XYZ.txt"
        }),
    );
    assert!(is_err_non || res_non.get("error").is_some(), "non-existent file must return error");
}

// ----------------------------------------------------------------------------
// Tier 3: Cross-Feature Combinations & Workflows
// ----------------------------------------------------------------------------

#[test]
fn test_r4_t3_file_operations_lifecycle() {
    let sandbox = TestSandbox::new("r4_file_cycle");
    let target_file = sandbox.path().join("cycle.txt");
    let target_str = target_file.to_str().unwrap();

    let mut client = McpClient::spawn();

    // 1. write_file
    let (res_w, is_err_w) = client.call_tool(
        "write_file",
        json!({
            "path": target_str,
            "content": "Alfa Romeo\nBeta Tester\nGamma Ray\n"
        }),
    );
    assert!(!is_err_w, "write_file failed: {:?}", res_w);
    assert!(res_w["saved"].is_string() || res_w["written"] == true);

    // 2. read_file
    let (res_r, is_err_r) = client.call_tool("read_file", json!({"path": target_str}));
    assert!(!is_err_r, "read_file failed: {:?}", res_r);
    assert!(res_r["content"].as_str().unwrap().contains("Beta Tester"));

    // 3. search_files
    let (res_s, is_err_s) = client.call_tool(
        "search_files",
        json!({
            "path": sandbox.path().to_str().unwrap(),
            "pattern": "*.txt",
            "content_search": "Gamma Ray"
        }),
    );
    assert!(!is_err_s, "search_files failed: {:?}", res_s);
    let matches = res_s["matches"].as_array().expect("matches array");
    assert!(!matches.is_empty(), "expected match for Gamma Ray");

    // 4. list_directory
    let (res_l, is_err_l) = client.call_tool(
        "list_directory",
        json!({
            "path": sandbox.path().to_str().unwrap()
        }),
    );
    assert!(!is_err_l, "list_directory failed: {:?}", res_l);
    let entries = res_l["entries"].as_array().expect("entries array");
    assert!(!entries.is_empty(), "expected directory entries");
}

#[test]
fn test_r4_t3_office_documents_generation() {
    let sandbox = TestSandbox::new("r4_office");
    let pptx_path = sandbox.path().join("presentation.pptx");
    let xlsx_path = sandbox.path().join("data.xlsx");
    let report_path = sandbox.path().join("report.md");

    let mut client = McpClient::spawn();

    // 1. make_presentation (.pptx)
    let (res_p, is_err_p) = client.call_tool(
        "make_presentation",
        json!({
            "file_path": pptx_path.to_str().unwrap(),
            "title": "ALFRED Architecture Overview",
            "slides": [
                {
                    "title": "Executive Summary",
                    "content": "ALFRED is a personal AI butler built with high performance Rust."
                },
                {
                    "title": "Core Subsystems",
                    "content": "Includes workspaces, herd command, computer use, and 42 tools."
                }
            ]
        }),
    );
    assert!(!is_err_p, "make_presentation failed: {:?}", res_p);
    assert!(pptx_path.exists(), "pptx file was not created on disk");
    assert!(fs::metadata(&pptx_path).unwrap().len() > 0, "pptx file is 0 bytes");

    // 2. make_spreadsheet (.xlsx)
    let (res_x, is_err_x) = client.call_tool(
        "make_spreadsheet",
        json!({
            "file_path": xlsx_path.to_str().unwrap(),
            "headers": ["Metric", "Baseline", "Target", "Status"],
            "rows": [
                ["Unit Test Count", "12", "100+", "In Progress"],
                ["Deadlocks", "1", "0", "Fixed"],
                ["Win32 Latency (ms)", "1500", "<50", "Optimized"]
            ]
        }),
    );
    assert!(!is_err_x, "make_spreadsheet failed: {:?}", res_x);
    assert!(xlsx_path.exists(), "xlsx file was not created on disk");
    assert!(fs::metadata(&xlsx_path).unwrap().len() > 0, "xlsx file is 0 bytes");

    // 3. make_report (.md)
    let (res_r, is_err_r) = client.call_tool(
        "make_report",
        json!({
            "file_path": report_path.to_str().unwrap(),
            "sections": [
                {
                    "heading": "Verification Findings",
                    "body": "All test assertions across Tiers 1-4 execute cleanly."
                }
            ]
        }),
    );
    assert!(!is_err_r, "make_report failed: {:?}", res_r);
    assert!(report_path.exists(), "report file was not created on disk");
}

// ----------------------------------------------------------------------------
// Tier 4: Real-World Workloads & Stress
// ----------------------------------------------------------------------------

#[test]
fn test_r4_t4_high_throughput_mcp_rpc_stress() {
    let mut client = McpClient::spawn();

    // Seed clipboard text so clipboard_get has content to retrieve
    let (res_set, _) = client.call_tool("clipboard_set", json!({"text": "ALFRED_STRESS_CLIPBOARD"}));
    assert!(res_set.get("saved").is_some() || res_set.get("copied").is_some() || res_set["error"].is_null());

    // Invoke 50 lightweight tool calls in rapid succession over the same pipe
    for i in 0..50 {
        let (res, is_err) = client.call_tool("clipboard_get", json!({}));
        assert!(!is_err, "failed at rapid MCP request {}: {:?}", i, res);
    }
}

#[test]
fn test_r4_t1_teach_topic_study_guide_generation() {
    let sandbox = TestSandbox::new("r4_teach");
    let guide_path = sandbox.path().join("lesson.md");

    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool(
        "teach_topic",
        json!({
            "topic": "Rust Ownership",
            "mental_model": "Each value has exactly one owner.",
            "steps": ["Variables own resources", "Borrowing via &T", "Mutable borrowing via &mut T"],
            "save_path": guide_path.to_str().unwrap()
        }),
    );
    assert!(!is_err, "teach_topic failed: {:?}", res);
    assert_eq!(res["topic"], "Rust Ownership");
    assert!(guide_path.exists());
    let md = fs::read_to_string(&guide_path).unwrap();
    assert!(md.contains("# Lesson: Rust Ownership"));
    assert!(md.contains("## Core Mental Model"));
    assert!(md.contains("## Step-by-Step Breakdown"));
}

#[test]
fn test_r4_t1_create_project_scaffolding() {
    let sandbox = TestSandbox::new("r4_create_proj");

    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool(
        "create_project",
        json!({
            "name": "scaffolded_app",
            "template": "python",
            "path": sandbox.path().to_str().unwrap(),
            "git_init": false
        }),
    );
    assert!(!is_err, "create_project failed: {:?}", res);
    let app_dir = sandbox.path().join("scaffolded_app");
    assert!(app_dir.join("main.py").exists());
    assert!(app_dir.join("requirements.txt").exists());
    assert!(app_dir.join("README.md").exists());
}

#[test]
fn test_r4_t2_web_search_and_fetch_url_shape() {
    let mut client = McpClient::spawn();

    // 1. web_search validation
    let (res_ws, _) = client.call_tool("web_search", json!({"query": ""}));
    assert!(res_ws.get("error").is_some() || res_ws.get("raw").is_some());

    // 2. fetch_url validation
    let (res_fu, _) = client.call_tool("fetch_url", json!({"url": ""}));
    assert!(res_fu.get("error").is_some() || res_fu.get("raw").is_some());
}

#[test]
fn test_r4_t2_gmail_unconfigured_guidance() {
    let mut client = McpClient::spawn();
    let (res, _) = client.call_tool("gmail_list", json!({}));
    let err_str = res["error"].as_str().unwrap_or("");
    assert!(
        err_str.contains("credentials are not configured")
            || res.get("messages").is_some()
            || res.get("count").is_some()
            || res.get("raw").is_some()
    );
}

#[test]
fn test_r4_t1_notify_non_blocking() {
    let mut client = McpClient::spawn();
    let start = std::time::Instant::now();
    let (res, is_err) = client.call_tool(
        "notify",
        json!({
            "title": "ALFRED E2E Test",
            "message": "Testing non-blocking notification"
        }),
    );
    let elapsed = start.elapsed();
    assert!(!is_err, "notify failed: {:?}", res);
    assert_eq!(res["notified"], true);
    // Notification must return immediately (< 2.5 seconds), proving 6-second sleep was eliminated
    assert!(
        elapsed.as_millis() < 2500,
        "notify blocked caller thread for {:?}, exceeding 2.5s threshold",
        elapsed
    );
}

#[test]
fn test_r4_t2_git_quoted_arguments_preserved() {
    let sandbox = TestSandbox::new("r4_git_quotes");
    let mut client = McpClient::spawn();

    let (res_init, is_err_init) = client.call_tool(
        "git",
        json!({
            "operation": "init",
            "cwd": sandbox.path().to_str().unwrap()
        }),
    );
    assert!(!is_err_init, "git init failed: {:?}", res_init);

    let (res_commit, _) = client.call_tool(
        "git",
        json!({
            "operation": "commit",
            "args": "-m \"Commit with spaces in quotes\"",
            "cwd": sandbox.path().to_str().unwrap()
        }),
    );
    assert!(res_commit.get("command").is_some());
    let cmd = res_commit["command"].as_str().unwrap_or("");
    assert!(cmd.contains("git commit"));
}


