//! Tool registry — every skill Alfred knows, wired to its schema and handler.

pub mod agents;
pub mod apps;
pub mod computer;
pub mod deck;
pub mod excel;
pub mod files;
pub mod git;
pub mod gmail;
pub mod memory_tools;
pub mod projects;
pub mod report;
pub mod shell;
pub mod system;
pub mod tutor;
pub mod voice;
pub mod web;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::config::truncate;
use crate::memory::Memory;
pub use crate::workspaces::{
    determine_session_status, extract_project_from_text, extract_prompt_fallback, parse_pbtxt_title,
    project_name_from_path,
};

// ---------------------------------------------------------------------------
// Herder Delegation Job Manager — persistent, log-backed, real-time streaming.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub agent: String,
    pub prompt: String,
    #[serde(default)]
    pub title: String,
    pub cwd: String,
    pub status: String, // running | blocked | done | failed | timeout | stopped | killed | error: ...
    #[serde(default)]
    pub pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub started: String,
    pub finished: Option<String>,
    pub output_tail: String,
    pub reported: bool,
}

pub fn kill_process_tree(pid: u32) {
    if pid <= 4 || pid == std::process::id() {
        return;
    }
    if cfg!(windows) {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output();
    } else {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output();
    }
}

pub type JobObserver = Arc<dyn Fn(&Job, Option<&str>) + Send + Sync>;

#[derive(Clone)]
pub struct Jobs {
    inner: Arc<Mutex<BTreeMap<String, Job>>>,
    counter: Arc<AtomicU64>,
    live_cache: Arc<Mutex<Option<(std::time::Instant, Vec<Job>)>>>,
    is_refreshing: Arc<AtomicBool>,
    stdins: Arc<Mutex<BTreeMap<String, std::process::ChildStdin>>>,
    observer: Arc<Mutex<Option<JobObserver>>>,
}

impl Jobs {
    pub fn new() -> Self {
        let map = Self::load_persisted();
        let next = (map.len() as u64) + 1;
        Self {
            inner: Arc::new(Mutex::new(map)),
            counter: Arc::new(AtomicU64::new(next)),
            live_cache: Arc::new(Mutex::new(None)),
            is_refreshing: Arc::new(AtomicBool::new(false)),
            stdins: Arc::new(Mutex::new(BTreeMap::new())),
            observer: Arc::new(Mutex::new(None)),
        }
    }

    #[cfg(test)]
    pub fn for_test_jobs(items: &[(&str, &str, &str)]) -> Self {
        let mut map = BTreeMap::new();
        for (idx, (agent, status, prompt)) in items.iter().enumerate() {
            let id = format!("test-job-{}", idx + 1);
            map.insert(
                id.clone(),
                Job {
                    id,
                    agent: (*agent).to_string(),
                    prompt: (*prompt).to_string(),
                    title: String::new(),
                    cwd: "ALFRED".to_string(),
                    status: (*status).to_string(),
                    pid: None,
                    exit_code: if *status == "done" { Some(0) } else { None },
                    started: "00:00:00".to_string(),
                    finished: None,
                    output_tail: "working cleanly".to_string(),
                    reported: false,
                },
            );
        }
        Self {
            inner: Arc::new(Mutex::new(map)),
            counter: Arc::new(AtomicU64::new((items.len() as u64) + 1)),
            live_cache: Arc::new(Mutex::new(Some((std::time::Instant::now(), Vec::new())))),
            is_refreshing: Arc::new(AtomicBool::new(false)),
            stdins: Arc::new(Mutex::new(BTreeMap::new())),
            observer: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_observer(&self, observer: JobObserver) {
        if let Ok(mut guard) = self.observer.lock() {
            *guard = Some(observer);
        }
    }

    fn notify(&self, job: &Job, log_line: Option<&str>) {
        let obs = self.observer.lock().ok().and_then(|g| g.clone());
        if let Some(cb) = obs {
            cb(job, log_line);
        }
    }

    pub fn jobs_dir() -> PathBuf {
        crate::config::alfred_home().join("jobs")
    }

    fn jobs_index_path() -> PathBuf {
        Self::jobs_dir().join("jobs.json")
    }

    fn load_persisted() -> BTreeMap<String, Job> {
        let path = Self::jobs_index_path();
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<BTreeMap<String, Job>>(&raw).ok())
            .unwrap_or_default()
    }

    fn persist_locked(map: &BTreeMap<String, Job>) {
        let dir = Self::jobs_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(body) = serde_json::to_string_pretty(map) {
            let _ = std::fs::write(Self::jobs_index_path(), body);
        }
    }

    pub fn register_stdin(&self, id: &str, stdin: std::process::ChildStdin) {
        if let Ok(mut map) = self.stdins.lock() {
            map.insert(id.to_string(), stdin);
        }
    }

    pub fn write_stdin(&self, id: &str, text: &str) -> Result<(), String> {
        let mut stdins = self.stdins.lock().map_err(|e| e.to_string())?;
        let target_key = if stdins.contains_key(id) {
            Some(id.to_string())
        } else {
            stdins.keys().find(|k| k.ends_with(id) || k.contains(id)).cloned()
        };

        let target_key = match target_key {
            Some(k) => k,
            None => {
                if let Ok(map) = self.inner.lock() {
                    if let Some(j) = map.values().find(|j| j.id == id || j.id.ends_with(id)) {
                        return Err(format!("Job '{}' is not running (status: {})", j.id, j.status));
                    }
                }
                return Err(format!("Job '{}' not found or has no active stdin", id));
            }
        };

        let stdin = stdins
            .get_mut(&target_key)
            .ok_or_else(|| format!("Job '{}' has no active stdin", target_key))?;
        let formatted = if text.ends_with('\n') {
            text.to_string()
        } else {
            format!("{}\n", text)
        };

        stdin
            .write_all(formatted.as_bytes())
            .map_err(|e| format!("Failed to write to stdin of {}: {}", target_key, e))?;
        stdin
            .flush()
            .map_err(|e| format!("Failed to flush stdin of {}: {}", target_key, e))?;

        // Append line to job log
        self.append_line(&target_key, &format!("[stdin] {}", text.trim_end()));

        // If job was in blocked state, transition it back to running
        if let Ok(mut map) = self.inner.lock() {
            if let Some(j) = map.get_mut(&target_key) {
                if j.status == "blocked" {
                    j.status = "running".into();
                }
            }
        }

        Ok(())
    }

    pub fn start(&self, agent: &str, prompt: &str, cwd: &str, pid: Option<u32>) -> String {
        let n = self.counter.fetch_add(1, Ordering::SeqCst);
        let id = format!("job-{}-{:02}", chrono::Local::now().format("%Y%m%d-%H%M%S"), n);
        let job = Job {
            id: id.clone(),
            agent: agent.to_string(),
            prompt: truncate(prompt, 500),
            title: truncate(prompt, 120),
            cwd: cwd.to_string(),
            status: "running".into(),
            pid,
            exit_code: None,
            started: chrono::Local::now().format("%H:%M:%S").to_string(),
            finished: None,
            output_tail: String::new(),
            reported: false,
        };
        let job_clone = job.clone();
        if let Ok(mut map) = self.inner.lock() {
            map.insert(id.clone(), job);
            Self::persist_locked(&map);
        }
        self.notify(&job_clone, None);
        id
    }

    /// Append a live stdout/stderr line from a running agent, updating `output_tail`
    /// and detecting interactive permission prompts (`blocked` state).
    pub fn append_line(&self, id: &str, line: &str) {
        let dir = Self::jobs_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("{}.log", id)))
        {
            let _ = writeln!(f, "{}", line);
        }

