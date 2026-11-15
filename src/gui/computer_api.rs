//! REST endpoint handlers for Windows Computer Use integration (Requirement R3).
//! Exposes screen capture, window listing/focusing, mouse/keyboard simulation, and emergency stop.

use axum::extract::Query;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Json};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize, Default)]
pub struct ScreenshotQuery {
    pub window_id: Option<u64>,
    pub hwnd: Option<u64>,
    pub format: Option<String>,
    pub scale: Option<f32>,
    pub quality: Option<u8>,
}

#[derive(Debug, Deserialize, Default)]
pub struct WindowsQuery {
    pub format: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct FocusRequest {
    pub window_id: Option<u64>,
    pub hwnd: Option<u64>,
    pub pid: Option<u32>,
    pub title: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ComputerActionRequest {
    pub action: String,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub smooth: Option<bool>,
    pub button: Option<String>,
    pub btn: Option<String>,
    pub count: Option<u32>,
    pub clicks: Option<i32>,
    pub text: Option<String>,
    pub keys: Option<String>,
    pub combo: Option<String>,
    pub window_id: Option<u64>,
    pub hwnd: Option<u64>,
    pub relative_to_window: Option<u64>,
}

/// GET /api/computer/screenshot
/// Captures full desktop or target window with sub-15ms latency. Encodes JPEG
/// for the live pane, PNG on request, or Base64 JSON for vision models.
pub async fn screenshot_handler(
    Query(query): Query<ScreenshotQuery>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    let target_hwnd = query.window_id.or(query.hwnd);

    let raw_res = tokio::task::spawn_blocking(move || match target_hwnd {
        Some(hwnd) => crate::computer::capture_window_raw(hwnd),
        None => crate::computer::capture_screen_raw(),
    })
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Screen capture task failed: {}", e) })),
        )
    })?;

    let img = raw_res.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Screen capture failed: {}", e) })),
        )
    })?;

    let final_img = if let Some(s) = query.scale {
        img.downscale(s)
    } else {
        img
    };

    let format = query.format.as_deref().unwrap_or("jpeg");
    let width = final_img.width;
    let height = final_img.height;
    let origin_x = final_img.origin_x;
    let origin_y = final_img.origin_y;

    if format == "png" || format == "raw" {
        let png_bytes = final_img.to_png();
        return Ok((
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            png_bytes,
        )
            .into_response());
    }

    if format == "jpeg" || format == "jpg" {
        let quality = query.quality.unwrap_or(74);
        let jpeg_bytes = tokio::task::spawn_blocking(move || final_img.to_jpeg(quality))
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("JPEG encode task failed: {}", e) })),
                )
            })?;
        let mut response = (StatusCode::OK, jpeg_bytes).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, "image/jpeg".parse().unwrap());
        headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
        headers.insert("x-frame-width", width.to_string().parse().unwrap());
        headers.insert("x-frame-height", height.to_string().parse().unwrap());
        headers.insert("x-frame-x", origin_x.to_string().parse().unwrap());
        headers.insert("x-frame-y", origin_y.to_string().parse().unwrap());
        return Ok(response);
    }

    let png_bytes = final_img.to_png();
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use base64::Engine;
    let b64 = BASE64_STANDARD.encode(&png_bytes);

    Ok(Json(json!({
        "status": "ok",
        "image_base64": b64,
        "width": width,
        "height": height,
        "bytes": png_bytes.len(),
        "window_id": target_hwnd,
        "hwnd": target_hwnd,
    }))
    .into_response())
}

/// GET /api/computer/windows
/// Enumerates visible desktop windows with titles, PIDs, and bounds.
pub async fn list_windows_handler(
    Query(query): Query<WindowsQuery>,
) -> impl IntoResponse {
    let raw_windows = crate::computer::native_list_windows();
    let windows_json: Vec<Value> = raw_windows
        .into_iter()
        .map(|w| {
            json!({
                "id": w.hwnd,
                "hwnd": w.hwnd,
                "pid": w.pid,
                "process": w.process,
                "title": w.title,
                "bounds": {
                    "x": w.bounds.x,
                    "y": w.bounds.y,
                    "width": w.bounds.width,
                    "height": w.bounds.height,
                    "w": w.bounds.width,
                    "h": w.bounds.height,
                }
            })
        })
        .collect();

    if query.format.as_deref() == Some("object") {
        Json(json!({
            "windows": windows_json,
            "count": windows_json.len()
        }))
    } else {
        Json(json!(windows_json))
    }
}

