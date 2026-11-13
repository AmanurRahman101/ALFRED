//! Automated integration tests for ALFRED Cybernetic Command Center Frontend Dashboard
//! Verifies embedded static assets (HTML, CSS, JS, favicon) and desktop integration.

use alfred_gui::{start_gui_server, GuiConfig, Jobs};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

/// Helper to spin up an isolated test server instance.
fn spawn_test_dashboard_server(base_port: u16) -> (alfred_gui::GuiServerHandle, Arc<Jobs>) {
    let tmp = std::env::temp_dir().join(format!("alfred_test_dash_{}_{}", base_port, std::process::id()));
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
    let handle = start_gui_server(jobs.clone(), cfg).expect("failed to start test GUI server");
    std::thread::sleep(Duration::from_millis(50));
    (handle, jobs)
}

#[test]
fn test_dashboard_root_serves_html() {
    let (server, _jobs) = spawn_test_dashboard_server(4240);
    let url = format!("{}/", server.url());

    let resp = reqwest::blocking::get(&url).expect("GET / failed");
    assert_eq!(resp.status(), 200);

    let content_type = resp
        .headers()
        .get("content-type")
        .expect("missing content-type")
        .to_str()
        .unwrap();
    assert!(
        content_type.contains("text/html"),
        "expected text/html, got {}",
        content_type
    );

    let body = resp.text().expect("failed to read response body");
    // Verify key Cybernetic Obsidian dashboard elements
    assert!(body.contains("ALFRED"), "body must contain ALFRED title");
    assert!(
        body.contains("COMMAND CENTER"),
        "body must contain COMMAND CENTER header"
    );
    assert!(
        body.contains("obsidian-theme"),
        "body must include obsidian-theme class"
    );
    assert!(
        body.contains("telemetryBar"),
        "body must contain telemetryBar container"
    );
    assert!(
        body.contains("fleetCardsList"),
        "body must contain fleetCardsList"
    );
    assert!(
        body.contains("terminalContainer"),
        "body must contain terminalContainer"
    );
    assert!(
        body.contains("urgentStdinBanner"),
        "body must contain urgentStdinBanner"
    );
    assert!(
        body.contains("dispatchModal"),
        "body must contain dispatchModal"
    );
    assert!(
        body.contains("btnMic") && body.contains("voiceStrip"),
        "body must expose the hands-free voice controls"
    );
    assert!(
        body.contains("slashMenu")
            && body.contains("slashHelpModal")
            && body.contains("slashHelpList"),
        "body must expose the slash command menu and reference"
    );
    assert!(
        body.contains("/style.css"),
        "body must reference stylesheet /style.css"
    );
    assert!(
        body.contains("/app.js"),
        "body must reference script /app.js"
    );

    server.shutdown();
}

#[test]
fn test_dashboard_index_html_alias() {
    let (server, _jobs) = spawn_test_dashboard_server(4241);
    let url = format!("{}/index.html", server.url());

    let resp = reqwest::blocking::get(&url).expect("GET /index.html failed");
    assert_eq!(resp.status(), 200);

    let body = resp.text().expect("failed to read body");
    assert!(body.contains("ALFRED"));
    assert!(body.contains("obsidian-theme"));

    server.shutdown();
}

#[test]
fn test_dashboard_style_css_served() {
    let (server, _jobs) = spawn_test_dashboard_server(4242);
    let url = format!("{}/style.css", server.url());

    let resp = reqwest::blocking::get(&url).expect("GET /style.css failed");
    assert_eq!(resp.status(), 200);

    let content_type = resp
        .headers()
        .get("content-type")
        .expect("missing content-type")
        .to_str()
        .unwrap();
    assert!(
        content_type.contains("text/css"),
        "expected text/css, got {}",
        content_type
    );

    let body = resp.text().expect("failed to read body");
    assert!(
        body.contains("obsidian-theme"),
        "CSS must contain obsidian-theme rule"
    );
    assert!(
        body.contains("--accent-gold"),
        "CSS must define gold accent variable"
    );
    assert!(
        body.contains("ansi-"),
        "CSS must define ANSI color classes for terminal log rendering"
    );
    assert!(
        body.contains("stdin-urgent-banner"),
        "CSS must style urgent stdin banner"
    );
    assert!(
        body.contains(".slash-menu") && body.contains(".slash-help-modal"),
        "CSS must style the slash command menu and reference"
    );

    server.shutdown();
}

