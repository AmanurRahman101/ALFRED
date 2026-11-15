//! ALFRED Universal GUI Agent Harness & Common Command Center
//! Core embedded HTTP & WebSocket server engine and fleet job supervisor.

pub mod agent_api;
pub mod agents;
pub mod api;
pub mod chat;
pub mod chat_api;
pub mod harness;
#[path = "../tools/computer.rs"]
pub mod computer;
pub mod computer_api;
pub mod nlip;
pub mod nlip_api;
pub mod server;
pub mod telemetry;
#[path = "../tts_edge.rs"]
pub mod tts_edge;
pub mod window;
pub mod ws;

pub use api::*;
pub use chat::*;
pub use chat_api::*;
pub use harness::*;
pub use computer_api::*;
pub use nlip::*;
pub use nlip_api::*;
pub use server::{create_router, start_gui_server, start_gui_server_with_chat, AppState, GuiConfig, GuiServerHandle};
pub use telemetry::{SystemTelemetry, TelemetryCollector};
pub use window::*;
pub use ws::EventHub;

/// Minimal context structure for computer tool integration in GUI context
#[derive(Clone, Default)]
pub struct Ctx;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Terminate an OS process tree using Windows native taskkill.
pub fn kill_process_tree(pid: u32) {
    if pid <= 4 || pid == std::process::id() {
        return;
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output();
    }
}

/// Truncate a string safely at char boundaries.
fn truncate_str(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        let mut idx = 0;
        for (i, _) in s.char_indices() {
            if i > max_len {
                break;
            }
            idx = i;
        }
        s[..idx].to_string()
    }
}

/// Supervised Job session model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub agent: String,
    pub prompt: String,
    #[serde(default)]
    pub title: String,
    pub cwd: String,
    pub status: String, // "running" | "blocked" | "done" | "failed" | "killed" | "timeout"
    pub pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub started: String,
    pub finished: Option<String>,
    pub output_tail: String,
    #[serde(default)]
    pub reported: bool,
}

static GLOBAL_JOB_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Fleet Job Manager — thread-safe, persistence-backed, interactive stdin-aware.
pub type StdinForwarder = Arc<dyn Fn(&str, &str) -> Result<(), String> + Send + Sync>;
pub type KillForwarder = Arc<dyn Fn(&str) -> Result<Vec<String>, String> + Send + Sync>;

#[derive(Clone)]
pub struct Jobs {
    inner: Arc<Mutex<BTreeMap<String, Job>>>,
    counter: Arc<AtomicU64>,
    stdins: Arc<Mutex<BTreeMap<String, Arc<Mutex<ChildStdin>>>>>,
    event_hub: Arc<Mutex<Option<Arc<EventHub>>>>,
    stdin_forwarder: Arc<Mutex<Option<StdinForwarder>>>,
    kill_forwarder: Arc<Mutex<Option<KillForwarder>>>,
}

