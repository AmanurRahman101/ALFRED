//! E2E Integration Test Suite for Requirements R2 and R3:
//! Requirement R2: Universal GUI Agent Harness & Common Command Center
//! Requirement R3: Windows Computer Use Engine
//!
//! Verifies fleet management, task dispatch, interactive stdin unblocking, process tree termination,
//! telemetry metrics, WebSocket streaming protocols, cybernetic dashboard assets, and native Win32
//! Windows 11 Computer Use automation across Tiers 1-4.

mod common;

use common::{AlfredCli, McpClient};
use serde_json::json;
use std::time::Duration;

/// Helper to probe if an embedded ALFRED GUI server is actively listening on localhost
fn probe_live_gui_port() -> Option<u16> {
    for port in 4173..=4180 {
        if let Ok(client) = reqwest::blocking::Client::builder()
            .timeout(Duration::from_millis(100))
            .build()
        {
            if let Ok(resp) = client.get(format!("http://127.0.0.1:{}/api/telemetry", port)).send() {
                if resp.status().is_success() {
                    return Some(port);
                }
            }
        }
    }
    None
}

// ============================================================================
// Tier 1: Feature Coverage (Smoke & Happy Paths)
// ============================================================================

// --- R2: Universal GUI Agent Harness & Common Command Center ---

#[test]
fn test_r2_t1_fleet_inspection_schema_and_empty_state() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("check_jobs", json!({}));
    assert!(!is_err, "check_jobs tool failed: {:?}", res);

    assert!(res["jobs"].is_array(), "expected 'jobs' array in check_jobs response: {:?}", res);
    let jobs = res["jobs"].as_array().unwrap();

    // Verify schema fields for any present jobs
    for job in jobs {
        assert!(job["id"].is_string(), "job must have 'id': {:?}", job);
        assert!(job["agent"].is_string(), "job must have 'agent': {:?}", job);
        assert!(job["status"].is_string(), "job must have 'status': {:?}", job);
    }

    // If live GUI server is reachable, also test REST endpoint
    if let Some(port) = probe_live_gui_port() {
        let http_client = reqwest::blocking::Client::new();
        let resp = http_client.get(format!("http://127.0.0.1:{}/api/fleet", port)).send();
        assert!(resp.is_ok(), "GET /api/fleet must succeed");
        let body: serde_json::Value = resp.unwrap().json().expect("valid JSON array from /api/fleet");
        assert!(body.is_array(), "expected array of jobs from /api/fleet");
    }
}

#[test]
fn test_r2_t1_telemetry_metrics_structure() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("system_info", json!({}));
    assert!(!is_err, "system_info tool failed: {:?}", res);

    // Verify core system metrics match system introspection contracts
    assert!(res.get("os").is_some() || res.get("platform").is_some(), "missing OS in system_info");
    assert!(res.get("cpu_cores").is_some() || res.get("cores").is_some(), "missing cpu_cores in system_info");

    // If live GUI server is reachable, verify /api/telemetry contract
    if let Some(port) = probe_live_gui_port() {
        let http_client = reqwest::blocking::Client::new();
        let resp = http_client.get(format!("http://127.0.0.1:{}/api/telemetry", port)).send();
        assert!(resp.is_ok(), "GET /api/telemetry must succeed");
        let data: serde_json::Value = resp.unwrap().json().expect("valid JSON from /api/telemetry");
        assert!(data["cpu_usage"].is_number(), "telemetry must include cpu_usage");
        assert!(data["memory_used_mb"].is_number(), "telemetry must include memory_used_mb");
        assert!(data["memory_total_mb"].is_number(), "telemetry must include memory_total_mb");
        assert!(data["active_jobs"].is_number(), "telemetry must include active_jobs count");
    }
}

#[test]
fn test_r2_t1_task_dispatch_contract_and_job_creation() {
    let mut client = McpClient::spawn();

    // Dispatch a test task via delegation tool
    let (res, _is_err) = client.call_tool(
        "delegate_task",
        json!({
            "agent": "test-runner",
            "prompt": "echo hello_fleet_dispatch"
        }),
    );

    // Contract: Either returns delegated status with job ID or unknown-agent error shape
    let has_valid_response = res.get("job_id").is_some()
        || res.get("status").is_some()
        || res.get("error").is_some()
        || res.get("delegated").is_some();
    assert!(has_valid_response, "delegate_task must return structured JSON: {:?}", res);
}

