//! Adversarial stress test harness for ALFRED Windows Computer Use automation (Milestone M5).
//! Tests boundary coordinates, non-existent/invalid HWNDs, rapid sequential actions,
//! GDI/HDC/kernel handle leaks, emergency stop halt concurrency, and complex Unicode text typing.

use alfred_gui::computer::{
    capture_rect_raw, capture_screen_raw, capture_window_raw, get_cursor_position,
    get_virtual_screen_geometry, glide_cursor_to, is_emergency_stopped, move_mouse,
    native_focus_window, parse_key_combination, press_keys, reset_emergency_stop,
    trigger_emergency_stop, type_text,
};
use alfred_gui::{start_gui_server, Ctx, GuiConfig, Jobs};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetGuiResources(hProcess: *mut std::ffi::c_void, uiFlags: u32) -> u32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn GetProcessHandleCount(hProcess: *mut std::ffi::c_void, pdwHandleCount: *mut u32) -> i32;
}

const GR_GDIOBJECTS: u32 = 0;
const GR_USEROBJECTS: u32 = 1;

fn get_gdi_objects() -> u32 {
    #[cfg(windows)]
    unsafe {
        GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS)
    }
    #[cfg(not(windows))]
    0
}

fn get_user_objects() -> u32 {
    #[cfg(windows)]
    unsafe {
        GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS)
    }
    #[cfg(not(windows))]
    0
}

fn get_kernel_handles() -> u32 {
    #[cfg(windows)]
    unsafe {
        let mut count: u32 = 0;
        GetProcessHandleCount(GetCurrentProcess(), &mut count);
        count
    }
    #[cfg(not(windows))]
    0
}

fn spawn_test_server(base_port: u16) -> alfred_gui::GuiServerHandle {
    let jobs = Arc::new(Jobs::new());
    let cfg = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: base_port,
        max_port: base_port + 20,
        open_window: false,
        auto_port_search: true,
    };
    let handle = start_gui_server(jobs, cfg).expect("failed to start test gui server");
    std::thread::sleep(Duration::from_millis(60));
    handle
}

// ============================================================================
// 1. Boundary Coordinates & Extreme Coordinates
// ============================================================================

#[test]
fn test_adversarial_boundary_coordinates_move_mouse() {
    let ctx = Ctx;
    reset_emergency_stop();

    // 1. Coordinates at (0, 0)
    let res = move_mouse(&ctx, &json!({"x": 0, "y": 0, "smooth": false}));
    assert!(res.is_ok(), "move_mouse(0, 0) failed: {:?}", res);

    // 2. Coordinates exceeding desktop boundaries
    let (_vx, _vy, vw, vh) = get_virtual_screen_geometry();
    let res_exceed = move_mouse(&ctx, &json!({"x": vw + 500, "y": vh + 500, "smooth": false}));
    println!("move_mouse exceeding desktop bounds: {:?}", res_exceed);

    // 3. Negative coordinates
    let res_neg = move_mouse(&ctx, &json!({"x": -500, "y": -500, "smooth": false}));
    println!("move_mouse negative coordinates: {:?}", res_neg);

    // 4. Extreme large coordinates with smooth=false
    let res_large = move_mouse(&ctx, &json!({"x": 50000, "y": 50000, "smooth": false}));
    println!("move_mouse extreme 50000 with smooth=false: {:?}", res_large);
}

#[test]
fn test_adversarial_glide_cursor_overflow_check() {
    reset_emergency_stop();
    // Test coordinates where (target_x - start_x)^2 could overflow i32
    // Max i32 is 2,147,483,647. sqrt is ~46340.
    // If distance is > 46340, i32::pow(2) will overflow if computed in i32!
    let (cur_x, cur_y) = get_cursor_position();

    println!("Current cursor position: ({}, {})", cur_x, cur_y);

    // Test with catch_unwind to observe if it panics or handles gracefully
    let test_x = cur_x + 50000;
    let test_y = cur_y + 50000;

    let unwind_res = std::panic::catch_unwind(|| {
        glide_cursor_to(test_x, test_y, 60)
    });

    match unwind_res {
        Ok(res) => {
            println!("glide_cursor_to result for delta=50000: {:?}", res);
        }
        Err(panic_err) => {
            let msg = if let Some(s) = panic_err.downcast_ref::<&'static str>() {
                s.to_string()
            } else if let Some(s) = panic_err.downcast_ref::<String>() {
                s.clone()
            } else {
                "Unknown panic".to_string()
            };
            panic!("CRITICAL BUG: glide_cursor_to panicked on large coordinate delta! Error: {}", msg);
        }
    }
}

