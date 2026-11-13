//! Automated integration tests for ALFRED GUI REST endpoints.

use alfred_gui::{
    start_gui_server, GuiConfig, Jobs,
};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

/// Helper to spin up a GUI server on an isolated port range for testing.
fn spawn_test_server(base_port: u16) -> (alfred_gui::GuiServerHandle, Arc<Jobs>) {
    let tmp = std::env::temp_dir().join(format!("alfred_test_api_{}_{}", base_port, std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    std::env::set_var("ALFRED_HOME", &tmp);
    let jobs = Arc::new(Jobs::new());
    let cfg = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: base_port,
        max_port: base_port + 5,
        open_window: false,
        auto_port_search: true,
    };
    let handle = start_gui_server(jobs.clone(), cfg).expect("failed to start test gui server");
    // Give server background thread a moment to bind and accept connections
    std::thread::sleep(Duration::from_millis(50));
    (handle, jobs)
}

#[test]
fn test_api_health_endpoint() {
    let (server, _jobs) = spawn_test_server(4201);
    let url = format!("{}/api/health", server.url());

    let resp = reqwest::blocking::get(&url).expect("GET /api/health failed");
    assert_eq!(resp.status(), 200);

    let body: Value = resp.json().expect("parse json");
    assert_eq!(body["status"], "ok");
    assert!(body["version"].is_string());
    assert_eq!(body["service"], "alfred-gui-command-center");

    server.shutdown();
}

#[test]
fn test_api_telemetry_endpoint() {
    let (server, jobs) = spawn_test_server(4202);
    // Add a dummy running job to verify active count
    let _job_id = jobs.start("test_agent", "telemetry test prompt", ".", Some(12345));

    let url = format!("{}/api/telemetry", server.url());
    let resp = reqwest::blocking::get(&url).expect("GET /api/telemetry failed");
    assert_eq!(resp.status(), 200);

    let body: Value = resp.json().expect("parse json");
    assert!(body["cpu_usage"].is_number() || body["cpu_usage_pct"].is_number());
    assert!(body["memory_used_mb"].as_u64().unwrap_or(0) > 0);
    assert!(body["memory_total_mb"].as_u64().unwrap_or(0) > 0);
    assert!(!body["os"].as_str().unwrap_or("").is_empty());
    assert!(body["uptime_sec"].is_number() || body["uptime_seconds"].is_number());
    assert!(body["active_jobs"].as_u64().unwrap_or(0) >= 1);

    server.shutdown();
}

#[test]
fn test_api_fleet_list_and_get() {
    let (server, jobs) = spawn_test_server(4203);

    // Insert mock jobs
    let id1 = jobs.start("agy", "Analyze security posture", "C:\\Projects\\ALFRED", Some(9001));
    jobs.append_line(&id1, "Scanning files...");

    let url_list = format!("{}/api/fleet", server.url());
    let resp = reqwest::blocking::get(&url_list).expect("GET /api/fleet");
    assert_eq!(resp.status(), 200);

    let array: Vec<Value> = resp.json().expect("expected json array");
    let found = array.iter().find(|j| j["id"] == id1).expect("job in list");
    assert_eq!(found["agent"], "agy");
    assert_eq!(found["cwd"], "C:\\Projects\\ALFRED");
    assert_eq!(found["status"], "running");
    assert_eq!(found["pid"], 9001);
    assert!(found["started"].is_string());
    assert!(found["output_tail"].as_str().unwrap().contains("Scanning files..."));

    // Query single job
    let url_get = format!("{}/api/fleet/{}", server.url(), id1);
    let resp_get = reqwest::blocking::get(&url_get).expect("GET /api/fleet/:id");
    assert_eq!(resp_get.status(), 200);
    let job_obj: Value = resp_get.json().expect("job object");
    assert_eq!(job_obj["id"], id1);

    // Query 404 for nonexistent job
    let url_404 = format!("{}/api/fleet/job-does-not-exist-9999", server.url());
    let resp_404 = reqwest::blocking::get(&url_404).expect("GET /api/fleet/:id 404");
    assert_eq!(resp_404.status(), 404);

    server.shutdown();
}

#[test]
fn test_api_fleet_dispatch_execution() {
    let (server, _jobs) = spawn_test_server(4204);

    let url_dispatch = format!("{}/api/fleet/dispatch", server.url());
    let client = reqwest::blocking::Client::new();

    let payload = serde_json::json!({
        "agent": "cmd",
        "prompt": "echo ALFRED_DISPATCH_SUCCESS_TOKEN",
        "auto_approve": true
    });

    let resp = client
        .post(&url_dispatch)
        .json(&payload)
        .send()
        .expect("POST /api/fleet/dispatch");
    assert_eq!(resp.status(), 201);

    let body: Value = resp.json().expect("dispatch response");
    assert_eq!(body["status"], "ok");
    let job_id = body["job_id"].as_str().expect("job_id string").to_string();
    assert!(body["pid"].is_number());

    // Poll until job completes
    let mut finished = false;
    let url_poll = format!("{}/api/fleet/{}", server.url(), job_id);
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(poll_resp) = reqwest::blocking::get(&url_poll) {
            if let Ok(poll_body) = poll_resp.json::<Value>() {
                let status = poll_body["status"].as_str().unwrap_or("");
                if status == "done" || status == "failed" {
                    finished = true;
                    break;
                }
            }
        }
    }
    assert!(finished, "dispatched job did not finish in time");

    // Verify log contents via logs endpoint
    let url_logs = format!("{}/api/fleet/{}/logs", server.url(), job_id);
    let resp_logs = reqwest::blocking::get(&url_logs).expect("GET /api/fleet/:id/logs");
    assert_eq!(resp_logs.status(), 200);
    let log_body: Value = resp_logs.json().expect("parse log json");
    let log_text = log_body["logs"].as_str().unwrap_or("");
    assert!(
        log_text.contains("ALFRED_DISPATCH_SUCCESS_TOKEN"),
        "expected token in logs: {}",
        log_text
    );

    server.shutdown();
}

