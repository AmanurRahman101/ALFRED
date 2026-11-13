#![allow(dead_code, unused_imports)]

mod common;

use common::{McpClient, TestSandbox};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::process::Command;

// ============================================================================
// Requirement R1: Flawless Project and Session Detection
// ============================================================================

// ----------------------------------------------------------------------------
// Tier 1: Feature Coverage (Smoke & Happy Paths)
// ----------------------------------------------------------------------------

#[test]
fn test_r1_t1_manage_workspaces_list() {
    let mut client = McpClient::spawn();
    let (res, is_err) = client.call_tool("manage_workspaces", json!({"action": "list"}));
    assert!(!is_err, "manage_workspaces list failed: {:?}", res);
    assert!(res["workspaces"].is_array(), "expected workspaces array: {:?}", res);
}

#[test]
fn test_r1_t1_manage_workspaces_add_and_switch() {
    let sandbox = TestSandbox::new("r1_ws_add");
    let proj_dir = sandbox.create_dir("MyTestProject");
    let proj_str = proj_dir.to_string_lossy().to_string();

    let mut client = McpClient::spawn();

    // 1. Add workspace
    let (res_add, is_err_add) = client.call_tool(
        "manage_workspaces",
        json!({
            "action": "add",
            "path": proj_str
        }),
    );
    assert!(!is_err_add, "failed to add workspace: {:?}", res_add);
    assert!(res_add.get("added").is_some(), "expected 'added' key: {:?}", res_add);

    // 2. Switch workspace
    let (res_switch, is_err_switch) = client.call_tool(
        "manage_workspaces",
        json!({
            "action": "switch",
            "path": proj_str
        }),
    );
    assert!(!is_err_switch, "failed to switch workspace: {:?}", res_switch);
    assert!(res_switch.get("switched_to").is_some(), "expected 'switched_to': {:?}", res_switch);

    // 3. Verify in list
    let (res_list, is_err_list) = client.call_tool("manage_workspaces", json!({"action": "list"}));
    assert!(!is_err_list, "failed to list workspaces: {:?}", res_list);
    let ws_arr = res_list["workspaces"].as_array().expect("workspaces array");
    let found = ws_arr.iter().any(|w| {
        w["name"] == "MyTestProject"
            || w["path"].as_str().map(|p| p.replace('/', "\\").eq_ignore_ascii_case(&proj_str.replace('/', "\\"))).unwrap_or(false)
    });
    assert!(found, "newly added workspace was not found in list: {:?}", ws_arr);
}

#[test]
fn test_r1_t1_project_scaffolding_and_workspace_registration() {
    let sandbox = TestSandbox::new("r1_scaffold");
    let target_parent = sandbox.create_dir("ScaffoldParent");
    let target_parent_str = target_parent.to_string_lossy().to_string();

    let mut client = McpClient::spawn();

    let (res, is_err) = client.call_tool(
        "create_project",
        json!({
            "name": "AlphaBot",
            "template": "empty",
            "path": target_parent_str,
            "git_init": true
        }),
    );
    assert!(!is_err, "create_project failed: {:?}", res);
    assert!(res.get("project_root").is_some(), "expected project_root: {:?}", res);

    let created_path = target_parent.join("AlphaBot");
    assert!(created_path.exists(), "project directory was not created on disk");
    assert!(created_path.join(".git").exists(), "git was not initialized in project");
}

#[test]
fn test_r1_t1_cli_harness_prefix_normalization() {
    let mut client = McpClient::spawn();

    // When invoking delegate_task with a known harness name with or without 'cli:' prefix,
    // it should recognize the harness (even if the binary is missing or fails execution,
    // the error must NOT say 'Unknown agent cli:claude').
    let (res_claude, _) = client.call_tool(
        "delegate_task",
        json!({
            "prompt": "echo test",
            "agent": "cli:claude"
        }),
    );
    let err_str = res_claude["error"].as_str().unwrap_or("");
    assert!(
        !err_str.contains("Unknown agent 'cli:claude'"),
        "agent prefix 'cli:' was not normalized: {}",
        err_str
    );

    let (res_opencode, _) = client.call_tool(
        "delegate_task",
        json!({
            "prompt": "echo test",
            "agent": "cli:opencode"
        }),
    );
    let err_opencode = res_opencode["error"].as_str().unwrap_or("");
    assert!(
        !err_opencode.contains("Unknown agent 'cli:opencode'"),
        "agent prefix 'cli:' was not normalized: {}",
        err_opencode
    );
}

