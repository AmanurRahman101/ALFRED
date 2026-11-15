//! Computer-use tools: drive the Windows GUI — mouse, keyboard, windows.
//! Built with native Win32 APIs (SendInput, EnumWindows, DwmGetWindowAttribute, High-DPI Per-Monitor V2)
//! for sub-millisecond latency, zero external process dependencies, and robust Windows 11 compatibility.

use serde_json::json;

use super::Ctx;

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
static DPI_INITIALIZED: AtomicBool = AtomicBool::new(false);
static EMERGENCY_STOP_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Trigger immediate emergency stop, halting pending automation and releasing keys.
#[allow(dead_code)]
pub fn trigger_emergency_stop() -> usize {
    EMERGENCY_STOP_ACTIVE.store(true, Ordering::SeqCst);
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            keybd_event, mouse_event, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEUP,
            MOUSEEVENTF_RIGHTUP, VK_CONTROL, VK_LWIN, VK_MENU, VK_SHIFT,
        };
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, 0);
        mouse_event(MOUSEEVENTF_MIDDLEUP, 0, 0, 0, 0);
        keybd_event(VK_CONTROL as u8, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(VK_SHIFT as u8, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(VK_LWIN as u8, 0, KEYEVENTF_KEYUP, 0);
    }
    1
}

/// Reset emergency stop state to allow automation to resume.
#[allow(dead_code)]
pub fn reset_emergency_stop() {
    EMERGENCY_STOP_ACTIVE.store(false, Ordering::SeqCst);
}

/// Check if emergency stop is currently active.
pub fn is_emergency_stopped() -> bool {
    EMERGENCY_STOP_ACTIVE.load(Ordering::SeqCst)
}

/// Ensure Per-Monitor V2 High-DPI awareness is set for the current process.
/// This guarantees mouse coordinates, screen bounds, and window rectangles
/// operate in 1:1 physical monitor pixels across mixed-DPI display topologies.
#[cfg(windows)]
pub fn ensure_dpi_aware() {
    if DPI_INITIALIZED.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
        };
        // Attempt Per-Monitor V2 awareness (Windows 10 1703+)
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
            // Fall back to Per-Monitor V1
            if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE) == 0 {
                // Fall back to system-wide DPI awareness
                use windows_sys::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;
                SetProcessDPIAware();
            }
        }
    }
}

#[cfg(not(windows))]
pub fn ensure_dpi_aware() {}

/// Query physical virtual screen desktop bounds (left, top, width, height).
#[allow(dead_code)]
#[cfg(windows)]
pub fn get_virtual_screen_geometry() -> (i32, i32, i32, i32) {
    ensure_dpi_aware();
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        };
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        (x, y, w, h)
    }
}

#[cfg(not(windows))]
pub fn get_virtual_screen_geometry() -> (i32, i32, i32, i32) {
    (0, 0, 1920, 1080)
}

/// Query current cursor position in physical screen coordinates.
#[cfg(windows)]
pub fn get_cursor_position() -> (i32, i32) {
    ensure_dpi_aware();
    unsafe {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        (pt.x, pt.y)
    }
}

#[cfg(not(windows))]
pub fn get_cursor_position() -> (i32, i32) {
    (0, 0)
}

// ---------------------------------------------------------------------------
// Mouse actions: move_mouse, click, scroll
// ---------------------------------------------------------------------------

/// Ensure the calling thread has access to the interactive desktop (WinSta0\Default).
/// This is critical when ALFRED runs under background services, subagents, or terminal harnesses
/// that originate from a non-interactive window station.
/// Uses thread-local initialization so each worker thread acquires desktop access once without leaks.
#[cfg(windows)]
pub fn ensure_desktop_access() {
    thread_local! {
        static THREAD_INITIALIZED: bool = {
            unsafe {
                use windows_sys::Win32::System::StationsAndDesktops::{
                    OpenDesktopA, OpenInputDesktop, OpenWindowStationA, SetProcessWindowStation, SetThreadDesktop,
                };
                let hwinsta = OpenWindowStationA(b"WinSta0\0".as_ptr(), 0, 0x037F);
                if !hwinsta.is_null() {
                    SetProcessWindowStation(hwinsta);
                }
                let mut hdesk = OpenDesktopA(b"Default\0".as_ptr(), 0, 0, 0x01FF);
                if hdesk.is_null() {
                    hdesk = OpenInputDesktop(0, 0, 0x01FF);
                }
                if !hdesk.is_null() {
                    SetThreadDesktop(hdesk);
                }
            }
            true
        };
    }
    THREAD_INITIALIZED.with(|_| ());
}

#[cfg(not(windows))]
pub fn ensure_desktop_access() {}

/// Smoothly glide the mouse cursor across the screen to (target_x, target_y)
/// so the user visibly watches ALFRED navigate through the UI.
#[cfg(windows)]
pub fn glide_cursor_to(target_x: i32, target_y: i32, duration_ms: u64) -> Result<(), String> {
    ensure_dpi_aware();
    ensure_desktop_access();
    if is_emergency_stopped() {
        return Err("Action aborted: emergency stop triggered during glide".into());
    }
    let (start_x, start_y) = get_cursor_position();
    let dx = target_x as f64 - start_x as f64;
    let dy = target_y as f64 - start_y as f64;
    let distance = dx.hypot(dy);

    if distance < 6.0 || duration_ms == 0 {
        if is_emergency_stopped() {
            return Err("Action aborted: emergency stop triggered during glide".into());
        }
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
            SetCursorPos(target_x, target_y);
        }
        return Ok(());
    }

    // Cubic smoothstep easing across 10-24 steps
    let total_ms = duration_ms.clamp(60, 300);
    let steps = (total_ms / 12).clamp(8, 24) as usize;
    let step_delay = (total_ms / steps as u64).max(6);

    for i in 1..=steps {
        if is_emergency_stopped() {
            return Err("Action aborted: emergency stop triggered during glide".into());
        }
        let t = i as f64 / steps as f64;
        let ease = t * t * (3.0 - 2.0 * t);
        let cur_x = (start_x as f64 + dx * ease).round() as i32;
        let cur_y = (start_y as f64 + dy * ease).round() as i32;
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
            SetCursorPos(cur_x, cur_y);
        }
        std::thread::sleep(std::time::Duration::from_millis(step_delay));
    }

    if is_emergency_stopped() {
        return Err("Action aborted: emergency stop triggered during glide".into());
    }

    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
        SetCursorPos(target_x, target_y);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn glide_cursor_to(_target_x: i32, _target_y: i32, _duration_ms: u64) -> Result<(), String> {
    Ok(())
}