#[test]
fn test_dashboard_app_js_served() {
    let (server, _jobs) = spawn_test_dashboard_server(4243);
    let url = format!("{}/app.js", server.url());

    let resp = reqwest::blocking::get(&url).expect("GET /app.js failed");
    assert_eq!(resp.status(), 200);

    let content_type = resp
        .headers()
        .get("content-type")
        .expect("missing content-type")
        .to_str()
        .unwrap();
    assert!(
        content_type.contains("javascript"),
        "expected javascript content-type, got {}",
        content_type
    );

    let body = resp.text().expect("failed to read body");
    assert!(
        body.contains("connectWebSocket"),
        "JS must contain WebSocket connector"
    );
    assert!(
        body.contains("parseAnsiToHtml"),
        "JS must contain ANSI color parser"
    );
    assert!(
        body.contains("sendStdin"),
        "JS must contain Stdin unblocking sender"
    );
    assert!(
        body.contains("fetchFleet"),
        "JS must contain fleet fetcher"
    );
    assert!(
        body.contains("selectSession"),
        "JS must contain session selector"
    );
    assert!(
        body.contains("startVoiceListen") && body.contains("startSessionRename"),
        "JS must contain voice capture and per-chat rename handlers"
    );
    assert!(
        body.contains("getSlashCommands")
            && body.contains("handleSlashCommand")
            && body.contains("renderSlashMenu")
            && body.contains("openSlashHelp"),
        "JS must contain the slash command registry, dispatcher, menu, and reference"
    );

    server.shutdown();
}

#[test]
fn test_dashboard_favicon_served() {
    let (server, _jobs) = spawn_test_dashboard_server(4244);
    let url = format!("{}/favicon.ico", server.url());

    let resp = reqwest::blocking::get(&url).expect("GET /favicon.ico failed");
    assert_eq!(resp.status(), 200);

    let body = resp.text().expect("failed to read body");
    assert!(body.contains("<svg"), "favicon should serve SVG emblem");

    server.shutdown();
}

#[test]
fn test_dashboard_brain_picker_present_and_api() {
    let (server, _jobs) = spawn_test_dashboard_server(4246);

    let html = reqwest::blocking::get(format!("{}/", server.url()))
        .expect("GET /")
        .text()
        .expect("read html");
    for marker in ["brainModal", "brainProviderList", "brainModelList", "pillModel", "btnBrainPicker"] {
        assert!(html.contains(marker), "dashboard must expose {}", marker);
    }

    let resp = reqwest::blocking::get(format!("{}/api/brain", server.url()))
        .expect("GET /api/brain");
    assert_eq!(resp.status(), 200);
    let state: Value = resp.json().expect("parse brain state");
    assert!(state.get("provider").is_some(), "brain state must report provider");
    assert!(state.get("models").is_some(), "brain state must report model catalog");
    assert!(state.get("providers").is_some(), "brain state must report provider catalog");

    // Switching must fail cleanly rather than panic on the standalone backend.
    let resp = reqwest::blocking::Client::new()
        .post(format!("{}/api/brain", server.url()))
        .json(&serde_json::json!({ "provider": "openai", "model": "gpt-4.1" }))
        .send()
        .expect("POST /api/brain");
    assert_eq!(resp.status(), 400);

    server.shutdown();
}