// ----------------------------------------------------------------------------
// Tier 2: Boundary & Corner Cases
// ----------------------------------------------------------------------------

#[test]
fn test_r1_t2_git_worktree_detection() {
    let sandbox = TestSandbox::new("r1_worktree");
    let main_repo = sandbox.create_dir("main_repo");
    let wt_dir = sandbox.create_dir("wt_dir");

    // Initialize main git repo
    let status = Command::new("git")
        .args(&["init"])
        .current_dir(&main_repo)
        .status();
    if status.is_err() || !status.unwrap().success() {
        eprintln!("git not available in environment; skipping worktree command test");
        return;
    }

    // Configure minimal git user for commits
    let _ = Command::new("git").args(&["config", "user.email", "alfred@test.local"]).current_dir(&main_repo).status();
    let _ = Command::new("git").args(&["config", "user.name", "Alfred Test"]).current_dir(&main_repo).status();

    // Create a commit so HEAD exists
    sandbox.write_file("main_repo/README.md", "# Main Repo\n");
    let _ = Command::new("git").args(&["add", "README.md"]).current_dir(&main_repo).status();
    let _ = Command::new("git").args(&["commit", "-m", "initial commit"]).current_dir(&main_repo).status();

    // Create a git worktree
    let wt_status = Command::new("git")
        .args(&["worktree", "add", "-b", "feature-wt", wt_dir.to_str().unwrap()])
        .current_dir(&main_repo)
        .status();

    if let Ok(s) = wt_status {
        if s.success() {
            // In a worktree, .git is a FILE containing 'gitdir: ...'
            let git_file = wt_dir.join(".git");
            assert!(git_file.is_file(), "worktree .git must be a file");

            let mut client = McpClient::spawn();
            let (res, is_err) = client.call_tool(
                "manage_workspaces",
                json!({
                    "action": "add",
                    "path": wt_dir.to_str().unwrap()
                }),
            );
            assert!(!is_err, "failed to add worktree workspace: {:?}", res);

            // Workspace list should report the correct worktree branch 'feature-wt'
            let (res_list, _) = client.call_tool("manage_workspaces", json!({"action": "list"}));
            let ws_arr = res_list["workspaces"].as_array().expect("workspaces array");
            let wt_entry = ws_arr.iter().find(|w| {
                w["name"] == "wt_dir"
                    || w["path"].as_str().map(|p| p.replace('/', "\\").eq_ignore_ascii_case(&wt_dir.to_string_lossy().replace('/', "\\"))).unwrap_or(false)
            });
            assert!(wt_entry.is_some(), "worktree workspace not found in list");
            let branch = wt_entry.unwrap()["branch"].as_str().unwrap_or("");
            assert_eq!(branch, "feature-wt", "worktree branch resolution failed");
        }
    }
}