        let lower = line.to_lowercase();
        let looks_blocked = lower.contains("[y/n]")
            || lower.contains("approve?")
            || lower.contains("allow ") && lower.contains('?')
            || lower.contains("permission required");

        let mut updated_job: Option<Job> = None;
        if let Ok(mut map) = self.inner.lock() {
            if let Some(job) = map.get_mut(id) {
                if !job.output_tail.is_empty() {
                    job.output_tail.push('\n');
                }
                job.output_tail.push_str(line);
                if job.output_tail.len() > 2400 {
                    let keep_from = job.output_tail.len() - 2000;
                    let safe_idx = job
                        .output_tail
                        .char_indices()
                        .find(|(i, _)| *i >= keep_from)
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    job.output_tail = job.output_tail[safe_idx..].to_string();
                }
                if job.status == "running" && looks_blocked {
                    job.status = "blocked".into();
                } else if job.status == "blocked" && !looks_blocked {
                    job.status = "running".into();
                }
                updated_job = Some(job.clone());
            }
        }
        if let Some(j) = updated_job {
            self.notify(&j, Some(line));
        }
    }

    pub fn finish(&self, id: &str, status: &str, exit_code: Option<i32>, output: &str) {
        let tail = truncate(output.trim(), 2000);
        let mut finished_job: Option<Job> = None;
        if let Ok(mut map) = self.inner.lock() {
            if let Some(job) = map.get_mut(id) {
                if job.status != "stopped" && job.status != "killed" {
                    job.status = status.to_string();
                }
                job.exit_code = exit_code;
                job.finished = Some(chrono::Local::now().format("%H:%M:%S").to_string());
                if !tail.is_empty() {
                    job.output_tail = tail;
                }
                finished_job = Some(job.clone());
            }
            Self::persist_locked(&map);
        }
        if let Ok(mut stdins) = self.stdins.lock() {
            stdins.remove(id);
        }
        if !output.trim().is_empty() {
            let dir = Self::jobs_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(format!("{}.log", id)), output);
        }
        if let Some(j) = finished_job {
            self.notify(&j, None);
        }
    }

    pub fn mark(&self, id: &str, status: &str) {
        let mut marked_job: Option<Job> = None;
        if let Ok(mut map) = self.inner.lock() {
            if let Some(job) = map.get_mut(id) {
                job.status = status.to_string();
                job.finished = Some(chrono::Local::now().format("%H:%M:%S").to_string());
                marked_job = Some(job.clone());
            }
            Self::persist_locked(&map);
        }
        if let Some(j) = marked_job {
            self.notify(&j, None);
        }
    }

    /// Kill a running background job by ID (or `"all"` to stop all running jobs, or by PID).
    pub fn kill(&self, id_or_all: &str) -> Result<Vec<String>, String> {
        let mut killed = vec![];
        let id_clean = id_or_all.trim();
        let parsed_pid = id_clean.parse::<u32>().ok();

        let mut killed_jobs: Vec<Job> = vec![];
        // 1. Terminate ALFRED-managed jobs in memory
        if let Ok(mut map) = self.inner.lock() {
            for job in map.values_mut() {
                let is_active = job.status == "running" || job.status == "blocked";
                let matches = id_clean == "all"
                    || job.id == id_clean
                    || job.id.ends_with(id_clean)
                    || (parsed_pid.is_some() && job.pid == parsed_pid);

                if is_active && matches {
                    if let Some(pid) = job.pid {
                        if pid != std::process::id() {
                            kill_process_tree(pid);
                        }
                    }
                    job.status = "killed".into();
                    job.finished = Some(chrono::Local::now().format("%H:%M:%S").to_string());
                    killed.push(job.id.clone());
                    killed_jobs.push(job.clone());
                }
            }
            Self::persist_locked(&map);
        }
        for kj in &killed_jobs {
            self.notify(kj, None);
        }

        // Clean up stdin handles for killed jobs
        if let Ok(mut stdins) = self.stdins.lock() {
            if id_clean == "all" {
                stdins.clear();
            } else {
                for k in &killed {
                    stdins.remove(k);
                }
                stdins.retain(|k, _| k != id_clean && !k.ends_with(id_clean));
            }
        }

        // 2. Also check if id_clean matches a specific discovered external session (e.g. agy-..., claude-..., opencode-...)
        if id_clean != "all" {
            let live_sessions = self.live_antigravity_jobs();
            for ext in &live_sessions {
                let matches = ext.id == id_clean
                    || ext.id.ends_with(id_clean)
                    || (parsed_pid.is_some() && ext.pid == parsed_pid);

                if matches && (ext.status == "running" || ext.status == "blocked") {
                    if let Some(pid) = ext.pid {
                        if pid != std::process::id() {
                            kill_process_tree(pid);
                        }
                    }
                    if !killed.contains(&ext.id) {
                        killed.push(ext.id.clone());
                    }
                }
            }
        }

        // 3. If a raw PID was provided and didn't match any tracked job, still terminate that process tree
        if killed.is_empty() {
            if let Some(pid) = parsed_pid {
                if pid != std::process::id() && pid > 4 {
                    kill_process_tree(pid);
                    killed.push(format!("pid-{}", pid));
                }
            }
        }

        if !killed.is_empty() {
            // Invalidate live cache to refresh external status
            if let Ok(mut guard) = self.live_cache.lock() {
                *guard = None;
            }
        }

        Ok(killed)
    }

    pub fn read_log(&self, id_query: &str) -> Option<(String, String)> {
        if let Ok(map) = self.inner.lock() {
            if let Some(job_id) = map
                .keys()
                .rev()
                .find(|k| *k == id_query || k.ends_with(id_query))
                .cloned()
            {
                let path = Self::jobs_dir().join(format!("{}.log", job_id));
                let log = std::fs::read_to_string(path).unwrap_or_else(|_| {
                    map.get(&job_id).map(|j| j.output_tail.clone()).unwrap_or_default()
                });
                return Some((job_id, log));
            }
        }
        for j in self.live_antigravity_jobs() {
            if j.id == id_query || j.id.ends_with(id_query) || j.id.contains(id_query) {
                return Some((j.id, format!("{}\n{}", j.prompt, j.output_tail)));
            }
        }
        None
    }

    fn live_antigravity_jobs(&self) -> Vec<Job> {
        if let Ok(guard) = self.live_cache.lock() {
            if let Some((ts, cached)) = guard.as_ref() {
                if ts.elapsed().as_millis() >= 2000 {
                    if self
                        .is_refreshing
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                    {
                        let cache_arc = self.live_cache.clone();
                        let flag = self.is_refreshing.clone();
                        std::thread::spawn(move || {
                            let fresh = discover_live_agents();
                            if let Ok(mut g) = cache_arc.lock() {
                                *g = Some((std::time::Instant::now(), fresh));
                            }
                            flag.store(false, Ordering::SeqCst);
                        });
                    }
                }
                return cached.clone();
            }
        }
        let fresh = discover_live_agents();
        if let Ok(mut guard) = self.live_cache.lock() {
            *guard = Some((std::time::Instant::now(), fresh.clone()));
        }
        fresh
    }

    /// Structured copy of every job (for the TUI's Herder sidebar), combining
    /// ALFRED's delegated jobs with live Antigravity conversations running on the machine.
    pub fn list(&self) -> Vec<Job> {
        let mut all: Vec<Job> = self
            .inner
            .lock()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        let mut live = self.live_antigravity_jobs();
        // Put live Antigravity sessions at the end so `.iter().rev()` in TUI displays them at the top!
        live.reverse();
        all.extend(live);
        all
    }

    pub fn snapshot(&self) -> Value {
        let list: Vec<Value> = self
            .list()
            .into_iter()
            .map(|j| {
                json!({
                    "id": j.id,
                    "agent": j.agent,
                    "title": if j.title.is_empty() { &j.prompt } else { &j.title },
                    "prompt": j.prompt,
                    "cwd": j.cwd,
                    "status": j.status,
                    "pid": j.pid,
                    "exit_code": j.exit_code,
                    "started": j.started,
                    "finished": j.finished,
                    "output_tail": j.output_tail,
                })
            })
            .collect();
        serde_json::json!({"jobs": list, "count": list.len()})
    }

    /// Summaries of jobs that finished since the last drain — the "report back".
    pub fn drain_reports(&self) -> Vec<String> {
        let mut reports: Vec<String> = vec![];
        if let Ok(mut map) = self.inner.lock() {
            let mut changed = false;
            for job in map.values_mut() {
                if !job.reported && job.status != "running" && job.status != "blocked" {
                    let line = match job.status.as_str() {
                        "done" => format!(
                            "✅ {} ({}) finished successfully — output tail: {}",
                            job.id,
                            job.agent,
                            truncate(&job.output_tail, 200)
                        ),
                        "stopped" | "killed" => format!("🛑 {} ({}) was stopped.", job.id, job.agent),
                        "timeout" => format!("⏰ {} ({}) hit its time limit and was stopped.", job.id, job.agent),
                        s if s.starts_with("error") => format!("⚠️ {} ({}) crashed: {}", job.id, job.agent, s),
                        _ => format!(
                            "❌ {} ({}) FAILED (exit {:?}) — tail: {}",
                            job.id,
                            job.agent,
                            job.exit_code,
                            truncate(&job.output_tail, 200)
                        ),
                    };
                    reports.push(line);
                    job.reported = true;
                    changed = true;
                }
            }
            if changed {
                Self::persist_locked(&map);
            }
        }
        reports
    }
}

