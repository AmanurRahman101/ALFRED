//! Adversarial Empirical Stress & Boundary Test Suite for ALFRED GUI Server
//!
//! Stress-tests:
//! 1. Concurrent task dispatches via /api/fleet/dispatch
//! 2. Rapid WebSocket connect, reconnect, subscription storm & malformed frames (/ws/fleet)
//! 3. Concurrent stdin unblocking with multiple interactive processes (/api/fleet/:id/stdin)
//! 4. Process tree termination under load and Win32 process cleanup (/api/fleet/:id/kill)
//! 5. Port collision handling, multi-port escalation, and port exhaustion
//! 6. Status race conditions on termination over WebSocket
//! 7. Malformed payloads, boundary conditions, and path traversal resilience

use alfred_gui::{start_gui_server, GuiConfig, Jobs};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::net::TcpListener as StdTcpListener;
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

fn spawn_stress_server(base_port: u16) -> (alfred_gui::GuiServerHandle, Arc<Jobs>) {
    let tmp = std::env::temp_dir().join(format!("alfred_test_stress_{}_{}", base_port, std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    std::env::set_var("ALFRED_HOME", &tmp);
    let jobs = Arc::new(Jobs::new());
    let cfg = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: base_port,
        max_port: base_port + 20,
        open_window: false,
        auto_port_search: true,
    };
    let handle = start_gui_server(jobs.clone(), cfg).expect("failed to start stress test gui server");
    std::thread::sleep(Duration::from_millis(60));
    (handle, jobs)
}

/// 1. STRESS: Concurrent task dispatches via /api/fleet/dispatch
#[test]
fn test_stress_concurrent_fleet_dispatch() {
    let (server, jobs) = spawn_stress_server(4401);
    let num_concurrent = 20;
    let url_dispatch = format!("{}/api/fleet/dispatch", server.url());

    let mut handles = vec![];
    for i in 0..num_concurrent {
        let url = url_dispatch.clone();
        let handle = std::thread::spawn(move || {
            let client = reqwest::blocking::Client::new();
            let payload = json!({
                "agent": format!("stress_agent_{}", i),
                "prompt": format!("echo STRESS_DISPATCH_TOKEN_{}", i),
                "auto_approve": true
            });
            let resp = client
                .post(&url)
                .json(&payload)
                .send()
                .expect("dispatch post request failed");
            assert_eq!(resp.status(), 201, "expected 201 Created");
            let body: Value = resp.json().expect("parse response json");
            assert_eq!(body["status"], "ok");
            let id = body["job_id"].as_str().expect("job_id string").to_string();
            let pid = body["pid"].as_u64().expect("valid pid");
            (id, pid, i)
        });
        handles.push(handle);
    }

    let mut dispatched_results = vec![];
    for h in handles {
        dispatched_results.push(h.join().expect("thread join"));
    }

    // Verify all job IDs are strictly unique
    let mut ids: Vec<String> = dispatched_results.iter().map(|(id, _, _)| id.clone()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), num_concurrent, "all dispatched job IDs must be unique");

    // Verify all jobs are present in GET /api/fleet
    let url_fleet = format!("{}/api/fleet", server.url());
    let resp = reqwest::blocking::get(&url_fleet).expect("GET /api/fleet failed");
    assert_eq!(resp.status(), 200);
    let fleet_list: Vec<Value> = resp.json().expect("parse fleet array");
    for (id, _, _) in &dispatched_results {
        assert!(
            fleet_list.iter().any(|j| j["id"] == id.as_str()),
            "job {} must exist in /api/fleet",
            id
        );
    }

    // Poll until all jobs complete execution
    let client = reqwest::blocking::Client::new();
    let mut finished_count = 0;
    for _ in 0..60 {
        finished_count = 0;
        for (id, _, _) in &dispatched_results {
            if let Some(j) = jobs.get(id) {
                if j.status == "done" || j.status == "failed" {
                    finished_count += 1;
                }
            }
        }
        if finished_count == num_concurrent {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        finished_count, num_concurrent,
        "all concurrent jobs must complete within timeout"
    );

    // Verify each job's output tail or logs contains its specific token
    for (id, _, i) in &dispatched_results {
        let expected_token = format!("STRESS_DISPATCH_TOKEN_{}", i);
        let url_log = format!("{}/api/fleet/{}/logs", server.url(), id);
        let resp_log = client.get(&url_log).send().expect("GET logs");
        let body: Value = resp_log.json().expect("parse log json");
        let log_content = body["logs"].as_str().unwrap_or("");
        assert!(
            log_content.contains(&expected_token),
            "log for job {} missing token {}: {}",
            id,
            expected_token,
            log_content
        );
    }

    server.shutdown();
}

/// 2. STRESS: Rapid WebSocket connects, reconnects, subscription storm & malformed frames
#[tokio::test]
async fn test_stress_rapid_websocket_storm_and_fault_tolerance() {
    let (server, jobs) = spawn_stress_server(4425);
    let num_clients = 20;
    let ws_url = format!("ws://127.0.0.1:{}/ws/fleet", server.port);

    // Phase A: 20 simultaneous WebSocket connections
    let mut clients = vec![];
    for _ in 0..num_clients {
        let (ws_stream, _) = connect_async(&ws_url)
            .await
            .expect("concurrent ws connect failed");
        clients.push(ws_stream);
    }
    assert_eq!(clients.len(), num_clients);

    // Verify all 20 receive initial greeting frame with telemetry
    for client in &mut clients {
        let (_, mut rx) = client.split();
        let frame = tokio::time::timeout(Duration::from_secs(2), rx.next())
            .await
            .expect("timeout waiting for ws greeting")
            .expect("stream ended prematurely")
            .expect("ws error reading greeting");

        if let Message::Text(text) = frame {
            let val: Value = serde_json::from_str(&text).expect("valid json greeting");
            assert_eq!(val["type"], "connected");
            assert!(val["telemetry"].is_object());
        } else {
            panic!("expected Text message, got {:?}", frame);
        }
    }

    // Phase B: Broadcast event during active subscription
    let job_id = jobs.start("stress_hub", "Active broadcast", ".", Some(9911));
    jobs.append_line(&job_id, "BROADCAST_STORM_TEST_PAYLOAD");

    // Phase C: Send pings from half the clients and malformed frames from the other half
    for (idx, client) in clients.iter_mut().enumerate() {
        let (mut tx, _) = client.split();
        if idx % 2 == 0 {
            // Ping frame
            let _ = tx.send(Message::Ping(vec![1, 2, 3, 4].into())).await;
        } else {
            // Malformed non-JSON frame
            let _ = tx.send(Message::Text("INVALID_CORRUPTED_JSON_FRAME_{{[".into())).await;
            // Oversized text frame
            let huge_payload = "X".repeat(16384);
            let _ = tx.send(Message::Text(huge_payload.into())).await;
        }
    }

    // Phase D: Abruptly drop 10 clients without WebSocket close handshake
    drop(clients.drain(0..10));
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Phase E: The remaining 10 clients should still receive subsequent broadcasts
    jobs.append_line(&job_id, "SECOND_BROADCAST_AFTER_DISCONNECT");
    for client in &mut clients {
        let (_, mut rx) = client.split();
        let mut received = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Some(Ok(Message::Text(text)))) =
                tokio::time::timeout(Duration::from_millis(200), rx.next()).await
            {
                if text.contains("SECOND_BROADCAST_AFTER_DISCONNECT") {
                    received = true;
                    break;
                }
            }
        }
        assert!(received, "surviving client must receive broadcast after peer drops");
    }

    // Phase F: Rapid reconnect loop (10 reconnects in rapid succession)
    for _ in 0..10 {
        let (ws_stream, _) = connect_async(&ws_url).await.expect("reconnect failed");
        let (mut tx, mut rx) = ws_stream.split();
        let _ = rx.next().await; // consume greeting
        let _ = tx.send(Message::Ping(vec![42].into())).await;
        let _ = tx.send(Message::Close(None)).await;
    }

    // Phase G: Verify server is completely healthy and responding
    let client = reqwest::Client::new();
    let health_resp = client
        .get(format!("{}/api/health", server.url()))
        .send()
        .await
        .expect("health check after ws storm");
    assert_eq!(health_resp.status(), 200);

    server.shutdown();
}

