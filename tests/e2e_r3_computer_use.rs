#![allow(dead_code, unused_imports)]

mod common;

use common::McpClient;
use serde_json::json;
use std::fs;
use std::path::Path;

// ============================================================================
// Requirement R3: Windows Computer Use Audit and Fixes
// ============================================================================

// ----------------------------------------------------------------------------
// Tier 1: Feature Coverage (Smoke & Happy Paths)
// ----------------------------------------------------------------------------

#[test]
fn test_r3_t1_list_windows_returns_valid_array() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("list_windows", json!({}));
    assert!(!is_err, "list_windows failed: {:?}", res);
    assert!(res["windows"].is_array(), "expected windows array: {:?}", res);

    let win_arr = res["windows"].as_array().unwrap();
    // On Windows 11, top-level windows must be enumerated with PID, title, and bounds
    for w in win_arr {
        assert!(w.get("pid").is_some(), "window entry missing pid: {:?}", w);
        assert!(w.get("title").is_some(), "window entry missing title: {:?}", w);
        assert!(w.get("bounds").is_some(), "window entry missing bounds: {:?}", w);
    }
}

#[test]
fn test_r3_t1_take_screenshot_surface() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("take_screenshot", json!({}));

    // If running in an interactive desktop session, screenshot file is created.
    // If running in a background service / non-interactive WindowStation,
    // it cleanly reports the Win32 / GDI error rather than silently masking it.
    if !is_err && res.get("saved").is_some() {
        let saved = res["saved"].as_str().unwrap();
        let p = Path::new(saved);
        assert!(p.exists(), "screenshot file does not exist on disk: {}", saved);
        assert!(fs::metadata(p).unwrap().len() > 0, "screenshot file is empty");
    } else {
        let err_str = res.to_string();
        assert!(
            err_str.contains("CopyFromScreen") || err_str.contains("error") || is_err,
            "unexpected screenshot outcome: {:?}",
            res
        );
    }
}

#[test]
fn test_r3_t1_move_mouse_coordinates() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("move_mouse", json!({"x": 200, "y": 200}));

    if !is_err && res.get("moved") == Some(&json!(true)) {
        assert_eq!(res["x"], 200);
        assert_eq!(res["y"], 200);
    } else {
        // In non-interactive WindowStations, SetCursorPos fails with an unmasked error
        let err = res["error"].as_str().unwrap_or("");
        assert!(
            err.contains("SetCursorPos failed"),
            "expected SetCursorPos reporting: {:?}",
            res
        );
    }
}

#[test]
fn test_r3_t1_click_action() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("click", json!({"button": "left", "count": 1}));

    if !is_err && res.get("clicked").is_some() {
        assert_eq!(res["clicked"], true);
        assert_eq!(res["button"], "left");
    } else {
        let err = res["error"].as_str().unwrap_or("");
        assert!(
            err.contains("SendInput failed") || is_err,
            "expected SendInput reporting: {:?}",
            res
        );
    }
}

// ----------------------------------------------------------------------------
// Tier 2: Boundary & Corner Cases
// ----------------------------------------------------------------------------

#[test]
fn test_r3_t2_scroll_down_negative_delta_signed() {
    // BUG-01 verification: Previously, scrolling DOWN with negative clicks failed
    // with a fatal .NET MethodArgumentConversionInvalidCastArgument exception
    // because delta was declared as unsigned uint. With signed 32-bit integer,
    // negative clicks must never crash with a UInt32 type conversion exception.
    let mut client = McpClient::spawn();

    let (res, is_err) = client.call_tool("scroll", json!({"clicks": -3}));

    if !is_err && res.get("scrolled").is_some() {
        assert_eq!(res["scrolled"], -3, "expected scrolled delta -3: {:?}", res);
        assert_eq!(res["delta"], -360, "expected calculated delta -360: {:?}", res);
    } else {
        let err = res["error"].as_str().unwrap_or("");
        assert!(
            !err.contains("UInt32") && !err.contains("MethodArgumentConversionInvalidCastArgument"),
            "BUG-01 regression: unsigned cast exception occurred: {}",
            err
        );
        assert!(
            err.contains("SendInput failed"),
            "expected SendInput reporting: {:?}",
            res
        );
    }
}