pub fn find_live_process_pid(harness: &str, project_cwd: &str) -> Option<u32> {
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All);

    let harness_clean = harness.strip_prefix("cli:").unwrap_or(harness).to_lowercase();
    let norm_cwd = project_cwd.to_lowercase().replace('\\', "/");

    let mut candidate_pid: Option<u32> = None;
    for (pid, proc) in sys.processes() {
        let name = proc.name().to_string_lossy().to_lowercase();
        let cmd = proc
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");

        let matches_harness = match harness_clean.as_str() {
            "claude" => name.contains("claude") || cmd.contains("claude"),
            "opencode" => name.contains("opencode") || cmd.contains("opencode"),
            "agy" | "antigravity" => false, // Antigravity is the host IDE session, read-only
            other => name.contains(other) || cmd.contains(other),
        };

        if matches_harness {
            let pid_u32 = pid.as_u32();
            if !norm_cwd.is_empty() {
                let proc_cwd = proc
                    .cwd()
                    .map(|p| p.to_string_lossy().to_lowercase().replace('\\', "/"))
                    .unwrap_or_default();
                if cmd.contains(&norm_cwd) || proc_cwd.contains(&norm_cwd) || norm_cwd.contains(&proc_cwd) {
                    return Some(pid_u32);
                }
            }
            if candidate_pid.is_none() {
                candidate_pid = Some(pid_u32);
            }
        }
    }
    candidate_pid
}