/// 3. STRESS: Concurrent stdin unblocking with multiple interactive processes
#[test]
fn test_stress_concurrent_stdin_unblocking() {
    let (server, jobs) = spawn_stress_server(4450);
    let num_interactive = 4;
    let mut job_info = vec![];

    // Spawn 4 processes that prompt for user input and print it back
    for i in 0..num_interactive {
        let script = format!(
            "echo Approve task {}? [y/n] & set /p user_choice= & echo USER_ENTERED_CHOICE_{}:%user_choice%",
            i, i
        );
        let (job_id, _, _, _) = jobs
            .dispatch(&alfred_gui::TaskDispatchRequest {
                agent: Some(format!("interactive_{}", i)),
                harness: None,
                prompt: script,
                cwd: None,
                model: None,
                auto_approve: false,
                isolate_worktree: false,
                max_seconds: Some(30),
            })
            .expect("dispatch interactive job");
        job_info.push((job_id, i));
    }

    // Wait until all 4 processes transition to "blocked"
    for (id, i) in &job_info {
        let mut blocked = false;
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(50));
            if let Some(j) = jobs.get(id) {
                if j.status == "blocked" {
                    blocked = true;
                    break;
                }
            }
        }
        assert!(blocked, "interactive job {} ({}) failed to enter blocked status", i, id);
    }

    // Concurrently write stdin to all 4 jobs from separate threads
    let mut write_handles = vec![];
    for (id, i) in &job_info {
        let url = format!("{}/api/fleet/{}/stdin", server.url(), id);
        let id_clone = id.clone();
        let idx = *i;
        let h = std::thread::spawn(move || {
            let client = reqwest::blocking::Client::new();
            let token = format!("CONCURRENT_STDIN_VALUE_{}", idx);
            let payload = json!({ "input": format!("{}\n", token) });
            let resp = client.post(&url).json(&payload).send().expect("post stdin");
            assert_eq!(resp.status(), 200, "stdin write must succeed");
            let body: Value = resp.json().expect("parse stdin response");
            assert_eq!(body["status"], "ok");
            assert_eq!(body["job_id"], id_clone);
            token
        });
        write_handles.push(h);
    }

    let mut sent_tokens = vec![];
    for h in write_handles {
        sent_tokens.push(h.join().expect("thread join"));
    }

    // Wait until all 4 jobs complete
    for (id, i) in &job_info {
        let mut done = false;
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(50));
            if let Some(j) = jobs.get(id) {
                if j.status == "done" {
                    done = true;
                    break;
                }
            }
        }
        assert!(done, "interactive job {} ({}) did not finish after stdin unblocking", i, id);
    }

    // Verify logs of each job contain its own unique token (no crosstalk)
    for ((id, i), token) in job_info.iter().zip(sent_tokens.iter()) {
        let log = jobs.read_log(id).unwrap_or_default();
        let expected_echo = format!("USER_ENTERED_CHOICE_{}:{}", i, token);
        assert!(
            log.contains(&expected_echo) || log.contains(token),
            "job {} log must contain {}: {}",
            id,
            expected_echo,
            log
        );
    }

    // Boundary: Write stdin to nonexistent job returns 400
    let url_fake = format!("{}/api/fleet/nonexistent_id_9999/stdin", server.url());
    let client = reqwest::blocking::Client::new();
    let resp_fake = client
        .post(&url_fake)
        .json(&json!({ "input": "test\n" }))
        .send()
        .expect("post fake");
    assert_eq!(resp_fake.status(), 400);

    server.shutdown();
}