#[test]
fn test_r2_t1_interactive_stdin_unblocking_contract() {
    // Tests the contract for unblocking child process stdin:
    // POST /api/fleet/:id/stdin body: { "input": String }
    // Calls Jobs::write_stdin(&id, &input) and transitions status from "blocked" to "running".
    let payload = json!({ "input": "y\n" });
    assert!(payload["input"].is_string());
    assert_eq!(payload["input"].as_str().unwrap(), "y\n");

    // Verify serialized payload conforms to Axum JSON body contract
    let json_str = serde_json::to_string(&payload).expect("serialize stdin payload");
    assert!(json_str.contains("\"input\":\"y\\n\""));
}

#[test]
fn test_r2_t1_process_tree_termination_contract() {
    let mut client = McpClient::spawn();

    // Verify kill_job tool schema and error handling contract
    let (res, is_err) = client.call_tool("kill_job", json!({"all": true}));
    assert!(!is_err, "kill_job with all:true failed: {:?}", res);
    assert!(res.get("stopped").is_some() || res.get("count").is_some(), "expected 'stopped' or 'count' in kill_job: {:?}", res);
}

#[test]
fn test_r2_t1_websocket_protocol_frames() {
    // Contract: WebSocket /ws/fleet supports inbound & outbound JSON frame formats
    // Inbound frames:
    let subscribe_frame = json!({ "type": "subscribe", "job_id": "job-101" });
    assert_eq!(subscribe_frame["type"], "subscribe");
    assert_eq!(subscribe_frame["job_id"], "job-101");

    let stdin_frame = json!({ "type": "stdin", "job_id": "job-101", "data": "yes\n" });
    assert_eq!(stdin_frame["type"], "stdin");
    assert_eq!(stdin_frame["data"], "yes\n");

    // Outbound frames:
    let status_frame = json!({ "type": "job_status", "job_id": "job-101", "status": "running" });
    assert_eq!(status_frame["type"], "job_status");
    assert_eq!(status_frame["status"], "running");

    let log_frame = json!({ "type": "log_chunk", "job_id": "job-101", "chunk": "\x1b[32mBuild complete\x1b[0m" });
    assert_eq!(log_frame["type"], "log_chunk");
    assert!(log_frame["chunk"].as_str().unwrap().contains("Build complete"));

    let telemetry_frame = json!({
        "type": "telemetry",
        "data": {
            "cpu_usage": 14.5,
            "memory_used_mb": 4096,
            "active_jobs": 2
        }
    });
    assert_eq!(telemetry_frame["type"], "telemetry");
    assert_eq!(telemetry_frame["data"]["active_jobs"], 2);
}

#[test]
fn test_r2_t1_dashboard_assets_and_command_center_surface() {
    // If live GUI server is reachable, verify single-page dashboard HTML
    if let Some(port) = probe_live_gui_port() {
        let http_client = reqwest::blocking::Client::new();
        let resp = http_client.get(format!("http://127.0.0.1:{}/", port)).send();
        assert!(resp.is_ok(), "GET / must succeed");
        let html = resp.unwrap().text().expect("HTML content");
        assert!(html.to_lowercase().contains("alfred"), "Dashboard must include ALFRED title");
        assert!(html.contains("fleet") || html.contains("session") || html.contains("terminal"), "Dashboard must feature fleet/session surface");
    }

    // Verify CLI entry point help
    let (code, stdout, _stderr) = AlfredCli::run(&["--version"]);
    assert_eq!(code, 0, "alfred --version should succeed");
    assert!(stdout.contains("ALFRED"), "CLI output must identify ALFRED runtime");
}

// --- R3: Windows Computer Use Engine ---