#[test]
fn test_r1_t2_git_detached_head_tag() {
    let sandbox = TestSandbox::new("r1_detached_head");
    let repo_dir = sandbox.create_dir("tag_repo");

    let status = Command::new("git").args(&["init"]).current_dir(&repo_dir).status();
    if status.is_err() || !status.unwrap().success() {
        return;
    }

    let _ = Command::new("git").args(&["config", "user.email", "alfred@test.local"]).current_dir(&repo_dir).status();
    let _ = Command::new("git").args(&["config", "user.name", "Alfred Test"]).current_dir(&repo_dir).status();

    sandbox.write_file("tag_repo/file.txt", "v1 content\n");
    let _ = Command::new("git").args(&["add", "file.txt"]).current_dir(&repo_dir).status();
    let _ = Command::new("git").args(&["commit", "-m", "tag commit"]).current_dir(&repo_dir).status();
    let _ = Command::new("git").args(&["tag", "v1.0.0"]).current_dir(&repo_dir).status();

    // Detach HEAD to tag
    let _ = Command::new("git").args(&["checkout", "v1.0.0"]).current_dir(&repo_dir).status();

    let mut client = McpClient::spawn();
    let (res, _) = client.call_tool(
        "manage_workspaces",
        json!({
            "action": "add",
            "path": repo_dir.to_str().unwrap()
        }),
    );
    assert!(res.get("added").is_some());

    let (res_list, _) = client.call_tool("manage_workspaces", json!({"action": "list"}));
    let ws_arr = res_list["workspaces"].as_array().expect("workspaces array");
    let entry = ws_arr.iter().find(|w| {
        w["name"] == "tag_repo"
            || w["path"].as_str().map(|p| p.replace('/', "\\").eq_ignore_ascii_case(&repo_dir.to_string_lossy().replace('/', "\\"))).unwrap_or(false)
    });
    assert!(entry.is_some(), "detached HEAD workspace not in list");
    let branch = entry.unwrap()["branch"].as_str().unwrap_or("");
    // Branch must NOT be corrupt like "ref: re"
    assert!(!branch.starts_with("ref: "), "branch name should not contain ref: prefix: {}", branch);
    assert!(!branch.is_empty(), "branch name should not be empty for valid commit/tag");
}

#[test]
fn test_r1_t2_paths_outside_projects_and_with_spaces() {
    let sandbox = TestSandbox::new("r1_non_projects");
    let special_dir = sandbox.create_dir("Repositories/Special App & Co (v2.0)");
    let special_str = special_dir.to_string_lossy().to_string();

    let mut client = McpClient::spawn();

    let (res_add, is_err) = client.call_tool(
        "manage_workspaces",
        json!({
            "action": "add",
            "path": special_str
        }),
    );
    assert!(!is_err, "failed to add special path: {:?}", res_add);

    let (res_list, _) = client.call_tool("manage_workspaces", json!({"action": "list"}));
    let ws_arr = res_list["workspaces"].as_array().expect("workspaces array");
    let found = ws_arr.iter().any(|w| {
        w["name"] == "Special App & Co (v2.0)"
            || w["path"].as_str().map(|p| p.replace('/', "\\").eq_ignore_ascii_case(&special_str.replace('/', "\\"))).unwrap_or(false)
    });
    assert!(found, "workspace outside Projects with spaces was dropped: {:?}", ws_arr);
}

#[test]
fn test_r1_t2_invalid_action_and_nonexistent_paths() {
    let mut client = McpClient::spawn();

    // 1. Invalid action
    let (res_inv, is_err_inv) = client.call_tool(
        "manage_workspaces",
        json!({
            "action": "unsupported_action_xyz"
        }),
    );
    assert!(is_err_inv || res_inv.get("error").is_some(), "invalid action must produce error: {:?}", res_inv);

    // 2. Non-existent path for add
    let (res_non, is_err_non) = client.call_tool(
        "manage_workspaces",
        json!({
            "action": "add",
            "path": "C:\\DoesNotExist_Alfred_12345\\NeverLand"
        }),
    );
    assert!(is_err_non || res_non.get("error").is_some(), "non-existent path should report error");
}

// ----------------------------------------------------------------------------
// Tier 3: Cross-Feature Combinations & Workflows
// ----------------------------------------------------------------------------