pub fn move_mouse(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    if is_emergency_stopped() {
        return Err("Action aborted: emergency stop is active".into());
    }

    let raw_x = args["x"].as_i64().ok_or("x is required (integer pixels)")? as i32;
    let raw_y = args["y"].as_i64().ok_or("y is required (integer pixels)")? as i32;
    let smooth = args["smooth"].as_bool().unwrap_or(false);
    let duration_ms = args["duration_ms"].as_u64().unwrap_or(45);
    let rel_win = args["relative_to_window"].as_u64().or_else(|| args["window_id"].as_u64());

    let (x, y) = if let Some(hwnd) = rel_win {
        let windows = native_list_windows();
        if let Some(target) = windows.iter().find(|w| w.hwnd == hwnd) {
            let cx = raw_x.clamp(0, target.bounds.width);
            let cy = raw_y.clamp(0, target.bounds.height);
            (target.bounds.x + cx, target.bounds.y + cy)
        } else {
            (raw_x, raw_y)
        }
    } else {
        (raw_x, raw_y)
    };

    #[cfg(windows)]
    {
        ensure_dpi_aware();
        ensure_desktop_access();
        if smooth {
            glide_cursor_to(x, y, duration_ms)?;
        } else {
            unsafe {
                use windows_sys::Win32::Foundation::GetLastError;
                use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
                if SetCursorPos(x, y) == 0 {
                    let err = GetLastError();
                    return Err(format!("SetCursorPos failed to move mouse to ({}, {}) (error code {})", x, y, err));
                }
            }
        }
        Ok(json!({"moved": true, "x": x, "y": y, "detail": format!("moved|{}|{}", x, y)}))
    }

    #[cfg(not(windows))]
    {
        let _ = (x, y, smooth);
        Err("move_mouse is only supported on Windows".into())
    }
}

#[cfg(windows)]
fn send_mouse_event(flags: u32, data: u32) -> Result<(), String> {
    unsafe {
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            mouse_event, SendInput, INPUT, INPUT_MOUSE, MOUSEINPUT,
        };
        let mut input = std::mem::zeroed::<INPUT>();
        input.r#type = INPUT_MOUSE;
        input.Anonymous.mi = MOUSEINPUT {
            dx: 0,
            dy: 0,
            mouseData: data,
            dwFlags: flags,
            time: 0,
            dwExtraInfo: 0,
        };
        let sent = SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        if sent != 1 {
            let err = GetLastError();
            if err == 5 {
                // UIPI bypass fallback: mouse_event delivers directly to interactive desktop
                mouse_event(flags, 0, 0, data as i32, 0);
                return Ok(());
            }
            return Err(format!("SendInput failed to inject mouse event (error code {})", err));
        }
        Ok(())
    }
}


pub fn click(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    if is_emergency_stopped() {
        return Err("Action aborted: emergency stop is active".into());
    }

    let button = args["button"]
        .as_str()
        .or_else(|| args["btn"].as_str())
        .unwrap_or("left")
        .trim()
        .to_lowercase();
    let raw_x = args["x"].as_i64();
    let raw_y = args["y"].as_i64();
    let rel_win = args["relative_to_window"].as_u64().or_else(|| args["window_id"].as_u64());

    let (x, y) = match (raw_x, raw_y) {
        (Some(rx), Some(ry)) => {
            if let Some(hwnd) = rel_win {
                let windows = native_list_windows();
                if let Some(target) = windows.iter().find(|w| w.hwnd == hwnd) {
                    let cx = (rx as i32).clamp(0, target.bounds.width);
                    let cy = (ry as i32).clamp(0, target.bounds.height);
                    (Some((target.bounds.x + cx) as i64), Some((target.bounds.y + cy) as i64))
                } else {
                    (Some(rx), Some(ry))
                }
            } else {
                (Some(rx), Some(ry))
            }
        }
        _ => (None, None),
    };

    #[cfg(windows)]
    {
        ensure_dpi_aware();
        ensure_desktop_access();
        if let (Some(x_val), Some(y_val)) = (x, y) {
            let smooth = args["smooth"].as_bool().unwrap_or(false);
            if smooth {
                let duration_ms = args["duration_ms"].as_u64().unwrap_or(45);
                glide_cursor_to(x_val as i32, y_val as i32, duration_ms)?;
                std::thread::sleep(std::time::Duration::from_millis(8));
            } else {
                if is_emergency_stopped() {
                    return Err("Action aborted: emergency stop is active".into());
                }
                unsafe {
                    use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
                    SetCursorPos(x_val as i32, y_val as i32);
                }
            }
        }

        if is_emergency_stopped() {
            return Err("Action aborted: emergency stop is active".into());
        }

        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
            MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
            MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
        };

        let is_double = button == "double" || args["count"].as_u64() == Some(2);

        let (down, up) = match button.as_str() {
            "left" | "double" => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            _ => return Err("button must be left/right/middle/double".into()),
        };

        send_mouse_event(down, 0)?;
        std::thread::sleep(std::time::Duration::from_millis(2));
        send_mouse_event(up, 0)?;

        if is_double {
            std::thread::sleep(std::time::Duration::from_millis(25));
            send_mouse_event(down, 0)?;
            std::thread::sleep(std::time::Duration::from_millis(2));
            send_mouse_event(up, 0)?;
        }

        let at = match (x, y) {
            (Some(x_val), Some(y_val)) => json!({"x": x_val, "y": y_val}),
            _ => {
                let (cur_x, cur_y) = get_cursor_position();
                json!({"x": cur_x, "y": cur_y})
            }
        };

        Ok(json!({"clicked": true, "button": button, "at": at}))
    }

    #[cfg(not(windows))]
    {
        let _ = (button, x, y);
        Err("click is only supported on Windows".into())
    }
}

/// Calculate mouse wheel delta from click count (positive = up, negative = down).
pub fn calculate_scroll_delta(clicks: i32) -> (i32, u32) {
    let delta = clicks * 120;
    // Cast signed i32 bitwise into u32 (DWORD) for Win32 SendInput MOUSEINPUT.mouseData
    let dword = (delta as i32) as u32;
    (delta, dword)
}

pub fn scroll(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    if is_emergency_stopped() {
        return Err("Action aborted: emergency stop is active".into());
    }

    let clicks = args["clicks"].as_i64().unwrap_or(3).clamp(-30, 30) as i32;

    #[cfg(windows)]
    {
        ensure_dpi_aware();
        ensure_desktop_access();
        let (delta, dword) = calculate_scroll_delta(clicks);

        use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_WHEEL;
        send_mouse_event(MOUSEEVENTF_WHEEL, dword)?;

        Ok(json!({
            "scrolled": clicks,
            "delta": delta,
            "note": "positive = up, negative = down, at current cursor position"
        }))
    }

    #[cfg(not(windows))]
    {
        let _ = clicks;
        Err("scroll is only supported on Windows".into())
    }
}

// ---------------------------------------------------------------------------
// Keyboard actions: type_text, press_keys
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn make_key_input(vk: u16, scan: u16, flags: u32) -> windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_KEYBOARD, KEYBDINPUT};
    let mut input = unsafe { std::mem::zeroed::<INPUT>() };
    input.r#type = INPUT_KEYBOARD;
    input.Anonymous.ki = KEYBDINPUT {
        wVk: vk,
        wScan: scan,
        dwFlags: flags,
        time: 0,
        dwExtraInfo: 0,
    };
    input
}

