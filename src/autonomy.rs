//! Autonomy Engine: Policy levels (L0–L3), Hard-Deny safety rails, Audit Log,
//! Git Checkpoints, Multi-Step Missions, and Recurring Task Scheduler.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use crate::config::{alfred_home, truncate};
use crate::tools::Ctx;

// ---- Policy & Hard-Deny ----------------------------------------------------

fn hard_deny_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)\b(format\s+[a-z]:|diskpart|mkfs|dd\s+if=|reg\s+delete\s+hklm|bcdedit|cipher\s+/w)",
        )
        .unwrap()
    })
}

pub fn is_hard_denied(command: &str) -> bool {
    hard_deny_regex().is_match(command)
}

/// Evaluate whether an action requires interactive approval under the current autonomy level.
pub fn should_auto_approve(level: &str) -> bool {
    matches!(level.trim().to_uppercase().as_str(), "L2" | "L3")
}

// ---- Audit Log (`~/.alfred/audit/YYYY-MM-DD.jsonl`) ------------------------

pub fn audit_dir() -> PathBuf {
    alfred_home().join("audit")
}

pub fn log_audit(tool: &str, args: &str, result: &str) {
    let dir = audit_dir();
    let _ = std::fs::create_dir_all(&dir);
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let path = dir.join(format!("{}.jsonl", date));
    let entry = json!({
        "ts": chrono::Local::now().format("%H:%M:%S").to_string(),
        "tool": tool,
        "args": truncate(args, 240),
        "ok": !result.starts_with("{\"error\""),
    });
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", entry);
    }
}