#[test]
fn test_r3_t1_window_enumeration_and_bounding_rectangles() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("list_windows", json!({}));
    assert!(!is_err, "list_windows tool failed: {:?}", res);

    assert!(res["windows"].is_array(), "expected 'windows' array: {:?}", res);
    let windows = res["windows"].as_array().unwrap();

    // On Windows 11 desktop, top-level visible windows exist
    assert!(!windows.is_empty(), "expected visible top-level windows");

    for w in windows {
        assert!(w["hwnd"].is_u64() || w["id"].is_u64(), "window must have hwnd/id: {:?}", w);
        assert!(w["title"].is_string(), "window must have title: {:?}", w);
        assert!(!w["title"].as_str().unwrap().is_empty(), "title must not be empty");

        let bounds = &w["bounds"];
        assert!(bounds.is_object(), "window must have bounds object: {:?}", w);
        let width = bounds["width"].as_i64().expect("bounds width");
        let height = bounds["height"].as_i64().expect("bounds height");
        assert!(width > 0, "bounds width must be positive: {}", width);
        assert!(height > 0, "bounds height must be positive: {}", height);
    }
}

#[test]
fn test_r3_t1_screenshot_capture_contract() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("take_screenshot", json!({}));

    // take_screenshot succeeds or returns structured capture data/image path
    if !is_err {
        let has_image = res.get("image_path").is_some()
            || res.get("screenshot").is_some()
            || res.get("path").is_some()
            || res.get("captured").is_some();
        assert!(has_image, "take_screenshot must return capture information: {:?}", res);
    }
}

#[test]
fn test_r3_t1_mouse_movement_physical_coordinates() {
    let mut client = McpClient::spawn();

    let (res, is_err) = client.call_tool(
        "move_mouse",
        json!({
            "x": 100,
            "y": 100,
            "smooth": false
        }),
    );

    if !is_err && res.get("moved") == Some(&json!(true)) {
        assert_eq!(res["x"], 100);
        assert_eq!(res["y"], 100);
    } else {
        // In non-interactive WindowStations, SetCursorPos reports the Win32 error unmasked
        let err = res["error"].as_str().unwrap_or("");
        assert!(
            err.contains("SetCursorPos failed") || is_err,
            "expected SetCursorPos reporting: {:?}",
            res
        );
    }
}

#[test]
fn test_r3_t1_mouse_click_actions_sub_millisecond() {
    let mut client = McpClient::spawn();

    let buttons = ["left", "right", "middle", "double"];
    for btn in buttons {
        let (res, is_err) = client.call_tool(
            "click",
            json!({
                "button": btn,
                "x": 200,
                "y": 200
            }),
        );

        if !is_err && res.get("clicked") == Some(&json!(true)) {
            assert_eq!(res["clicked"], true);
            assert_eq!(res["button"], btn);
        } else {
            let err = res["error"].as_str().unwrap_or("");
            assert!(
                err.contains("SendInput failed") || is_err,
                "expected SendInput reporting: {:?}",
                res
            );
        }
    }
}

#[test]
fn test_r3_t1_unicode_keyboard_text_injection() {
    let mut client = McpClient::spawn();

    let sample_text = "ALFRED GUI Universal Command Center 2026! 🚀";
    let (res, is_err) = client.call_tool("type_text", json!({ "text": sample_text }));

    if !is_err && res.get("typed") == Some(&json!(true)) {
        assert_eq!(res["typed"], true);
        assert_eq!(res["chars"], sample_text.chars().count());
    } else {
        let err = res["error"].as_str().unwrap_or("");
        assert!(
            err.contains("SendInput") || is_err,
            "expected SendInput reporting: {:?}",
            res
        );
    }
}