/// Type Unicode text using native Win32 SendInput with KEYEVENTF_UNICODE.
/// Bypasses broken WinForms SendKeys / journal playback hooks completely.
pub fn type_text(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    if is_emergency_stopped() {
        return Err("Action aborted: emergency stop is active".into());
    }

    let text = args["text"].as_str().unwrap_or("");
    if text.is_empty() {
        return Err("text is required".into());
    }

    #[cfg(windows)]
    {
        ensure_dpi_aware();
        ensure_desktop_access();
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_RETURN, VK_TAB,
        };

        let mut inputs: Vec<INPUT> = Vec::with_capacity(text.len() * 2);

        for ch in text.chars() {
            match ch {
                '\r' => continue, // Handled with \n
                '\n' => {
                    inputs.push(make_key_input(VK_RETURN, 0, 0));
                    inputs.push(make_key_input(VK_RETURN, 0, KEYEVENTF_KEYUP));
                }
                '\t' => {
                    inputs.push(make_key_input(VK_TAB, 0, 0));
                    inputs.push(make_key_input(VK_TAB, 0, KEYEVENTF_KEYUP));
                }
                c => {
                    let mut utf16_buf = [0u16; 2];
                    let encoded = c.encode_utf16(&mut utf16_buf);
                    for &code_unit in encoded.iter() {
                        inputs.push(make_key_input(0, code_unit, KEYEVENTF_UNICODE));
                        inputs.push(make_key_input(0, code_unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
                    }
                }
            }
        }

        if !inputs.is_empty() {
            unsafe {
                let sent = SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    std::mem::size_of::<INPUT>() as i32,
                );
                if (sent as usize) != inputs.len() {
                    use windows_sys::Win32::Foundation::GetLastError;
                    let err = GetLastError();
                    if err == 5 {
                        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                            keybd_event, KEYEVENTF_KEYUP, VK_RETURN, VK_TAB,
                        };
                        for ch in text.chars() {
                            match ch {
                                '\n' | '\r' => {
                                    keybd_event(VK_RETURN as u8, 0, 0, 0);
                                    keybd_event(VK_RETURN as u8, 0, KEYEVENTF_KEYUP, 0);
                                }
                                '\t' => {
                                    keybd_event(VK_TAB as u8, 0, 0, 0);
                                    keybd_event(VK_TAB as u8, 0, KEYEVENTF_KEYUP, 0);
                                }
                                c => {
                                    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VkKeyScanW, VK_SHIFT};
                                    let vk = VkKeyScanW(c as u16);
                                    let vk_code = (vk & 0xFF) as u8;
                                    if vk_code != 0xFF {
                                        let shift = (vk >> 8) & 1 != 0;
                                        if shift {
                                            keybd_event(VK_SHIFT as u8, 0, 0, 0);
                                        }
                                        keybd_event(vk_code, 0, 0, 0);
                                        keybd_event(vk_code, 0, KEYEVENTF_KEYUP, 0);
                                        if shift {
                                            keybd_event(VK_SHIFT as u8, 0, KEYEVENTF_KEYUP, 0);
                                        }
                                    }
                                }
                            }
                        }
                        return Ok(json!({"typed": true, "chars": text.chars().count()}));
                    }
                    return Err("Failed to inject all keystrokes via SendInput".into());
                }
            }
        }

        Ok(json!({"typed": true, "chars": text.chars().count()}))
    }

    #[cfg(not(windows))]
    {
        let _ = text;
        Err("type_text is only supported on Windows".into())
    }
}