/// 4. STRESS: Process termination under load (/api/fleet/:id/kill)
#[test]
fn test_stress_process_termination_under_load() {
    let (server, jobs) = spawn_stress_server(4470);
    let num_jobs = 8;
    let mut spawned_pids = vec![];
    let mut spawned_ids = vec![];

    // Spawn 8 genuine background jobs that sleep for 60 seconds
    for i in 0..num_jobs {
        let (job_id, _, _, pid) = jobs
            .dispatch(&alfred_gui::TaskDispatchRequest {
                agent: Some(format!("sleep_agent_{}", i)),
                harness: None,
                prompt: "ping 127.0.0.1 -n 60 > nul".into(),
                cwd: None,
                model: None,
                auto_approve: false,
                isolate_worktree: false,
                max_seconds: Some(60),
            })
            .expect("dispatch sleep job");
        let pid_val = pid.expect("valid pid");
        spawned_pids.push(pid_val);
        spawned_ids.push(job_id);
    }

    std::thread::sleep(Duration::from_millis(150));

    // Concurrently kill the first 4 individually via POST /api/fleet/:id/kill
    let mut kill_handles = vec![];
    for id in spawned_ids.iter().take(4) {
        let url = format!("{}/api/fleet/{}/kill", server.url(), id);
        let id_clone = id.clone();
        let h = std::thread::spawn(move || {
            let client = reqwest::blocking::Client::new();
            let resp = client.post(&url).send().expect("post kill");
            assert_eq!(resp.status(), 200);
            let body: Value = resp.json().expect("parse kill json");
            assert_eq!(body["status"], "ok");
            assert!(body["killed"].as_array().unwrap().contains(&json!(id_clone)));
        });
        kill_handles.push(h);
    }

    for h in kill_handles {
        h.join().expect("join kill thread");
    }

    // Now issue a bulk kill "all" for the remaining 4 jobs
    let url_kill_all = format!("{}/api/fleet/all/kill", server.url());
    let client = reqwest::blocking::Client::new();
    let resp_all = client.post(&url_kill_all).send().expect("post kill all");
    assert_eq!(resp_all.status(), 200);

    // Verify all 8 jobs now have status "killed"
    for id in &spawned_ids {
        let job = jobs.get(id).expect("job exists");
        assert_eq!(job.status, "killed", "job {} status must be killed", id);
    }

    // Repeated kill on already killed jobs should be idempotent and return 200
    let resp_repeat = client.post(&url_kill_all).send().expect("repeat kill all");
    assert_eq!(resp_repeat.status(), 200);

    server.shutdown();
}