#[test]
fn test_adversarial_capture_rect_dimensions() {
    // 1. Negative dimensions must return Err, not panic
    let res_neg = capture_rect_raw(0, 0, -100, -100);
    assert!(res_neg.is_err(), "capture_rect_raw with negative dimensions must fail");

    // 2. Zero dimensions must return Err, not panic
    let res_zero = capture_rect_raw(0, 0, 0, 0);
    assert!(res_zero.is_err(), "capture_rect_raw with zero dimensions must fail");

    // 3. Small 1x1 rect should succeed or fail gracefully
    let res_small = capture_rect_raw(0, 0, 1, 1);
    println!("capture_rect_raw(1x1) result: {:?}", res_small.is_ok());
}

// ============================================================================
// 2. Non-existent & Invalid Window Handles
// ============================================================================

#[test]
fn test_adversarial_invalid_window_handles_capture() {
    // 1. Invalid hwnd = 0
    let res_zero = capture_window_raw(0);
    assert!(res_zero.is_err(), "capture_window_raw(0) must return Err");
    assert!(res_zero.unwrap_err().contains("invalid dimensions"));

    // 2. Bogus hwnd = 0xDEADBEEF
    let res_bogus = capture_window_raw(0xDEAD_BEEF);
    assert!(res_bogus.is_err(), "capture_window_raw(bogus) must return Err");

    // 3. Max u64 hwnd
    let res_max = capture_window_raw(u64::MAX);
    assert!(res_max.is_err(), "capture_window_raw(u64::MAX) must return Err");
}

#[test]
fn test_adversarial_invalid_window_handles_focus() {
    // 1. Invalid hwnd = 0
    let res_zero = native_focus_window(0);
    assert!(res_zero.is_err(), "native_focus_window(0) must return Err");
    assert!(res_zero.unwrap_err().contains("not a valid window"));

    // 2. Bogus hwnd = 999999999
    let res_bogus = native_focus_window(999_999_999);
    assert!(res_bogus.is_err(), "native_focus_window(bogus) must return Err");
    assert!(res_bogus.unwrap_err().contains("not a valid window"));
}

#[test]
fn test_adversarial_rest_invalid_window_endpoints() {
    let server = spawn_test_server(4410);
    let client = reqwest::blocking::Client::new();

    // 1. GET /api/computer/screenshot?window_id=999999999
    let url_ss = format!("{}/api/computer/screenshot?window_id=999999999", server.url());
    let resp_ss = client.get(&url_ss).send().expect("GET screenshot failed");
    // Should return 500 or 404, but NOT hang, NOT panic server
    assert!(resp_ss.status().is_server_error() || resp_ss.status() == 404);
    let body_ss: Value = resp_ss.json().expect("parse error json");
    assert!(body_ss.get("error").is_some());

    // 2. POST /api/computer/focus with invalid window_id
    let url_focus = format!("{}/api/computer/focus", server.url());
    let resp_focus = client.post(&url_focus).json(&json!({
        "window_id": 999999999u64
    })).send().expect("POST focus failed");
    assert_eq!(resp_focus.status(), 404, "Invalid window_id focus must return 404");

    // 3. POST /api/computer/action with invalid window_id for relative move
    let url_act = format!("{}/api/computer/action", server.url());
    let resp_act = client.post(&url_act).json(&json!({
        "action": "move_mouse",
        "x": 100,
        "y": 100,
        "relative_to_window": 999999999u64
    })).send().expect("POST action relative failed");
    // If window not found, should fallback or succeed without panic
    assert!(resp_act.status().is_success() || resp_act.status() == 400);

    server.shutdown();
}