impl Jobs {
    pub fn new() -> Self {
        let loaded = Self::load_persisted();
        let next = (loaded.len() as u64) + 1;
        Self {
            inner: Arc::new(Mutex::new(loaded)),
            counter: Arc::new(AtomicU64::new(next)),
            stdins: Arc::new(Mutex::new(BTreeMap::new())),
            event_hub: Arc::new(Mutex::new(None)),
            stdin_forwarder: Arc::new(Mutex::new(None)),
            kill_forwarder: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_forwarders(&self, stdin_fw: StdinForwarder, kill_fw: KillForwarder) {
        if let Ok(mut guard) = self.stdin_forwarder.lock() {
            *guard = Some(stdin_fw);
        }
        if let Ok(mut guard) = self.kill_forwarder.lock() {
            *guard = Some(kill_fw);
        }
    }

    /// Synchronizes an externally managed background job (e.g. from `tools::Jobs::delegate_task`)
    /// into the GUI Fleet state and broadcasts live updates over WebSocket `EventHub`.
    pub fn ingest_external(&self, job: Job, log_line: Option<&str>) {
        let id = job.id.clone();
        let new_status = job.status.clone();
        let mut status_changed = true;
        if let Ok(mut map) = self.inner.lock() {
            if let Some(prev) = map.get(&id) {
                status_changed = prev.status != new_status;
            }
            map.insert(id.clone(), job);
            Self::persist_locked(&map);
        }
        if let Some(line) = log_line {
            let stream = if line.starts_with("[stderr]") { "stderr" } else { "stdout" };
            self.broadcast_log(&id, line, stream);
        }
        if status_changed {
            let hint = if new_status == "blocked" { log_line } else { None };
            self.broadcast_status(&id, &new_status, hint);
        }
    }

    pub fn set_event_hub(&self, hub: Arc<EventHub>) {
        if let Ok(mut guard) = self.event_hub.lock() {
            *guard = Some(hub);
        }
    }

    fn broadcast_status(&self, id: &str, status: &str, hint: Option<&str>) {
        if let Ok(guard) = self.event_hub.lock() {
            if let Some(hub) = guard.as_ref() {
                hub.broadcast_job_status(id, status, hint);
            }
        }
    }

    fn broadcast_log(&self, id: &str, chunk: &str, stream: &str) {
        if let Ok(guard) = self.event_hub.lock() {
            if let Some(hub) = guard.as_ref() {
                hub.broadcast_log_chunk(id, chunk, stream);
            }
        }
    }

    fn jobs_dir() -> PathBuf {
        if let Ok(p) = std::env::var("ALFRED_HOME") {
            return PathBuf::from(p).join("jobs");
        }
        dirs::home_dir()
            .map(|h| h.join(".alfred").join("jobs"))
            .unwrap_or_else(|| PathBuf::from("target").join(".alfred").join("jobs"))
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

    pub fn start(&self, agent: &str, prompt: &str, cwd: &str, pid: Option<u32>) -> String {
        let mut n = GLOBAL_JOB_COUNTER.fetch_add(1, Ordering::SeqCst);
        let _ = self.counter.fetch_add(1, Ordering::SeqCst);
        let time_str = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let mut id = format!("job-{}-{:04}", time_str, n % 10000);

        if let Ok(mut map) = self.inner.lock() {
            while map.contains_key(&id) || Self::jobs_dir().join(format!("{}.log", id)).exists() {
                n = GLOBAL_JOB_COUNTER.fetch_add(1, Ordering::SeqCst);
                id = format!("job-{}-{:04}", time_str, n % 10000);
            }

            let job = Job {
                id: id.clone(),
                agent: agent.to_string(),
                prompt: truncate_str(prompt, 500),
                title: truncate_str(prompt, 120),
                cwd: cwd.to_string(),
                status: "running".into(),
                pid,
                exit_code: None,
                started: chrono::Local::now().format("%H:%M:%S").to_string(),
                finished: None,
                output_tail: String::new(),
                reported: false,
            };

            map.insert(id.clone(), job);
            Self::persist_locked(&map);
        }

        self.broadcast_status(&id, "running", None);
        id
    }

    pub fn register_stdin(&self, id: &str, stdin: ChildStdin) {
        if let Ok(mut map) = self.stdins.lock() {
            map.insert(id.to_string(), Arc::new(Mutex::new(stdin)));
        }
    }

    pub fn write_stdin(&self, id: &str, text: &str) -> Result<(), String> {
        let (target_key, maybe_stdin_arc) = {
            let stdins = self.stdins.lock().map_err(|e| e.to_string())?;

            let target_key = if stdins.contains_key(id) {
                Some(id.to_string())
            } else {
                stdins
                    .keys()
                    .find(|k| k.ends_with(id) || k.contains(id))
                    .cloned()
            };

            match target_key {
                Some(k) => {
                    let stdin_arc = stdins.get(&k).cloned();
                    (k, stdin_arc)
                }
                None => {
                    if let Ok(map) = self.inner.lock() {
                        if let Some(j) = map.values().find(|j| j.id == id || j.id.ends_with(id)) {
                            (j.id.clone(), None)
                        } else {
                            return Err(format!("Job '{}' not found or has no active stdin", id));
                        }
                    } else {
                        return Err(format!("Job '{}' not found or has no active stdin", id));
                    }
                }
            }
        };

        let formatted = if text.ends_with('\n') {
            text.to_string()
        } else {
            format!("{}\n", text)
        };

        if let Some(stdin_arc) = maybe_stdin_arc {
            let mut stdin = stdin_arc.lock().map_err(|e| e.to_string())?;
            if let Err(e) = stdin.write_all(formatted.as_bytes()) {
                if e.kind() != std::io::ErrorKind::BrokenPipe {
                    return Err(format!("Failed to write to stdin of {}: {}", target_key, e));
                }
            } else if let Err(e) = stdin.flush() {
                if e.kind() != std::io::ErrorKind::BrokenPipe {
                    return Err(format!("Failed to flush stdin of {}: {}", target_key, e));
                }
            }
        } else {
            let fw = self.stdin_forwarder.lock().ok().and_then(|g| g.clone());
            if let Some(cb) = fw {
                cb(&target_key, text)?;
            }
        }

        // Append line to job log
        self.append_line(&target_key, &format!("[stdin] {}", text.trim_end()));

        // If job was in blocked state, transition it back to running
        if let Ok(mut map) = self.inner.lock() {
            if let Some(j) = map.get_mut(&target_key) {
                if j.status == "blocked" {
                    j.status = "running".into();
                }
            }
            Self::persist_locked(&map);
        }

        self.broadcast_status(&target_key, "running", None);
        Ok(())
    }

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
            || (lower.contains("allow ") && lower.contains('?'))
            || lower.contains("permission required")
            || lower.contains("continue? (y/n)");

        let mut transitioned_to_blocked = false;
        let mut transitioned_to_running = false;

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
                    transitioned_to_blocked = true;
                } else if job.status == "blocked" && !looks_blocked {
                    job.status = "running".into();
                    transitioned_to_running = true;
                }
            }
        }