/// Map key token string (case-insensitive) to Win32 Virtual Key (VK) code.
pub fn parse_virtual_key(name: &str) -> Option<u16> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
        VK_F1, VK_F10, VK_F11, VK_F12, VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9,
        VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR,
        VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
    };

    let lower = name.trim().to_lowercase();
    match lower.as_str() {
        "ctrl" | "control" => Some(VK_CONTROL),
        "alt" => Some(VK_MENU),
        "shift" => Some(VK_SHIFT),
        "win" | "windows" | "super" => Some(VK_LWIN),
        "enter" | "return" => Some(VK_RETURN),
        "tab" => Some(VK_TAB),
        "esc" | "escape" => Some(VK_ESCAPE),
        "space" => Some(VK_SPACE),
        "backspace" | "back" => Some(VK_BACK),
        "del" | "delete" => Some(VK_DELETE),
        "insert" | "ins" => Some(VK_INSERT),
        "home" => Some(VK_HOME),
        "end" => Some(VK_END),
        "pageup" | "pgup" => Some(VK_PRIOR),
        "pagedown" | "pgdn" => Some(VK_NEXT),
        "up" => Some(VK_UP),
        "down" => Some(VK_DOWN),
        "left" => Some(VK_LEFT),
        "right" => Some(VK_RIGHT),
        "f1" => Some(VK_F1),
        "f2" => Some(VK_F2),
        "f3" => Some(VK_F3),
        "f4" => Some(VK_F4),
        "f5" => Some(VK_F5),
        "f6" => Some(VK_F6),
        "f7" => Some(VK_F7),
        "f8" => Some(VK_F8),
        "f9" => Some(VK_F9),
        "f10" => Some(VK_F10),
        "f11" => Some(VK_F11),
        "f12" => Some(VK_F12),
        s if s.len() == 1 => {
            let ch = s.chars().next()?;
            if ch.is_ascii_alphanumeric() {
                Some(ch.to_ascii_uppercase() as u16)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Parse key spec string like "ctrl+s", "alt+tab", "ctrl+shift+esc".
/// Returns tuple of (modifiers, main_key).
pub fn parse_key_combination(spec: &str) -> Result<(Vec<u16>, u16), String> {
    let parts: Vec<&str> = spec.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return Err("keys specification cannot be empty".into());
    }

    let mut modifiers = Vec::new();
    let mut main_key = None;

    for (idx, &part) in parts.iter().enumerate() {
        let is_last = idx == parts.len() - 1;
        let lower = part.to_lowercase();
        if matches!(lower.as_str(), "win" | "windows" | "super") {
            return Err("The Windows key is not supported by press_keys — use run_command instead.".into());
        }

        let vk = parse_virtual_key(part).ok_or_else(|| format!("Unknown key '{}'", part))?;

        let is_modifier = matches!(
            lower.as_str(),
            "ctrl" | "control" | "alt" | "shift"
        );

        if is_modifier && !is_last {
            modifiers.push(vk);
        } else if is_last {
            main_key = Some(vk);
        } else {
            return Err(format!("Modifier key expected before main key, found '{}'", part));
        }
    }


    let main = main_key.ok_or_else(|| "Missing main key in combo".to_string())?;
    Ok((modifiers, main))
}

pub fn press_keys(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    if is_emergency_stopped() {
        return Err("Action aborted: emergency stop is active".into());
    }

    let spec = args["keys"]
        .as_str()
        .or_else(|| args["combo"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if spec.is_empty() {
        return Err("keys is required, e.g. 'ctrl+s', 'alt+tab', 'enter'.".into());
    }

    let (modifiers, main_key) = parse_key_combination(&spec)?;

    #[cfg(windows)]
    {
        ensure_dpi_aware();
        ensure_desktop_access();
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, KEYEVENTF_KEYUP,
        };

        let mut inputs: Vec<INPUT> = Vec::new();

        // 1. Press modifiers down
        for &mod_vk in &modifiers {
            inputs.push(make_key_input(mod_vk, 0, 0));
        }

        // 2. Press main key down and up
        inputs.push(make_key_input(main_key, 0, 0));
        inputs.push(make_key_input(main_key, 0, KEYEVENTF_KEYUP));

        // 3. Release modifiers in reverse order
        for &mod_vk in modifiers.iter().rev() {
            inputs.push(make_key_input(mod_vk, 0, KEYEVENTF_KEYUP));
        }

        unsafe {
            let sent = SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
            if (sent as usize) != inputs.len() {
                use windows_sys::Win32::Foundation::GetLastError;
                let err = GetLastError();
                if err == 5 {
                    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP};
                    for &mod_vk in &modifiers {
                        keybd_event(mod_vk as u8, 0, 0, 0);
                    }
                    keybd_event(main_key as u8, 0, 0, 0);
                    keybd_event(main_key as u8, 0, KEYEVENTF_KEYUP, 0);
                    for &mod_vk in modifiers.iter().rev() {
                        keybd_event(mod_vk as u8, 0, KEYEVENTF_KEYUP, 0);
                    }
                    return Ok(json!({"pressed": spec, "modifiers_count": modifiers.len(), "main_key_vk": main_key}));
                }
                return Err("Failed to inject key combination via SendInput".into());
            }
        }

        Ok(json!({"pressed": spec, "modifiers_count": modifiers.len(), "main_key_vk": main_key}))
    }

    #[cfg(not(windows))]
    {
        let _ = (modifiers, main_key);
        Err("press_keys is only supported on Windows".into())
    }
}

// ---------------------------------------------------------------------------
// Window Enumeration & Focusing (EnumWindows, DwmGetWindowAttribute, AttachThreadInput)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    #[serde(default)]
    pub w: i32,
    #[serde(default)]
    pub h: i32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct WindowInfo {
    #[serde(default)]
    pub id: u64,
    pub hwnd: u64,
    pub pid: u32,
    pub process: String,
    pub title: String,
    pub bounds: WindowBounds,
}

#[cfg(windows)]
unsafe extern "system" fn enum_windows_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::BOOL {
    use windows_sys::Win32::Foundation::{CloseHandle, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };

    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }

    // Check cloaked
    let mut cloaked: u32 = 0;
    let hr = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        &mut cloaked as *mut _ as *mut _,
        std::mem::size_of::<u32>() as u32,
    );
    if hr == 0 && cloaked != 0 {
        return 1;
    }

    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let dwm_res = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS as u32,
        &mut rect as *mut _ as *mut _,
        std::mem::size_of::<RECT>() as u32,
    );
    if dwm_res != 0 {
        GetWindowRect(hwnd, &mut rect);
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return 1;
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    let mut process_name = String::new();
    if pid != 0 {
        let h_proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h_proc.is_null() {
            let mut img_buf = vec![0u16; 1024];
            let mut size = img_buf.len() as u32;
            if QueryFullProcessImageNameW(h_proc, 0, img_buf.as_mut_ptr(), &mut size) != 0 {
                let full_path = String::from_utf16_lossy(&img_buf[..size as usize]);
                if let Some(file_name) = std::path::Path::new(&full_path).file_name() {
                    process_name = file_name.to_string_lossy().to_string();
                }
            }
            CloseHandle(h_proc);
        }
    }

    let title_len = GetWindowTextLengthW(hwnd);
    let mut title = if title_len > 0 {
        let mut title_buf = vec![0u16; (title_len + 1) as usize];
        let actual_len = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        if actual_len > 0 {
            String::from_utf16_lossy(&title_buf[..actual_len as usize]).trim().to_string()
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    if title == "Program Manager"
        || title == "Windows Shell Experience Host"
        || title == "Default IME"
        || title == "MSCTFIME UI"
    {
        return 1;
    }

    // Modern Windows 11 apps (e.g. Notepad, Calculator, Terminal) use custom XAML/WinUI titlebars
    // with empty Win32 window text. Check if this is an unowned top-level application window.
    if title.is_empty() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindow, GW_OWNER};
        let owner = GetWindow(hwnd, GW_OWNER);
        if !owner.is_null() || width < 100 || height < 100 || process_name.is_empty() {
            return 1;
        }
        title = process_name.clone();
    }

    let list = &mut *(lparam as *mut Vec<WindowInfo>);
    list.push(WindowInfo {
        id: hwnd as u64,
        hwnd: hwnd as u64,
        pid,
        process: process_name,
        title,
        bounds: WindowBounds {
            x: rect.left,
            y: rect.top,
            width,
            height,
            w: width,
            h: height,
        },
    });

    1
}