// ============================================================================
// 3. Rapid Sequential Screenshots & GDI / HDC Leak Detection
// ============================================================================

#[test]
fn test_adversarial_rapid_screenshots_gdi_leak() {
    println!("\n=== Rapid Screenshot GDI / Handle Leak Stress Test ===");
    let gdi_before = get_gdi_objects();
    let user_before = get_user_objects();
    let handles_before = get_kernel_handles();

    println!("Before 50 screenshots: GDI={}, USER={}, Handles={}", gdi_before, user_before, handles_before);

    // Warm-up 2 iterations
    for _ in 0..2 {
        let _ = capture_screen_raw();
    }
    let gdi_warmed = get_gdi_objects();
    let user_warmed = get_user_objects();
    let handles_warmed = get_kernel_handles();

    println!("After warm-up: GDI={}, USER={}, Handles={}", gdi_warmed, user_warmed, handles_warmed);

    // Run 50 rapid screen captures
    let t0 = std::time::Instant::now();
    let count = 50;
    for i in 1..=count {
        let res = capture_screen_raw();
        assert!(res.is_ok(), "Rapid screenshot #{} failed: {:?}", i, res.err());
    }
    let elapsed = t0.elapsed();
    let avg_ms = elapsed.as_secs_f64() * 1000.0 / (count as f64);
    println!("Executed {} captures in {:?} (avg {:.2} ms/capture)", count, elapsed, avg_ms);

    let gdi_after = get_gdi_objects();
    let user_after = get_user_objects();
    let handles_after = get_kernel_handles();

    println!("After 50 screenshots: GDI={}, USER={}, Handles={}", gdi_after, user_after, handles_after);

    let gdi_growth = gdi_after.saturating_sub(gdi_warmed);
    let user_growth = user_after.saturating_sub(user_warmed);
    let handle_growth = handles_after.saturating_sub(handles_warmed);

    println!("Resource growth: GDI delta = +{}, USER delta = +{}, Handle delta = +{}", gdi_growth, user_growth, handle_growth);

    // A leak would result in +50 or +100 objects (1 or 2 per capture).
    // Allow small runtime jitter (<= 3), but fail if there is a real leak.
    assert!(gdi_growth <= 3, "LEAK DETECTED: GDI object count grew by {} across {} captures!", gdi_growth, count);
    assert!(user_growth <= 3, "LEAK DETECTED: USER object count grew by {} across {} captures!", user_growth, count);
    assert!(handle_growth <= 10, "LEAK DETECTED: Kernel handle count grew by {} across {} captures!", handle_growth, count);
}


// ============================================================================
// 4. Rapid Sequential Mouse/Keyboard Actions & Handle Leak Detection
// ============================================================================

#[test]
fn test_adversarial_rapid_mouse_actions_handle_leak() {
    println!("\n=== Rapid Mouse / Desktop Access Handle Leak Test ===");
    let ctx = Ctx;
    reset_emergency_stop();

    let gdi_before = get_gdi_objects();
    let user_before = get_user_objects();
    let handles_before = get_kernel_handles();

    println!("Before 50 mouse moves: GDI={}, USER={}, Handles={}", gdi_before, user_before, handles_before);

    // Run 50 rapid mouse moves
    for i in 1..=50 {
        let x = 100 + (i % 50);
        let y = 100 + (i % 50);
        let _ = move_mouse(&ctx, &json!({"x": x, "y": y, "smooth": false}));
    }

    let gdi_after = get_gdi_objects();
    let user_after = get_user_objects();
    let handles_after = get_kernel_handles();

    println!("After 50 mouse moves: GDI={}, USER={}, Handles={}", gdi_after, user_after, handles_after);

    let handle_delta = handles_after as i64 - handles_before as i64;
    let user_delta = user_after as i64 - user_before as i64;
    println!("Handle delta: {}, USER delta: {}", handle_delta, user_delta);

    // Check if ensure_desktop_access leaks window station / desktop handles
    assert!(handle_delta < 40, "LEAK DETECTED: Handle count increased by {} after 50 mouse moves!", handle_delta);
}