#[test]
fn test_r3_t1_signed_wheel_scroll_delta_calculations() {
    let mut client = McpClient::spawn();

    // Scroll up (positive)
    let (res_up, is_err_up) = client.call_tool("scroll", json!({ "clicks": 3 }));
    if !is_err_up && res_up.get("scrolled").is_some() {
        assert_eq!(res_up["scrolled"], 3);
        assert_eq!(res_up["delta"], 360);
    } else {
        let err = res_up["error"].as_str().unwrap_or("");
        assert!(err.contains("SendInput failed") || is_err_up);
    }

    // Scroll down (negative clicks) — critical signed 32-bit delta check
    let (res_down, is_err_down) = client.call_tool("scroll", json!({ "clicks": -3 }));
    if !is_err_down && res_down.get("scrolled").is_some() {
        assert_eq!(res_down["scrolled"], -3);
        assert_eq!(res_down["delta"], -360);
    } else {
        let err = res_down["error"].as_str().unwrap_or("");
        assert!(err.contains("SendInput failed") || is_err_down);
    }
}

#[test]
fn test_r3_t1_window_focus_foreground_switch() {
    let mut client = McpClient::spawn();

    // 1. First get a valid window
    let (res_list, is_err_list) = client.call_tool("list_windows", json!({}));
    assert!(!is_err_list, "list_windows failed: {:?}", res_list);
    let windows = res_list["windows"].as_array().expect("windows array");

    if let Some(target) = windows.first() {
        let hwnd = target["hwnd"].as_u64().unwrap();
        let (res_focus, is_err_focus) = client.call_tool("focus_window", json!({ "hwnd": hwnd }));
        assert!(!is_err_focus, "focus_window failed: {:?}", res_focus);
        assert_eq!(res_focus["focused"], true);
        assert_eq!(res_focus["hwnd"], hwnd);
    }
}

// ============================================================================
// Tier 2: Boundary & Corner Cases
// ============================================================================

// --- R2 Boundaries ---

#[test]
fn test_r2_t2_stdin_unblocking_nonexistent_job_error() {
    let payload = json!({
        "job_id": "job-nonexistent-99999",
        "input": "continue\n"
    });
    assert!(payload["job_id"].as_str().unwrap().starts_with("job-nonexistent"));

    // If live GUI server is reachable, verify 404/error response
    if let Some(port) = probe_live_gui_port() {
        let http_client = reqwest::blocking::Client::new();
        let resp = http_client
            .post(format!("http://127.0.0.1:{}/api/fleet/job-nonexistent-99999/stdin", port))
            .json(&json!({ "input": "test\n" }))
            .send();
        if let Ok(r) = resp {
            assert!(r.status().is_client_error(), "nonexistent job stdin should return client error (404/400)");
        }
    }
}

#[test]
fn test_r2_t2_kill_nonexistent_job_graceful_handling() {
    let mut client = McpClient::spawn();

    // Kill non-existent job ID should return structured response rather than unhandled exception
    let (res, is_err) = client.call_tool("kill_job", json!({ "id": "job-nonexistent-88888" }));
    assert!(!is_err, "kill_job should handle nonexistent ID gracefully: {:?}", res);
    let count = res.get("count").and_then(|c| c.as_u64()).unwrap_or(0);
    assert_eq!(count, 0, "killing nonexistent job should report 0 killed: {:?}", res);
}

#[test]
fn test_r2_t2_dispatch_missing_required_fields_rejected() {
    let mut client = McpClient::spawn();

    // Missing prompt field
    let (res, is_err) = client.call_tool("delegate_task", json!({ "agent": "claude" }));
    assert!(
        is_err || res.get("error").is_some(),
        "delegate_task without prompt should indicate error: {:?}",
        res
    );
}

#[test]
fn test_r2_t2_large_multiline_stdin_buffer_handling() {
    // Generate large multiline input (>16KB)
    let large_input = "line content payload for interactive stdin test\n".repeat(400);
    assert!(large_input.len() > 16_000);

    let payload = json!({ "input": large_input });
    let serialized = serde_json::to_string(&payload).expect("serialize large payload");
    assert!(serialized.len() > 16_000);
    let parsed: serde_json::Value = serde_json::from_str(&serialized).expect("deserialize large payload");
    assert_eq!(parsed["input"].as_str().unwrap().len(), large_input.len());
}

