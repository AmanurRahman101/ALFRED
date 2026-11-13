use std::sync::Arc;
use alfred_gui::harness::{clean_file_uri, HarnessManager};
use alfred_gui::{
    start_gui_server_with_chat, GuiConfig, Jobs, NullChatBackend, ThreadStore,
};

#[test]
fn test_clean_file_uri_decoding() {
    let raw = "file:///c%3A/Users/rahma/OneDrive/Documents/Projects/465%20assignment";
    let cleaned = clean_file_uri(raw);
    assert_eq!(cleaned, "C:/Users/rahma/OneDrive/Documents/Projects/465 assignment");

    let unix_style = "file:///home/user/my%20project";
    let cleaned_unix = clean_file_uri(unix_style);
    assert_eq!(cleaned_unix, "home/user/my project");
}

#[tokio::test]
async fn test_harness_manager_listing_and_sessions() {
    let tmp_home = std::env::temp_dir().join(format!("alfred_harness_test_1_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_home);
    let _ = std::fs::create_dir_all(&tmp_home);
    std::env::set_var("ALFRED_HOME", &tmp_home);

    let threads = Arc::new(ThreadStore::new());
    let jobs = Arc::new(Jobs::new());

    // Create a sample thread
    threads.create(Some("Test Chat"), "C:/Projects/Sample", "alfred");

    let mgr = HarnessManager::new(threads.clone(), jobs.clone());

    let harnesses = mgr.list_harnesses();
    assert!(harnesses.len() >= 6);

    let alfred_harness = harnesses.iter().find(|h| h.id == "alfred").expect("alfred harness");
    assert_eq!(alfred_harness.name, "ALFRED Native");
    assert!(alfred_harness.installed);
    assert!(alfred_harness.surfaces.contains(&"cli".to_string()));
    assert!(alfred_harness.surfaces.contains(&"app".to_string()));

    let sessions = mgr.discover_sessions("alfred");
    assert!(!sessions.is_empty());
    assert_eq!(sessions[0].project_name, "Sample");
    assert_eq!(sessions[0].title, "Test Chat");
}

#[tokio::test]
async fn test_harness_rest_endpoints() {
    let tmp_home = std::env::temp_dir().join(format!("alfred_harness_test_2_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_home);
    let _ = std::fs::create_dir_all(&tmp_home);
    std::env::set_var("ALFRED_HOME", &tmp_home);

    let jobs = Arc::new(Jobs::new());
    let cfg = GuiConfig {
        bind_host: "127.0.0.1".to_string(),
        bind_port: 4890,
        max_port: 4900,
        open_window: false,
        auto_port_search: true,
    };

    let srv = start_gui_server_with_chat(jobs.clone(), cfg, Arc::new(NullChatBackend))
        .expect("start server");
    let base_url = srv.url();

    let client = reqwest::Client::new();

    // 1. GET /api/harnesses
    let res = client
        .get(format!("{}/api/harnesses", base_url))
        .send()
        .await
        .expect("get harnesses");
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let list: serde_json::Value = res.json().await.expect("json");
    assert!(list.as_array().expect("array").len() >= 6);

    // 2. GET /api/harnesses/alfred/sessions
    let res2 = client
        .get(format!("{}/api/harnesses/alfred/sessions", base_url))
        .send()
        .await
        .expect("get alfred sessions");
    assert_eq!(res2.status(), reqwest::StatusCode::OK);

    srv.shutdown();
}


#[test]
fn test_harness_hermes_registered_and_session_detail_endpoints() {
    let (server, _jobs, tmp) = {
        let tmp_home = std::env::temp_dir().join(format!("alfred_harness_p4_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_home);
        let _ = std::fs::create_dir_all(&tmp_home);
        std::env::set_var("ALFRED_HOME", &tmp_home);
        let jobs = std::sync::Arc::new(alfred_gui::Jobs::new());
        let cfg = alfred_gui::GuiConfig {
            bind_host: "127.0.0.1".to_string(),
            bind_port: 4540,
            max_port: 4550,
            open_window: false,
            auto_port_search: true,
        };
        let handle = alfred_gui::start_gui_server(jobs.clone(), cfg).expect("start test gui server");
        std::thread::sleep(std::time::Duration::from_millis(50));
        (handle, jobs, tmp_home)
    };

    let client = reqwest::blocking::Client::new();
    let harnesses: Vec<serde_json::Value> = client
        .get(format!("{}/api/harnesses", server.url()))
        .send()
        .expect("GET /api/harnesses")
        .json()
        .expect("parse harnesses");
    assert!(
        harnesses.iter().any(|h| h["id"] == "hermes"),
        "hermes harness must be registered"
    );

    let hermes_sessions: serde_json::Value = client
        .get(format!("{}/api/harnesses/hermes/sessions", server.url()))
        .send()
        .expect("GET /api/harnesses/hermes/sessions")
        .json()
        .expect("parse hermes sessions");
    assert!(hermes_sessions.is_array());

    // Create a native ALFRED thread and inspect + fork via harness transcript endpoints.
    let created: serde_json::Value = client
        .post(format!("{}/api/threads", server.url()))
        .json(&serde_json::json!({
            "title": "Transcript Source",
            "workspace": tmp.to_string_lossy().to_string(),
            "harness": "alfred"
        }))
        .send()
        .expect("POST /api/threads")
        .json()
        .expect("parse thread");
    let sid = created["id"].as_str().unwrap();

    let detail_resp = client
        .get(format!("{}/api/harnesses/alfred/sessions/{}", server.url(), sid))
        .send()
        .expect("GET transcript");
    assert_eq!(detail_resp.status(), 200);
    let detail: serde_json::Value = detail_resp.json().expect("parse transcript");
    assert_eq!(detail["session_id"], sid);
    assert_eq!(detail["harness"], "alfred");
    assert!(detail["messages"].is_array());

    let fork_resp = client
        .post(format!("{}/api/harnesses/alfred/sessions/{}/fork", server.url(), sid))
        .send()
        .expect("POST fork");
    assert!(fork_resp.status().is_success());
    let forked: serde_json::Value = fork_resp.json().expect("parse forked thread");
    assert_ne!(forked["id"].as_str().unwrap(), sid);
    assert!(forked["title"].as_str().unwrap().contains("Transcript Source"));

    server.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}