/// POST /api/computer/focus
/// Focuses target window by hwnd, window_id, pid, or title substring.
pub async fn focus_window_handler(
    Json(payload): Json<FocusRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let target_hwnd = if let Some(id) = payload.window_id.or(payload.hwnd) {
        Some(id)
    } else {
        let windows = crate::computer::native_list_windows();
        windows.into_iter().find_map(|w| {
            if let Some(p) = payload.pid {
                if w.pid == p {
                    return Some(w.hwnd);
                }
            }
            if let Some(t) = &payload.title {
                if !t.trim().is_empty() && w.title.to_lowercase().contains(&t.trim().to_lowercase()) {
                    return Some(w.hwnd);
                }
            }
            None
        })
    };

    let hwnd = target_hwnd.ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Target window not found" })),
        )
    })?;

    crate::computer::native_focus_window(hwnd).map_err(|e| {
        let code = if e.contains("not a valid window") {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        (
            code,
            Json(json!({ "error": format!("Failed to focus window: {}", e) })),
        )
    })?;

    Ok(Json(json!({
        "status": "ok",
        "focused": true,
        "window_id": hwnd,
        "hwnd": hwnd
    })))
}

/// POST /api/computer/action
/// Dispatches mouse movements, clicks, scrolling, text typing, or hotkeys.
pub async fn action_handler(
    Json(payload): Json<ComputerActionRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let act = payload.action.trim().to_lowercase();
    let ctx = crate::Ctx;

    if act == "emergency_stop" {
        crate::computer::trigger_emergency_stop();
        return Ok(Json(json!({
            "status": "ok",
            "action": "emergency_stop",
            "emergency_stopped": true
        })));
    }

    if act == "reset_emergency_stop" {
        crate::computer::reset_emergency_stop();
        return Ok(Json(json!({
            "status": "ok",
            "action": "reset_emergency_stop",
            "emergency_stopped": false
        })));
    }

    if crate::computer::is_emergency_stopped() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Action rejected: emergency stop is active" })),
        ));
    }

    let rel_win = payload.relative_to_window.or(payload.window_id).or(payload.hwnd);

    let res = match act.as_str() {
        "click" => {
            let mut args = json!({
                "button": payload.button.or(payload.btn).unwrap_or_else(|| "left".into()),
            });
            if let Some(x) = payload.x {
                args["x"] = json!(x);
            }
            if let Some(y) = payload.y {
                args["y"] = json!(y);
            }
            if let Some(s) = payload.smooth {
                args["smooth"] = json!(s);
            }
            if let Some(c) = payload.count {
                args["count"] = json!(c);
            }
            if let Some(rw) = rel_win {
                args["relative_to_window"] = json!(rw);
            }
            crate::computer::click(&ctx, &args)
        }
        "move_mouse" => {
            let x = payload.x.ok_or_else(|| (StatusCode::BAD_REQUEST, Json(json!({ "error": "x is required for move_mouse" }))))?;
            let y = payload.y.ok_or_else(|| (StatusCode::BAD_REQUEST, Json(json!({ "error": "y is required for move_mouse" }))))?;
            let mut args = json!({
                "x": x,
                "y": y,
                "smooth": payload.smooth.unwrap_or(false),
            });
            if let Some(rw) = rel_win {
                args["relative_to_window"] = json!(rw);
            }
            crate::computer::move_mouse(&ctx, &args)
        }
        "scroll" => {
            let clicks = payload.clicks.unwrap_or(3);
            crate::computer::scroll(&ctx, &json!({ "clicks": clicks }))
        }
        "type_text" => {
            let text = payload.text.ok_or_else(|| (StatusCode::BAD_REQUEST, Json(json!({ "error": "text is required for type_text" }))))?;
            crate::computer::type_text(&ctx, &json!({ "text": text }))
        }
        "press_keys" => {
            let keys = payload.keys.or(payload.combo).ok_or_else(|| (StatusCode::BAD_REQUEST, Json(json!({ "error": "keys/combo is required for press_keys" }))))?;
            crate::computer::press_keys(&ctx, &json!({ "keys": keys }))
        }
        unknown => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Unknown computer action '{}'", unknown) })),
            ));
        }
    };

    match res {
        Ok(val) => Ok(Json(json!({
            "status": "ok",
            "action": act,
            "result": val
        }))),
        Err(e) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e })),
        )),
    }
}

/// POST /api/computer/emergency-stop
/// Halts all automation, clears input queues, and releases stuck keys/buttons.
pub async fn emergency_stop_handler() -> impl IntoResponse {
    crate::computer::trigger_emergency_stop();
    Json(json!({
        "status": "ok",
        "emergency_stopped": true,
        "message": "Emergency stop activated. Input queues purged and keys released."
    }))
}

/// GET /api/computer/status
/// Returns current computer use state including emergency stop status and cursor position.
pub async fn status_handler() -> impl IntoResponse {
    let (cur_x, cur_y) = crate::computer::get_cursor_position();
    Json(json!({
        "status": "ok",
        "emergency_stopped": crate::computer::is_emergency_stopped(),
        "cursor": {
            "x": cur_x,
            "y": cur_y
        }
    }))
}