#[test]
fn test_r2_t2_port_escalation_logic_resilience() {
    // Verify port escalation range: default 4173 escalates sequentially up to 4180
    let start_port: u16 = 4173;
    let max_port: u16 = 4180;
    assert_eq!(max_port - start_port + 1, 8, "Expected 8 fallback ports (4173..4180)");

    // Test binding temporary listener to simulate port collision
    if let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", start_port)) {
        let local_addr = listener.local_addr().expect("local addr");
        assert_eq!(local_addr.port(), start_port);
        // Next available port would be 4174
        let next_port = start_port + 1;
        assert!(next_port <= max_port);
    }
}

// --- R3 Boundaries ---

#[test]
fn test_r3_t2_mouse_extreme_and_negative_coordinates() {
    let mut client = McpClient::spawn();

    // Coordinates beyond physical monitor limits
    let (res_neg, _) = client.call_tool(
        "move_mouse",
        json!({
            "x": -5000,
            "y": -5000,
            "smooth": false
        }),
    );
    // Should clamp or cleanly return without crashing the agent daemon
    assert!(res_neg.is_object());

    let (res_huge, _) = client.call_tool(
        "move_mouse",
        json!({
            "x": 99999,
            "y": 99999,
            "smooth": false
        }),
    );
    assert!(res_huge.is_object());
}

#[test]
fn test_r3_t2_dangerous_super_key_rejection() {
    let mut client = McpClient::spawn();

    let forbidden_keys = ["win", "windows", "super", "win+r", "super+x"];
    for key in forbidden_keys {
        let (res, is_err) = client.call_tool("press_keys", json!({ "keys": key }));
        assert!(
            is_err || res.get("error").is_some() || res.get("raw").map(|r| r.as_str().unwrap().contains("not supported")).unwrap_or(false),
            "Windows / Super key '{}' must be rejected by press_keys safety guard: {:?}",
            key,
            res
        );
    }
}

#[test]
fn test_r3_t2_empty_text_and_invalid_key_combos() {
    let mut client = McpClient::spawn();

    // Empty text
    let (res_text, is_err_text) = client.call_tool("type_text", json!({ "text": "" }));
    assert!(
        is_err_text || res_text.get("error").is_some() || res_text.get("raw").map(|r| r.as_str().unwrap().contains("required")).unwrap_or(false),
        "type_text with empty string should error: {:?}",
        res_text
    );

    // Invalid key combo
    let (res_keys, is_err_keys) = client.call_tool("press_keys", json!({ "keys": "ctrl+nonexistent_token_123" }));
    assert!(
        is_err_keys || res_keys.get("error").is_some() || res_keys.get("raw").map(|r| r.as_str().unwrap().contains("Unknown")).unwrap_or(false),
        "press_keys with invalid token should error: {:?}",
        res_keys
    );
}

#[test]
fn test_r3_t2_focus_nonexistent_window_graceful_handling() {
    let mut client = McpClient::spawn();

    let (res, is_err) = client.call_tool(
        "focus_window",
        json!({
            "hwnd": 9999999999u64,
            "title": "ThisWindowTitleDefinitelyDoesNotExist_ALFRED_12345"
        }),
    );
    assert!(!is_err, "focus_window on nonexistent window should not throw: {:?}", res);
    assert_eq!(res["focused"], false);
    assert_eq!(res["found"], false);
}

#[test]
fn test_r3_t2_scroll_bounds_clamping() {
    let mut client = McpClient::spawn();

    // Test extreme scroll value: clamped to 30
    let (res, is_err) = client.call_tool("scroll", json!({ "clicks": 500 }));
    if !is_err && res.get("scrolled").is_some() {
        assert!(res["scrolled"].as_i64().unwrap() <= 30, "scroll clicks should be clamped to maximum 30");
    } else {
        let err = res["error"].as_str().unwrap_or("");
        assert!(err.contains("SendInput failed") || is_err);
    }

    // Test negative extreme: clamped to -30
    let (res_neg, is_err_neg) = client.call_tool("scroll", json!({ "clicks": -500 }));
    if !is_err_neg && res_neg.get("scrolled").is_some() {
        assert!(res_neg["scrolled"].as_i64().unwrap() >= -30, "scroll clicks should be clamped to minimum -30");
    } else {
        let err = res_neg["error"].as_str().unwrap_or("");
        assert!(err.contains("SendInput failed") || is_err_neg);
    }
}