#[test]
fn test_dashboard_end_to_end_flow() {
    let (server, _jobs) = spawn_test_dashboard_server(4245);
    let client = reqwest::blocking::Client::new();

    // 1. Load HTML dashboard
    let html_resp = client
        .get(format!("{}/", server.url()))
        .send()
        .expect("GET /");
    assert_eq!(html_resp.status(), 200);

    // 2. Dispatch a task via REST
    let dispatch_payload = serde_json::json!({
        "agent": "alfred",
        "prompt": "echo dashboard_e2e_verified",
        "cwd": "."
    });
    let dispatch_resp = client
        .post(format!("{}/api/fleet/dispatch", server.url()))
        .json(&dispatch_payload)
        .send()
        .expect("POST /api/fleet/dispatch");
    assert_eq!(dispatch_resp.status(), 201);
    let dispatch_data: Value = dispatch_resp.json().expect("parse json");
    let job_id = dispatch_data["id"].as_str().expect("job id string");

    // 3. Inspect job in fleet list
    let fleet_resp = client
        .get(format!("{}/api/fleet", server.url()))
        .send()
        .expect("GET /api/fleet");
    assert_eq!(fleet_resp.status(), 200);
    let fleet_data: Value = fleet_resp.json().expect("parse fleet");
    let fleet_list = fleet_data.as_array().expect("array of jobs");
    assert!(
        fleet_list.iter().any(|j| j["id"] == job_id),
        "dispatched job must appear in fleet list"
    );

    // 4. Test interactive stdin endpoint
    let stdin_payload = serde_json::json!({
        "input": "test_input_stream\n"
    });
    let stdin_resp = client
        .post(format!("{}/api/fleet/{}/stdin", server.url(), job_id))
        .json(&stdin_payload)
        .send()
        .expect("POST /api/fleet/:id/stdin");
    assert_eq!(stdin_resp.status(), 200);

    // 5. Query telemetry
    let tel_resp = client
        .get(format!("{}/api/telemetry", server.url()))
        .send()
        .expect("GET /api/telemetry");
    assert_eq!(tel_resp.status(), 200);

    server.shutdown();
}


#[test]
fn test_dashboard_phase3_workbench_and_agent_resize_contract() {
    let (server, _jobs) = spawn_test_dashboard_server(4248);
    let client = reqwest::blocking::Client::new();

    let html = client
        .get(format!("{}/", server.url()))
        .send()
        .expect("GET /")
        .text()
        .expect("read html");

    for marker in [
        "mentionMenu",
        "composerQueue",
        "diffFilterBar",
        "btnReviewDiff",
        "btnAgentDirectMode",
        "btnDrawerWide",
        "<option value=\"hermes\">hermes</option>",
    ] {
        assert!(html.contains(marker), "dashboard must expose {}", marker);
    }

    let js = client
        .get(format!("{}/app.js", server.url()))
        .send()
        .expect("GET /app.js")
        .text()
        .expect("read app.js");
    for fn_name in [
        "forkExternalSession",
        "resumeExternalInAgent",
        "toggleAgentDirectMode",
        "runWorkspaceGitAction",
        "updateMentionMenu",
        "startEditMessage",
        "regenerateFromCard",
    ] {
        assert!(js.contains(fn_name), "app.js must define {}", fn_name);
    }

    // Spawn a shell pane, check ANSI read & resize endpoint, and stop cleanly.
    let spawn = client
        .post(format!("{}/api/agents", server.url()))
        .json(&serde_json::json!({ "kind": "shell", "name": "phase3-test" }))
        .send()
        .expect("POST /api/agents");
    if spawn.status().is_success() {
        let body: Value = spawn.json().expect("parse spawn");
        let pane_id = body["pane_id"].as_str().unwrap();

        let resize = client
            .post(format!("{}/api/agents/{}/resize", server.url(), pane_id))
            .json(&serde_json::json!({ "cols": 100, "rows": 30 }))
            .send()
            .expect("POST /api/agents/:id/resize");
        assert!(resize.status().is_success());

        let read = client
            .get(format!("{}/api/agents/{}/read", server.url(), pane_id))
            .send()
            .expect("GET /api/agents/:id/read");
        assert_eq!(read.status(), 200);
        let read_json: Value = read.json().expect("parse read");
        assert!(read_json.get("ansi_text").is_some(), "read response must include ansi_text");

        let _ = client
            .post(format!("{}/api/agents/{}/stop", server.url(), pane_id))
            .send();
    }

    server.shutdown();
}