/// 5. STRESS: Port collision handling, multi-port auto-escalation, and port exhaustion
#[test]
fn test_stress_port_auto_escalation_and_exhaustion() {
    let base_port = 4500;

    // Occupy 4500, 4501, 4502 with standard OS TCP listeners
    let l0 = StdTcpListener::bind(format!("127.0.0.1:{}", base_port)).expect("bind 4500");
    let l1 = StdTcpListener::bind(format!("127.0.0.1:{}", base_port + 1)).expect("bind 4501");
    let l2 = StdTcpListener::bind(format!("127.0.0.1:{}", base_port + 2)).expect("bind 4502");

    // Launch server with bind_port: 4500, max_port: 4505
    let jobs = Arc::new(Jobs::new());
    let cfg = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: base_port,
        max_port: base_port + 5,
        open_window: false,
        auto_port_search: true,
    };

    let server = start_gui_server(jobs, cfg).expect("server must auto-escalate past occupied ports");
    // Should have skipped 4500, 4501, 4502 and bound 4503!
    assert_eq!(
        server.port,
        base_port + 3,
        "server must escalate to first available port 4503"
    );

    // Verify /api/health responds on port 4503
    let resp = reqwest::blocking::get(format!("{}/api/health", server.url())).expect("health check");
    assert_eq!(resp.status(), 200);

    server.shutdown();
    drop(l0);
    drop(l1);
    drop(l2);

    // Test port exhaustion: occupy all ports in a tight range and verify clean error
    let exhaust_base = 4510;
    let ex0 = StdTcpListener::bind(format!("127.0.0.1:{}", exhaust_base)).unwrap();
    let ex1 = StdTcpListener::bind(format!("127.0.0.1:{}", exhaust_base + 1)).unwrap();
    let ex2 = StdTcpListener::bind(format!("127.0.0.1:{}", exhaust_base + 2)).unwrap();

    let jobs_ex = Arc::new(Jobs::new());
    let cfg_ex = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: exhaust_base,
        max_port: exhaust_base + 2, // only 4510..=4512 allowed, all 3 are occupied
        open_window: false,
        auto_port_search: true,
    };

    let err_result = start_gui_server(jobs_ex, cfg_ex);
    assert!(
        err_result.is_err(),
        "server must return error when all ports in range are occupied"
    );
    let err_msg = err_result.err().unwrap().to_string();
    assert!(
        err_msg.contains("all ports in range"),
        "error message must describe port exhaustion: {}",
        err_msg
    );

    drop(ex0);
    drop(ex1);
    drop(ex2);
}

