//! Integration test suite for ALFRED Windows Computer Use REST API endpoints (Milestone M4).
//! Validates /api/computer/screenshot, /api/computer/windows, /api/computer/focus,
//! /api/computer/action, /api/computer/emergency-stop, and /api/computer/status.

use alfred_gui::{start_gui_server, GuiConfig, Jobs};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Helper to spin up a GUI server on an isolated port range for testing.
fn spawn_test_server(base_port: u16) -> alfred_gui::GuiServerHandle {
    let tmp = std::env::temp_dir().join(format!("alfred_test_comp_{}_{}", base_port, std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    std::env::set_var("ALFRED_HOME", &tmp);
    let jobs = Arc::new(Jobs::new());
    let cfg = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: base_port,
        max_port: base_port + 10,
        open_window: false,
        auto_port_search: true,
    };
    let handle = start_gui_server(jobs, cfg).expect("failed to start test gui server");
    std::thread::sleep(Duration::from_millis(60));
    handle
}

#[test]
fn test_computer_api_windows_list() {
    let server = spawn_test_server(4310);
    let client = reqwest::blocking::Client::new();

    // 1. Array format (default)
    let url = format!("{}/api/computer/windows", server.url());
    let resp = client.get(&url).send().expect("GET /api/computer/windows failed");
    assert_eq!(resp.status(), 200);

    let body: Value = resp.json().expect("parse json");
    assert!(body.is_array(), "expected array of windows: {:?}", body);
    let win_list = body.as_array().unwrap();

    #[cfg(windows)]
    {
        assert!(!win_list.is_empty(), "expected at least 1 desktop window");
        for w in win_list {
            assert!(w.get("id").is_some(), "missing id: {:?}", w);
            assert!(w.get("hwnd").is_some(), "missing hwnd: {:?}", w);
            assert!(w.get("pid").is_some(), "missing pid: {:?}", w);
            assert!(w.get("title").is_some(), "missing title: {:?}", w);
            let bounds = w.get("bounds").expect("missing bounds");
            assert!(bounds.get("x").is_some(), "missing bounds.x");
            assert!(bounds.get("y").is_some(), "missing bounds.y");
            assert!(bounds.get("w").is_some() || bounds.get("width").is_some());
            assert!(bounds.get("h").is_some() || bounds.get("height").is_some());
        }
    }

    // 2. Object format (?format=object)
    let url_obj = format!("{}/api/computer/windows?format=object", server.url());
    let resp_obj = client.get(&url_obj).send().expect("GET /api/computer/windows?format=object failed");
    assert_eq!(resp_obj.status(), 200);
    let body_obj: Value = resp_obj.json().expect("parse json");
    assert!(body_obj["windows"].is_array());
    assert!(body_obj["count"].is_number());

    server.shutdown();
}

#[test]
fn test_computer_api_screenshot_base64() {
    let server = spawn_test_server(4320);
    let client = reqwest::blocking::Client::new();

    let url = format!("{}/api/computer/screenshot?scale=0.25", server.url());
    let resp = client.get(&url).send().expect("GET /api/computer/screenshot failed");

    #[cfg(windows)]
    {
        if resp.status().is_success() {
            let body: Value = resp.json().expect("parse json");
            assert_eq!(body["status"], "ok");
            assert!(body["width"].as_u64().unwrap_or(0) > 0);
            assert!(body["height"].as_u64().unwrap_or(0) > 0);
            let b64 = body["image_base64"].as_str().expect("missing image_base64");
            assert!(!b64.is_empty());

            use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
            use base64::Engine;
            let decoded = BASE64_STANDARD.decode(b64).expect("decode base64 png");
            // Check PNG header
            assert!(decoded.len() > 8);
            assert_eq!(&decoded[0..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        }
    }

    server.shutdown();
}

#[test]
fn test_computer_api_screenshot_raw_png() {
    let server = spawn_test_server(4330);
    let client = reqwest::blocking::Client::new();

    let url = format!("{}/api/computer/screenshot?format=png&scale=0.25", server.url());
    let resp = client.get(&url).send().expect("GET /api/computer/screenshot?format=png failed");

    #[cfg(windows)]
    {
        if resp.status().is_success() {
            let content_type = resp.headers().get("content-type").map(|v| v.to_str().unwrap_or(""));
            assert_eq!(content_type, Some("image/png"));
            let bytes = resp.bytes().expect("read bytes");
            assert!(bytes.len() > 8);
            assert_eq!(&bytes[0..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        }
    }

    server.shutdown();
}

#[test]
fn test_computer_api_status_and_cursor() {
    let server = spawn_test_server(4340);
    let client = reqwest::blocking::Client::new();

    let url = format!("{}/api/computer/status", server.url());
    let resp = client.get(&url).send().expect("GET /api/computer/status failed");
    assert_eq!(resp.status(), 200);

    let body: Value = resp.json().expect("parse json");
    assert_eq!(body["status"], "ok");
    assert!(body["emergency_stopped"].is_boolean());
    assert!(body["cursor"].is_object());
    assert!(body["cursor"]["x"].is_number());
    assert!(body["cursor"]["y"].is_number());

    server.shutdown();
}

#[test]
fn test_computer_api_emergency_stop_lifecycle() {
    let _lock = TEST_LOCK.lock().unwrap();
    let server = spawn_test_server(4350);
    let client = reqwest::blocking::Client::new();

    // 1. Activate Emergency Stop
    let stop_url = format!("{}/api/computer/emergency-stop", server.url());
    let stop_resp = client.post(&stop_url).send().expect("POST /api/computer/emergency-stop failed");
    assert_eq!(stop_resp.status(), 200);
    let stop_body: Value = stop_resp.json().expect("parse json");
    assert_eq!(stop_body["emergency_stopped"], true);

    // 2. Check /api/computer/status reflects emergency stop
    let status_url = format!("{}/api/computer/status", server.url());
    let st_resp = client.get(&status_url).send().expect("GET /api/computer/status failed");
    let st_body: Value = st_resp.json().expect("parse json");
    assert_eq!(st_body["emergency_stopped"], true);

    // 3. Normal action must be rejected while emergency stop is active
    let action_url = format!("{}/api/computer/action", server.url());
    let act_resp = client.post(&action_url).json(&json!({
        "action": "move_mouse",
        "x": 100,
        "y": 100
    })).send().expect("POST action failed");
    assert_eq!(act_resp.status(), 400);
    let act_body: Value = act_resp.json().expect("parse json");
    assert!(act_body["error"].as_str().unwrap().contains("emergency stop"));

    // 4. Reset Emergency Stop via action
    let reset_resp = client.post(&action_url).json(&json!({
        "action": "reset_emergency_stop"
    })).send().expect("POST reset failed");
    assert_eq!(reset_resp.status(), 200);
    let reset_body: Value = reset_resp.json().expect("parse json");
    assert_eq!(reset_body["emergency_stopped"], false);

    // 5. Check /api/computer/status is restored
    let st_resp2 = client.get(&status_url).send().expect("GET /api/computer/status failed");
    let st_body2: Value = st_resp2.json().expect("parse json");
    assert_eq!(st_body2["emergency_stopped"], false);

    server.shutdown();
}

#[test]
fn test_computer_api_mouse_and_keyboard_actions() {
    let _lock = TEST_LOCK.lock().unwrap();
    let server = spawn_test_server(4360);
    let client = reqwest::blocking::Client::new();
    let action_url = format!("{}/api/computer/action", server.url());

    // Ensure emergency stop is not active
    let _ = client.post(&action_url).json(&json!({ "action": "reset_emergency_stop" })).send();

    // 1. move_mouse
    let resp = client.post(&action_url).json(&json!({
        "action": "move_mouse",
        "x": 200,
        "y": 200,
        "smooth": false
    })).send().expect("POST move_mouse failed");
    assert!(resp.status().is_success() || resp.status() == 400);

    // 2. click
    let resp = client.post(&action_url).json(&json!({
        "action": "click",
        "button": "left",
        "count": 1
    })).send().expect("POST click failed");
    assert!(resp.status().is_success() || resp.status() == 400);

    // 3. scroll
    let resp = client.post(&action_url).json(&json!({
        "action": "scroll",
        "clicks": 2
    })).send().expect("POST scroll failed");
    assert!(resp.status().is_success() || resp.status() == 400);

    // 4. type_text
    let resp = client.post(&action_url).json(&json!({
        "action": "type_text",
        "text": "ALFRED"
    })).send().expect("POST type_text failed");
    assert!(resp.status().is_success() || resp.status() == 400);

    // 5. press_keys
    let resp = client.post(&action_url).json(&json!({
        "action": "press_keys",
        "keys": "ctrl+c"
    })).send().expect("POST press_keys failed");
    assert!(resp.status().is_success() || resp.status() == 400);

    // 6. Unknown action returns 400
    let resp = client.post(&action_url).json(&json!({
        "action": "non_existent_action_xyz"
    })).send().expect("POST unknown action failed");
    assert_eq!(resp.status(), 400);

    server.shutdown();
}

#[test]
fn test_computer_api_focus_window() {
    let server = spawn_test_server(4370);
    let client = reqwest::blocking::Client::new();
    let focus_url = format!("{}/api/computer/focus", server.url());

    // 1. Focus on non-existent window returns 404 or 500
    let resp = client.post(&focus_url).json(&json!({
        "window_id": 999999999999999u64
    })).send().expect("POST focus non-existent failed");
    assert!(resp.status() == 404 || resp.status() == 500);

    // 2. Focus on first real window from /api/computer/windows
    let list_url = format!("{}/api/computer/windows", server.url());
    let list_resp = client.get(&list_url).send().expect("GET /api/computer/windows failed");
    let win_list: Vec<Value> = list_resp.json().expect("parse json");
    if let Some(target) = win_list.first() {
        let hwnd = target["hwnd"].as_u64().unwrap();
        let resp_focus = client.post(&focus_url).json(&json!({ "window_id": hwnd })).send().expect("POST focus failed");
        assert!(resp_focus.status().is_success(), "failed to focus real window: {:?}", resp_focus.text());
        let body: Value = resp_focus.json().expect("parse json");
        assert_eq!(body["status"], "ok");
        assert_eq!(body["focused"], true);
    }

    server.shutdown();
}