// ============================================================================
// 5. Emergency Stop Concurrency & Immediate Halt
// ============================================================================

#[test]
fn test_adversarial_emergency_stop_halts_glide_mid_flight() {
    reset_emergency_stop();
    assert!(!is_emergency_stopped());

    let (start_x, start_y) = get_cursor_position();
    let target_x = if start_x < 500 { 900 } else { 200 };
    let target_y = if start_y < 500 { 900 } else { 200 };

    // Spawn a thread that triggers emergency stop after 30ms (during a 300ms glide)
    let stopper = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(30));
        trigger_emergency_stop();
        println!("Emergency stop triggered by stopper thread");
    });

    // Start 300ms glide towards target
    let glide_res = glide_cursor_to(target_x, target_y, 300);
    stopper.join().unwrap();

    let (final_x, final_y) = get_cursor_position();
    println!("Start: ({}, {}), Target: ({}, {}), Final: ({}, {})", start_x, start_y, target_x, target_y, final_x, final_y);

    // If emergency stop halted immediately, glide_cursor_to must return Err and cursor must not reach target
    assert!(glide_res.is_err(), "BUG: glide_cursor_to did not return Err when emergency stop triggered mid-glide! Result was: {:?}", glide_res);
    assert!((final_x - target_x).abs() > 30 || (final_y - target_y).abs() > 30, "BUG: cursor reached target ({}, {}) despite emergency stop! Pos: ({}, {})", target_x, target_y, final_x, final_y);

    reset_emergency_stop();
}

// ============================================================================
// 6. Text Typing Stress Test: Unicode, Emojis, Long Strings, Special Keys
// ============================================================================

#[test]
fn test_adversarial_type_text_unicode_and_emojis() {
    let ctx = Ctx;
    reset_emergency_stop();

    // 1. Multilingual text: CJK, Arabic, Hebrew, Accents, Math
    let complex_unicode = "你好世界 🚀 CRAB 🦀 ∑(x_i)=42 €100 — Café & Über «test»";
    let res = type_text(&ctx, &json!({"text": complex_unicode}));
    assert!(res.is_ok(), "type_text with complex unicode failed: {:?}", res);
    let val = res.unwrap();
    assert_eq!(val["typed"], true);

    // 2. Empty string must return Err, not panic
    let res_empty = type_text(&ctx, &json!({"text": ""}));
    assert!(res_empty.is_err());

    // 3. String with newlines and tabs
    let formatting_text = "Line 1\r\n\tTabbed\nLine 3";
    let res_fmt = type_text(&ctx, &json!({"text": formatting_text}));
    assert!(res_fmt.is_ok(), "type_text with newlines/tabs failed: {:?}", res_fmt);

    // 4. Moderately long text (200 characters)
    let long_text = "A".repeat(200);
    let res_long = type_text(&ctx, &json!({"text": long_text}));
    assert!(res_long.is_ok(), "type_text with 200 chars failed: {:?}", res_long);
}

#[test]
fn test_adversarial_press_keys_syntax_and_combos() {
    let ctx = Ctx;
    reset_emergency_stop();

    // 1. Invalid keys should error cleanly, no panic
    assert!(press_keys(&ctx, &json!({"keys": ""})).is_err());
    assert!(press_keys(&ctx, &json!({"keys": "invalidkey123"})).is_err());
    assert!(press_keys(&ctx, &json!({"keys": "ctrl+invalidkey123"})).is_err());

    // 2. Windows key rejection
    let win_res = press_keys(&ctx, &json!({"keys": "win+r"}));
    assert!(win_res.is_err());
    assert!(win_res.unwrap_err().contains("Windows key is not supported"));

    // 3. Modifier in invalid position
    let mod_res = press_keys(&ctx, &json!({"keys": "a+ctrl"}));
    assert!(mod_res.is_err());

    // 4. Valid combinations
    assert!(parse_key_combination("ctrl+c").is_ok());
    assert!(parse_key_combination("ctrl+shift+esc").is_ok());
    assert!(parse_key_combination("alt+f4").is_ok());
    assert!(parse_key_combination("enter").is_ok());
    assert!(parse_key_combination("backspace").is_ok());
}