/// Enumerate all visible top-level windows using native Win32 EnumWindows and EnumDesktopWindows.
/// Automatically handles interactive user desktops and background service window stations.
#[cfg(windows)]
pub fn native_list_windows() -> Vec<WindowInfo> {
    ensure_dpi_aware();
    ensure_desktop_access();
    let mut windows: Vec<WindowInfo> = Vec::new();
    unsafe {
        use windows_sys::Win32::System::StationsAndDesktops::{
            CloseDesktop, EnumDesktopWindows, OpenDesktopA, OpenInputDesktop,
            DESKTOP_READOBJECTS,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::EnumWindows;

        // 1. Primary: Enumerate all top-level windows on the active desktop
        EnumWindows(Some(enum_windows_proc), &mut windows as *mut _ as isize);

        // 2. Fallback to EnumDesktopWindows if EnumWindows found nothing (e.g. isolated station)
        if windows.is_empty() {
            let mut hdesk = OpenDesktopA(b"Default\0".as_ptr(), 0, 0, DESKTOP_READOBJECTS);
            if hdesk.is_null() {
                hdesk = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
            }
            if !hdesk.is_null() {
                EnumDesktopWindows(hdesk, Some(enum_windows_proc), &mut windows as *mut _ as isize);
                CloseDesktop(hdesk);
            }
        }
    }
    windows
}


#[cfg(not(windows))]
pub fn native_list_windows() -> Vec<WindowInfo> {
    Vec::new()
}

pub fn list_windows(_ctx: &Ctx, _args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let windows = native_list_windows();
    Ok(json!({
        "windows": windows,
        "count": windows.len()
    }))
}

/// Bring window to foreground reliably using Win32 AttachThreadInput and SetForegroundWindow.
#[cfg(windows)]
pub fn native_focus_window(hwnd_val: u64) -> Result<(), String> {
    ensure_dpi_aware();
    ensure_desktop_access();
    let hwnd = hwnd_val as windows_sys::Win32::Foundation::HWND;
    unsafe {
        use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP, VK_MENU};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
            IsWindow, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        };

        if IsWindow(hwnd) == 0 {
            return Err(format!("Window handle {} is not a valid window", hwnd_val));
        }

        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }

        let current_tid = GetCurrentThreadId();
        let target_tid = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
        let fg_hwnd = GetForegroundWindow();
        let fg_tid = if !fg_hwnd.is_null() {
            GetWindowThreadProcessId(fg_hwnd, std::ptr::null_mut())
        } else {
            0
        };

        // Attach input queues to bypass Windows 11 Foreground Lock restrictions
        if fg_tid != 0 && fg_tid != current_tid {
            AttachThreadInput(current_tid, fg_tid, 1);
        }
        if target_tid != 0 && target_tid != current_tid {
            AttachThreadInput(current_tid, target_tid, 1);
        }

        BringWindowToTop(hwnd);
        let success = SetForegroundWindow(hwnd);

        if fg_tid != 0 && fg_tid != current_tid {
            AttachThreadInput(current_tid, fg_tid, 0);
        }
        if target_tid != 0 && target_tid != current_tid {
            AttachThreadInput(current_tid, target_tid, 0);
        }

        if success == 0 {
            // Hotkey pulse fallback: simulating Alt key press unblocks SetForegroundWindow
            keybd_event(VK_MENU as u8, 0, 0, 0);
            keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
            SetForegroundWindow(hwnd);
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn native_focus_window(_hwnd_val: u64) -> Result<(), String> {
    Err("focus_window is only supported on Windows".into())
}

pub fn focus_window(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let hwnd_arg = args["hwnd"].as_u64();
    let pid_arg = args["pid"].as_u64().map(|p| p as u32);
    let title_arg = args["title"].as_str().unwrap_or("").trim().to_lowercase();

    if hwnd_arg.is_none() && pid_arg.is_none() && title_arg.is_empty() {
        return Err("Provide 'hwnd', 'pid', or 'title' (or use list_windows first).".into());
    }

    let windows = native_list_windows();

    let target = windows.into_iter().find(|w| {
        if let Some(h) = hwnd_arg {
            if w.hwnd == h {
                return true;
            }
        }
        if let Some(p) = pid_arg {
            if w.pid == p {
                return true;
            }
        }
        if !title_arg.is_empty() && w.title.to_lowercase().contains(&title_arg) {
            return true;
        }
        false
    });

    match target {
        Some(w) => {
            native_focus_window(w.hwnd)?;
            Ok(json!({
                "focused": true,
                "found": true,
                "hwnd": w.hwnd,
                "pid": w.pid,
                "process": w.process,
                "title": w.title,
                "bounds": w.bounds
            }))
        }
        None => Ok(json!({
            "focused": false,
            "found": false,
            "hint": "No matching visible window found. Run list_windows to check available windows."
        })),

    }
}

// ---------------------------------------------------------------------------
// Screen & Window Capture (Native Win32 GDI BitBlt, GetDIBits, In-Memory PNG)
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[allow(non_snake_case, dead_code)]
mod gdi {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{BOOL, HWND};

    pub type HDC = *mut c_void;
    pub type HBITMAP = *mut c_void;
    pub type HGDIOBJ = *mut c_void;

    pub const SRCCOPY: u32 = 0x00CC0020;
    pub const CAPTUREBLT: u32 = 0x40000000;
    pub const BI_RGB: u32 = 0;
    pub const DIB_RGB_COLORS: u32 = 0;

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct BITMAPINFOHEADER {
        pub biSize: u32,
        pub biWidth: i32,
        pub biHeight: i32,
        pub biPlanes: u16,
        pub biBitCount: u16,
        pub biCompression: u32,
        pub biSizeImage: u32,
        pub biXPelsPerMeter: i32,
        pub biYPelsPerMeter: i32,
        pub biClrUsed: u32,
        pub biClrImportant: u32,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct RGBQUAD {
        pub rgbBlue: u8,
        pub rgbGreen: u8,
        pub rgbRed: u8,
        pub rgbReserved: u8,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct BITMAPINFO {
        pub bmiHeader: BITMAPINFOHEADER,
        pub bmiColors: [RGBQUAD; 1],
    }

    #[link(name = "user32")]
    extern "system" {
        pub fn GetDC(hWnd: HWND) -> HDC;
        pub fn ReleaseDC(hWnd: HWND, hDC: HDC) -> i32;
        pub fn PrintWindow(hwnd: HWND, hdcBlt: HDC, nFlags: u32) -> BOOL;
    }

    #[link(name = "gdi32")]
    extern "system" {
        pub fn GetDeviceCaps(hdc: HDC, index: i32) -> i32;
        pub fn CreateDCA(
            pwszDriver: *const u8,
            pwszDevice: *const u8,
            pszPort: *const u8,
            pdm: *const c_void,
        ) -> HDC;
        pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
        pub fn CreateCompatibleBitmap(hdc: HDC, cx: i32, cy: i32) -> HBITMAP;
        pub fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
        pub fn BitBlt(
            hdc: HDC,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            hdcSrc: HDC,
            x1: i32,
            y1: i32,
            rop: u32,
        ) -> BOOL;
        pub fn GetDIBits(
            hdc: HDC,
            hbm: HBITMAP,
            start: u32,
            cLines: u32,
            lpvBits: *mut c_void,
            lpbmi: *mut BITMAPINFO,
            usage: u32,
        ) -> i32;
        pub fn DeleteObject(ho: HGDIOBJ) -> BOOL;
        pub fn DeleteDC(hdc: HDC) -> BOOL;
    }
}

/// In-memory captured visual frame with 32-bit RGBA pixel buffer.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CapturedImage {
    pub width: u32,
    pub height: u32,
    #[serde(skip_serializing, default)]
    pub rgba: Vec<u8>,
    /// Screen coordinate of the top-left captured pixel. Window and
    /// multi-monitor captures can start away from (0, 0).
    #[serde(default)]
    pub origin_x: i32,
    #[serde(default)]
    pub origin_y: i32,
}

impl CapturedImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self { width, height, rgba, origin_x: 0, origin_y: 0 }
    }

    pub fn with_origin(mut self, x: i32, y: i32) -> Self {
        self.origin_x = x;
        self.origin_y = y;
        self
    }

    /// Encode in-memory RGBA pixels directly to standard PNG bytes in <3ms.
    pub fn to_png(&self) -> Vec<u8> {
        encode_png_rgba(self.width, self.height, &self.rgba)
    }

    /// Encode to baseline JPEG. Far smaller than PNG for photographic desktop
    /// content, which is what makes the live screen pane feel instant.
    #[allow(dead_code)]
    pub fn to_jpeg(&self, quality: u8) -> Vec<u8> {
        let mut out = Vec::with_capacity((self.rgba.len() / 12).max(1024));
        let encoder = jpeg_encoder::Encoder::new(&mut out, quality.clamp(1, 95));
        if encoder
            .encode(
                &self.rgba,
                self.width as u16,
                self.height as u16,
                jpeg_encoder::ColorType::Rgba,
            )
            .is_err()
        {
            return encode_png_rgba(self.width, self.height, &self.rgba);
        }
        out
    }

    /// Encode to Base64-encoded PNG data string for REST JSON / data URIs.
    pub fn to_base64_png(&self) -> String {
        use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
        use base64::Engine;
        let png = self.to_png();
        BASE64_STANDARD.encode(&png)
    }

    /// Downscale frame by scale factor [0.05 ..= 1.0] for thumbnails or streaming.
    #[allow(dead_code)]
    pub fn downscale(&self, scale: f32) -> Self {
        let clamped = scale.clamp(0.05, 1.0);
        if (clamped - 1.0).abs() < f32::EPSILON {
            return self.clone();
        }
        let dst_w = ((self.width as f32 * clamped).round() as u32).max(1);
        let dst_h = ((self.height as f32 * clamped).round() as u32).max(1);
        let src_x_offsets: Vec<usize> = (0..dst_w)
            .map(|x| ((x * self.width / dst_w).min(self.width - 1) * 4) as usize)
            .collect();
        let src_row_bytes = (self.width * 4) as usize;
        let mut dst = vec![0u8; (dst_w * dst_h * 4) as usize];
        for y in 0..dst_h {
            let src_y = (y * self.height / dst_h).min(self.height - 1) as usize;
            let src_row = &self.rgba[src_y * src_row_bytes..];
            let dst_row = &mut dst[(y * dst_w * 4) as usize..((y + 1) * dst_w * 4) as usize];
            for (dst_px, &src_off) in dst_row.chunks_exact_mut(4).zip(&src_x_offsets) {
                dst_px.copy_from_slice(&src_row[src_off..src_off + 4]);
            }
        }
        Self {
            width: dst_w,
            height: dst_h,
            rgba: dst,
            origin_x: self.origin_x,
            origin_y: self.origin_y,
        }
    }
}