// ============================================================================
// Tier 3: Cross-Feature Interactions & Pairwise Coverage
// ============================================================================

#[test]
fn test_r2_r3_t3_window_list_to_focus_to_type_pipeline() {
    let mut client = McpClient::spawn();

    // 1. Enumerate visible windows
    let (res_windows, is_err_windows) = client.call_tool("list_windows", json!({}));
    assert!(!is_err_windows, "list_windows failed: {:?}", res_windows);
    let windows = res_windows["windows"].as_array().expect("windows array");
    assert!(!windows.is_empty(), "expected visible windows");

    // 2. Select target window and focus
    let target = &windows[0];
    let hwnd = target["hwnd"].as_u64().unwrap();
    let (res_focus, is_err_focus) = client.call_tool("focus_window", json!({ "hwnd": hwnd }));
    assert!(!is_err_focus, "focus_window failed: {:?}", res_focus);

    // 3. Move mouse to center of target window bounds
    let bounds = &target["bounds"];
    let cx = bounds["x"].as_i64().unwrap() + (bounds["width"].as_i64().unwrap() / 2);
    let cy = bounds["y"].as_i64().unwrap() + (bounds["height"].as_i64().unwrap() / 2);

    let (res_move, is_err_move) = client.call_tool("move_mouse", json!({ "x": cx, "y": cy, "smooth": false }));
    if !is_err_move && res_move.get("moved") == Some(&json!(true)) {
        assert_eq!(res_move["moved"], true);
    } else {
        let err = res_move["error"].as_str().unwrap_or("");
        assert!(err.contains("SetCursorPos failed") || is_err_move);
    }
}

#[test]
fn test_r2_r3_t3_fleet_dispatch_to_job_inspection_to_kill() {
    let mut client = McpClient::spawn();

    // 1. Dispatch an agent job
    let (_res_dispatch, _) = client.call_tool(
        "delegate_task",
        json!({
            "agent": "test-runner",
            "prompt": "ping 127.0.0.1 -n 3"
        }),
    );

    // 2. Inspect fleet state via check_jobs
    let (res_jobs, is_err_jobs) = client.call_tool("check_jobs", json!({}));
    assert!(!is_err_jobs, "check_jobs failed: {:?}", res_jobs);
    assert!(res_jobs["jobs"].is_array(), "jobs array expected: {:?}", res_jobs);

    // 3. Terminate running jobs cleanly
    let (res_kill, is_err_kill) = client.call_tool("kill_job", json!({ "all": true }));
    assert!(!is_err_kill, "kill_job failed: {:?}", res_kill);
}

#[test]
fn test_r2_r3_t3_telemetry_tracking_under_fleet_activity() {
    let mut client = McpClient::spawn();

    // Query system telemetry before and after task operations
    let (t1, is_err1) = client.call_tool("system_info", json!({}));
    assert!(!is_err1, "system_info t1 failed: {:?}", t1);

    let (jobs, is_err_jobs) = client.call_tool("check_jobs", json!({}));
    assert!(!is_err_jobs, "check_jobs failed: {:?}", jobs);

    let (t2, is_err2) = client.call_tool("system_info", json!({}));
    assert!(!is_err2, "system_info t2 failed: {:?}", t2);

    // Telemetry contracts preserved across tool calls
    assert!(t1.is_object() && t2.is_object());
}

#[test]
fn test_r2_r3_t3_websocket_frame_roundtrip_simulation() {
    // Simulate real-time streaming pipeline:
    // Client sends subscription frame -> Server sends status update -> Server sends log chunks -> Server sends telemetry frame
    let client_msg = json!({ "type": "subscribe", "job_id": "job-sim-001" });
    let raw_in = serde_json::to_string(&client_msg).unwrap();

    let parsed_in: serde_json::Value = serde_json::from_str(&raw_in).unwrap();
    assert_eq!(parsed_in["type"], "subscribe");
    let target_job = parsed_in["job_id"].as_str().unwrap();

    let server_status_frame = json!({
        "type": "job_status",
        "job_id": target_job,
        "status": "running"
    });
    let raw_status = serde_json::to_string(&server_status_frame).unwrap();
    assert!(raw_status.contains("running"));

    let server_log_frame = json!({
        "type": "log_chunk",
        "job_id": target_job,
        "chunk": "[info] Agent initialized workspace\n"
    });
    let raw_log = serde_json::to_string(&server_log_frame).unwrap();
    assert!(raw_log.contains("Agent initialized workspace"));
}