#[test]
fn test_r1_t3_scaffold_project_and_create_worktree() {
    let sandbox = TestSandbox::new("r1_scaffold_wt");
    let base = sandbox.create_dir("BaseCode");

    let status = Command::new("git").args(&["init"]).current_dir(&base).status();
    if status.is_err() || !status.unwrap().success() {
        return;
    }
    let _ = Command::new("git").args(&["config", "user.email", "alfred@test.local"]).current_dir(&base).status();
    let _ = Command::new("git").args(&["config", "user.name", "Alfred Test"]).current_dir(&base).status();

    sandbox.write_file("BaseCode/init.txt", "seed\n");
    let _ = Command::new("git").args(&["add", "init.txt"]).current_dir(&base).status();
    let _ = Command::new("git").args(&["commit", "-m", "seed"]).current_dir(&base).status();

    let mut client = McpClient::spawn();

    // Add workspace
    let _ = client.call_tool(
        "manage_workspaces",
        json!({
            "action": "add",
            "path": base.to_string_lossy().to_string()
        }),
    );

    // Create worktree via manage_workspaces
    let (res_wt, is_err_wt) = client.call_tool(
        "manage_workspaces",
        json!({
            "action": "create_worktree",
            "path": base.to_string_lossy().to_string(),
            "name": "bugfix-99"
        }),
    );
    assert!(!is_err_wt, "create_worktree failed: {:?}", res_wt);
    assert!(res_wt.get("worktree_path").is_some(), "expected worktree_path: {:?}", res_wt);

    let wt_path = res_wt["worktree_path"].as_str().expect("worktree_path");
    assert!(fs::metadata(wt_path).is_ok(), "worktree path does not exist on disk: {}", wt_path);
}

// ----------------------------------------------------------------------------
// Tier 4: Real-World Workloads & Stress
// ----------------------------------------------------------------------------

#[test]
fn test_r1_t4_workspace_deduplication_preserves_distinct_paths() {
    let sandbox = TestSandbox::new("r1_dedup");
    let dir_a = sandbox.create_dir("RootA/shared_project_name");
    let dir_b = sandbox.create_dir("RootB/shared_project_name");

    let mut client = McpClient::spawn();

    let (res_a, is_err_a) = client.call_tool("manage_workspaces", json!({"action": "add", "path": dir_a.to_string_lossy()}));
    let (res_b, is_err_b) = client.call_tool("manage_workspaces", json!({"action": "add", "path": dir_b.to_string_lossy()}));

    assert!(!is_err_a && res_a.get("added").is_some());
    assert!(!is_err_b && res_b.get("added").is_some());

    let (res_list, _) = client.call_tool("manage_workspaces", json!({"action": "list"}));
    let ws_arr = res_list["workspaces"].as_array().expect("workspaces array");

    let found_a = ws_arr.iter().any(|w| {
        w["path"].as_str().map(|p| p.replace('/', "\\").eq_ignore_ascii_case(&dir_a.to_string_lossy().replace('/', "\\"))).unwrap_or(false)
    });
    let found_b = ws_arr.iter().any(|w| {
        w["path"].as_str().map(|p| p.replace('/', "\\").eq_ignore_ascii_case(&dir_b.to_string_lossy().replace('/', "\\"))).unwrap_or(false)
    });

    assert!(found_a, "workspace A was unexpectedly dropped: {:?}", ws_arr);
    assert!(found_b, "workspace B was dropped due to identical directory name collision: {:?}", ws_arr);
}

#[test]
fn test_r1_t4_rapid_workspace_switching_stress() {
    let sandbox = TestSandbox::new("r1_stress");
    let mut dirs = vec![];
    for i in 0..8 {
        dirs.push(sandbox.create_dir(&format!("RepoStress_{}", i)));
    }

    let mut client = McpClient::spawn();

    for d in &dirs {
        let (res, is_err) = client.call_tool(
            "manage_workspaces",
            json!({
                "action": "add",
                "path": d.to_string_lossy()
            }),
        );
        assert!(!is_err, "add failed during stress test: {:?}", res);
    }

    // Rapid switches across all workspaces
    for _ in 0..2 {
        for d in &dirs {
            let (res, is_err) = client.call_tool(
                "manage_workspaces",
                json!({
                    "action": "switch",
                    "path": d.to_string_lossy()
                }),
            );
            assert!(!is_err, "switch failed during stress: {:?}", res);
            assert_eq!(res["switched_to"], d.to_string_lossy().to_string());
        }
    }
}