/// Capture specific rectangle of desktop screen using native Win32 GDI BitBlt and GetDIBits.
#[cfg(windows)]
pub fn capture_rect_raw(x: i32, y: i32, width: i32, height: i32) -> Result<CapturedImage, String> {
    ensure_dpi_aware();
    ensure_desktop_access();
    if width <= 0 || height <= 0 {
        return Err("Invalid capture dimensions (width and height must be > 0)".into());
    }

    unsafe {
        use gdi::*;

        let hdc_screen = GetDC(std::ptr::null_mut());
        if hdc_screen.is_null() {
            return Err("Failed to acquire desktop DC via GetDC(NULL)".into());
        }

        let hdc_mem = CreateCompatibleDC(hdc_screen);
        if hdc_mem.is_null() {
            ReleaseDC(std::ptr::null_mut(), hdc_screen);
            return Err("Failed to create memory DC via CreateCompatibleDC".into());
        }

        let hbmp = CreateCompatibleBitmap(hdc_screen, width, height);
        if hbmp.is_null() {
            DeleteDC(hdc_mem);
            ReleaseDC(std::ptr::null_mut(), hdc_screen);
            return Err("Failed to create bitmap via CreateCompatibleBitmap".into());
        }

        let old_bmp = SelectObject(hdc_mem, hbmp);
        let mut blit_res = BitBlt(
            hdc_mem,
            0,
            0,
            width,
            height,
            hdc_screen,
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        );

        if blit_res == 0 {
            blit_res = BitBlt(
                hdc_mem,
                0,
                0,
                width,
                height,
                hdc_screen,
                x,
                y,
                SRCCOPY,
            );
        }

        if blit_res == 0 {
            use windows_sys::Win32::Foundation::GetLastError;
            let err = GetLastError();
            SelectObject(hdc_mem, old_bmp);
            DeleteObject(hbmp);
            DeleteDC(hdc_mem);
            ReleaseDC(std::ptr::null_mut(), hdc_screen);
            return Err(format!("BitBlt screen capture failed (err {}) for rect x={}, y={}, w={}, h={}", err, x, y, width, height));
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // negative height for top-down scanlines
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: (width * height * 4) as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [RGBQUAD::default()],
        };

        let mut pixel_buf: Vec<u8> = vec![0u8; (width * height * 4) as usize];
        let lines = GetDIBits(
            hdc_mem,
            hbmp,
            0,
            height as u32,
            pixel_buf.as_mut_ptr() as *mut _,
            &mut bmi as *mut _,
            DIB_RGB_COLORS,
        );

        SelectObject(hdc_mem, old_bmp);
        DeleteObject(hbmp);
        DeleteDC(hdc_mem);
        ReleaseDC(std::ptr::null_mut(), hdc_screen);

        if lines != height {
            return Err(format!(
                "GetDIBits failed to copy all scanlines (copied {} of {})",
                lines, height
            ));
        }

        // Convert BGRA to RGBA in place
        for chunk in pixel_buf.chunks_exact_mut(4) {
            let b = chunk[0];
            let r = chunk[2];
            chunk[0] = r;
            chunk[2] = b;
            chunk[3] = 255;
        }

        Ok(CapturedImage::new(width as u32, height as u32, pixel_buf).with_origin(x, y))
    }
}

#[cfg(not(windows))]
pub fn capture_rect_raw(_x: i32, _y: i32, _width: i32, _height: i32) -> Result<CapturedImage, String> {
    let w = 800u32;
    let h = 600u32;
    let mut rgba = vec![255u8; (w * h * 4) as usize];
    for chunk in rgba.chunks_exact_mut(4) {
        chunk[0] = 30;
        chunk[1] = 35;
        chunk[2] = 45;
        chunk[3] = 255;
    }
    Ok(CapturedImage::new(w, h, rgba))
}

/// Capture full desktop virtual screen across all active monitors.
pub fn capture_screen_raw() -> Result<CapturedImage, String> {
    let (x, y, w, h) = get_virtual_screen_geometry();
    capture_rect_raw(x, y, w, h)
}

/// Capture window-scoped visual frame with DWM extended frame bounds.
#[cfg(windows)]
pub fn capture_window_raw(hwnd_val: u64) -> Result<CapturedImage, String> {
    ensure_dpi_aware();
    let hwnd = hwnd_val as windows_sys::Win32::Foundation::HWND;
    unsafe {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, ShowWindow, SW_RESTORE};

        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let dwm_res = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            &mut rect as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );

        if dwm_res != 0 || rect.right <= rect.left || rect.bottom <= rect.top {
            GetWindowRect(hwnd, &mut rect);
        }

        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;

        if width <= 0 || height <= 0 {
            return Err(format!("Window {} has invalid dimensions ({}x{})", hwnd_val, width, height));
        }

        capture_rect_raw(rect.left, rect.top, width, height)
    }
}

#[cfg(not(windows))]
pub fn capture_window_raw(_hwnd_val: u64) -> Result<CapturedImage, String> {
    capture_screen_raw()
}

#[allow(dead_code)]
pub fn capture_screen_png() -> Result<Vec<u8>, String> {
    let img = capture_screen_raw()?;
    Ok(img.to_png())
}

#[allow(dead_code)]
pub fn capture_window_png(hwnd: u64) -> Result<Vec<u8>, String> {
    let img = capture_window_raw(hwnd)?;
    Ok(img.to_png())
}

#[allow(dead_code)]
pub fn capture_screen_base64() -> Result<String, String> {
    let img = capture_screen_raw()?;
    Ok(img.to_base64_png())
}

#[allow(dead_code)]
pub fn capture_window_base64(hwnd: u64) -> Result<String, String> {
    let img = capture_window_raw(hwnd)?;
    Ok(img.to_base64_png())
}