        let stream = if line.starts_with("[stderr]") { "stderr" } else { "stdout" };
        self.broadcast_log(id, line, stream);

        if transitioned_to_blocked {
            self.broadcast_status(id, "blocked", Some(line));
        } else if transitioned_to_running {
            self.broadcast_status(id, "running", None);
        }
    }

    pub fn finish(&self, id: &str, status: &str, exit_code: Option<i32>, output: &str) {
        let tail = truncate_str(output.trim(), 2000);
        let final_status = if let Ok(mut map) = self.inner.lock() {
            let s = if let Some(job) = map.get_mut(id) {
                if job.status != "stopped" && job.status != "killed" {
                    job.status = status.to_string();
                }
                job.exit_code = exit_code;
                job.finished = Some(chrono::Local::now().format("%H:%M:%S").to_string());
                if !tail.is_empty() {
                    job.output_tail = tail;
                }
                job.status.clone()
            } else {
                status.to_string()
            };
            Self::persist_locked(&map);
            s
        } else {
            status.to_string()
        };

        if let Ok(mut stdins) = self.stdins.lock() {
            stdins.remove(id);
        }

        if !output.trim().is_empty() {
            let dir = Self::jobs_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(format!("{}.log", id)), output);
        }

        self.broadcast_status(id, &final_status, None);
    }

    pub fn kill(&self, id_or_all: &str) -> Result<Vec<String>, String> {
        let mut killed = vec![];
        let id_clean = id_or_all.trim();
        let parsed_pid = id_clean.parse::<u32>().ok();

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
                }
            }
            Self::persist_locked(&map);
        }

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

        for k in &killed {
            self.broadcast_status(k, "killed", None);
        }

        let fw = self.kill_forwarder.lock().ok().and_then(|g| g.clone());
        if let Some(cb) = fw {
            if let Ok(extra) = cb(id_or_all) {
                for ek in extra {
                    if !killed.contains(&ek) {
                        killed.push(ek);
                    }
                }
            }
        }

        Ok(killed)
    }

    pub fn list(&self) -> Vec<Job> {
        self.inner
            .lock()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn prune(&self) -> usize {
        let mut pruned = 0;
        if let Ok(mut map) = self.inner.lock() {
            let before = map.len();
            map.retain(|_, job| job.status == "running" || job.status == "blocked");
            pruned = before.saturating_sub(map.len());
            Self::persist_locked(&map);
        }
        pruned
    }

    pub fn get(&self, id: &str) -> Option<Job> {
        self.inner
            .lock()
            .ok()
            .and_then(|m| {
                m.get(id)
                    .cloned()
                    .or_else(|| m.values().find(|j| j.id.ends_with(id) || j.id.contains(id)).cloned())
            })
    }

    pub fn read_log(&self, id: &str) -> Option<String> {
        let path = Self::jobs_dir().join(format!("{}.log", id));
        if path.exists() {
            std::fs::read_to_string(path).ok()
        } else if let Some(job) = self.get(id) {
            Some(job.output_tail)
        } else {
            None
        }
    }

    pub fn active_count(&self) -> usize {
        self.inner
            .lock()
            .map(|m| {
                m.values()
                    .filter(|j| j.status == "running" || j.status == "blocked")
                    .count()
            })
            .unwrap_or(0)
    }

    pub fn blocked_count(&self) -> usize {
        self.inner
            .lock()
            .map(|m| m.values().filter(|j| j.status == "blocked").count())
            .unwrap_or(0)
    }

    /// Genuine process spawner for background jobs.
    pub fn dispatch(
        &self,
        req: &TaskDispatchRequest,
    ) -> Result<(String, String, String, Option<u32>), String> {
        let prompt = req.prompt.trim();
        if prompt.is_empty() {
            return Err("prompt cannot be empty".to_string());
        }

        let agent = req
            .agent
            .as_deref()
            .or(req.harness.as_deref())
            .unwrap_or("alfred")
            .to_string();

        let effective_cwd = if let Some(c) = &req.cwd {
            c.clone()
        } else {
            std::env::current_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        };

        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd.exe");
            c.args(["/C", prompt]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", prompt]);
            c
        };

        if !effective_cwd.is_empty() {
            cmd.current_dir(&effective_cwd);
        }

        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn process for '{}': {}", agent, e))?;

        let pid = Some(child.id());
        let job_id = self.start(&agent, prompt, &effective_cwd, pid);

        if let Some(cin) = child.stdin.take() {
            self.register_stdin(&job_id, cin);
        }

        let out_handle = child.stdout.take().map(|so| {
            let jobs_out = self.clone();
            let id_out = job_id.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(so).lines().map_while(Result::ok) {
                    jobs_out.append_line(&id_out, &line);
                }
            })
        });

        let err_handle = child.stderr.take().map(|se| {
            let jobs_err = self.clone();
            let id_err = job_id.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(se).lines().map_while(Result::ok) {
                    jobs_err.append_line(&id_err, &format!("[stderr] {}", line));
                }
            })
        });

        let jobs_wait = self.clone();
        let id_wait = job_id.clone();
        let max_sec = req.max_seconds.unwrap_or(1800);

        std::thread::spawn(move || {
            use wait_timeout::ChildExt;
            let status = match child.wait_timeout(std::time::Duration::from_secs(max_sec)) {
                Ok(Some(st)) => {
                    let code = st.code().unwrap_or(-1);
                    let final_status = if code == 0 { "done" } else { "failed" };
                    if let Some(h) = out_handle {
                        let _ = h.join();
                    }
                    if let Some(h) = err_handle {
                        let _ = h.join();
                    }
                    jobs_wait.finish(&id_wait, final_status, Some(code), "");
                    final_status.to_string()
                }
                Ok(None) => {
                    kill_process_tree(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(h) = out_handle {
                        let _ = h.join();
                    }
                    if let Some(h) = err_handle {
                        let _ = h.join();
                    }
                    jobs_wait.finish(&id_wait, "timeout", Some(-1), "");
                    "timeout".to_string()
                }
                Err(e) => {
                    if let Some(h) = out_handle {
                        let _ = h.join();
                    }
                    if let Some(h) = err_handle {
                        let _ = h.join();
                    }
                    jobs_wait.finish(&id_wait, "failed", Some(-1), &e.to_string());
                    "failed".to_string()
                }
            };
            let _ = status;
        });

        Ok((job_id, agent, effective_cwd, pid))
    }
}

impl Default for Jobs {
    fn default() -> Self {
        Self::new()
    }
}
