//! Automated integration tests for ALFRED GUI WebSocket real-time event streaming.

use alfred_gui::{
    start_gui_server, GuiConfig, Jobs,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

fn spawn_ws_test_server(port: u16) -> (alfred_gui::GuiServerHandle, Arc<Jobs>) {
    let tmp = std::env::temp_dir().join(format!("alfred_test_ws_{}_{}", port, std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    std::env::set_var("ALFRED_HOME", &tmp);
    let jobs = Arc::new(Jobs::new());
    let cfg = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: port,
        max_port: port + 5,
        open_window: false,
        auto_port_search: true,
    };
    let handle = start_gui_server(jobs.clone(), cfg).expect("failed to spawn ws server");
    std::thread::sleep(Duration::from_millis(50));
    (handle, jobs)
}

#[tokio::test]
async fn test_ws_initial_connection_and_telemetry_greeting() {
    let (server, _jobs) = spawn_ws_test_server(4221);
    let ws_url = format!("ws://127.0.0.1:{}/ws/fleet", server.port);

    let (ws_stream, _) = connect_async(&ws_url)
        .await
        .expect("connect to /ws/fleet");

    let (_ws_tx, mut ws_rx) = ws_stream.split();

    // The server immediately sends an initial connected greeting frame with telemetry
    let first_msg = tokio::time::timeout(Duration::from_secs(2), ws_rx.next())
        .await
        .expect("timeout waiting for initial ws frame")
        .expect("stream ended")
        .expect("ws error");

    if let Message::Text(text) = first_msg {
        let val: Value = serde_json::from_str(&text).expect("valid json greeting");
        assert_eq!(val["type"], "connected");
        assert!(val["telemetry"].is_object());
        assert!(val["telemetry"]["cpu_usage"].is_number() || val["telemetry"]["cpu_usage_pct"].is_number());
    } else {
        panic!("expected text frame, got: {:?}", first_msg);
    }

    server.shutdown();
}

#[tokio::test]
async fn test_ws_live_log_chunk_streaming() {
    let (server, jobs) = spawn_ws_test_server(4222);
    let ws_url = format!("ws://127.0.0.1:{}/ws/events", server.port);

    let (ws_stream, _) = connect_async(&ws_url)
        .await
        .expect("connect to /ws/events");
    let (_ws_tx, mut ws_rx) = ws_stream.split();

    // Read and discard initial connected message
    let _ = ws_rx.next().await;

    // Start a job and stream a log line with ANSI colors
    let job_id = jobs.start("opencode", "Compiling crate", ".", Some(4455));
    let ansi_log_chunk = "\x1b[32mFinished\x1b[0m dev [unoptimized + debuginfo] target(s) in 0.42s";
    jobs.append_line(&job_id, ansi_log_chunk);

    // Assert client receives session_log_chunk event frame within 500ms
    let mut received_log = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);

    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(Ok(Message::Text(text)))) = tokio::time::timeout(Duration::from_millis(300), ws_rx.next()).await {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                let event = val.get("event").or_else(|| val.get("type")).and_then(|v| v.as_str()).unwrap_or("");
                if event == "session_log_chunk" || event == "log_chunk" {
                    if val["job_id"] == job_id || val["data"]["id"] == job_id {
                        let chunk = val["chunk"].as_str().or_else(|| val["data"]["chunk"].as_str()).unwrap_or("");
                        if chunk.contains("Finished") && chunk.contains("0.42s") {
                            received_log = true;
                            break;
                        }
                    }
                }
            }
        }
    }

    assert!(received_log, "failed to receive broadcast ANSI log chunk over websocket");
    server.shutdown();
}