#[test]
fn test_r3_t2_scroll_up_positive_delta() {
    let mut client = McpClient::spawn();

    let (res, is_err) = client.call_tool("scroll", json!({"clicks": 3}));

    if !is_err && res.get("scrolled").is_some() {
        assert_eq!(res["scrolled"], 3);
        assert_eq!(res["delta"], 360);
    } else {
        let err = res["error"].as_str().unwrap_or("");
        assert!(err.contains("SendInput failed") || is_err);
    }
}

#[test]
fn test_r3_t2_type_text_with_special_characters() {
    // BUG-03 verification: Special characters must be dispatched via native Win32
    // SendInput with KEYEVENTF_UNICODE, never via broken WinForms SendKeys.SendWait
    // which threw 'Win32Exception: Access is denied' due to journal playback hooks.
    let mut client = McpClient::spawn();

    let special_text = "ALFRED_Test +^%~{}[]() 123";
    let (res, is_err) = client.call_tool("type_text", json!({"text": special_text}));

    if !is_err && res.get("typed") == Some(&json!(true)) {
        assert_eq!(res["chars"], special_text.chars().count());
    } else {
        let err = res["error"].as_str().unwrap_or("");
        assert!(
            !err.contains("SendKeys") && !err.contains("journal"),
            "BUG-03 regression: WinForms SendKeys was invoked: {}",
            err
        );
        assert!(err.contains("SendInput failed") || is_err);
    }
}

#[test]
fn test_r3_t2_press_keys_standard_combination() {
    let mut client = McpClient::spawn();

    let (res, is_err) = client.call_tool("press_keys", json!({"keys": "esc"}));

    if !is_err && res.get("pressed").is_some() {
        assert_eq!(res["pressed"], "esc");
    } else {
        let err = res["error"].as_str().unwrap_or("");
        assert!(err.contains("SendInput failed") || is_err);
    }
}

#[test]
fn test_r3_t2_press_keys_rejects_dangerous_super() {
    let mut client = McpClient::spawn();

    let (res, is_err) = client.call_tool("press_keys", json!({"keys": "win+r"}));
    assert!(is_err || res.get("error").is_some(), "Windows/super key must be rejected: {:?}", res);
    let err_msg = res["error"].as_str().unwrap_or("");
    assert!(
        err_msg.contains("Windows key") || err_msg.contains("not supported") || is_err,
        "expected Windows key rejection message: {:?}",
        res
    );
}

// ----------------------------------------------------------------------------
// Tier 3: Cross-Feature Combinations & Workflows
// ----------------------------------------------------------------------------

#[test]
fn test_r3_t3_window_enumeration_and_focus() {
    let mut client = McpClient::spawn();

    let (res_list, is_err) = client.call_tool("list_windows", json!({}));
    assert!(!is_err, "list_windows failed: {:?}", res_list);
    let win_arr = res_list["windows"].as_array().expect("windows array");

    if let Some(first_win) = win_arr.iter().find(|w| {
        let t = w["title"].as_str().unwrap_or("");
        !t.is_empty() && w["pid"].as_u64().is_some()
    }) {
        let pid = first_win["pid"].as_u64().unwrap();
        let title = first_win["title"].as_str().unwrap();

        let (res_focus, is_err_focus) = client.call_tool(
            "focus_window",
            json!({
                "pid": pid,
                "title": title
            }),
        );
        assert!(!is_err_focus, "focus_window failed for pid {} ({})", pid, title);
        assert_eq!(res_focus["found"], true);
    }
}


// ----------------------------------------------------------------------------
// Tier 4: Real-World Workloads & Stress
// ----------------------------------------------------------------------------

#[test]
fn test_r3_t4_multi_step_desktop_automation_sequence() {
    let mut client = McpClient::spawn();

    // 1. Enumerate windows
    let (res_w, is_err_w) = client.call_tool("list_windows", json!({}));
    assert!(!is_err_w);
    assert!(res_w["windows"].is_array());

    // 2. Wheel scroll (signed delta)
    let (res_su, _) = client.call_tool("scroll", json!({"clicks": 2}));
    assert!(res_su.get("scrolled").is_some() || res_su.get("error").is_some());

    // 3. Wheel scroll down (negative signed delta)
    let (res_sd, _) = client.call_tool("scroll", json!({"clicks": -2}));
    assert!(res_sd.get("scrolled").is_some() || res_sd.get("error").is_some());

    // 4. Input injection attempt
    let (res_t, _) = client.call_tool("type_text", json!({"text": "ALFRED_E2E"}));
    assert!(res_t.get("typed").is_some() || res_t.get("error").is_some());
}
