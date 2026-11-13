//! Integration test suite for Chat, Threads, Workspaces, and Context Detection (Milestone Phase 1).

use alfred_gui::{start_gui_server, GuiConfig, Jobs};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Helper to spin up a GUI server with an isolated temporary ALFRED_HOME and unique port.
fn spawn_isolated_test_server(base_port: u16) -> (alfred_gui::GuiServerHandle, Arc<Jobs>, PathBuf) {
    let tmp_home = std::env::temp_dir().join(format!("alfred_chat_test_{}_{}", base_port, std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_home);
    let _ = std::fs::create_dir_all(&tmp_home);
    std::env::set_var("ALFRED_HOME", &tmp_home);

    let jobs = Arc::new(Jobs::new());
    let cfg = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: base_port,
        max_port: base_port + 10,
        open_window: false,
        auto_port_search: true,
    };
    let handle = start_gui_server(jobs.clone(), cfg).expect("failed to start test gui server");
    std::thread::sleep(Duration::from_millis(60));
    (handle, jobs, tmp_home)
}

#[test]
fn test_api_context_detection() {
    let (server, _jobs, tmp) = spawn_isolated_test_server(4610);
    let client = reqwest::blocking::Client::new();

    let resp = client
        .get(format!("{}/api/context", server.url()))
        .send()
        .expect("GET /api/context failed");

    assert_eq!(resp.status(), 200);
    let body: Value = resp.json().expect("parse context json");

    assert!(body["harness"].is_string(), "harness must be string");
    assert!(body["project_name"].is_string(), "project_name must be string");
    assert!(body["project_path"].is_string(), "project_path must be string");
    assert!(body["branch"].is_string(), "branch must be string");
    assert!(body["chat_title"].is_string(), "chat_title must be string");
    assert!(body["active_threads"].is_number(), "active_threads must be number");

    server.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_api_workspaces_list_and_switch() {
    let (server, _jobs, tmp) = spawn_isolated_test_server(4620);
    let client = reqwest::blocking::Client::new();

    // 1. List workspaces
    let resp = client
        .get(format!("{}/api/workspaces", server.url()))
        .send()
        .expect("GET /api/workspaces failed");

    assert_eq!(resp.status(), 200);
    let body: Value = resp.json().expect("parse workspaces json");
    assert!(body.is_array());
    let arr = body.as_array().unwrap();
    assert!(!arr.is_empty(), "must contain at least current workspace");

    // 2. Switch workspace to temp directory
    let switch_resp = client
        .post(format!("{}/api/workspaces/switch", server.url()))
        .json(&json!({ "path": tmp.to_string_lossy().to_string() }))
        .send()
        .expect("POST /api/workspaces/switch failed");

    assert_eq!(switch_resp.status(), 200);
    let switch_body: Value = switch_resp.json().expect("parse switch json");
    assert_eq!(switch_body["status"], "ok");

    server.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_api_threads_crud_lifecycle() {
    let (server, _jobs, tmp) = spawn_isolated_test_server(4630);
    let client = reqwest::blocking::Client::new();

    // 1. Initially threads list should be empty
    let list_resp: Vec<Value> = client
        .get(format!("{}/api/threads", server.url()))
        .send()
        .expect("GET /api/threads failed")
        .json()
        .expect("parse threads list");
    assert!(list_resp.is_empty());

    // 2. Create new thread
    let create_resp = client
        .post(format!("{}/api/threads", server.url()))
        .json(&json!({
            "title": "Refactor Telemetry Hooks",
            "workspace": tmp.to_string_lossy().to_string(),
            "harness": "claude"
        }))
        .send()
        .expect("POST /api/threads failed");

    assert_eq!(create_resp.status(), 201);
    let created: Value = create_resp.json().expect("parse created thread");
    let thread_id = created["id"].as_str().expect("id must be string").to_string();
    assert_eq!(created["title"], "Refactor Telemetry Hooks");
    assert_eq!(created["harness"], "claude");

    // 3. Get thread detail
    let get_resp = client
        .get(format!("{}/api/threads/{}", server.url(), thread_id))
        .send()
        .expect("GET thread detail failed");

    assert_eq!(get_resp.status(), 200);
    let detail: Value = get_resp.json().expect("parse detail json");
    assert_eq!(detail["id"], thread_id);
    assert_eq!(detail["messages"].as_array().map(|a| a.len()), Some(0));

    // 4. Update thread title (PATCH)
    let patch_resp = client
        .patch(format!("{}/api/threads/{}", server.url(), thread_id))
        .json(&json!({ "title": "Settings Panel Refactor" }))
        .send()
        .expect("PATCH thread failed");

    assert_eq!(patch_resp.status(), 200);

    // 5. Verify updated title
    let verify_resp: Value = client
        .get(format!("{}/api/threads/{}", server.url(), thread_id))
        .send()
        .expect("GET after patch failed")
        .json()
        .expect("parse json");
    assert_eq!(verify_resp["title"], "Settings Panel Refactor");

    // 6. Delete thread (DELETE)
    let del_resp = client
        .delete(format!("{}/api/threads/{}", server.url(), thread_id))
        .send()
        .expect("DELETE thread failed");
    assert_eq!(del_resp.status(), 200);

    // 7. Verify 404 after delete
    let after_del = client
        .get(format!("{}/api/threads/{}", server.url(), thread_id))
        .send()
        .expect("GET after delete");
    assert_eq!(after_del.status(), 404);

    server.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_api_send_message_and_stream() {
    let (server, _jobs, tmp) = spawn_isolated_test_server(4640);
    let client = reqwest::blocking::Client::new();

    // 1. Create a thread
    let created: Value = client
        .post(format!("{}/api/threads", server.url()))
        .json(&json!({
            "title": "Stream Test",
            "workspace": tmp.to_string_lossy().to_string(),
            "harness": "alfred"
        }))
        .send()
        .expect("POST thread failed")
        .json()
        .expect("parse thread");
    let thread_id = created["id"].as_str().unwrap();

    // 2. Send message turn
    let send_resp = client
        .post(format!("{}/api/threads/{}/messages", server.url(), thread_id))
        .json(&json!({
            "text": "Hello ALFRED, what is your status?",
            "harness": "alfred"
        }))
        .send()
        .expect("POST message failed");

    assert_eq!(send_resp.status(), 202);
    let send_body: Value = send_resp.json().expect("parse send response");
    assert_eq!(send_body["status"], "accepted");

    // Give background turn forwarder a moment to process NullChatBackend reply
    std::thread::sleep(Duration::from_millis(150));

    // 3. Verify messages were recorded in thread
    let detail: Value = client
        .get(format!("{}/api/threads/{}", server.url(), thread_id))
        .send()
        .expect("GET thread detail")
        .json()
        .expect("parse detail");

    let messages = detail["messages"].as_array().expect("messages array");
    assert!(messages.len() >= 2, "must contain user message and assistant reply, got {}", messages.len());
    assert_eq!(messages[0]["role"], "user");
    assert!(messages[0]["content"].as_str().unwrap().contains("Hello ALFRED"));
    assert_eq!(messages[1]["role"], "assistant");
    assert!(messages[1]["content"].as_str().unwrap().contains("received your instruction"));

    // 4. Test approval endpoint
    let app_resp = client
        .post(format!("{}/api/approvals/test-apr-1", server.url()))
        .json(&json!({ "allow": true }))
        .send()
        .expect("POST approval");
    assert_eq!(app_resp.status(), 200);

    server.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_api_fleet_prune() {
    let (server, jobs, tmp) = spawn_isolated_test_server(4650);
    let client = reqwest::blocking::Client::new();

    // Create a finished test job in this isolated jobs store
    let job_id = jobs.start("test_agent", "prune test prompt", &tmp.to_string_lossy(), None);
    jobs.finish(&job_id, "done", Some(0), "completed output");

    // Verify job exists
    assert_eq!(jobs.list().len(), 1);

    // Call POST /api/fleet/prune
    let prune_resp = client
        .post(format!("{}/api/fleet/prune", server.url()))
        .send()
        .expect("POST /api/fleet/prune failed");

    assert_eq!(prune_resp.status(), 200);
    let body: Value = prune_resp.json().expect("parse prune json");
    assert_eq!(body["status"], "ok");
    assert_eq!(body["pruned"], 1);

    // Verify jobs store is now empty
    assert_eq!(jobs.list().len(), 0);

    server.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}


#[test]
fn test_api_replace_from_and_workspace_files_git() {
    let (server, _jobs, tmp) = spawn_isolated_test_server(4660);
    let client = reqwest::blocking::Client::new();

    // 1. Thread replace_from truncation
    let created: Value = client
        .post(format!("{}/api/threads", server.url()))
        .json(&json!({
            "title": "Edit Resend Test",
            "workspace": tmp.to_string_lossy().to_string(),
            "harness": "alfred"
        }))
        .send()
        .expect("POST thread")
        .json()
        .expect("parse thread");
    let tid = created["id"].as_str().unwrap();

    let r1 = client
        .post(format!("{}/api/threads/{}/messages", server.url(), tid))
        .json(&json!({ "text": "Initial turn", "harness": "alfred" }))
        .send()
        .expect("POST first message");
    assert_eq!(r1.status(), 202);
    std::thread::sleep(Duration::from_millis(120));

    let r2 = client
        .post(format!("{}/api/threads/{}/messages", server.url(), tid))
        .json(&json!({ "text": "Edited turn", "harness": "alfred", "replace_from": 0 }))
        .send()
        .expect("POST replace_from message");
    assert_eq!(r2.status(), 202);
    std::thread::sleep(Duration::from_millis(120));

    let detail: Value = client
        .get(format!("{}/api/threads/{}", server.url(), tid))
        .send()
        .expect("GET thread")
        .json()
        .expect("parse thread");
    let msgs = detail["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2, "replace_from=0 must replace prior turns cleanly, got {:?}", msgs);
    assert!(msgs[0]["content"].as_str().unwrap().contains("Edited turn"));

    // 2. Workspace files autocomplete endpoint
    let files_resp: Value = client
        .get(format!("{}/api/workspace/files?q=Cargo", server.url()))
        .send()
        .expect("GET /api/workspace/files")
        .json()
        .expect("parse workspace files");
    let files = files_resp["files"].as_array().expect("files array");
    assert!(
        files.iter().any(|f| f.as_str().map(|s| s.ends_with("Cargo.toml")).unwrap_or(false)),
        "expected Cargo.toml in workspace file results: {:?}",
        files
    );

    // 3. Git action path traversal guard
    let bad_git = client
        .post(format!("{}/api/workspace/git", server.url()))
        .json(&json!({ "action": "stage", "path": "../escape.txt" }))
        .send()
        .expect("POST /api/workspace/git traversal");
    assert_eq!(bad_git.status(), 400);

    server.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}
