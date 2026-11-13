#![allow(dead_code, unused_imports)]

mod common;

use common::McpClient;
use serde_json::json;

// ============================================================================
// Requirement R2: Central Fleet Command
// ============================================================================

// ----------------------------------------------------------------------------
// Tier 1: Feature Coverage (Smoke & Happy Paths)
// ----------------------------------------------------------------------------

#[test]
fn test_r2_t1_check_jobs_snapshot() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("check_jobs", json!({}));
    assert!(!is_err, "check_jobs failed: {:?}", res);
    assert!(res["jobs"].is_array(), "expected jobs array in snapshot: {:?}", res);
    assert!(res["count"].is_number(), "expected count in snapshot: {:?}", res);
}

#[test]
fn test_r2_t1_manage_missions_lifecycle() {
    let mut client = McpClient::spawn();

    // 1. Start mission
    let (res_start, is_err_start) = client.call_tool(
        "manage_missions",
        json!({
            "action": "start",
            "goal": "Audit ALFRED core subsystems",
            "steps": ["Survey codebase", "Implement fixes", "Verify with tests"]
        }),
    );
    assert!(!is_err_start, "manage_missions start failed: {:?}", res_start);
    let mission = &res_start["started"];
    assert!(mission.is_object(), "expected 'started' mission object: {:?}", res_start);
    let mission_id = mission["id"].as_str().expect("mission id");

    // 2. Update step (1-based index)
    let (res_step, is_err_step) = client.call_tool(
        "manage_missions",
        json!({
            "action": "update_step",
            "step": 1,
            "status": "done",
            "verification": "Survey completed with 3 explorers"
        }),
    );
    assert!(!is_err_step, "manage_missions update_step failed: {:?}", res_step);
    assert!(res_step["mission"].is_object(), "expected updated mission: {:?}", res_step);

    // 3. List missions
    let (res_list, is_err_list) = client.call_tool("manage_missions", json!({"action": "list"}));
    assert!(!is_err_list, "manage_missions list failed: {:?}", res_list);
    let missions = res_list["missions"].as_array().expect("missions array");
    let found = missions.iter().any(|m| m["id"] == mission_id);
    assert!(found, "newly started mission not in list: {:?}", missions);
}

#[test]
fn test_r2_t1_manage_schedules_crud() {
    let mut client = McpClient::spawn();

    let sched_prompt = "Run daily backup verification";

    // 1. Add one-shot schedule
    let (res_add, is_err_add) = client.call_tool(
        "manage_schedules",
        json!({
            "action": "add",
            "prompt": sched_prompt,
            "interval_minutes": 120,
            "one_shot": true
        }),
    );
    assert!(!is_err_add, "manage_schedules add failed: {:?}", res_add);
    let added = &res_add["added"];
    assert!(added.is_object(), "expected added schedule: {:?}", res_add);
    assert_eq!(added["one_shot"], true);
    let sched_id = added["id"].as_str().expect("sched id");

    // 2. List schedules
    let (res_list, is_err_list) = client.call_tool("manage_schedules", json!({"action": "list"}));
    assert!(!is_err_list, "manage_schedules list failed: {:?}", res_list);
    let schedules = res_list["schedules"].as_array().expect("schedules array");
    let found = schedules.iter().any(|s| s["id"] == sched_id);
    assert!(found, "schedule was not in list after add: {:?}", schedules);

    // 3. Trigger schedule execution
    let (res_trig, is_err_trig) = client.call_tool(
        "manage_schedules",
        json!({
            "action": "trigger",
            "id": sched_id
        }),
    );
    assert!(!is_err_trig, "manage_schedules trigger failed: {:?}", res_trig);
    assert_eq!(res_trig["triggered"], true);

    // 4. Verify schedule is now disabled
    let (res_list2, is_err_list2) = client.call_tool("manage_schedules", json!({"action": "list"}));
    assert!(!is_err_list2);
    let schedules2 = res_list2["schedules"].as_array().expect("schedules array");
    let item = schedules2.iter().find(|s| s["id"] == sched_id).expect("schedule in list");
    assert_eq!(item["enabled"], false, "one-shot schedule must be disabled after trigger");

    // 5. Remove schedule
    let (res_rem, is_err_rem) = client.call_tool(
        "manage_schedules",
        json!({
            "action": "remove",
            "id": sched_id
        }),
    );
    assert!(!is_err_rem, "manage_schedules remove failed: {:?}", res_rem);
    assert_eq!(res_rem["removed"], true);
}

// ----------------------------------------------------------------------------
// Tier 2: Boundary & Corner Cases
// ----------------------------------------------------------------------------