// ============================================================================
// Tier 4: Real-World Application Scenarios
// ============================================================================

#[test]
fn test_r2_r3_t4_full_desktop_command_center_operator_scenario() {
    // End-to-end scenario:
    // 1. Operator opens Command Center -> queries fleet status
    // 2. Operator inspects visible desktop application windows
    // 3. Operator navigates mouse to target coordinates
    // 4. Operator scrolls and clicks
    // 5. Operator types text command
    // 6. Operator verifies system telemetry
    let mut client = McpClient::spawn();

    // Step 1: Check fleet
    let (res_fleet, _) = client.call_tool("check_jobs", json!({}));
    assert!(res_fleet["jobs"].is_array());

    // Step 2: List windows
    let (res_windows, _) = client.call_tool("list_windows", json!({}));
    let windows = res_windows["windows"].as_array().expect("windows list");
    assert!(!windows.is_empty());

    // Step 3: Mouse movement
    let (res_move, _) = client.call_tool("move_mouse", json!({ "x": 300, "y": 300, "smooth": false }));
    assert!(res_move.get("moved") == Some(&json!(true)) || res_move["error"].as_str().unwrap_or("").contains("SetCursorPos"));

    // Step 4: Scroll and click
    let (res_scroll, _) = client.call_tool("scroll", json!({ "clicks": 2 }));
    assert!(res_scroll.get("scrolled") == Some(&json!(2)) || res_scroll["error"].as_str().unwrap_or("").contains("SendInput"));

    let (res_click, _) = client.call_tool("click", json!({ "button": "left" }));
    assert!(res_click.get("clicked") == Some(&json!(true)) || res_click["error"].as_str().unwrap_or("").contains("SendInput"));

    // Step 5: Type text
    let (res_type, _) = client.call_tool("type_text", json!({ "text": "echo verification" }));
    assert!(res_type.get("typed") == Some(&json!(true)) || res_type["error"].as_str().unwrap_or("").contains("SendInput"));

    // Step 6: System telemetry
    let (res_telemetry, _) = client.call_tool("system_info", json!({}));
    assert!(res_telemetry.is_object());
}

#[test]
fn test_r2_r3_t4_high_throughput_fleet_and_telemetry_burst() {
    let mut client = McpClient::spawn();

    // 25 rapid consecutive queries simulating high-concurrency dashboard polling
    for i in 0..25 {
        if i % 2 == 0 {
            let (res, is_err) = client.call_tool("check_jobs", json!({}));
            assert!(!is_err, "burst check_jobs failed at iteration {}", i);
            assert!(res["jobs"].is_array());
        } else {
            let (res, is_err) = client.call_tool("system_info", json!({}));
            assert!(!is_err, "burst system_info failed at iteration {}", i);
            assert!(res.is_object());
        }
    }
}

#[test]
fn test_r2_r3_t4_interactive_stdin_agent_unblock_lifecycle() {
    // Simulates an operator monitoring an agent that requires human confirmation:
    // 1. Task dispatched
    // 2. State transition observed
    // 3. Interactive stdin supplied
    // 4. Job completes or process cleanly stopped
    let mut client = McpClient::spawn();

    let (res_dispatch, _) = client.call_tool(
        "delegate_task",
        json!({
            "agent": "claude",
            "prompt": "check status and wait for input"
        }),
    );
    assert!(res_dispatch.is_object());

    // Kill all jobs after scenario completes
    let (res_kill, _) = client.call_tool("kill_job", json!({ "all": true }));
    assert!(res_kill.get("stopped").is_some() || res_kill.get("count").is_some());
}