#[test]
fn test_api_fleet_stdin_unblocking() {
    let (server, jobs) = spawn_test_server(4205);

    // Spawn a genuine child process that waits for stdin input on Windows
    let script = "echo Approve command? [y/n] & set /p user_choice= & echo USER_ENTERED:%user_choice%";
    let client = reqwest::blocking::Client::new();

    let (job_id, _, _, _) = jobs
        .dispatch(&alfred_gui::TaskDispatchRequest {
            agent: Some("cmd".into()),
            harness: None,
            prompt: script.into(),
            cwd: None,
            model: None,
            auto_approve: false,
            isolate_worktree: false,
            max_seconds: Some(30),
        })
        .expect("dispatch interactive script");

    // Wait until output is parsed and status transitions to blocked
    let mut is_blocked = false;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(j) = jobs.get(&job_id) {
            if j.status == "blocked" {
                is_blocked = true;
                break;
            }
        }
    }
    assert!(is_blocked, "job failed to transition to blocked status");

    // Unblock via POST /api/fleet/:id/stdin
    let url_stdin = format!("{}/api/fleet/{}/stdin", server.url(), job_id);
    let stdin_payload = serde_json::json!({
        "input": "yes_proceed\n"
    });

    let resp_stdin = client
        .post(&url_stdin)
        .json(&stdin_payload)
        .send()
        .expect("POST /api/fleet/:id/stdin");
    assert_eq!(resp_stdin.status(), 200);

    let stdin_body: Value = resp_stdin.json().expect("stdin json");
    assert_eq!(stdin_body["status"], "ok");
    assert_eq!(stdin_body["new_status"], "running");

    // Poll until job completes
    let mut finished = false;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(j) = jobs.get(&job_id) {
            if j.status == "done" {
                finished = true;
                break;
            }
        }
    }
    assert!(finished, "job did not finish after stdin was provided");

    let log = jobs.read_log(&job_id).unwrap_or_default();
    assert!(
        log.contains("USER_ENTERED:yes_proceed") || log.contains("[stdin] yes_proceed"),
        "expected user input reflected in log: {}",
        log
    );

    server.shutdown();
}

#[test]
fn test_api_fleet_kill_process_tree() {
    let (server, jobs) = spawn_test_server(4206);

    // Spawn a long-running child process
    let (job_id, _, _, pid) = jobs
        .dispatch(&alfred_gui::TaskDispatchRequest {
            agent: Some("cmd".into()),
            harness: None,
            prompt: "ping 127.0.0.1 -n 60 > nul".into(),
            cwd: None,
            model: None,
            auto_approve: false,
            isolate_worktree: false,
            max_seconds: Some(60),
        })
        .expect("dispatch long running ping");

    assert!(pid.is_some());
    std::thread::sleep(Duration::from_millis(100));

    // Kill process tree via POST /api/fleet/:id/kill
    let url_kill = format!("{}/api/fleet/{}/kill", server.url(), job_id);
    let client = reqwest::blocking::Client::new();
    let resp = client.post(&url_kill).send().expect("POST /api/fleet/:id/kill");
    assert_eq!(resp.status(), 200);

    let body: Value = resp.json().expect("kill response");
    assert_eq!(body["status"], "ok");
    let killed_list = body["killed"].as_array().expect("killed array");
    assert!(killed_list.iter().any(|k| k == &job_id));

    // Verify job status changed to killed
    let job = jobs.get(&job_id).expect("job exists");
    assert_eq!(job.status, "killed");

    server.shutdown();
}

#[test]
fn test_api_automatic_port_escalation() {
    // Start first server on 4207
    let (server1, _jobs1) = spawn_test_server(4207);
    assert_eq!(server1.port, 4207);

    // Start second server also requesting 4207 with auto_port_search=true
    let jobs2 = Arc::new(Jobs::new());
    let cfg2 = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: 4207,
        max_port: 4212,
        open_window: false,
        auto_port_search: true,
    };
    let server2 = start_gui_server(jobs2, cfg2).expect("server2 should escalate");
    assert_eq!(server2.port, 4208, "server2 should escalate to next port 4208");

    // Both servers should respond to health check
    let resp1 = reqwest::blocking::get(format!("{}/api/health", server1.url())).unwrap();
    assert_eq!(resp1.status(), 200);

    let resp2 = reqwest::blocking::get(format!("{}/api/health", server2.url())).unwrap();
    assert_eq!(resp2.status(), 200);

    server1.shutdown();
    server2.shutdown();
}
