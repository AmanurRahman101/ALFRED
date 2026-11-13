//! Herdr-style persistent agent panes.
//!
//! Each agent runs inside a real PTY (ConPTY on Windows). The PTY stays alive
//! independently of the chat window, its screen is parsed continuously, and a
//! small detection engine classifies the live bottom-of-buffer as
//! `working`, `blocked`, `done`, or `idle`. Panes can be driven over the local
//! HTTP API and the `alfred agent` CLI, so one agent can spawn, prompt, read,
//! and wait on another.
//!
//! The behavior is an independent implementation of the model documented by
//! herdr (workspaces -> panes -> agents, lifecycle state, attention rollups,
//! agent-native control). No herdr source is copied here; only the vendored
//! portable-pty hardening patches are reused, with attribution.

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use vt100::{Callbacks, Parser, Screen};

use crate::ws::EventHub;

/// Lifecycle state of the agent occupying a pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    /// Process spawned, first screen not classified yet.
    Starting,
    /// Prompt visible, no turn running.
    Idle,
    /// Actively producing output / running a turn.
    Working,
    /// Waiting for human input (approval, question, permission).
    Blocked,
    /// Finished a turn and not yet acknowledged. `idle` + unseen.
    Done,
    /// The process exited.
    Exited,
    /// Agent is present but the screen matches no known rule.
    Unknown,
}

impl AgentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Exited => "exited",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "starting" => Some(Self::Starting),
            "idle" => Some(Self::Idle),
            "working" => Some(Self::Working),
            "blocked" => Some(Self::Blocked),
            "done" => Some(Self::Done),
            "exited" | "stopped" | "killed" => Some(Self::Exited),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }

    /// `done` and `idle` both mean the agent can take another prompt.
    pub fn ready_for_input(self) -> bool {
        matches!(self, Self::Idle | Self::Done | Self::Unknown)
    }

    pub fn needs_attention(self) -> bool {
        matches!(self, Self::Blocked | Self::Done)
    }
}

/// Serialized view of one pane. This is the public shape of `/api/agents`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentPane {
    pub id: String,
    pub pane_id: String,
    pub name: String,
    pub kind: String,
    pub cwd: String,
    pub status: AgentStatus,
    pub seen: bool,
    pub pid: Option<u32>,
    pub cols: u16,
    pub rows: u16,
    pub created_at: String,
    pub updated_at: String,
    pub finished_at: Option<String>,
    pub exit_code: Option<i32>,
    pub last_line: String,
    pub last_rule: String,
    pub completion_seq: u64,
    pub state_change_seq: u64,
    pub resume_hint: Option<String>,
    pub live: bool,
    /// Set on historical records loaded after a server restart.
    #[serde(default)]
    pub restorable: bool,
    #[serde(default)]
    pub args: Vec<String>,
}

/// Rollup advertised to the UI: one blocked agent outranks any number of
/// working ones, and a finished-but-unseen turn is next in line.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AgentRollup {
    pub total: usize,
    pub live: usize,
    pub working: usize,
    pub blocked: usize,
    pub done: usize,
    pub idle: usize,
    pub exited: usize,
    pub unknown: usize,
    /// blocked + done
    pub attention: usize,
    /// blocked first, then done, then working.
    pub headline: String,
}

struct PaneRuntime {
    info: AgentPane,
    screen: String,
    screen_ansi: String,
    raw_tail: String,
    title: String,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Option<Box<dyn MasterPty + Send>>,
    child: Box<dyn Child + Send + Sync>,
    last_eval: Instant,
    stopped: Arc<AtomicBool>,
    pending_resize: Option<(u16, u16)>,
}

/// Thread-safe registry of live panes plus the persisted history.
pub struct Panes {
    live: Arc<Mutex<BTreeMap<String, Arc<Mutex<PaneRuntime>>>>>,
    history: Arc<Mutex<BTreeMap<String, AgentPane>>>,
    snapshots: Arc<Mutex<BTreeMap<String, (String, String)>>>,
    counter: Arc<AtomicU64>,
    event_hub: Arc<Mutex<Option<Arc<EventHub>>>>,
    gui_url: Arc<Mutex<String>>,
}