#[allow(dead_code)]
pub fn discover_live_antigravity_agents() -> Vec<Job> {
    discover_live_agents()
}

pub fn discover_live_agents() -> Vec<Job> {
    let mut out = discover_agy_sessions();
    out.extend(discover_claude_sessions());
    out.extend(discover_opencode_sessions());
    out
}

pub fn discover_agy_sessions() -> Vec<Job> {
    use std::io::{Read, Seek, SeekFrom};
    let Some(home) = dirs::home_dir() else {
        return vec![];
    };
    let agy_root = home.join(".gemini").join("antigravity");
    let brain_dir = agy_root.join("brain");
    let annot_dir = agy_root.join("annotations");
    let Ok(rd) = std::fs::read_dir(&brain_dir) else {
        return vec![];
    };

    let now = std::time::SystemTime::now();
    let mut candidates: Vec<(u64, u64, String, PathBuf, String)> = vec![];

    for entry in rd.filter_map(|e| e.ok()) {
        let conv_id = entry.file_name().to_string_lossy().to_string();
        if conv_id == "tempmediaStorage" || conv_id.starts_with('.') {
            continue;
        }
        let log_path = entry
            .path()
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let Ok(meta) = std::fs::metadata(&log_path) else {
            continue;
        };
        let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        let mtime_secs = mtime
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let age_secs = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(u64::MAX);

        let pb_path = annot_dir.join(format!("{}.pbtxt", conv_id));
        let pb_raw = std::fs::read_to_string(&pb_path).unwrap_or_default();
        if pb_raw.contains("archived:true") || pb_raw.contains("archived: true") {
            continue;
        }
        let title = parse_pbtxt_title(&pb_raw).unwrap_or_default();
        let view_secs = pb_raw
            .split("last_user_view_time:{seconds:")
            .nth(1)
            .and_then(|s| s.split_whitespace().next())
            .and_then(|s| s.trim_end_matches('}').parse::<u64>().ok())
            .unwrap_or(0);

        // Include conversations active or viewed recently
        let sort_key = mtime_secs.max(view_secs);
        if age_secs <= 172_800 || !title.is_empty() {
            candidates.push((sort_key, age_secs, conv_id, log_path, title));
        }
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0));

    let mut out: Vec<Job> = vec![];
    for (_, age_secs, conv_id, log_path, title) in candidates.into_iter().take(6) {
        let Ok(mut f) = std::fs::File::open(&log_path) else {
            continue;
        };
        let file_len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let mut head_buf = vec![0u8; (file_len as usize).min(4096)];
        let _ = f.read(&mut head_buf);
        let head_str = String::from_utf8_lossy(&head_buf).to_string();

        let tail_str = if file_len > 16384 {
            let _ = f.seek(SeekFrom::End(-16384));
            let mut buf = Vec::with_capacity(16384);
            let _ = f.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).to_string()
        } else {
            let _ = f.seek(SeekFrom::Start(0));
            let mut buf = Vec::new();
            let _ = f.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).to_string()
        };

        let project = extract_project_from_text(&head_str)
            .or_else(|| extract_project_from_text(&tail_str))
            .unwrap_or_default();

        let mut step_idx = 0u64;
        let mut last_status = "DONE".to_string();
        let mut last_type = String::new();
        let mut has_tool_calls = false;
        let mut latest_action = String::new();

        for line in tail_str.lines().rev() {
            let l = line.trim();
            if !l.starts_with('{') {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(l) {
                if step_idx == 0 {
                    step_idx = v["step_index"].as_u64().unwrap_or(0);
                    last_status = v["status"].as_str().unwrap_or("DONE").to_string();
                    last_type = v["type"].as_str().unwrap_or("").to_string();
                    has_tool_calls = v.get("tool_calls").and_then(|t| t.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
                }
                if latest_action.is_empty() {
                    if let Some(tcs) = v.get("tool_calls").and_then(|t| t.as_array()) {
                        if let Some(tc) = tcs.last() {
                            let tname = tc["name"].as_str().unwrap_or("tool");
                            let tsum = tc["args"]["toolSummary"]
                                .as_str()
                                .or_else(|| tc["args"]["Path"].as_str())
                                .unwrap_or("")
                                .trim_matches('"');
                            latest_action = if tsum.is_empty() {
                                format!("⚙ {}", tname)
                            } else {
                                format!("⚙ {}: {}", tname, tsum)
                            };
                        }
                    } else if let Some(th) = v["thinking"].as_str() {
                        let clean_th = th.lines().find(|s| !s.trim().is_empty()).unwrap_or("").trim();
                        if !clean_th.is_empty() {
                            latest_action = clean_th.to_string();
                        }
                    } else if let Some(ct) = v["content"].as_str() {
                        if !ct.starts_with("The following is a <SYSTEM_MESSAGE>") && !ct.starts_with("Created At:") {
                            let clean_ct = ct
                                .replace("<USER_REQUEST>", "")
                                .replace("</USER_REQUEST>", "");
                            let first_l = clean_ct.lines().find(|s| !s.trim().is_empty()).unwrap_or("").trim();
                            if !first_l.is_empty() {
                                latest_action = first_l.to_string();
                            }
                        }
                    }
                }
                if step_idx > 0 && !latest_action.is_empty() {
                    break;
                }
            }
        }

        let (status, exit_code) = determine_session_status(&last_status, &last_type, has_tool_calls, age_secs);

        let display_title = if !title.is_empty() {
            title
        } else if let Some(fb) = extract_prompt_fallback(&head_str).or_else(|| extract_prompt_fallback(&tail_str)) {
            fb
        } else {
            format!("Session {}", &conv_id[..8.min(conv_id.len())])
        };

        let tail_combined = if latest_action.is_empty() {
            display_title.clone()
        } else {
            format!("{} — {}", display_title, latest_action)
        };

        let finished = if status == "running" {
            None
        } else {
            Some(chrono::Local::now().format("%H:%M:%S").to_string())
        };

        let pid = if status == "running" {
            find_live_process_pid("agy", &project)
        } else {
            None
        };

        out.push(Job {
            id: format!("agy-{}", &conv_id[..8.min(conv_id.len())]),
            agent: "agy".to_string(),
            prompt: display_title.clone(),
            title: display_title,
            cwd: project,
            status,
            pid,
            exit_code,
            started: format!("#{}", step_idx),
            finished,
            output_tail: tail_combined,
            reported: true,
        });
    }
    out
}