#[test]
fn test_r2_t2_delegate_task_unknown_agent_error() {
    let mut client = McpClient::spawn();

    let (res, _) = client.call_tool(
        "delegate_task",
        json!({
            "prompt": "echo hello",
            "agent": "nonexistent_harness_xyz_99"
        }),
    );
    let err = res["error"].as_str().unwrap_or("");
    assert!(
        err.contains("Unknown agent") || err.contains("Supported:"),
        "expected unknown agent error, got: {:?}",
        res
    );
}

#[test]
fn test_r2_t2_kill_nonexistent_job_handling() {
    let mut client = McpClient::spawn();

    let (res, _) = client.call_tool(
        "kill_job",
        json!({
            "job_id": "job-nonexistent-uuid-99999"
        }),
    );
    // Gracefully returns count: 0 and stopped: [] without panic
    assert!(
        res["count"].as_u64() == Some(0) || res["stopped"].as_array().map(|a| a.is_empty()).unwrap_or(false),
        "expected graceful 0 stopped for nonexistent job: {:?}",
        res
    );
}

#[test]
fn test_r2_t2_manage_missions_invalid_action() {
    let mut client = McpClient::spawn();

    let (res, is_err) = client.call_tool(
        "manage_missions",
        json!({
            "action": "unsupported_action"
        }),
    );
    assert!(is_err || res.get("error").is_some(), "expected error for invalid mission action");
}

#[test]
fn test_r2_t2_manage_schedules_invalid_action() {
    let mut client = McpClient::spawn();

    let (res, is_err) = client.call_tool(
        "manage_schedules",
        json!({
            "action": "unsupported_schedule_action"
        }),
    );
    assert!(is_err || res.get("error").is_some(), "expected error for invalid schedule action");
}

// ----------------------------------------------------------------------------
// Tier 3: Cross-Feature Combinations & Workflows
// ----------------------------------------------------------------------------

#[test]
fn test_r2_t3_kill_all_jobs_surface() {
    let mut client = McpClient::spawn();

    // Kill all background jobs
    let (res, is_err) = client.call_tool(
        "kill_job",
        json!({
            "job_id": "all"
        }),
    );
    assert!(!is_err, "kill_job all failed: {:?}", res);
    assert!(
        res.get("count").is_some() || res.get("stopped").is_some(),
        "expected count or stopped array in kill_job response: {:?}",
        res
    );
}

// ----------------------------------------------------------------------------
// Tier 4: Real-World Workloads & Stress
// ----------------------------------------------------------------------------

#[test]
fn test_r2_t4_rapid_job_inspection_stress() {
    let mut client = McpClient::spawn();

    // Rapidly poll check_jobs to stress thread synchronization and mutex locks
    for i in 0..25 {
        let (res, is_err) = client.call_tool("check_jobs", json!({}));
        assert!(!is_err, "check_jobs failed at iteration {}: {:?}", i, res);
        assert!(res["jobs"].is_array());
    }
}

#[test]
fn test_r2_t1_check_jobs_fields_and_title() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("check_jobs", json!({}));
    assert!(!is_err, "check_jobs failed: {:?}", res);
    let jobs = res["jobs"].as_array().expect("jobs array");
    for j in jobs {
        assert!(j.get("id").is_some());
        assert!(j.get("agent").is_some());
        assert!(j.get("status").is_some());
        assert!(j.get("cwd").is_some());
        assert!(j.get("prompt").is_some());
        assert!(j.get("title").is_some());
    }
}

#[test]
fn test_r2_t2_check_jobs_stdin_unblocking() {
    let mut client = McpClient::spawn();
    // Test sending input without job_id returns error
    let (err_res, is_err) = client.call_tool("check_jobs", json!({"input": "y"}));
    assert!(is_err || err_res.get("error").is_some(), "expected error when job_id missing");

    // Test sending input to nonexistent job returns error gracefully
    let (err_res2, is_err2) = client.call_tool("check_jobs", json!({"job_id": "job-missing-99999", "input": "y"}));
    assert!(is_err2 || err_res2.get("error").is_some(), "expected error for missing job stdin");
}

#[test]
fn test_r2_t3_kill_job_with_all_flag_and_pid() {
    let mut client = McpClient::spawn();

    // Kill with all: true flag
    let (res_all, is_err_all) = client.call_tool("kill_job", json!({"all": true}));
    assert!(!is_err_all, "kill_job with all: true failed: {:?}", res_all);
    assert!(res_all.get("stopped").is_some());
    assert!(res_all.get("killed").is_some());
    assert!(res_all.get("count").is_some());

    // Kill with pid parameter
    let (res_pid, is_err_pid) = client.call_tool("kill_job", json!({"pid": 999999}));
    assert!(!is_err_pid, "kill_job with pid failed: {:?}", res_pid);
    assert!(res_pid.get("stopped").is_some());
}