impl Clone for Panes {
    fn clone(&self) -> Self {
        Self {
            live: self.live.clone(),
            history: self.history.clone(),
            snapshots: self.snapshots.clone(),
            counter: self.counter.clone(),
            event_hub: self.event_hub.clone(),
            gui_url: self.gui_url.clone(),
        }
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct SpawnRequest {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cols: Option<u16>,
    #[serde(default)]
    pub rows: Option<u16>,
    #[serde(default)]
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpawnResult {
    pub agent: AgentPane,
    pub pid: Option<u32>,
    #[serde(default)]
    pub warning: Option<String>,
}

impl Panes {
    pub fn new() -> Self {
        let history = Self::load_history();
        let next = history.len() as u64 + 1;
        Self {
            live: Arc::new(Mutex::new(BTreeMap::new())),
            history: Arc::new(Mutex::new(history)),
            snapshots: Arc::new(Mutex::new(BTreeMap::new())),
            counter: Arc::new(AtomicU64::new(next)),
            event_hub: Arc::new(Mutex::new(None)),
            gui_url: Arc::new(Mutex::new("http://127.0.0.1:4173".to_string())),
        }
    }

    pub fn set_event_hub(&self, hub: Arc<EventHub>) {
        if let Ok(mut guard) = self.event_hub.lock() {
            *guard = Some(hub);
        }
    }

    pub fn set_gui_url(&self, url: impl Into<String>) {
        if let Ok(mut guard) = self.gui_url.lock() {
            *guard = url.into();
        }
    }

    fn dir() -> PathBuf {
        if let Ok(p) = std::env::var("ALFRED_HOME") {
            return PathBuf::from(p);
        }
        dirs::home_dir()
            .map(|h| h.join(".alfred"))
            .unwrap_or_else(|| PathBuf::from("target").join(".alfred"))
    }

    fn history_path() -> PathBuf {
        Self::dir().join("panes.json")
    }

    fn load_history() -> BTreeMap<String, AgentPane> {
        std::fs::read_to_string(Self::history_path())
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<AgentPane>>(&raw).ok())
            .map(|panes| {
                panes
                    .into_iter()
                    .map(|mut p| {
                        p.live = false;
                        p.status = AgentStatus::Exited;
                        p.restorable = true;
                        p.pane_id = p.id.clone();
                        (p.id.clone(), p)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn persist(&self) {
        let mut all: Vec<AgentPane> = self
            .live
            .lock()
            .map(|m| {
                m.values()
                    .filter_map(|p| p.lock().ok().map(|r| r.info.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if let Ok(hist) = self.history.lock() {
            for pane in hist.values() {
                if !all.iter().any(|p| p.id == pane.id) {
                    all.push(pane.clone());
                }
            }
        }
        all.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        if all.len() > 500 {
            let drain = all.len() - 500;
            all.drain(0..drain);
        }
        let dir = Self::dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(body) = serde_json::to_string_pretty(&all) {
            let _ = std::fs::write(Self::history_path(), body);
        }
    }

    fn broadcast_status(&self, view: &AgentPane) {
        if let Ok(guard) = self.event_hub.lock() {
            if let Some(hub) = guard.as_ref() {
                hub.broadcast_agent_status(view, &self.rollup());
            }
        }
    }

    fn broadcast_log(&self, id: &str, chunk: &str) {
        if let Ok(guard) = self.event_hub.lock() {
            if let Some(hub) = guard.as_ref() {
                hub.broadcast_agent_log(id, chunk);
            }
        }
    }

    /// Start an interactive agent in a fresh PTY.
    pub fn spawn(&self, req: &SpawnRequest) -> Result<SpawnResult, String> {
        let kind = req.kind.trim().to_lowercase();
        let spec = launch_spec(&kind)?;
        let cwd = req
            .cwd
            .clone()
            .filter(|c| !c.trim().is_empty())
            .or_else(|| std::env::current_dir().ok().map(|p| p.display().to_string()))
            .unwrap_or_default();
        if !cwd.is_empty() && !std::path::Path::new(&cwd).is_dir() {
            return Err(format!("cwd is not a directory: {}", cwd));
        }

        let id_num = self.counter.fetch_add(1, Ordering::SeqCst);
        let id = format!("pane-{:02}", id_num);
        let name = req
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| format!("{}-{}", kind, id_num));

        let mut builder = CommandBuilder::new(&spec.program);
        for arg in &spec.prefix_args {
            builder.arg(arg);
        }
        for arg in &req.args {
            builder.arg(arg);
        }
        if !cwd.is_empty() {
            builder.cwd(&cwd);
        }
        let gui_url = self
            .gui_url
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "http://127.0.0.1:4173".to_string());
        builder.env("ALFRED", "1");
        builder.env("ALFRED_PANE_ID", &id);
        builder.env("ALFRED_AGENT_KIND", &kind);
        builder.env("ALFRED_AGENT_NAME", &name);
        builder.env("ALFRED_GUI_URL", &gui_url);
        builder.env("TERM", "xterm-256color");
        builder.env("COLORTERM", "truecolor");

        let cols = req.cols.unwrap_or(120).clamp(40, 300);
        let rows = req.rows.unwrap_or(40).clamp(12, 120);
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Failed to open PTY: {}", e))?;

        let child = pair
            .slave
            .spawn_command(builder)
            .map_err(|e| format!("Failed to launch {}: {}", kind, e))?;
        drop(pair.slave);

        let pid = child.process_id();
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Failed to read PTY: {}", e))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("Failed to write PTY: {}", e))?;

        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let info = AgentPane {
            id: id.clone(),
            pane_id: id.clone(),
            name,
            kind: kind.clone(),
            cwd: cwd.clone(),
            status: AgentStatus::Starting,
            seen: true,
            pid,
            cols,
            rows,
            created_at: now.clone(),
            updated_at: now,
            finished_at: None,
            exit_code: None,
            last_line: String::new(),
            last_rule: "spawned".into(),
            completion_seq: 0,
            state_change_seq: 0,
            resume_hint: spec.resume_hint.map(|s| s.to_string()),
            live: true,
            restorable: false,
            args: req.args.clone(),
        };

        let runtime = Arc::new(Mutex::new(PaneRuntime {
            info: info.clone(),
            screen: String::new(),
            screen_ansi: String::new(),
            raw_tail: String::new(),
            title: String::new(),
            writer: Arc::new(Mutex::new(writer)),
            master: Some(pair.master),
            child,
            last_eval: Instant::now() - Duration::from_secs(1),
            stopped: Arc::new(AtomicBool::new(false)),
            pending_resize: None,
        }));

        if let Ok(mut map) = self.live.lock() {
            map.insert(id.clone(), runtime.clone());
        }
        self.persist();
        self.broadcast_status(&info);

        // Reader + detector thread.
        let panes = self.clone();
        let rt_reader = runtime.clone();
        let reader_id = id.clone();
        std::thread::Builder::new()
            .name(format!("alfred-pane-{}", id))
            .spawn(move || panes.read_loop(&reader_id, rt_reader, reader, cols, rows))
            .map_err(|e| format!("Failed to start pane reader: {}", e))?;

        // Reaper thread: turn a process exit into a state transition.
        let panes = self.clone();
        let rt_reaper = runtime.clone();
        let reaper_id = id.clone();
        std::thread::Builder::new()
            .name(format!("alfred-pane-reaper-{}", id))
            .spawn(move || panes.reap_loop(&reaper_id, rt_reaper))
            .map_err(|e| format!("Failed to start pane reaper: {}", e))?;

        // An optional first prompt waits for the TUI to paint before typing,
        // otherwise the keystrokes land in the still-initialising console.
        if let Some(prompt) = req.prompt.clone().filter(|p| !p.trim().is_empty()) {
            let panes = self.clone();
            let target = id.clone();
            std::thread::Builder::new()
                .name(format!("alfred-pane-prompt-{}", target))
                .spawn(move || {
                    let deadline = Instant::now() + Duration::from_secs(25);
                    loop {
                        if Instant::now() >= deadline {
                            return;
                        }
                        match panes.get(&target) {
                            Some(view) if !view.live => return,
                            Some(view) if view.status != AgentStatus::Starting => break,
                            _ => std::thread::sleep(Duration::from_millis(120)),
                        }
                    }
                    std::thread::sleep(Duration::from_millis(500));
                    let _ = panes.write_text(&target, &prompt, true);
                })
                .map_err(|e| format!("Failed to start prompt thread: {}", e))?;
        }

        let warning = if kind == "opencode" && spec.program.contains("powershell") {
            Some("opencode is a PowerShell shim; launched through powershell.exe".to_string())
        } else {
            None
        };

        Ok(SpawnResult {
            agent: info,
            pid,
            warning,
        })
    }

    fn read_loop(
        &self,
        id: &str,
        runtime: Arc<Mutex<PaneRuntime>>,
        mut reader: Box<dyn Read + Send>,
        cols: u16,
        rows: u16,
    ) {
        let callbacks = TermCallbacks::default();
        let title_handle = callbacks.title.clone();
        let mut cur_cols = cols;
        let mut cur_rows = rows;
        let mut parser = Parser::new_with_callbacks(rows, cols, 400, callbacks);
        let mut buf = [0u8; 8192];

        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => break,
            };
            let chunk = &buf[..n];

            if let Ok(mut rt) = runtime.lock() {
                if let Some((nc, nr)) = rt.pending_resize.take() {
                    cur_cols = nc;
                    cur_rows = nr;
                    parser.screen_mut().set_size(nr, nc);
                }
            }

            // ConPTY asks the client for a cursor position before it will draw.
            // A real terminal answers; without this the pane looks frozen.
            let (cur_row, cur_col) = parser.screen().cursor_position();
            self.answer_terminal_queries(chunk, &runtime, cur_row + 1, cur_col + 1, cur_cols, cur_rows);
            parser.process(chunk);

            let screen = screen_text(parser.screen());
            let screen_ansi = screen_ansi_text(parser.screen());
            let title = title_handle
                .lock()
                .map(|t| t.clone())
                .unwrap_or_default();
            let text = String::from_utf8_lossy(chunk).to_string();

            let mut detected = None;
            let mut rule = String::new();
            if let Ok(mut rt) = runtime.lock() {
                rt.screen = screen.clone();
                rt.screen_ansi = screen_ansi;
                rt.title = title.clone();
                rt.raw_tail.push_str(&text);
                if rt.raw_tail.len() > 32_000 {
                    let cut = rt.raw_tail.len() - 24_000;
                    let safe = rt
                        .raw_tail
                        .char_indices()
                        .find(|(i, _)| *i >= cut)
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    rt.raw_tail = rt.raw_tail[safe..].to_string();
                }
                rt.info.last_line = screen
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .take(240)
                    .collect();

                // Detection is throttled: screen matching is cheap but not free,
                // and a busy agent can emit hundreds of chunks per second.
                if rt.last_eval.elapsed() >= Duration::from_millis(120)
                    || rt.info.status == AgentStatus::Starting
                {
                    rt.last_eval = Instant::now();
                    let (state, rule_id) =
                        detect(&rt.info.kind, &screen, &title, rt.info.status);
                    detected = Some(state);
                    rule = rule_id;
                }
            }

            self.broadcast_log(id, &text);
            if let Some(state) = detected {
                self.apply_detection(id, state, &rule);
            }
        }
    }

    fn answer_terminal_queries(
        &self,
        chunk: &[u8],
        runtime: &Arc<Mutex<PaneRuntime>>,
        row: u16,
        col: u16,
        cols: u16,
        rows: u16,
    ) {
        let mut reply = Vec::new();
        let mut i = 0;
        while i + 2 < chunk.len() {
            if chunk[i] == 0x1b && chunk[i + 1] == b'[' {
                // DSR: ESC [ 6 n
                if chunk[i + 2] == b'6' && i + 3 < chunk.len() && chunk[i + 3] == b'n' {
                    reply.extend_from_slice(format!("\x1b[{};{}R", row, col).as_bytes());
                    i += 4;
                    continue;
                }
                // DA: ESC [ c or ESC [ 0 c
                if chunk[i + 2] == b'c' {
                    reply.extend_from_slice(b"\x1b[?1;2c");
                    i += 3;
                    continue;
                }
                if chunk[i + 2] == b'0' && i + 3 < chunk.len() && chunk[i + 3] == b'c' {
                    reply.extend_from_slice(b"\x1b[?1;2c");
                    i += 4;
                    continue;
                }
                // Window size report: ESC [ 1 8 t
                if chunk[i + 2] == b'1'
                    && i + 4 < chunk.len()
                    && chunk[i + 3] == b'8'
                    && chunk[i + 4] == b't'
                {
                    reply.extend_from_slice(format!("\x1b[8;{};{}t", rows, cols).as_bytes());
                    i += 5;
                    continue;
                }
            }
            i += 1;
        }
        if reply.is_empty() {
            return;
        }
        if let Ok(rt) = runtime.lock() {
            if let Ok(mut w) = rt.writer.lock() {
                let _ = w.write_all(&reply);
                let _ = w.flush();
            }
        }
    }

    fn reap_loop(&self, id: &str, runtime: Arc<Mutex<PaneRuntime>>) {
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let exited = {
                let mut rt = match runtime.lock() {
                    Ok(rt) => rt,
                    Err(_) => return,
                };
                if rt.stopped.load(Ordering::SeqCst) {
                    return;
                }
                match rt.child.try_wait() {
                    Ok(Some(status)) => Some(status.exit_code() as i32),
                    Ok(None) => None,
                    Err(_) => Some(-1),
                }
            };
            if let Some(code) = exited {
                let (view, snap_plain, snap_ansi) = if let Ok(mut rt) = runtime.lock() {
                    rt.info.status = AgentStatus::Exited;
                    rt.info.exit_code = Some(code);
                    rt.info.finished_at = Some(
                        chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    );
                    rt.info.updated_at = rt.info.finished_at.clone().unwrap_or_default();
                    rt.info.last_rule = "process_exited".into();
                    rt.info.live = false;
                    rt.info.state_change_seq += 1;
                    // Closing the master is what ends the reader's blocking read.
                    rt.master.take();
                    (rt.info.clone(), rt.screen.clone(), rt.screen_ansi.clone())
                } else {
                    return;
                };
                self.save_snapshot(id, &snap_plain, &snap_ansi);
                if let Ok(mut hist) = self.history.lock() {
                    hist.insert(id.to_string(), view.clone());
                }
                self.persist();
                self.broadcast_status(&view);
                return;
            }
        }
    }

    fn apply_detection(&self, id: &str, detected: AgentStatus, rule: &str) {
        let view = {
            let runtime = match self.live.lock().ok().and_then(|m| m.get(id).cloned()) {
                Some(rt) => rt,
                None => return,
            };
            let mut rt = match runtime.lock() {
                Ok(rt) => rt,
                Err(_) => return,
            };
            if matches!(rt.info.status, AgentStatus::Exited | AgentStatus::Starting) {
                if rt.info.status == AgentStatus::Exited {
                    return;
                }
            }
            if detected == AgentStatus::Unknown && rt.info.status == AgentStatus::Unknown {
                return;
            }

            let prev = rt.info.status;
            let next = display_status(prev, detected);
            if next == prev {
                rt.info.last_rule = rule.to_string();
                return;
            }

            if detected == AgentStatus::Working && prev != AgentStatus::Working {
                rt.info.seen = true;
            }
            if next == AgentStatus::Done {
                rt.info.completion_seq += 1;
                rt.info.seen = false;
            }
            rt.info.status = next;
            rt.info.last_rule = rule.to_string();
            rt.info.state_change_seq += 1;
            rt.info.updated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            rt.info.clone()
        };
        self.persist();
        self.broadcast_status(&view);
    }

    pub fn list(&self) -> Vec<AgentPane> {
        let mut out: Vec<AgentPane> = self
            .live
            .lock()
            .map(|m| {
                m.values()
                    .filter_map(|p| p.lock().ok().map(|r| r.info.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if let Ok(hist) = self.history.lock() {
            for pane in hist.values() {
                if !out.iter().any(|p| p.id == pane.id) {
                    out.push(pane.clone());
                }
            }
        }
        out.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        out
    }

    pub fn rollup(&self) -> AgentRollup {
        let panes = self.list();
        let mut roll = AgentRollup {
            total: panes.len(),
            ..Default::default()
        };
        for pane in &panes {
            if pane.live {
                roll.live += 1;
            }
            match pane.status {
                AgentStatus::Working => roll.working += 1,
                AgentStatus::Blocked => roll.blocked += 1,
                AgentStatus::Done => roll.done += 1,
                AgentStatus::Idle => roll.idle += 1,
                AgentStatus::Exited => roll.exited += 1,
                AgentStatus::Unknown | AgentStatus::Starting => roll.unknown += 1,
            }
        }
        roll.attention = roll.blocked + roll.done;
        roll.headline = if roll.blocked > 0 {
            format!("{} blocked", roll.blocked)
        } else if roll.done > 0 {
            format!("{} done", roll.done)
        } else if roll.working > 0 {
            format!("{} working", roll.working)
        } else {
            "all quiet".to_string()
        };
        roll
    }

    pub fn get(&self, id_or_name: &str) -> Option<AgentPane> {
        let needle = id_or_name.trim();
        self.list()
            .into_iter()
            .find(|p| {
                p.id == needle
                    || p.pane_id == needle
                    || p.name.eq_ignore_ascii_case(needle)
                    || p.id.ends_with(needle)
            })
    }

    fn snapshot_dir() -> PathBuf {
        Self::dir().join("pane_logs")
    }

    fn save_snapshot(&self, id: &str, plain: &str, ansi: &str) {
        if let Ok(mut snaps) = self.snapshots.lock() {
            snaps.insert(id.to_string(), (plain.to_string(), ansi.to_string()));
        }
        let dir = Self::snapshot_dir();
        let _ = std::fs::create_dir_all(&dir);
        if !plain.is_empty() {
            let _ = std::fs::write(dir.join(format!("{}.txt", id)), plain);
        }
        if !ansi.is_empty() {
            let _ = std::fs::write(dir.join(format!("{}.ansi", id)), ansi);
        }
    }

    pub fn read(&self, id_or_name: &str, lines: Option<usize>) -> Result<(AgentPane, String), String> {
        let (pane, plain, _) = self.read_with_ansi(id_or_name, lines)?;
        Ok((pane, plain))
    }

    pub fn read_with_ansi(
        &self,
        id_or_name: &str,
        lines: Option<usize>,
    ) -> Result<(AgentPane, String, String), String> {
        let view = self
            .get(id_or_name)
            .ok_or_else(|| format!("agent '{}' not found", id_or_name))?;

        let (raw_plain, raw_ansi) = if let Some(runtime) =
            self.live.lock().ok().and_then(|m| m.get(&view.id).cloned())
        {
            let rt = runtime
                .lock()
                .map_err(|_| "pane state poisoned".to_string())?;
            (rt.screen.clone(), rt.screen_ansi.clone())
        } else if let Some((p, a)) =
            self.snapshots.lock().ok().and_then(|m| m.get(&view.id).cloned())
        {
            (p, a)
        } else {
            let dir = Self::snapshot_dir();
            let plain_disk = std::fs::read_to_string(dir.join(format!("{}.txt", view.id)))
                .unwrap_or_else(|_| {
                    if !view.last_line.is_empty() {
                        format!(
                            "[Pane '{}' ({}) exited{}. Last line:]\n{}",
                            view.name,
                            view.kind,
                            view.exit_code.map(|c| format!(" code {}", c)).unwrap_or_default(),
                            view.last_line
                        )
                    } else {
                        format!("[Pane '{}' ({}) is stopped. Click Resume to restart it.]", view.name, view.kind)
                    }
                });
            let ansi_disk = std::fs::read_to_string(dir.join(format!("{}.ansi", view.id)))
                .unwrap_or_else(|_| plain_disk.clone());
            (plain_disk, ansi_disk)
        };

        let slice_lines = |src: &str, n_opt: Option<usize>| -> String {
            match n_opt {
                Some(n) => {
                    let all: Vec<&str> = src.lines().collect();
                    let start = all.len().saturating_sub(n);
                    all[start..].join("\n")
                }
                None => src.to_string(),
            }
        };

        let plain = slice_lines(&raw_plain, lines);
        let ansi = if raw_ansi.is_empty() {
            plain.clone()
        } else {
            slice_lines(&raw_ansi, lines)
        };
        Ok((view, plain, ansi))
    }

    pub fn write_text(&self, id_or_name: &str, text: &str, enter: bool) -> Result<AgentPane, String> {
        self.write_bytes(id_or_name, text, enter, false)
    }

    /// Shared writer. `allow_blocked` is true for key presses, because the
    /// whole point of sending `enter`/`esc` is to clear a blocked prompt.
    fn write_bytes(
        &self,
        id_or_name: &str,
        text: &str,
        enter: bool,
        allow_blocked: bool,
    ) -> Result<AgentPane, String> {
        let view = self
            .get(id_or_name)
            .ok_or_else(|| format!("agent '{}' not found", id_or_name))?
            .clone();
        if !view.live {
            return Err(format!("agent '{}' is not running", view.id));
        }
        if view.status == AgentStatus::Blocked && !allow_blocked {
            return Err(format!(
                "agent_blocked: '{}' is waiting for human input; use keys first",
                view.id
            ));
        }
        let runtime = self
            .live
            .lock()
            .ok()
            .and_then(|m| m.get(&view.id).cloned())
            .ok_or_else(|| format!("agent '{}' is not running", view.id))?;
        {
            let rt = runtime
                .lock()
                .map_err(|_| "pane state poisoned".to_string())?;
            let mut writer = rt
                .writer
                .lock()
                .map_err(|_| "pane writer poisoned".to_string())?;
            writer
                .write_all(text.as_bytes())
                .map_err(|e| format!("write failed: {}", e))?;
            if enter {
                writer
                    .write_all(b"\r")
                    .map_err(|e| format!("write failed: {}", e))?;
            }
            writer.flush().map_err(|e| format!("flush failed: {}", e))?;
        }
        // Sending a prompt implicitly acknowledges the previous completion.
        if let Ok(mut rt) = runtime.lock() {
            if rt.info.status == AgentStatus::Done {
                rt.info.seen = true;
            }
            rt.info.last_rule = "prompt_sent".into();
            rt.info.updated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        }
        Ok(self.get(&view.id).unwrap_or(view))
    }

    pub fn send_keys(&self, id_or_name: &str, keys: &[String]) -> Result<AgentPane, String> {
        let mut out = String::new();
        for key in keys {
            out.push_str(&key_bytes(key));
        }
        self.write_bytes(id_or_name, &out, false, true)
    }

    pub fn mark_seen(&self, id_or_name: &str) -> Result<AgentPane, String> {
        let view = self
            .get(id_or_name)
            .ok_or_else(|| format!("agent '{}' not found", id_or_name))?
            .clone();
        if !view.live {
            return Ok(view);
        }
        let runtime = self
            .live
            .lock()
            .ok()
            .and_then(|m| m.get(&view.id).cloned())
            .ok_or_else(|| format!("agent '{}' is not running", view.id))?;
        let updated = {
            let mut rt = runtime.lock().map_err(|_| "pane state poisoned".to_string())?;
            if rt.info.status == AgentStatus::Done {
                rt.info.status = AgentStatus::Idle;
                rt.info.state_change_seq += 1;
            }
            rt.info.seen = true;
            rt.info.updated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            rt.info.clone()
        };
        self.persist();
        self.broadcast_status(&updated);
        Ok(updated)
    }

    pub fn rename(&self, id_or_name: &str, name: &str) -> Result<AgentPane, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("name cannot be empty".into());
        }
        if !name
            .chars()
            .next()
            .map(|c| c.is_ascii_alphabetic())
            .unwrap_or(false)
        {
            return Err("name must start with a letter".into());
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err("name may contain only letters, digits, '-' and '_'".into());
        }
        let view = self
            .get(id_or_name)
            .ok_or_else(|| format!("agent '{}' not found", id_or_name))?;
        if let Some(runtime) = self
            .live
            .lock()
            .ok()
            .and_then(|m| m.get(&view.id).cloned())
        {
            let updated = {
                let mut rt = runtime.lock().map_err(|_| "pane state poisoned".to_string())?;
                rt.info.name = name.to_string();
                rt.info.updated_at =
                    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
                rt.info.clone()
            };
            self.persist();
            self.broadcast_status(&updated);
            return Ok(updated);
        }
        if let Ok(mut hist) = self.history.lock() {
            if let Some(pane) = hist.get_mut(&view.id) {
                pane.name = name.to_string();
                let updated = pane.clone();
                drop(hist);
                self.persist();
                return Ok(updated);
            }
        }
        Err(format!("agent '{}' not found", view.id))
    }

    pub fn stop(&self, id_or_name: &str) -> Result<AgentPane, String> {
        let view = self
            .get(id_or_name)
            .ok_or_else(|| format!("agent '{}' not found", id_or_name))?;
        if !view.live {
            return Ok(view);
        }
        let runtime = self
            .live
            .lock()
            .ok()
            .and_then(|m| m.get(&view.id).cloned())
            .ok_or_else(|| format!("agent '{}' is not running", view.id))?;
        if let Ok(mut rt) = runtime.lock() {
            rt.stopped.store(true, Ordering::SeqCst);
            if let Some(pid) = rt.info.pid {
                crate::kill_process_tree(pid);
            } else {
                let _ = rt.child.kill();
            }
        };
        let (updated, snap_plain, snap_ansi) = {
            let mut rt = runtime.lock().map_err(|_| "pane state poisoned".to_string())?;
            rt.info.status = AgentStatus::Exited;
            rt.info.exit_code = Some(-1);
            rt.info.finished_at =
                Some(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
            rt.info.updated_at = rt.info.finished_at.clone().unwrap_or_default();
            rt.info.last_rule = "stopped".into();
            rt.info.live = false;
            rt.info.state_change_seq += 1;
            rt.master.take();
            (rt.info.clone(), rt.screen.clone(), rt.screen_ansi.clone())
        };
        self.save_snapshot(&updated.id, &snap_plain, &snap_ansi);
        if let Ok(mut hist) = self.history.lock() {
            hist.insert(updated.id.clone(), updated.clone());
        }
        self.persist();
        self.broadcast_status(&updated);
        Ok(updated)
    }

    pub fn resize(&self, id_or_name: &str, cols: u16, rows: u16) -> Result<AgentPane, String> {
        let view = self
            .get(id_or_name)
            .ok_or_else(|| format!("agent '{}' not found", id_or_name))?;
        let cols = cols.clamp(40, 300);
        let rows = rows.clamp(12, 120);
        let runtime = self
            .live
            .lock()
            .ok()
            .and_then(|m| m.get(&view.id).cloned())
            .ok_or_else(|| format!("agent '{}' is not running", view.id))?;
        let updated = {
            let mut rt = runtime.lock().map_err(|_| "pane state poisoned".to_string())?;
            if let Some(ref master) = rt.master {
                master
                    .resize(PtySize {
                        rows,
                        cols,
                        pixel_width: 0,
                        pixel_height: 0,
                    })
                    .map_err(|e| format!("Failed to resize PTY: {}", e))?;
            }
            rt.info.cols = cols;
            rt.info.rows = rows;
            rt.pending_resize = Some((cols, rows));
            rt.info.clone()
        };
        Ok(updated)
    }

    /// Restart a historical pane in the same cwd using the agent's resume form.
    pub fn resume(&self, id_or_name: &str) -> Result<SpawnResult, String> {
        let view = self
            .get(id_or_name)
            .ok_or_else(|| format!("agent '{}' not found", id_or_name))?;
        let mut req = SpawnRequest {
            kind: view.kind.clone(),
            name: Some(view.name.clone()),
            cwd: Some(view.cwd.clone()),
            args: resume_args(&view.kind),
            ..Default::default()
        };
        if req.args.is_empty() {
            req.args = view.args.clone();
        }
        self.spawn(&req)
    }

    pub fn wait_blocking(
        &self,
        id_or_name: &str,
        until: &[AgentStatus],
        timeout: Duration,
    ) -> Result<AgentPane, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let view = self
                .get(id_or_name)
                .ok_or_else(|| format!("agent '{}' not found", id_or_name))?;
            if until.contains(&view.status) {
                return Ok(view);
            }
            if !view.live {
                return Err(format!(
                    "agent '{}' exited before reaching {:?}",
                    view.id,
                    until.iter().map(|s| s.as_str()).collect::<Vec<_>>()
                ));
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for {:?} (current: {})",
                    until.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
                    view.status.as_str()
                ));
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    }
}

impl Default for Panes {
    fn default() -> Self {
        Self::new()
    }
}

/// vt100's `contents()` concatenates rows without newlines, which makes every
/// line-oriented rule match the whole screen. Join the visible rows instead.
fn screen_text(screen: &Screen) -> String {
    let (_, cols) = screen.size();
    screen.rows(0, cols).collect::<Vec<_>>().join("\n")
}

/// Extracts visible rows retaining inline ANSI SGR (`\x1b[...m`) color sequences
/// while stripping cursor-positioning CSI sequences so the SPA `parseAnsiToHtml()` renders rich terminal colors cleanly.
fn screen_ansi_text(screen: &Screen) -> String {
    let (_, cols) = screen.size();
    let mut lines: Vec<String> = screen
        .rows_formatted(0, cols)
        .map(|bytes| {
            let raw = String::from_utf8_lossy(&bytes);
            keep_only_sgr_escapes(&raw)
        })
        .collect();
    while lines.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines.join("\x1b[0m\n")
}

fn keep_only_sgr_escapes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            continue;
        }
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                let mut seq = String::new();
                let mut final_ch = None;
                while let Some(&nc) = chars.peek() {
                    chars.next();
                    if ('@'..='~').contains(&nc) {
                        final_ch = Some(nc);
                        break;
                    }
                    seq.push(nc);
                }
                if final_ch == Some('m') {
                    out.push_str("\x1b[");
                    out.push_str(&seq);
                    out.push('m');
                }
            }
        } else {
            out.push(c);
        }
    }
    out.trim_end().to_string()
}

fn last_non_empty(screen: &str, n: usize) -> String {
    let mut lines: Vec<&str> = screen
        .lines()
        .map(|l| l.trim_end())
        .filter(|l| !l.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(n);
    lines.drain(..start);
    lines.join("\n")
}

/// Map a fresh detection onto the displayed state. `Done` is the memory of a
/// finished turn: plain `idle` does not erase it until the user looks.
pub fn display_status(prev: AgentStatus, detected: AgentStatus) -> AgentStatus {
    match detected {
        AgentStatus::Idle => match prev {
            AgentStatus::Working | AgentStatus::Blocked => AgentStatus::Done,
            AgentStatus::Done => AgentStatus::Done,
            AgentStatus::Starting | AgentStatus::Unknown => AgentStatus::Idle,
            _ => AgentStatus::Idle,
        },
        other => other,
    }
}

fn key_bytes(key: &str) -> String {
    match key.trim().to_lowercase().as_str() {
        "enter" | "return" => "\r".into(),
        "esc" | "escape" => "\x1b".into(),
        "tab" => "\t".into(),
        "shift+tab" | "backtab" => "\x1b[Z".into(),
        "up" => "\x1b[A".into(),
        "down" => "\x1b[B".into(),
        "right" => "\x1b[C".into(),
        "left" => "\x1b[D".into(),
        "home" => "\x1b[H".into(),
        "end" => "\x1b[F".into(),
        "pageup" | "pgup" => "\x1b[5~".into(),
        "pagedown" | "pgdn" => "\x1b[6~".into(),
        "backspace" | "bs" => "\x7f".into(),
        "delete" | "del" => "\x1b[3~".into(),
        "space" => " ".into(),
        "ctrl+c" | "control+c" => "\x03".into(),
        "ctrl+d" | "control+d" => "\x04".into(),
        "ctrl+l" | "control+l" => "\x0c".into(),
        "ctrl+u" | "control+u" => "\x15".into(),
        "ctrl+z" | "control+z" => "\x1a".into(),
        other => {
            if let Some(rest) = other.strip_prefix("ctrl+").or_else(|| other.strip_prefix("control+")) {
                let mut chars = rest.chars();
                if let (Some(c), None) = (chars.next(), chars.next()) {
                    if c.is_ascii_alphabetic() {
                        let code = ((c.to_ascii_lowercase() as u8) - b'a') + 1;
                        return (code as char).to_string();
                    }
                }
            }
            other.to_string()
        }
    }
}

// ---------------------------------------------------------------------------
// Launch specs
// ---------------------------------------------------------------------------

struct LaunchSpec {
    program: String,
    prefix_args: Vec<String>,
    resume_hint: Option<&'static str>,
}

fn launch_spec(kind: &str) -> Result<LaunchSpec, String> {
    let clean = kind.strip_prefix("cli:").unwrap_or(kind);
    let (exe, resume) = match clean {
        "shell" | "cmd" | "terminal" => {
            if cfg!(windows) {
                ("cmd.exe", None)
            } else {
                ("sh", None)
            }
        }
        "claude" | "claude-code" => ("claude", Some("claude --continue")),
        "codex" => ("codex", Some("codex resume --last")),
        "hermes" => ("hermes", Some("hermes chat --continue")),
        "opencode" | "open-code" => ("opencode", Some("opencode --continue")),
        "agy" | "antigravity" => ("agy", None),
        "copilot" | "github-copilot" => ("copilot", None),
        "gemini" => ("gemini", Some("gemini --resume")),
        "cursor" | "cursor-agent" => ("cursor-agent", Some("cursor-agent --continue")),
        "grok" => ("grok", None),
        "qwen" | "qwen-code" => ("qwen", None),
        "aider" => ("aider", None),
        _ => {
            return Err(format!(
                "unknown agent kind '{}'; supported: shell, claude, codex, hermes, opencode, agy, copilot, gemini, cursor, grok, qwen, aider",
                kind
            ))
        }
    };

    let path = which::which(exe).map_err(|_| {
        format!(
            "'{}' is not installed or not on PATH (looked for {})",
            clean, exe
        )
    })?;

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    // A bare shell pane answers the PTY/DVR handshake and gives agents a
    // normal terminal to run in, matching herdr's pane primitive.
    let mut base_args: Vec<String> = Vec::new();
    if matches!(clean, "shell" | "cmd" | "terminal") {
        base_args.push(if cfg!(windows) { "/Q".into() } else { "-i".into() });
    } else if clean == "hermes" {
        base_args.push("chat".into());
    }

    // Prefer a real executable over a shell shim. npm installs opencode as a
    // .ps1, and PowerShell would otherwise become the agent's screen.
    if ext == "cmd" || ext == "bat" || ext == "ps1" {
        if clean == "opencode" {
            if let Some(dir) = path.parent() {
                let native = dir
                    .join("node_modules")
                    .join("@opencode")
                    .join("cli")
                    .join("bin")
                    .join("opencode.exe");
                if native.exists() {
                    return Ok(LaunchSpec {
                        program: native.display().to_string(),
                        prefix_args: vec![],
                        resume_hint: resume,
                    });
                }
            }
        }
        if ext == "ps1" {
            return Ok(LaunchSpec {
                program: "powershell".into(),
                prefix_args: vec![
                    "-NoLogo".into(),
                    "-NoProfile".into(),
                    "-ExecutionPolicy".into(),
                    "Bypass".into(),
                    "-File".into(),
                    path.display().to_string(),
                ],
                resume_hint: resume,
            });
        }
        return Ok(LaunchSpec {
            program: "cmd.exe".into(),
            prefix_args: vec!["/C".into(), path.display().to_string()],
            resume_hint: resume,
        });
    }

    Ok(LaunchSpec {
        program: path.display().to_string(),
        prefix_args: base_args,
        resume_hint: resume,
    })
}

fn resume_args(kind: &str) -> Vec<String> {
    match kind {
        "claude" | "claude-code" => vec!["--continue".into()],
        "codex" => vec!["resume".into(), "--last".into()],
        "hermes" => vec!["--continue".into()],
        "opencode" | "open-code" => vec!["--continue".into()],
        _ => vec![],
    }
}

// ---------------------------------------------------------------------------
// Detection engine
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct TermCallbacks {
    title: Arc<Mutex<String>>,
}

impl Callbacks for TermCallbacks {
    fn set_window_title(&mut self, _: &mut Screen, title: &[u8]) {
        if let Ok(mut t) = self.title.lock() {
            *t = String::from_utf8_lossy(title).to_string();
        }
    }

    fn set_window_icon_name(&mut self, _: &mut Screen, name: &[u8]) {
        if let Ok(mut t) = self.title.lock() {
            if t.trim().is_empty() {
                *t = String::from_utf8_lossy(name).to_string();
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Region {
    Whole,
    Prompt,
    Title,
}

struct Rule {
    id: &'static str,
    state: AgentStatus,
    priority: i32,
    region: Region,
    contains: Vec<&'static str>,
    any: Vec<&'static str>,
    none: Vec<&'static str>,
    line_any: Vec<Regex>,
    regex_any: Vec<Regex>,
    title_spinner: bool,
}

impl Rule {
    fn matches(&self, screen: &str, title: &str) -> bool {
        let region = match self.region {
            Region::Whole => screen.to_string(),
            Region::Prompt => last_non_empty(screen, 10),
            Region::Title => title.to_string(),
        };
        if region.trim().is_empty() && self.region != Region::Title {
            return false;
        }
        if self.title_spinner && !title_has_spinner(title) {
            return false;
        }
        let lower = region.to_lowercase();
        if !self.contains.is_empty()
            && !self
                .contains
                .iter()
                .all(|needle| lower.contains(&needle.to_lowercase()))
        {
            return false;
        }
        if !self.any.is_empty()
            && !self
                .any
                .iter()
                .any(|needle| lower.contains(&needle.to_lowercase()))
        {
            return false;
        }
        if self
            .none
            .iter()
            .any(|needle| lower.contains(&needle.to_lowercase()))
        {
            return false;
        }
        if !self.line_any.is_empty()
            && !region
                .lines()
                .any(|line| self.line_any.iter().any(|re| re.is_match(line)))
        {
            return false;
        }
        if !self.regex_any.is_empty()
            && !self.regex_any.iter().any(|re| re.is_match(&region))
        {
            return false;
        }
        true
    }
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|_| Regex::new("$^").expect("never empty"))
}

fn title_has_spinner(title: &str) -> bool {
    let Some(c) = title.chars().next() else {
        return false;
    };
    matches!(c,
        '\u{2800}'..='\u{28FF}' | '\u{25D0}'..='\u{25D3}'
        | '✳' | '✢' | '✶' | '✻' | '✽' | '⏳'
    )
}

fn rule(
    id: &'static str,
    state: AgentStatus,
    priority: i32,
    region: Region,
) -> Rule {
    Rule {
        id,
        state,
        priority,
        region,
        contains: Vec::new(),
        any: Vec::new(),
        none: Vec::new(),
        line_any: Vec::new(),
        regex_any: Vec::new(),
        title_spinner: false,
    }
}

fn rules_for(kind: &str) -> Vec<Rule> {
    let clean = kind.strip_prefix("cli:").unwrap_or(kind);
    let mut rules: Vec<Rule> = Vec::new();

    match clean {
        "claude" | "claude-code" => {
            let mut r = rule("live_blocked_form", AgentStatus::Blocked, 980, Region::Whole);
            r.contains = vec!["esc to cancel"];
            r.any = vec!["enter to confirm", "enter to select", "enter to submit"];
            rules.push(r);

            let mut r = rule("bash_permission_prompt", AgentStatus::Blocked, 940, Region::Whole);
            r.contains = vec!["do you want to proceed?"];
            r.any = vec!["1. yes", "2. no", "bash command", "bash("];
            rules.push(r);

            let mut r = rule("mcp_permission", AgentStatus::Blocked, 930, Region::Whole);
            r.any = vec![
                "waiting for permission",
                "do you want to allow this connection?",
                "tab to amend",
                "ctrl+e to explain",
            ];
            rules.push(r);

            let mut r = rule("osc_title_working", AgentStatus::Working, 1100, Region::Title);
            r.title_spinner = true;
            rules.push(r);

            let mut r = rule("live_turn_working", AgentStatus::Working, 970, Region::Whole);
            r.any = vec!["esc to interrupt", "ctrl+c to interrupt"];
            rules.push(r);

            let mut r = rule("background_work", AgentStatus::Working, 965, Region::Whole);
            r.any = vec![
                "background agents to finish",
                "mcp tasks still running",
                "waiting for 1 background",
            ];
            rules.push(r);

            let mut r = rule("live_prompt_box", AgentStatus::Idle, 950, Region::Prompt);
            r.line_any = vec![re(r"^\s*[>❯›]\s*$"), re(r"^\s*[>❯›]\s+")];
            r.none = vec!["esc to cancel", "enter to select", "do you want to"];
            rules.push(r);

            let mut r = rule("shortcuts_idle", AgentStatus::Idle, 700, Region::Prompt);
            r.any = vec!["? for shortcuts", "bypass permissions on"];
            r.none = vec!["esc to interrupt"];
            rules.push(r);
        }
        "codex" => {
            let mut r = rule("osc_title_blocked", AgentStatus::Blocked, 1100, Region::Title);
            r.contains = vec!["action required"];
            rules.push(r);

            let mut r = rule("trust_directory", AgentStatus::Blocked, 950, Region::Whole);
            r.any = vec![
                "do you trust the contents of this directory?",
                "trust this folder?",
                "folder access",
            ];
            rules.push(r);

            let mut r = rule("startup_update", AgentStatus::Blocked, 945, Region::Whole);
            r.contains = vec!["update available"];
            r.any = vec!["update now", "skip until next version"];
            rules.push(r);

            let mut r = rule("live_strong_blocker", AgentStatus::Blocked, 900, Region::Whole);
            r.any = vec![
                "press enter to confirm or esc to cancel",
                "enter to submit answer",
                "enter to submit all",
                "allow command?",
                "[y/n]",
            ];
            rules.push(r);

            let mut r = rule("osc_title_working", AgentStatus::Working, 1050, Region::Title);
            r.title_spinner = true;
            rules.push(r);

            let mut r = rule("screen_working", AgentStatus::Working, 500, Region::Whole);
            r.any = vec!["to interrupt)", "esc to interrupt"];
            rules.push(r);

            let mut r = rule("prompt_idle", AgentStatus::Idle, 100, Region::Prompt);
            r.line_any = vec![re(r"^\s*[>›]\s*$"), re(r"^\s*[>›]\s+")];
            r.none = vec!["esc to interrupt", "do you want to"];
            rules.push(r);

            let mut r = rule("osc_title_idle", AgentStatus::Idle, 90, Region::Title);
            r.none = vec!["action required"];
            rules.push(r);
        }
        "opencode" | "open-code" => {
            let mut r = rule("permission_required", AgentStatus::Blocked, 300, Region::Whole);
            r.any = vec!["permission required", "permission denied"];
            r.contains = vec!["permission required"];
            rules.push(r);

            let mut r = rule("permission_footer", AgentStatus::Blocked, 300, Region::Whole);
            r.contains = vec!["esc dismiss"];
            r.any = vec!["enter confirm", "enter submit", "enter toggle"];
            rules.push(r);

            let mut r = rule("interrupt_hint_working", AgentStatus::Working, 110, Region::Whole);
            r.any = vec![
                "esc to interrupt",
                "ctrl+c to interrupt",
                "press esc to interrupt",
            ];
            rules.push(r);

            let mut r = rule("progress_working", AgentStatus::Working, 100, Region::Whole);
            r.regex_any = vec![re(r"[█▓▒░]{4,}")];
            r.none = vec!["esc dismiss"];
            rules.push(r);

            let mut r = rule("prompt_idle", AgentStatus::Idle, 90, Region::Prompt);
            r.line_any = vec![re(r"^\s*[>❯›]\s*$"), re(r"^\s*[>❯›]\s+")];
            rules.push(r);

            let mut r = rule("ask_anything_idle", AgentStatus::Idle, 80, Region::Whole);
            r.any = vec!["ask anything", "type your message"];
            r.none = vec!["esc to interrupt", "permission required"];
            rules.push(r);
        }
        _ => {
            // agy, copilot, gemini, cursor, grok, qwen, aider and future kinds
            let mut r = rule("generic_blocked", AgentStatus::Blocked, 400, Region::Whole);
            r.any = vec![
                "do you want to proceed?",
                "would you like to",
                "waiting for permission",
                "permission required",
                "[y/n]",
                "yes (y)",
                "allow command?",
            ];
            r.none = vec!["esc to interrupt"];
            rules.push(r);

            let mut r = rule("generic_blocked_footer", AgentStatus::Blocked, 390, Region::Whole);
            r.contains = vec!["esc to cancel"];
            r.any = vec!["enter to confirm", "enter to select", "enter to submit"];
            rules.push(r);

            let mut r = rule("generic_working", AgentStatus::Working, 200, Region::Whole);
            r.any = vec![
                "esc to interrupt",
                "ctrl+c to interrupt",
                "press esc to interrupt",
                "thinking...",
                "generating...",
            ];
            rules.push(r);

            let mut r = rule("generic_idle", AgentStatus::Idle, 100, Region::Prompt);
            r.line_any = vec![re(r"^\s*[>❯›]\s*$"), re(r"^\s*[>❯›]\s+")];
            r.none = vec!["esc to interrupt", "esc to cancel"];
            rules.push(r);
        }
    }

    rules.sort_by(|a, b| b.priority.cmp(&a.priority));
    rules
}

fn cached_rules(kind: &str) -> Arc<Vec<Rule>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Vec<Rule>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = kind.to_lowercase();
    if let Ok(map) = cache.lock() {
        if let Some(rules) = map.get(&key) {
            return rules.clone();
        }
    }
    let built = Arc::new(rules_for(&key));
    if let Ok(mut map) = cache.lock() {
        map.insert(key, built.clone());
    }
    built
}

/// Classify the live screen. Returns the detected state and the winning rule.
pub fn detect(kind: &str, screen: &str, title: &str, prev: AgentStatus) -> (AgentStatus, String) {
    for rule in cached_rules(kind).iter() {
        if rule.matches(screen, title) {
            return (rule.state, rule.id.to_string());
        }
    }
    // A known agent that has shown an idle prompt before is probably idle even
    // if a novel dialog shape appears; never silently call that working.
    if matches!(prev, AgentStatus::Idle | AgentStatus::Done) && !screen.trim().is_empty() {
        return (AgentStatus::Idle, "default_known_agent_idle_fallback".into());
    }
    (AgentStatus::Unknown, "no_rule_matched".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_permission_screen_is_blocked() {
        let screen = "Do you want to proceed?\n❯ 1. Yes\n  2. Yes, and don't ask again\n  3. No\nEsc to cancel";
        let (state, rule) = detect("claude", screen, "claude", AgentStatus::Working);
        assert_eq!(state, AgentStatus::Blocked, "rule={}", rule);
    }

    #[test]
    fn claude_active_turn_is_working() {
        let screen = "✻ Thinking… (12s · esc to interrupt)\n";
        let (state, _) = detect("claude", screen, "✳ Claude", AgentStatus::Idle);
        assert_eq!(state, AgentStatus::Working);
    }

    #[test]
    fn codex_action_required_title_is_blocked() {
        let screen = "some transcript\n";
        let (state, rule) = detect("codex", screen, "Action Required", AgentStatus::Working);
        assert_eq!(state, AgentStatus::Blocked, "rule={}", rule);
    }

    #[test]
    fn opencode_interrupt_hint_is_working() {
        let screen = "working on it\nctrl+c to interrupt\n";
        let (state, _) = detect("opencode", screen, "opencode", AgentStatus::Idle);
        assert_eq!(state, AgentStatus::Working);
    }

    #[test]
    fn idle_prompt_is_idle() {
        let screen = "previous response\n\n❯ \n";
        let (state, rule) = detect("claude", screen, "claude", AgentStatus::Idle);
        assert_eq!(state, AgentStatus::Idle, "rule={}", rule);
    }

    #[test]
    fn finished_work_becomes_done_until_seen() {
        assert_eq!(
            display_status(AgentStatus::Working, AgentStatus::Idle),
            AgentStatus::Done
        );
        assert_eq!(
            display_status(AgentStatus::Blocked, AgentStatus::Idle),
            AgentStatus::Done
        );
        assert_eq!(
            display_status(AgentStatus::Done, AgentStatus::Idle),
            AgentStatus::Done
        );
        assert_eq!(
            display_status(AgentStatus::Starting, AgentStatus::Idle),
            AgentStatus::Idle
        );
    }

    #[test]
    fn key_sequences_cover_agent_controls() {
        assert_eq!(key_bytes("esc"), "\x1b");
        assert_eq!(key_bytes("enter"), "\r");
        assert_eq!(key_bytes("ctrl+c"), "\x03");
        assert_eq!(key_bytes("up"), "\x1b[A");
    }

    #[test]
    fn vt100_ansi_snapshot_and_exited_pane_read() {
        let mut parser = vt100::Parser::new(24, 80, 0);
        parser.process(b"\x1b[33mGOLD_TEXT\x1b[0m plain");
        parser.screen_mut().set_size(40, 120);
        assert_eq!(parser.screen().size(), (40, 120));

        let ansi = screen_ansi_text(parser.screen());
        assert!(ansi.contains("GOLD_TEXT"));
        assert!(ansi.contains("\x1b["), "ansi output must preserve SGR sequence");

        let panes = Panes {
            live: Arc::new(Mutex::new(BTreeMap::new())),
            history: Arc::new(Mutex::new(BTreeMap::new())),
            snapshots: Arc::new(Mutex::new(BTreeMap::new())),
            counter: Arc::new(AtomicU64::new(1)),
            event_hub: Arc::new(Mutex::new(None)),
            gui_url: Arc::new(Mutex::new("http://127.0.0.1:4173".to_string())),
        };
        let id = "pane-exited-1".to_string();
        {
            let mut reg = panes.history.lock().unwrap();
            reg.insert(
                id.clone(),
                AgentPane {
                    id: id.clone(),
                    pane_id: "%1".into(),
                    name: "exited-test".into(),
                    kind: "shell".into(),
                    cwd: ".".into(),
                    status: AgentStatus::Exited,
                    seen: true,
                    pid: None,
                    cols: 120,
                    rows: 40,
                    created_at: "2026-11-12 00:00:00".into(),
                    updated_at: "2026-11-12 00:00:05".into(),
                    finished_at: Some("2026-11-12 00:00:05".into()),
                    exit_code: Some(0),
                    last_line: "GOLD_TEXT plain".into(),
                    last_rule: "exited".into(),
                    completion_seq: 1,
                    state_change_seq: 1,
                    resume_hint: None,
                    live: false,
                    restorable: false,
                    args: vec![],
                },
            );
        }
        {
            let mut snaps = panes.snapshots.lock().unwrap();
            snaps.insert(id.clone(), ("GOLD_TEXT plain".into(), ansi.clone()));
        }

        let (pane, plain_out, ansi_out) = panes
            .read_with_ansi(&id, None)
            .expect("exited pane snapshot should remain readable");
        assert!(!pane.live);
        assert!(plain_out.contains("GOLD_TEXT plain"));
        assert!(ansi_out.contains("\x1b["));
    }
}