pub fn discover_claude_sessions() -> Vec<Job> {
    use std::io::Read;
    let Some(home) = dirs::home_dir() else {
        return vec![];
    };
    let claude_root = home.join(".claude");
    let projects_dir = claude_root.join("projects");
    let history_file = claude_root.join("history.jsonl");

    // Pre-parse history map: sessionId -> (project_path, display_text, timestamp)
    let mut history_map: BTreeMap<String, (String, String, u64)> = BTreeMap::new();
    if let Ok(h_raw) = std::fs::read_to_string(&history_file) {
        for line in h_raw.lines() {
            let l = line.trim();
            if !l.starts_with('{') {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(l) {
                if let Some(sid) = v["sessionId"].as_str() {
                    let proj = v["project"].as_str().unwrap_or("").to_string();
                    let disp = v["display"].as_str().unwrap_or("").to_string();
                    let ts = v["timestamp"].as_u64().unwrap_or(0);
                    history_map.insert(sid.to_string(), (proj, disp, ts));
                }
            }
        }
    }

    let Ok(rd) = std::fs::read_dir(&projects_dir) else {
        return vec![];
    };

    let now = std::time::SystemTime::now();
    let mut candidates: Vec<(u64, u64, String, PathBuf, String, String)> = vec![];

    for p_entry in rd.filter_map(|e| e.ok()) {
        let p_path = p_entry.path();
        if !p_path.is_dir() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&p_path) else {
            continue;
        };
        for f_entry in files.filter_map(|e| e.ok()) {
            let f_path = f_entry.path();
            if f_path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let session_id = f_path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if session_id.is_empty() || session_id == "history" {
                continue;
            }

            let Ok(meta) = std::fs::metadata(&f_path) else {
                continue;
            };
            let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            let mtime_secs = mtime
                .duration_since(std::time::SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let age_secs = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(u64::MAX);

            if age_secs > 172_800 {
                continue;
            }

            let (h_proj, h_disp, _) = history_map
                .get(&session_id)
                .cloned()
                .unwrap_or_default();

            candidates.push((mtime_secs, age_secs, session_id, f_path, h_proj, h_disp));
        }
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0));

    let mut out: Vec<Job> = vec![];
    for (_, age_secs, session_id, log_path, h_proj, h_disp) in candidates.into_iter().take(4) {
        let mut f_proj = h_proj;
        let mut title = h_disp;

        if f_proj.is_empty() || title.is_empty() {
            if let Ok(mut f) = std::fs::File::open(&log_path) {
                let file_len = f.metadata().map(|m| m.len()).unwrap_or(0);
                let mut buf = vec![0u8; (file_len as usize).min(8192)];
                let _ = f.read(&mut buf);
                let text = String::from_utf8_lossy(&buf);
                for line in text.lines() {
                    let l = line.trim();
                    if !l.starts_with('{') {
                        continue;
                    }
                    if let Ok(v) = serde_json::from_str::<Value>(l) {
                        if f_proj.is_empty() {
                            if let Some(c) = v["cwd"].as_str() {
                                f_proj = c.to_string();
                            }
                        }
                        if title.is_empty() {
                            if let Some(msg) = v.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_str()) {
                                let first_l = msg.lines().find(|s| !s.trim().is_empty()).unwrap_or("").trim();
                                if !first_l.is_empty() && !first_l.starts_with('<') {
                                    title = first_l.chars().take(60).collect();
                                }
                            }
                        }
                    }
                    if !f_proj.is_empty() && !title.is_empty() {
                        break;
                    }
                }
            }
        }

        let project_name = if !f_proj.is_empty() {
            project_name_from_path(&f_proj)
        } else {
            String::new()
        };

        let display_title = if !title.is_empty() {
            title
        } else {
            format!("Session {}", &session_id[..8.min(session_id.len())])
        };

        let status = if age_secs <= 300 {
            "running".to_string()
        } else {
            "done".to_string()
        };

        let exit_code = if status == "running" { None } else { Some(0) };

        let pid = if status == "running" {
            find_live_process_pid("claude", &f_proj)
        } else {
            None
        };

        out.push(Job {
            id: format!("claude-{}", &session_id[..8.min(session_id.len())]),
            agent: "claude".to_string(),
            prompt: display_title.clone(),
            title: display_title.clone(),
            cwd: project_name,
            status,
            pid,
            exit_code,
            started: "active".to_string(),
            finished: None,
            output_tail: display_title,
            reported: true,
        });
    }
    out
}

pub fn discover_opencode_sessions() -> Vec<Job> {
    let Some(home) = dirs::home_dir() else {
        return vec![];
    };
    let state_dir = home.join(".local").join("state").join("opencode");
    let candidate_paths = [
        state_dir.join("latest").join("tui").join("tabs.json"),
        state_dir.join("tui").join("tabs.json"),
    ];

    let mut tabs_file = None;
    for p in candidate_paths {
        if p.exists() {
            tabs_file = Some(p);
            break;
        }
    }

    let Some(tf) = tabs_file else {
        return vec![];
    };

    let Ok(content) = std::fs::read_to_string(&tf) else {
        return vec![];
    };

    let Ok(v) = serde_json::from_str::<Value>(&content) else {
        return vec![];
    };

    let now = std::time::SystemTime::now();
    let mtime = std::fs::metadata(&tf)
        .and_then(|m| m.modified())
        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    let age_secs = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(u64::MAX);

    let status = if age_secs <= 600 {
        "running".to_string()
    } else {
        "done".to_string()
    };
    let exit_code = if status == "running" { None } else { Some(0) };

    let mut out: Vec<Job> = vec![];
    if let Some(cwds) = v.get("cwd").and_then(|c| c.as_object()) {
        for (dir_path, dir_info) in cwds {
            let project_name = project_name_from_path(dir_path);
            if let Some(tabs) = dir_info.get("tabs").and_then(|t| t.as_array()) {
                for tab in tabs {
                    let session_id = tab["sessionID"].as_str().unwrap_or("unknown");
                    let title = tab["title"].as_str().unwrap_or("").trim().to_string();
                    let display_title = if !title.is_empty() {
                        title
                    } else {
                        format!("Session {}", &session_id[..8.min(session_id.len())])
                    };

                    let pid = if status == "running" {
                        find_live_process_pid("opencode", dir_path)
                    } else {
                        None
                    };

                    out.push(Job {
                        id: format!("opencode-{}", &session_id[..8.min(session_id.len())]),
                        agent: "opencode".to_string(),
                        prompt: display_title.clone(),
                        title: display_title.clone(),
                        cwd: project_name.clone(),
                        status: status.clone(),
                        pid,
                        exit_code,
                        started: "active".to_string(),
                        finished: None,
                        output_tail: display_title,
                        reported: true,
                    });
                }
            }
        }
    }
    out
}