#[tokio::test]
async fn test_ws_status_change_to_blocked() {
    let (server, jobs) = spawn_ws_test_server(4223);
    let ws_url = format!("ws://127.0.0.1:{}/ws/fleet", server.port);

    let (ws_stream, _) = connect_async(&ws_url).await.expect("connect");
    let (_ws_tx, mut ws_rx) = ws_stream.split();

    // Discard initial frame
    let _ = ws_rx.next().await;

    let job_id = jobs.start("claude", "Run migration", ".", Some(7788));

    // Trigger blocked prompt detection
    jobs.append_line(&job_id, "Allow command: npx prisma migrate? [y/n]");

    // Verify WebSocket receives status transition to 'blocked'
    let mut received_blocked = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);

    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(Ok(Message::Text(text)))) = tokio::time::timeout(Duration::from_millis(300), ws_rx.next()).await {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                let event = val.get("event").or_else(|| val.get("type")).and_then(|v| v.as_str()).unwrap_or("");
                if event == "session_status_changed" || event == "job_status" {
                    let status = val.get("status").or_else(|| val["data"].get("status")).and_then(|v| v.as_str()).unwrap_or("");
                    if status == "blocked" {
                        received_blocked = true;
                        break;
                    }
                }
            }
        }
    }

    assert!(received_blocked, "client did not receive blocked status event");
    server.shutdown();
}

#[tokio::test]
async fn test_ws_inbound_stdin_unblocking() {
    let (server, jobs) = spawn_ws_test_server(4224);
    let ws_url = format!("ws://127.0.0.1:{}/ws/fleet", server.port);

    let (ws_stream, _) = connect_async(&ws_url).await.expect("connect");
    let (mut ws_tx, mut ws_rx) = ws_stream.split();

    // Discard initial frame
    let _ = ws_rx.next().await;

    // Dispatch real child waiting for input
    let (job_id, _, _, _) = jobs.dispatch(&alfred_gui::TaskDispatchRequest {
        agent: Some("cmd".into()),
        harness: None,
        prompt: "echo Proceed? [y/n] & set /p resp= & echo RESULT:%resp%".into(),
        cwd: None,
        model: None,
        auto_approve: false,
        isolate_worktree: false,
        max_seconds: Some(30),
    }).expect("dispatch child");

    // Wait for blocked state
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if let Some(j) = jobs.get(&job_id) {
            if j.status == "blocked" {
                break;
            }
        }
    }

    // Send stdin unblock frame over WebSocket
    let inbound_frame = serde_json::json!({
        "type": "stdin",
        "job_id": job_id,
        "data": "yes_from_ws\n"
    });
    ws_tx.send(Message::Text(inbound_frame.to_string().into())).await.expect("send stdin over ws");

    // Poll until child finishes with our response
    let mut finished = false;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if let Some(j) = jobs.get(&job_id) {
            if j.status == "done" {
                finished = true;
                break;
            }
        }
    }
    assert!(finished, "child process did not finish after ws stdin input");

    let log = jobs.read_log(&job_id).unwrap_or_default();
    assert!(
        log.contains("RESULT:yes_from_ws") || log.contains("[stdin] yes_from_ws"),
        "expected stdin reflected in output: {}",
        log
    );

    // Consume remaining frames to verify status frame
    let mut saw_running = false;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(Ok(Message::Text(text)))) = tokio::time::timeout(Duration::from_millis(100), ws_rx.next()).await {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                let status = val.get("status").or_else(|| val["data"].get("status")).and_then(|v| v.as_str()).unwrap_or("");
                if status == "running" {
                    saw_running = true;
                    break;
                }
            }
        }
    }
    assert!(saw_running, "expected job status transition back to running over websocket");

    server.shutdown();
}

#[tokio::test]
async fn test_ws_periodic_telemetry_stream() {
    let (server, _jobs) = spawn_ws_test_server(4225);
    let ws_url = format!("ws://127.0.0.1:{}/ws/fleet", server.port);

    let (ws_stream, _) = connect_async(&ws_url).await.expect("connect");
    let (_ws_tx, mut ws_rx) = ws_stream.split();

    // Discard initial frame
    let _ = ws_rx.next().await;

    // Wait up to 2.5s for periodic 1-second telemetry broadcast
    let mut received_telemetry_tick = false;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(2500);

    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(Ok(Message::Text(text)))) = tokio::time::timeout(Duration::from_millis(400), ws_rx.next()).await {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                let event = val.get("event").or_else(|| val.get("type")).and_then(|v| v.as_str()).unwrap_or("");
                if event == "telemetry_tick" || event == "telemetry" {
                    if val["data"]["cpu_usage"].is_number() || val["data"]["cpu_usage_pct"].is_number() {
                        received_telemetry_tick = true;
                        break;
                    }
                }
            }
        }
    }

    assert!(received_telemetry_tick, "client failed to receive periodic telemetry tick");
    server.shutdown();
}