/// 6. ADVERSARIAL: WebSocket status consistency during process termination
#[tokio::test]
async fn test_adversarial_websocket_status_race_on_kill() {
    let (server, jobs) = spawn_stress_server(4530);
    let ws_url = format!("ws://127.0.0.1:{}/ws/fleet", server.port);

    let (ws_stream, _) = connect_async(&ws_url).await.expect("ws connect");
    let (_, mut rx) = ws_stream.split();

    // Consume initial greeting
    let _ = rx.next().await;

    // Dispatch a child process
    let (job_id, _, _, _) = jobs
        .dispatch(&alfred_gui::TaskDispatchRequest {
            agent: Some("kill_race_agent".into()),
            harness: None,
            prompt: "ping 127.0.0.1 -n 30 > nul".into(),
            cwd: None,
            model: None,
            auto_approve: false,
            isolate_worktree: false,
            max_seconds: Some(30),
        })
        .expect("dispatch");

    tokio::time::sleep(Duration::from_millis(100)).await;

    // Issue kill via HTTP
    let client = reqwest::Client::new();
    let url_kill = format!("{}/api/fleet/{}/kill", server.url(), job_id);
    let resp = client.post(&url_kill).send().await.expect("post kill");
    assert_eq!(resp.status(), 200);

    // Collect all WebSocket status events for this job over the next 1.5 seconds
    let mut observed_statuses = vec![];
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1500);

    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(Ok(Message::Text(text)))) =
            tokio::time::timeout(Duration::from_millis(200), rx.next()).await
        {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                let event = val.get("type").or_else(|| val.get("event")).and_then(|v| v.as_str()).unwrap_or("");
                if event == "job_status" || event == "session_status_changed" {
                    if val["job_id"] == job_id || val["data"]["id"] == job_id {
                        let st = val.get("status")
                            .or_else(|| val["data"].get("status"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        observed_statuses.push(st);
                    }
                }
            }
        }
    }

    println!("Observed WebSocket statuses for {}: {:?}", job_id, observed_statuses);
    // Verify that "killed" was emitted
    assert!(
        observed_statuses.contains(&"killed".to_string()),
        "WebSocket stream must emit status 'killed'"
    );

    // Verify REST API returns "killed"
    let job_rest = jobs.get(&job_id).expect("job exists");
    assert_eq!(job_rest.status, "killed");

    server.shutdown();
}

/// 7. ADVERSARIAL: Malformed payloads, boundary conditions, and path traversal resilience
#[test]
fn test_adversarial_malformed_and_boundary_inputs() {
    let (server, _jobs) = spawn_stress_server(4550);
    let client = reqwest::blocking::Client::new();

    // 1. Dispatch with empty prompt -> 400 Bad Request
    let resp = client
        .post(format!("{}/api/fleet/dispatch", server.url()))
        .json(&json!({ "prompt": "" }))
        .send()
        .unwrap();
    assert_eq!(resp.status(), 400);

    // 2. Dispatch with whitespace-only prompt -> 400 Bad Request
    let resp = client
        .post(format!("{}/api/fleet/dispatch", server.url()))
        .json(&json!({ "prompt": "   \t\n  " }))
        .send()
        .unwrap();
    assert_eq!(resp.status(), 400);

    // 3. Dispatch with huge prompt (1MB) -> server handles gracefully without panic
    let huge_prompt = "echo ".to_string() + &"A".repeat(1024 * 512);
    let resp_huge = client
        .post(format!("{}/api/fleet/dispatch", server.url()))
        .json(&json!({ "prompt": huge_prompt }))
        .send()
        .unwrap();
    // On Windows cmd.exe has an 8191 char limit, so Command::spawn or cmd.exe will fail gracefully with 400
    assert!(resp_huge.status() == 201 || resp_huge.status() == 400);

    // 4. Path traversal attempt in /api/fleet/:id/logs
    let traversal_ids = vec![
        "../../test",
        "..\\..\\windows",
        "....//....//boot.ini",
        "%2e%2e%2fetc%2fpasswd",
        "nul",
        "con",
    ];
    for tid in traversal_ids {
        let url = format!("{}/api/fleet/{}/logs", server.url(), tid);
        let resp_trav = client.get(&url).send().unwrap();
        // Must return 404 Not Found without panicking
        assert_eq!(resp_trav.status(), 404, "path traversal attempt must 404: {}", tid);
    }

    // 5. Rapid burst of 50 telemetry requests
    for _ in 0..50 {
        let resp_tel = client.get(format!("{}/api/telemetry", server.url())).send().unwrap();
        assert_eq!(resp_tel.status(), 200);
    }

    server.shutdown();
}