pub struct Ctx {
    pub cfg: crate::config::Config,
    pub memory: Arc<Mutex<Memory>>,
    pub jobs: Jobs,
    /// Front-end bridge: events out, approvals in (console, TUI, Telegram...).
    pub sink: Arc<dyn crate::core::Sink>,
}

impl Ctx {
    /// Returns the per-turn workspace working directory if configured, else falls back
    /// to process current_dir without mutating process-wide global state.
    pub fn working_dir(&self) -> Result<PathBuf, String> {
        if let Some(ref p) = self.cfg.working_dir {
            if !p.as_os_str().is_empty() && p.exists() {
                return Ok(p.clone());
            }
        }
        std::env::current_dir().map_err(|e| e.to_string())
    }

    /// Resolves a potentially relative tool path against `working_dir()`.
    pub fn resolve_path(&self, raw: &str) -> Result<PathBuf, String> {
        let p = PathBuf::from(raw);
        if p.is_absolute() || raw.is_empty() {
            Ok(p)
        } else {
            Ok(self.working_dir()?.join(p))
        }
    }
}

pub type Handler = fn(&Ctx, &Value) -> Result<Value, String>;
pub type BriefFn = fn(&Value) -> String;

pub struct Tool {
    pub name: &'static str,
    pub schema: Value,
    pub handler: Handler,
    pub brief: Option<BriefFn>,
}