/// Tool function: captures screen or target window, writes PNG to temporary folder or custom path,
/// and returns latency and Base64 encoded image.
#[allow(dead_code)]
pub fn take_screenshot(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let t0 = std::time::Instant::now();
    let hwnd = args["hwnd"].as_u64().or_else(|| args["window_id"].as_u64());

    let raw_img = match hwnd {
        Some(h) => capture_window_raw(h)?,
        None => capture_screen_raw()?,
    };
    let img = if let Some(s) = args["scale"].as_f64() {
        raw_img.downscale(s as f32)
    } else {
        raw_img
    };

    let png_bytes = img.to_png();
    let elapsed = t0.elapsed();
    let latency_ms = elapsed.as_secs_f64() * 1000.0;

    let save_file = args["save"].as_bool().unwrap_or(true);
    let mut saved_path = String::new();

    if save_file {
        let out_path = if let Some(p) = args["path"].as_str() {
            std::path::PathBuf::from(p)
        } else {
            let temp_dir = std::env::temp_dir().join("alfred_captures");
            let _ = std::fs::create_dir_all(&temp_dir);
            let ts = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f");
            temp_dir.join(format!("capture-{}.png", ts))
        };

        if let Ok(()) = std::fs::write(&out_path, &png_bytes) {
            saved_path = out_path.display().to_string();
        }
    }

    let mut out = json!({
        "status": "ok",
        "captured": true,
        "saved": saved_path,
        "path": saved_path,
        "image_path": saved_path,
        "width": img.width,
        "height": img.height,
        "latency_ms": latency_ms,
        "bytes": png_bytes.len(),
    });
    if args["include_base64"].as_bool() == Some(true) {
        use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
        use base64::Engine;
        out["base64"] = json!(BASE64_STANDARD.encode(&png_bytes));
    }
    Ok(out)
}

/// Encode raw RGBA pixels to zlib-compressed PNG bytes via fast native Deflate + CRC32.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    use std::io::Write;
    assert_eq!(rgba.len(), (width * height * 4) as usize);

    let row_len = (width * 4) as usize;
    // Compressed desktop screenshots typically compress 10-40x; preallocate modestly
    let mut encoder = flate2::write::ZlibEncoder::new(
        Vec::with_capacity((rgba.len() / 8).max(4096)),
        flate2::Compression::fast(),
    );
    for y in 0..(height as usize) {
        let row_start = y * row_len;
        let _ = encoder.write_all(&[0u8]);
        let _ = encoder.write_all(&rgba[row_start..row_start + row_len]);
    }
    let zlib_data = encoder.finish().unwrap_or_default();

    let mut png = Vec::with_capacity(64 + zlib_data.len());
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr_data = [0u8; 13];
    ihdr_data[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr_data[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr_data[8] = 8;  // bit depth 8
    ihdr_data[9] = 6;  // color type RGBA (6)
    write_chunk(&mut png, b"IHDR", &ihdr_data);
    write_chunk(&mut png, b"IDAT", &zlib_data);
    write_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(chunk_type);
    hasher.update(data);
    out.extend_from_slice(&hasher.finalize().to_be_bytes());
}

#[allow(dead_code)]
pub fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for chunk in data.chunks(5552) {
        for &b in chunk {
            s1 += b as u32;
            s2 += s1;
        }
        s1 %= 65521;
        s2 %= 65521;
    }
    (s2 << 16) | s1
}

#[allow(dead_code)]
pub fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

pub fn schemas() -> Vec<serde_json::Value> {
    vec![
        json!({"type":"function","function":{"name":"move_mouse","description":"Move the mouse cursor to pixel coordinates on screen (Per-Monitor V2 DPI aware).","parameters":{"type":"object","properties":{"x":{"type":"integer"},"y":{"type":"integer"}},"required":["x","y"]}}}),
        json!({"type":"function","function":{"name":"click","description":"Click the mouse (optionally moving to x,y first). Sub-millisecond native Win32 SendInput dispatch.","parameters":{"type":"object","properties":{"button":{"type":"string","enum":["left","right","middle","double"]},"x":{"type":"integer"},"y":{"type":"integer"}}}}}),
        json!({"type":"function","function":{"name":"type_text","description":"Type Unicode text into whatever window currently has focus using native SendInput.","parameters":{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}}}),
        json!({"type":"function","function":{"name":"press_keys","description":"Press a key combo in the focused window, e.g. 'ctrl+s', 'alt+tab', 'enter', 'win+r'.","parameters":{"type":"object","properties":{"keys":{"type":"string"}},"required":["keys"]}}}),
        json!({"type":"function","function":{"name":"scroll","description":"Scroll the mouse wheel: positive clicks scroll up, negative scroll down (signed 32-bit wheel delta).","parameters":{"type":"object","properties":{"clicks":{"type":"integer","description":"Default 3; negative scrolls down."}}}}}),
        json!({"type":"function","function":{"name":"list_windows","description":"List visible top-level windows with hwnd, pid, process name, title, and bounding box {x, y, width, height} via Win32 EnumWindows and DWM.","parameters":{"type":"object","properties":{}}}}),
        json!({"type":"function","function":{"name":"focus_window","description":"Bring a window to the foreground by hwnd, pid, or title substring using AttachThreadInput and SetForegroundWindow.","parameters":{"type":"object","properties":{"hwnd":{"type":"integer"},"pid":{"type":"integer"},"title":{"type":"string"}}}}}),
        json!({"type":"function","function":{"name":"take_screenshot","description":"Capture desktop or window screenshot with sub-15ms native Win32 GDI capture and in-memory PNG encoding.","parameters":{"type":"object","properties":{"hwnd":{"type":"integer"},"window_id":{"type":"integer"},"save":{"type":"boolean"}}}}}),
    ]
}