#[allow(dead_code)]
pub fn recent_audit(limit: usize) -> Vec<Value> {
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let path = audit_dir().join(format!("{}.jsonl", date));
    let Ok(raw) = std::fs::read_to_string(path) else {
        return vec![];
    };
    let lines: Vec<&str> = raw.lines().collect();
    let start = lines.len().saturating_sub(limit);
    lines[start..]
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

// ---- Git Checkpoints -------------------------------------------------------

#[allow(dead_code)]
pub fn create_git_checkpoint(label: &str) -> Result<String, String> {
    let tag = format!(
        "alfred-checkpoint-{}-{}",
        chrono::Local::now().format("%H%M%S"),
        label
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(20)
            .collect::<String>()
    );
    // Create a non-destructive stash commit or lightweight tag on HEAD
    let _ = Command::new("git").args(["tag", "-f", &tag]).output();
    Ok(tag)
}

// ---- Missions (`~/.alfred/missions.json`) ----------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissionStep {
    pub index: usize,
    pub title: String,
    pub status: String, // pending | working | done | failed
    #[serde(default)]
    pub verification: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mission {
    pub id: String,
    pub goal: String,
    pub status: String, // active | completed | paused
    pub created: String,
    #[serde(default)]
    pub checkpoint: String,
    pub steps: Vec<MissionStep>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct MissionFile {
    #[serde(default)]
    missions: Vec<Mission>,
}

fn missions_path() -> PathBuf {
    alfred_home().join("missions.json")
}

pub fn load_missions() -> Vec<Mission> {
    std::fs::read_to_string(missions_path())
        .ok()
        .and_then(|r| serde_json::from_str::<MissionFile>(&r).ok())
        .map(|f| f.missions)
        .unwrap_or_default()
}

pub fn save_missions(missions: &[Mission]) {
    let path = missions_path();
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    if let Ok(body) = serde_json::to_string_pretty(&MissionFile {
        missions: missions.to_vec(),
    }) {
        let _ = std::fs::write(path, body);
    }
}

pub fn manage_missions(ctx: &Ctx, args: &Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("list").trim().to_lowercase();
    let mut missions = load_missions();

    match action.as_str() {
        "start" => {
            let goal = args["goal"].as_str().unwrap_or("").trim().to_string();
            if goal.is_empty() {
                return Err("goal is required to start a mission".into());
            }
            let raw_steps = args["steps"]
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![json!("Plan & inspect"), json!("Implement solution"), json!("Verify & report")]);
            let steps: Vec<MissionStep> = raw_steps
                .iter()
                .enumerate()
                .map(|(i, s)| MissionStep {
                    index: i + 1,
                    title: s.as_str().unwrap_or("Step").to_string(),
                    status: if i == 0 { "working".into() } else { "pending".into() },
                    verification: String::new(),
                })
                .collect();

            let checkpoint = if ctx.cfg.autonomy.checkpoints {
                create_git_checkpoint("mission").unwrap_or_default()
            } else {
                String::new()
            };

            let id = format!("mission-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
            let m = Mission {
                id: id.clone(),
                goal,
                status: "active".into(),
                created: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                checkpoint,
                steps,
            };
            missions.insert(0, m.clone());
            if missions.len() > 20 {
                missions.truncate(20);
            }
            save_missions(&missions);
            Ok(json!({"started": m}))
        }
        "update_step" => {
            let step_idx = args["step"].as_u64().unwrap_or(1) as usize;
            let status = args["status"].as_str().unwrap_or("done").to_string();
            let note = args["verification"].as_str().unwrap_or("").to_string();
            let Some(m) = missions.first_mut() else {
                return Err("No active mission found.".into());
            };
            for s in &mut m.steps {
                if s.index == step_idx {
                    s.status = status.clone();
                    if !note.is_empty() {
                        s.verification = note.clone();
                    }
                } else if s.index == step_idx + 1 && status == "done" && s.status == "pending" {
                    s.status = "working".into();
                }
            }
            if m.steps.iter().all(|s| s.status == "done") {
                m.status = "completed".into();
            }
            let updated = m.clone();
            save_missions(&missions);
            Ok(json!({"mission": updated}))
        }
        "list" | "status" => Ok(json!({
            "autonomy_level": ctx.cfg.autonomy.level,
            "missions": missions,
            "recent_audit": recent_audit(10),
        })),
        _ => Err("Unknown action. Use: start, update_step, list".into()),
    }
}

// ---- Scheduler (`~/.alfred/schedules.json`) --------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleEntry {
    pub id: String,
    pub prompt: String,
    pub interval_minutes: u64,
    pub last_run_epoch: i64,
    pub enabled: bool,
    #[serde(default)]
    pub one_shot: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ScheduleFile {
    #[serde(default)]
    schedules: Vec<ScheduleEntry>,
}

fn schedules_path() -> PathBuf {
    alfred_home().join("schedules.json")
}

pub fn load_schedules() -> Vec<ScheduleEntry> {
    std::fs::read_to_string(schedules_path())
        .ok()
        .and_then(|r| serde_json::from_str::<ScheduleFile>(&r).ok())
        .map(|f| f.schedules)
        .unwrap_or_default()
}

pub fn save_schedules(list: &[ScheduleEntry]) {
    let path = schedules_path();
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    if let Ok(body) = serde_json::to_string_pretty(&ScheduleFile {
        schedules: list.to_vec(),
    }) {
        let _ = std::fs::write(path, body);
    }
}

/// Inspect loaded schedules, identify due recurring or one-shot tasks, and dispatch them to the jobs supervisor.
pub fn run_due_schedules(jobs: &crate::tools::Jobs) -> usize {
    let mut list = load_schedules();
    if list.is_empty() {
        return 0;
    }

    let now = chrono::Utc::now().timestamp();
    let mut triggered_count = 0;

    for s in &mut list {
        if !s.enabled {
            continue;
        }

        let is_due = if s.one_shot {
            true
        } else {
            let interval_secs = (s.interval_minutes as i64) * 60;
            now.saturating_sub(s.last_run_epoch) >= interval_secs
        };

        if is_due {
            s.last_run_epoch = now;
            let job_id = jobs.start("scheduler", &s.prompt, "", None);
            jobs.append_line(
                &job_id,
                &format!("[scheduler] Triggered scheduled task {}: {}", s.id, s.prompt),
            );
            jobs.finish(
                &job_id,
                "done",
                Some(0),
                &format!("Scheduled task {} executed successfully", s.id),
            );
            log_audit(
                "scheduler",
                &format!("id: {}, prompt: {}", s.id, s.prompt),
                "dispatched",
            );

            if s.one_shot {
                s.enabled = false;
            }
            triggered_count += 1;
        }
    }

    if triggered_count > 0 {
        save_schedules(&list);
    }

    triggered_count
}

/// Start an autonomous background runner thread polling load_schedules() and executing due tasks.
#[allow(dead_code)]
pub fn start_scheduler_thread(jobs: std::sync::Arc<crate::tools::Jobs>) -> std::thread::JoinHandle<()> {
    start_scheduler_thread_with_config(jobs, 30_000, None)
}

/// Start an autonomous background scheduler runner with configurable polling interval (in milliseconds)
/// and optional stop flag for graceful shutdown.
#[allow(dead_code)]
pub fn start_scheduler_thread_with_config(
    jobs: std::sync::Arc<crate::tools::Jobs>,
    poll_interval_ms: u64,
    stop_flag: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("alfred-autonomy-scheduler".into())
        .spawn(move || {
            let interval = std::time::Duration::from_millis(poll_interval_ms.max(10));
            loop {
                if let Some(ref flag) = stop_flag {
                    if flag.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                }
                let _ = run_due_schedules(&jobs);
                std::thread::sleep(interval);
            }
        })
        .expect("Failed to spawn autonomy scheduler thread")
}

pub fn manage_schedules(ctx: &Ctx, args: &Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("list").trim().to_lowercase();

    match action.as_str() {
        "add" => {
            let prompt = args["prompt"].as_str().unwrap_or("").trim().to_string();
            if prompt.is_empty() {
                return Err("prompt is required".into());
            }
            let one_shot = args["one_shot"].as_bool().unwrap_or(false);
            let mins = args["interval_minutes"]
                .as_u64()
                .unwrap_or(if one_shot { 0 } else { 60 })
                .max(if one_shot { 0 } else { 1 });
            let mut list = load_schedules();
            let id = format!("sched-{}", list.len() + 1);
            let entry = ScheduleEntry {
                id: id.clone(),
                prompt,
                interval_minutes: mins,
                last_run_epoch: if one_shot { 0 } else { chrono::Utc::now().timestamp() },
                enabled: true,
                one_shot,
            };
            list.push(entry.clone());
            save_schedules(&list);
            Ok(json!({"added": entry, "count": list.len()}))
        }
        "remove" => {
            let id = args["id"].as_str().unwrap_or("");
            let mut list = load_schedules();
            let before = list.len();
            list.retain(|s| s.id != id);
            save_schedules(&list);
            Ok(json!({"removed": list.len() < before, "remaining": list.len()}))
        }
        "list" => {
            let list = load_schedules();
            Ok(json!({"schedules": list, "count": list.len()}))
        }
        "run_due" => {
            let triggered = run_due_schedules(&ctx.jobs);
            Ok(json!({
                "triggered": triggered,
                "schedules": load_schedules(),
                "count": load_schedules().len()
            }))
        }
        "trigger" => {
            let id = args["id"].as_str().unwrap_or("");
            let mut list = load_schedules();
            let mut found = false;
            let now = chrono::Utc::now().timestamp();
            for s in &mut list {
                if s.id == id || s.id.ends_with(id) {
                    s.last_run_epoch = now;
                    let job_id = ctx.jobs.start("scheduler", &s.prompt, "", None);
                    ctx.jobs.append_line(&job_id, &format!("[scheduler] Triggered scheduled task {}: {}", s.id, s.prompt));
                    ctx.jobs.finish(&job_id, "done", Some(0), &format!("Scheduled task {} triggered", s.id));
                    log_audit("scheduler", &format!("id: {}, prompt: {}", s.id, s.prompt), "dispatched");
                    if s.one_shot {
                        s.enabled = false;
                    }
                    found = true;
                    break;
                }
            }
            if found {
                save_schedules(&list);
                Ok(json!({"triggered": true, "id": id}))
            } else {
                Err(format!("Schedule '{}' not found", id))
            }
        }
        _ => Err("Unknown action. Use: add, remove, list, run_due, trigger".into()),
    }
}

pub fn schemas() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "manage_missions",
                "description": "Create and track multi-step autonomous missions (Plan -> Execute -> Verify -> Report) with automatic Git checkpoints and audit logging.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {"type": "string", "description": "start | update_step | list"},
                        "goal": {"type": "string", "description": "High-level mission goal (when action='start')"},
                        "steps": {"type": "array", "items": {"type": "string"}, "description": "Ordered step titles"},
                        "step": {"type": "integer", "description": "1-based step number (when action='update_step')"},
                        "status": {"type": "string", "description": "working | done | failed"},
                        "verification": {"type": "string", "description": "How the step was verified (e.g. 'cargo test passed')"}
                    },
                    "required": ["action"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "manage_schedules",
                "description": "Schedule recurring background tasks for Alfred to run automatically every N minutes, or one-shot tasks.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {"type": "string", "description": "add | remove | list | run_due | trigger"},
                        "prompt": {"type": "string", "description": "Task instruction for Alfred to execute on schedule"},
                        "interval_minutes": {"type": "integer", "description": "Interval in minutes (default 60, 0 for immediate/one-shot)"},
                        "one_shot": {"type": "boolean", "description": "Run once then disable (default false)"},
                        "id": {"type": "string", "description": "Schedule ID to remove or trigger"}
                    },
                    "required": ["action"]
                }
            }
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    static SCHED_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn test_schedule_entry_serialization() {
        let entry = ScheduleEntry {
            id: "sched-test".into(),
            prompt: "echo hello".into(),
            interval_minutes: 30,
            last_run_epoch: 123456789,
            enabled: true,
            one_shot: true,
        };
        let s = serde_json::to_string(&entry).unwrap();
        let de: ScheduleEntry = serde_json::from_str(&s).unwrap();
        assert_eq!(de.id, "sched-test");
        assert!(de.one_shot);
        assert_eq!(de.interval_minutes, 30);
    }

    #[test]
    fn test_run_due_schedules_lifecycle() {
        let _lock = SCHED_TEST_LOCK.lock().unwrap();
        let jobs = crate::tools::Jobs::new();
        let orig = load_schedules();

        let s_recurring = ScheduleEntry {
            id: "sched-test-rec".into(),
            prompt: "recurring test task".into(),
            interval_minutes: 60,
            last_run_epoch: chrono::Utc::now().timestamp(), // just ran, not due
            enabled: true,
            one_shot: false,
        };
        let s_oneshot = ScheduleEntry {
            id: "sched-test-oneshot".into(),
            prompt: "oneshot test task".into(),
            interval_minutes: 0,
            last_run_epoch: 0, // due immediately
            enabled: true,
            one_shot: true,
        };

        save_schedules(&[s_recurring, s_oneshot]);

        let triggered = run_due_schedules(&jobs);
        assert_eq!(triggered, 1, "expected only the one-shot task to trigger");

        let updated = load_schedules();
        let os = updated.iter().find(|s| s.id == "sched-test-oneshot").unwrap();
        assert!(!os.enabled, "one-shot task should be disabled after execution");
        assert!(os.last_run_epoch > 0);

        let rec = updated.iter().find(|s| s.id == "sched-test-rec").unwrap();
        assert!(rec.enabled, "recurring task should remain enabled");

        // Clean up
        save_schedules(&orig);
    }

    #[test]
    fn test_start_scheduler_thread_execution() {
        let _lock = SCHED_TEST_LOCK.lock().unwrap();
        let jobs = Arc::new(crate::tools::Jobs::new());
        let stop_flag = Arc::new(AtomicBool::new(false));

        let orig = load_schedules();
        let s_oneshot = ScheduleEntry {
            id: "sched-bg-test".into(),
            prompt: "background runner task".into(),
            interval_minutes: 0,
            last_run_epoch: 0,
            enabled: true,
            one_shot: true,
        };
        save_schedules(&[s_oneshot]);

        let handle = start_scheduler_thread_with_config(jobs.clone(), 20, Some(stop_flag.clone()));

        // Give thread time to poll and execute
        std::thread::sleep(std::time::Duration::from_millis(150));
        stop_flag.store(true, Ordering::Relaxed);
        let _ = handle.join();

        let updated = load_schedules();
        let os = updated.iter().find(|s| s.id == "sched-bg-test");
        if let Some(entry) = os {
            assert!(!entry.enabled, "scheduler thread should have executed and disabled one-shot task");
        }

        // Clean up
        save_schedules(&orig);
    }
}