pub fn all_tools() -> Vec<Tool> {
    let mut v: Vec<Tool> = vec![
        Tool {
            name: "run_command",
            schema: shell::schema(),
            handler: shell::run,
            brief: Some(shell::brief),
        },
        Tool {
            name: "git",
            schema: git::schema(),
            handler: git::git,
            brief: Some(git::brief),
        },
        Tool {
            name: "create_project",
            schema: projects::schema(),
            handler: projects::create_project,
            brief: Some(projects::brief),
        },
        Tool {
            name: "make_presentation",
            schema: deck::schema(),
            handler: deck::make_presentation,
            brief: Some(deck::brief),
        },
        Tool {
            name: "make_spreadsheet",
            schema: excel::schema(),
            handler: excel::make_spreadsheet,
            brief: Some(excel::brief),
        },
        Tool {
            name: "make_report",
            schema: report::schema(),
            handler: report::make_report,
            brief: Some(report::brief),
        },
        Tool {
            name: "teach_topic",
            schema: tutor::schema(),
            handler: tutor::teach_topic,
            brief: Some(tutor::brief),
        },
        Tool {
            name: "manage_workspaces",
            schema: crate::workspaces::schema(),
            handler: crate::workspaces::manage_workspaces,
            brief: Some(crate::workspaces::brief),
        },
        Tool {
            name: "delegate_task",
            schema: agents::schema_delegate(),
            handler: agents::delegate_task,
            brief: Some(agents::brief_delegate),
        },
        Tool {
            name: "check_jobs",
            schema: agents::schema_check(),
            handler: agents::check_jobs,
            brief: None,
        },
        Tool {
            name: "kill_job",
            schema: agents::schema_kill(),
            handler: agents::kill_job,
            brief: Some(|a| a["job_id"].as_str().unwrap_or("all").to_string()),
        },
    ];
    // autonomy (missions + schedules)
    let auto_schemas = crate::autonomy::schemas();
    v.push(Tool {
        name: "manage_missions",
        schema: auto_schemas[0].clone(),
        handler: crate::autonomy::manage_missions,
        brief: Some(|a| a["action"].as_str().unwrap_or("list").to_string()),
    });
    v.push(Tool {
        name: "manage_schedules",
        schema: auto_schemas[1].clone(),
        handler: crate::autonomy::manage_schedules,
        brief: Some(|a| a["action"].as_str().unwrap_or("list").to_string()),
    });
    // files
    let file_schemas = files::schemas();
    let file_names = ["read_file", "write_file", "list_directory", "search_files"];
    for (name, schema) in file_names.iter().zip(file_schemas) {
        let handler: Handler = match *name {
            "read_file" => files::read_file,
            "write_file" => files::write_file,
            "list_directory" => files::list_directory,
            _ => files::search_files,
        };
        v.push(Tool {
            name,
            schema,
            handler,
            brief: Some(files::brief_read),
        });
    }
    // web
    let web_schemas = web::schemas();
    v.push(Tool {
        name: "web_search",
        schema: web_schemas[0].clone(),
        handler: web::web_search,
        brief: Some(web::brief_search),
    });
    v.push(Tool {
        name: "fetch_url",
        schema: web_schemas[1].clone(),
        handler: web::fetch_url,
        brief: Some(|a| a["url"].as_str().unwrap_or("").to_string()),
    });
    // system
    let sys_schemas = system::schemas();
    let sys_defs: Vec<(&str, Handler, Option<BriefFn>)> = vec![
        ("open_app_or_url", system::open_app_or_url, Some(system::brief_open)),
        ("system_info", system::system_info, None),
        ("clipboard_get", system::clipboard_get, None),
        ("clipboard_set", system::clipboard_set, Some(|a| truncate(a["text"].as_str().unwrap_or(""), 60))),
        ("take_screenshot", computer::take_screenshot, None),
        ("notify", system::notify, Some(|a| a["message"].as_str().unwrap_or("").to_string())),
        ("list_processes", system::list_processes, None),
        ("kill_process", system::kill_process, Some(|a| a["pid"].as_u64().unwrap_or(0).to_string())),
    ];
    for (name, handler, brief) in sys_defs {
        let schema = sys_schemas
            .iter()
            .find(|s| s["function"]["name"].as_str() == Some(name))
            .cloned()
            .expect("system schema mismatch");
        v.push(Tool { name, schema, handler, brief });
    }
    // app index (persistent per-machine lookup)
    v.push(Tool {
        name: "search_apps",
        schema: apps::schema_search(),
        handler: apps::search_apps,
        brief: Some(apps::brief_search),
    });
    // gmail
    let gmail_schemas = gmail::schemas();
    v.push(Tool { name: "gmail_send", schema: gmail_schemas[0].clone(), handler: gmail::gmail_send, brief: Some(gmail::brief_send) });
    v.push(Tool { name: "gmail_list", schema: gmail_schemas[1].clone(), handler: gmail::gmail_list, brief: Some(|a| a["query"].as_str().unwrap_or("UNSEEN").to_string()) });
    v.push(Tool { name: "gmail_read", schema: gmail_schemas[2].clone(), handler: gmail::gmail_read, brief: Some(|a| a["id"].as_u64().unwrap_or(0).to_string()) });
    // memory
    let mem_schemas = memory_tools::schemas();
    v.push(Tool { name: "remember_fact", schema: mem_schemas[0].clone(), handler: memory_tools::remember_fact, brief: Some(memory_tools::brief_remember) });
    v.push(Tool { name: "recall_facts", schema: mem_schemas[1].clone(), handler: memory_tools::recall_facts, brief: Some(|a| a["query"].as_str().unwrap_or("").to_string()) });
    v.push(Tool { name: "forget_fact", schema: mem_schemas[2].clone(), handler: memory_tools::forget_fact, brief: Some(|a| a["key"].as_str().unwrap_or("").to_string()) });
    // voice
    let voice_schemas = voice::schemas();
    v.push(Tool { name: "speak", schema: voice_schemas[0].clone(), handler: voice::speak, brief: Some(voice::brief_speak) });
    v.push(Tool { name: "listen", schema: voice_schemas[1].clone(), handler: voice::listen, brief: Some(|a| format!("{}s", a["max_seconds"].as_u64().unwrap_or(6))) });
    // computer use (GUI)
    let cu = computer::schemas();
    v.push(Tool { name: "move_mouse", schema: cu[0].clone(), handler: computer::move_mouse, brief: Some(|a| format!("{},{}", a["x"].as_i64().unwrap_or(0), a["y"].as_i64().unwrap_or(0))) });
    v.push(Tool { name: "click", schema: cu[1].clone(), handler: computer::click, brief: Some(computer::brief_click) });
    v.push(Tool { name: "type_text", schema: cu[2].clone(), handler: computer::type_text, brief: Some(|a| truncate(a["text"].as_str().unwrap_or(""), 60)) });
    v.push(Tool { name: "press_keys", schema: cu[3].clone(), handler: computer::press_keys, brief: Some(|a| a["keys"].as_str().unwrap_or("").to_string()) });
    v.push(Tool { name: "scroll", schema: cu[4].clone(), handler: computer::scroll, brief: Some(|a| a["clicks"].as_i64().unwrap_or(3).to_string()) });
    v.push(Tool { name: "list_windows", schema: cu[5].clone(), handler: computer::list_windows, brief: None });
    v.push(Tool { name: "focus_window", schema: cu[6].clone(), handler: computer::focus_window, brief: Some(|a| a["title"].as_str().unwrap_or("").to_string()) });
    v
}

pub fn schemas(tools: &[Tool]) -> Vec<Value> {
    tools.iter().map(|t| t.schema.clone()).collect()
}

pub fn execute(ctx: &Ctx, tools: &[Tool], name: &str, arguments_json: &str) -> String {
    let tool = match tools.iter().find(|t| t.name == name) {
        Some(t) => t,
        None => return json_error(&format!("Unknown tool '{}'.", name)),
    };
    let args: Value = if arguments_json.trim().is_empty() {
        Value::Object(Default::default())
    } else {
        match serde_json::from_str(arguments_json) {
            Ok(v) => v,
            Err(e) => return json_error(&format!("Bad tool arguments (invalid JSON): {}", e)),
        }
    };
    if !args.is_object() {
        return json_error("Tool arguments must be a JSON object.");
    }
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (tool.handler)(ctx, &args)
    }));
    match outcome {
        Ok(Ok(result)) => serde_json::to_string(&result).unwrap_or_else(|e| json_error(&e.to_string())),
        Ok(Err(e)) => json_error(&e),
        Err(panic_payload) => {
            let msg = panic_payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic_payload.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown panic".to_string());
            json_error(&format!("tool '{}' panicked internally: {}", name, truncate(&msg, 300)))
        }
    }
}

fn json_error(msg: &str) -> String {
    serde_json::to_string(&serde_json::json!({"error": msg})).unwrap()
}