/// 8. STRESS: High-volume rapid stdout logging (1,000 lines burst)
#[test]
fn test_stress_massive_stdout_streaming() {
    let (server, jobs) = spawn_stress_server(4570);
    let client = reqwest::blocking::Client::new();

    // Spawn process emitting 1000 lines rapidly via cmd.exe loop
    let script = "for /L %i in (1,1,1000) do @echo LOG_BURST_LINE_%i";
    let (job_id, _, _, _) = jobs
        .dispatch(&alfred_gui::TaskDispatchRequest {
            agent: Some("burst_logger".into()),
            harness: None,
            prompt: script.into(),
            cwd: None,
            model: None,
            auto_approve: true,
            isolate_worktree: false,
            max_seconds: Some(30),
        })
        .expect("dispatch burst logger");

    // Poll until completion
    let mut finished = false;
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(j) = jobs.get(&job_id) {
            if j.status == "done" || j.status == "failed" {
                finished = true;
                break;
            }
        }
    }
    assert!(finished, "burst logger job failed to finish in time");

    // Give background reader thread a moment to finish draining stdout
    std::thread::sleep(Duration::from_millis(300));

    // Verify disk log contains lines
    let log = jobs.read_log(&job_id).unwrap_or_default();
    println!("Burst logger total log len: {} bytes, line count: {}", log.len(), log.lines().count());
    let last_5_lines: Vec<&str> = log.lines().rev().take(5).collect();
    println!("Last 5 lines in log: {:?}", last_5_lines);
    assert!(log.contains("LOG_BURST_LINE_1\n") || log.contains("LOG_BURST_LINE_1\r") || log.contains("LOG_BURST_LINE_1"));
    assert!(log.contains("LOG_BURST_LINE_1000"), "log should contain LOG_BURST_LINE_1000. Last lines: {:?}", last_5_lines);

    // Verify REST API still responds
    let resp = client.get(format!("{}/api/fleet/{}", server.url(), job_id)).send().unwrap();
    assert_eq!(resp.status(), 200);

    server.shutdown();
}

/// 9. ADVERSARIAL: Multiple concurrent stdin writes to the same blocked job
#[test]
fn test_adversarial_concurrent_stdin_writes_to_same_job() {
    let (server, jobs) = spawn_stress_server(4590);
    let script = "echo Ready? [y/n] & set /p resp1= & set /p resp2= & echo GOT:%resp1%_AND_%resp2%";
    let (job_id, _, _, _) = jobs
        .dispatch(&alfred_gui::TaskDispatchRequest {
            agent: Some("dual_stdin".into()),
            harness: None,
            prompt: script.into(),
            cwd: None,
            model: None,
            auto_approve: false,
            isolate_worktree: false,
            max_seconds: Some(30),
        })
        .expect("dispatch");

    // Wait for blocked state
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(j) = jobs.get(&job_id) {
            if j.status == "blocked" {
                break;
            }
        }
    }

    // Two threads concurrently send stdin to the same job
    let url = format!("{}/api/fleet/{}/stdin", server.url(), job_id);
    let u1 = url.clone();
    let u2 = url.clone();

    let h1 = std::thread::spawn(move || {
        let client = reqwest::blocking::Client::new();
        client.post(&u1).json(&json!({ "input": "FIRST_TOKEN\n" })).send().unwrap()
    });
    let h2 = std::thread::spawn(move || {
        let client = reqwest::blocking::Client::new();
        client.post(&u2).json(&json!({ "input": "SECOND_TOKEN\n" })).send().unwrap()
    });

    let r1 = h1.join().unwrap();
    let r2 = h2.join().unwrap();

    // Both HTTP requests should succeed (200 OK) without deadlock or crash
    assert_eq!(r1.status(), 200);
    assert_eq!(r2.status(), 200);

    // Poll until completion
    let mut finished = false;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(j) = jobs.get(&job_id) {
            if j.status == "done" {
                finished = true;
                break;
            }
        }
    }
    assert!(finished, "job with dual stdin must complete");

    let log = jobs.read_log(&job_id).unwrap_or_default();
    assert!(log.contains("FIRST_TOKEN"));
    assert!(log.contains("SECOND_TOKEN"));

    server.shutdown();
}