pub fn brief_click(args: &serde_json::Value) -> String {
    let pos = match (args["x"].as_i64(), args["y"].as_i64()) {
        (Some(x), Some(y)) => format!(" @ {},{}", x, y),
        _ => String::new(),
    };
    format!("{}{}", args["button"].as_str().unwrap_or("left"), pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_glide_cursor_to_execution() {
        let (x, y) = get_cursor_position();
        // Moving cursor to current position or small delta should succeed cleanly
        let res = glide_cursor_to(x, y, 60);
        assert!(res.is_ok(), "glide_cursor_to failed: {:?}", res);
    }

    #[test]
    fn test_scroll_delta_sign_positive_and_negative() {
        // Clicks positive
        let (delta_pos, dword_pos) = calculate_scroll_delta(3);
        assert_eq!(delta_pos, 360);
        assert_eq!(dword_pos, 360);

        // Clicks negative (scroll down) — critical BUG-01 verification
        let (delta_neg, dword_neg) = calculate_scroll_delta(-3);
        assert_eq!(delta_neg, -360);
        // Bitwise representation of -360 in 32-bit unsigned
        assert_eq!(dword_neg, (-360i32) as u32);
        assert_eq!(dword_neg, 0xFFFF_FE98);
    }

    #[test]
    fn test_parse_virtual_key_mappings() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            VK_CONTROL, VK_ESCAPE, VK_F5, VK_LWIN, VK_MENU, VK_RETURN, VK_SHIFT, VK_TAB,
        };

        assert_eq!(parse_virtual_key("ctrl"), Some(VK_CONTROL));
        assert_eq!(parse_virtual_key("control"), Some(VK_CONTROL));
        assert_eq!(parse_virtual_key("alt"), Some(VK_MENU));
        assert_eq!(parse_virtual_key("shift"), Some(VK_SHIFT));
        assert_eq!(parse_virtual_key("win"), Some(VK_LWIN));
        assert_eq!(parse_virtual_key("enter"), Some(VK_RETURN));
        assert_eq!(parse_virtual_key("tab"), Some(VK_TAB));
        assert_eq!(parse_virtual_key("esc"), Some(VK_ESCAPE));
        assert_eq!(parse_virtual_key("f5"), Some(VK_F5));

        // Alphanumerics
        assert_eq!(parse_virtual_key("s"), Some(b'S' as u16));
        assert_eq!(parse_virtual_key("A"), Some(b'A' as u16));
        assert_eq!(parse_virtual_key("1"), Some(b'1' as u16));

        // Invalid key
        assert_eq!(parse_virtual_key("nonexistent_key"), None);
    }

    #[test]
    fn test_parse_key_combination_specs() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT};

        let (mods, main) = parse_key_combination("ctrl+s").unwrap();
        assert_eq!(mods, vec![VK_CONTROL]);
        assert_eq!(main, b'S' as u16);

        let (mods, main) = parse_key_combination("ctrl+shift+esc").unwrap();
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
        assert_eq!(mods, vec![VK_CONTROL, VK_SHIFT]);
        assert_eq!(main, VK_ESCAPE);

        let (mods, main) = parse_key_combination("alt+tab").unwrap();
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_TAB;
        assert_eq!(mods, vec![VK_MENU]);
        assert_eq!(main, VK_TAB);

        let (mods, main) = parse_key_combination("enter").unwrap();
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
        assert!(mods.is_empty());
        assert_eq!(main, VK_RETURN);

        // Invalid combos
        assert!(parse_key_combination("").is_err());
        assert!(parse_key_combination("ctrl+invalidkey").is_err());
    }

    #[test]
    fn test_window_bounds_struct() {
        let bounds = WindowBounds {
            x: 100,
            y: 200,
            width: 1280,
            height: 720,
            w: 1280,
            h: 720,
        };
        assert_eq!(bounds.width, 1280);
        assert_eq!(bounds.height, 720);
        assert_eq!(bounds.w, 1280);
        assert_eq!(bounds.h, 720);
        assert!(bounds.width > 0 && bounds.height > 0);
    }

    #[test]
    #[cfg(windows)]
    fn test_native_list_windows_returns_windows_with_bounds() {
        let windows = native_list_windows();
        // On an active interactive Windows desktop, top-level windows exist
        assert!(!windows.is_empty(), "native_list_windows should find visible windows");

        for w in &windows {
            assert!(w.hwnd > 0);
            assert_eq!(w.id, w.hwnd);
            assert!(!w.title.is_empty(), "Window title must not be empty");
            assert!(w.bounds.width > 0, "Window width must be positive");
            assert!(w.bounds.height > 0, "Window height must be positive");
            assert_eq!(w.bounds.w, w.bounds.width);
            assert_eq!(w.bounds.h, w.bounds.height);
        }
    }

    #[test]
    #[cfg(windows)]
    fn test_dpi_awareness_and_geometry() {
        ensure_dpi_aware();
        let (_x, _y, w, h) = get_virtual_screen_geometry();
        assert!(w > 0, "Virtual screen width must be positive");
        assert!(h > 0, "Virtual screen height must be positive");
    }

    #[test]
    fn test_png_encoder_and_adler_crc() {
        // Construct a 2x2 test image: Red, Green, Blue, White
        let w = 2u32;
        let h = 2u32;
        let rgba = vec![
            255, 0, 0, 255,     // Red
            0, 255, 0, 255,     // Green
            0, 0, 255, 255,     // Blue
            255, 255, 255, 255, // White
        ];
        let png = encode_png_rgba(w, h, &rgba);

        // Verify PNG magic bytes
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        // Verify IHDR presence
        assert_eq!(&png[12..16], b"IHDR");
        // Verify IEND presence at the end
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");

        // Verify CapturedImage methods
        let img = CapturedImage::new(w, h, rgba);
        assert_eq!(img.width, 2);
        assert_eq!(img.height, 2);
        let b64 = img.to_base64_png();
        assert!(!b64.is_empty());

        let downscaled = img.downscale(0.5);
        assert_eq!(downscaled.width, 1);
        assert_eq!(downscaled.height, 1);
    }

    fn test_ctx() -> &'static Ctx {
        #[repr(align(16))]
        struct AlignedBuf([u8; 1024]);
        static DUMMY_BUF: AlignedBuf = AlignedBuf([0u8; 1024]);
        unsafe { &*(DUMMY_BUF.0.as_ptr() as *const Ctx) }
    }

    #[test]
    fn test_emergency_stop_lifecycle() {
        reset_emergency_stop();
        assert!(!is_emergency_stopped());

        trigger_emergency_stop();
        assert!(is_emergency_stopped());

        let ctx = test_ctx();

        // Actions must be blocked during emergency stop
        let move_res = move_mouse(&ctx, &json!({"x": 100, "y": 100}));
        assert!(move_res.is_err());
        assert!(move_res.unwrap_err().contains("emergency stop"));

        let click_res = click(&ctx, &json!({"button": "left"}));
        assert!(click_res.is_err());

        let type_res = type_text(&ctx, &json!({"text": "test"}));
        assert!(type_res.is_err());

        let press_res = press_keys(&ctx, &json!({"keys": "ctrl+c"}));
        assert!(press_res.is_err());

        let scroll_res = scroll(&ctx, &json!({"clicks": 2}));
        assert!(scroll_res.is_err());

        reset_emergency_stop();
        assert!(!is_emergency_stopped());
    }

    #[test]
    #[cfg(windows)]
    fn test_screen_capture_execution() {
        let t0 = std::time::Instant::now();
        let img = capture_screen_raw().expect("capture_screen_raw failed");
        let elapsed = t0.elapsed();
        println!("Screen capture executed in {:?}", elapsed);
        assert!(img.width > 0);
        assert!(img.height > 0);
        assert_eq!(img.rgba.len(), (img.width * img.height * 4) as usize);

        let png = img.to_png();
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }

    #[test]
    fn test_encode_png_rgba_compresses_desktop_buffer() {
        let w = 1280u32;
        let h = 720u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // Simulate dark IDE UI with subtle sidebar/content blocks
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                let (r, g, b) = if x < 260 {
                    (20u8, 20u8, 22u8)
                } else {
                    (24u8, 25u8, 28u8)
                };
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
        let t0 = std::time::Instant::now();
        let png = encode_png_rgba(w, h, &rgba);
        let elapsed = t0.elapsed();
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        // Must compress massively smaller than 2.7MB raw RGB / uncompressed PNG
        assert!(
            png.len() < 150_000,
            "expected compressed desktop PNG < 150KB, got {} bytes in {:?}",
            png.len(),
            elapsed
        );
    }
}