pub fn brief(tools: &[Tool], name: &str, arguments_json: &str) -> String {
    let args: Value = serde_json::from_str(arguments_json).unwrap_or(Value::Null);
    if let Some(tool) = tools.iter().find(|t| t.name == name) {
        if let Some(f) = tool.brief {
            return f(&args);
        }
    }
    for key in ["command", "path", "query", "url", "target", "name", "operation", "title"] {
        if let Some(v) = args.get(key).and_then(|v| v.as_str()) {
            if key == "command" {
                let trimmed = v.trim_start();
                if trimmed.starts_with("python -c") || trimmed.starts_with("python3 -c") {
                    return "python script".into();
                }
                if trimmed.starts_with("powershell -Command") || trimmed.starts_with("pwsh -c") {
                    return "powershell script".into();
                }
            }
            return truncate(v, 100);
        }
    }
    truncate(&args.to_string(), 100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::agents::find_pattern;

    #[test]
    fn test_find_pattern_strips_cli_prefix() {
        assert!(find_pattern("claude").is_some());
        assert!(find_pattern("cli:claude").is_some());
        assert!(find_pattern("opencode").is_some());
        assert!(find_pattern("cli:opencode").is_some());
        assert!(find_pattern("cli:agy").is_some());
        assert!(find_pattern("cli:nonexistent").is_none());
    }

    #[test]
    fn test_multi_harness_session_discovery_job_schema() {
        let jobs = discover_live_agents();
        for job in &jobs {
            // Harness must be clean name: "agy", "claude", "opencode"
            assert!(
                !job.agent.starts_with("agy:"),
                "Job.agent '{}' must not conflate harness with project",
                job.agent
            );
            assert!(
                matches!(job.agent.as_str(), "agy" | "claude" | "opencode"),
                "Unexpected agent harness '{}'",
                job.agent
            );
            // Prompt/title must not be empty
            assert!(!job.prompt.is_empty(), "Job prompt must not be empty");
            // Exit code matches status
            if job.status == "running" {
                assert_eq!(job.exit_code, None);
            } else if job.status == "done" {
                assert_eq!(job.exit_code, Some(0));
            }
        }
    }

    #[test]
    fn test_job_snapshot_structure() {
        let jobs = Jobs::new();
        let job_id = jobs.start("test_agent", "Test prompt for fleet inspection", "C:/Repos/TestProject", Some(4321));
        let snap = jobs.snapshot();
        assert!(snap["jobs"].is_array());
        assert!(snap["count"].as_u64().unwrap_or(0) >= 1);
        let found = snap["jobs"].as_array().unwrap().iter().find(|j| j["id"] == job_id);
        assert!(found.is_some(), "created job should be in snapshot");
        let j = found.unwrap();
        assert_eq!(j["agent"], "test_agent");
        assert_eq!(j["cwd"], "C:/Repos/TestProject");
        assert_eq!(j["pid"], 4321);
        assert_eq!(j["status"], "running");
        assert!(!j["title"].as_str().unwrap().is_empty());
        assert_eq!(j["prompt"], "Test prompt for fleet inspection");

        // Clean up
        let _ = jobs.kill(&job_id);
    }

    #[test]
    fn test_jobs_append_line_blocked_transition() {
        let jobs = Jobs::new();
        let job_id = jobs.start("test_agent", "Check prompt", "", None);

        // Initially running
        {
            let map = jobs.inner.lock().unwrap();
            assert_eq!(map.get(&job_id).unwrap().status, "running");
        }

        // Line with approval prompt triggers "blocked"
        jobs.append_line(&job_id, "Do you approve? [y/n]");
        {
            let map = jobs.inner.lock().unwrap();
            assert_eq!(map.get(&job_id).unwrap().status, "blocked");
        }

        // Simulating stdin unblocking
        if let Ok(mut map) = jobs.inner.lock() {
            if let Some(j) = map.get_mut(&job_id) {
                j.status = "running".into();
            }
        }
        {
            let map = jobs.inner.lock().unwrap();
            assert_eq!(map.get(&job_id).unwrap().status, "running");
        }

        // Clean up
        let _ = jobs.kill(&job_id);
    }

    #[test]
    fn test_jobs_kill_by_id_and_all() {
        let jobs = Jobs::new();
        let j1 = jobs.start("agent1", "prompt 1", "", None);
        let j2 = jobs.start("agent2", "prompt 2", "", None);

        // Kill j1
        let killed1 = jobs.kill(&j1).unwrap();
        assert!(killed1.contains(&j1));
        {
            let map = jobs.inner.lock().unwrap();
            assert_eq!(map.get(&j1).unwrap().status, "killed");
            assert!(map.get(&j1).unwrap().finished.is_some());
            assert_eq!(map.get(&j2).unwrap().status, "running");
        }

        // Kill all
        let killed_all = jobs.kill("all").unwrap();
        assert!(killed_all.contains(&j2));
        {
            let map = jobs.inner.lock().unwrap();
            assert_eq!(map.get(&j2).unwrap().status, "killed");
        }
    }

    #[test]
    fn test_jobs_kill_by_pid_matching() {
        let jobs = Jobs::new();
        let j = jobs.start("agent_pid", "prompt", "", Some(999888));
        let killed = jobs.kill("999888").unwrap();
        assert!(killed.contains(&j));
        {
            let map = jobs.inner.lock().unwrap();
            assert_eq!(map.get(&j).unwrap().status, "killed");
        }
    }

    #[test]
    fn test_all_42_tools_registered_with_valid_schemas() {
        let tools = all_tools();
        assert_eq!(tools.len(), 42, "all_tools() must return exactly 42 native tools");

        let schemas_list = schemas(&tools);
        assert_eq!(schemas_list.len(), 42);

        for t in &tools {
            assert!(!t.name.is_empty(), "tool name must not be empty");
            assert_eq!(t.schema["type"], "function");
            let func = &t.schema["function"];
            assert_eq!(func["name"], t.name);
            assert!(func["description"].is_string(), "tool '{}' missing description", t.name);
            assert!(func["parameters"].is_object(), "tool '{}' missing parameters", t.name);
        }
    }

    #[test]
    fn test_execute_error_and_panic_handling() {
        let ctx = Ctx {
            cfg: crate::config::Config::default(),
            memory: Arc::new(Mutex::new(Memory { facts: vec![] })),
            jobs: Jobs::new(),
            sink: Arc::new(crate::core::ConsoleSink),
        };
        let tools = all_tools();

        // 1. Unknown tool
        let res_unk = execute(&ctx, &tools, "non_existent_tool", "{}");
        assert!(res_unk.contains("Unknown tool"));

        // 2. Invalid JSON args
        let res_bad_json = execute(&ctx, &tools, "system_info", "{not_valid_json");
        assert!(res_bad_json.contains("invalid JSON"));

        // 3. Non-object args
        let res_non_obj = execute(&ctx, &tools, "system_info", "[1, 2, 3]");
        assert!(res_non_obj.contains("must be a JSON object"));

        // 4. Valid tool call
        let res_valid = execute(&ctx, &tools, "system_info", "{}");
        assert!(res_valid.contains("os"));
    }
}

