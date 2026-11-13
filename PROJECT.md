# Project: ALFRED Universal GUI Agent Harness & Common Command Center with Windows Computer Use

## Architecture

ALFRED is an advanced native Rust terminal intelligence runtime, desktop agent, and fleet supervisor. This project extends ALFRED with a production-grade Universal GUI Agent Harness & Common Command Center and native Windows 11 Computer Use automation, informed by deep swarm research across open-source agent harnesses.

### Core Subsystems & Boundaries

1. **Swarm Research & Knowledge Base (`docs/SWARM_RESEARCH_REPORT.md`)**:
   - Comprehensive comparative analysis of open-source harnesses: OpenClaw, Herdr, Grokbot, Codex, Claude Code, DeepSeek, and community Jarvis projects.
   - Design patterns: in-band OSC 7501 telemetry, decoupled PTY process supervision, subagent prompt-cache isolation, hybrid UIA + vision perception, and execution kill-switches.

2. **Universal GUI Agent Harness Server (`src/gui/`, `src/tools/agents.rs`, `src/tools/mod.rs`)**:
   - High-performance, zero-bloat embedded Tokio/Axum HTTP & WebSocket server operating inside `alfred.exe` on a background thread.
   - REST API & WebSocket event bus bridging ALFRED's `Arc<Jobs>`, `Arc<Memory>`, and tool registry to the GUI.
   - Centralized fleet coordination: multi-harness session scanning (`agy`, `claude`, `opencode`), live status monitoring, task dispatching, and interactive child stdin unblocking.

3. **Command Center GUI Surface (`src/gui/static/`, `src/gui/window.rs`, `src/main.rs`, `src/tui.rs`)**:
   - Modern, zero-dependency Cybernetic Obsidian single-page dashboard embedded directly into the binary via `include_str!`.
   - Desktop integration on Windows 11: Edge WebView2 window launch with automatic fallback to system browser via the `open` crate.
   - CLI entry point `alfred gui [--port <N>] [--open]` and TUI command `/gui on|off` for simultaneous terminal and graphical operation.

4. **Windows 11 Computer Use & Visual Viewport (`src/tools/computer.rs`, `src/gui/computer_api.rs`)**:
   - High-speed native Win32 GDI screen capture (<12ms, in-memory stream, window-scoped `capture_window`) replacing slow PowerShell calls.
   - Win32 `SendInput` mouse movement/clicks, signed scrolling, and Unicode keyboard injection respecting Per-Monitor V2 High-DPI scaling.
   - Interactive visual computer use viewport in the GUI Command Center with coordinate inspector, target window picker, and emergency kill-switch.

5. **Dual-Track Verification & Test Harness (`tests/`, `scripts/`, `TEST_INFRA.md`)**:
   - Independent opaque-box E2E test suite covering Tiers 1-4 (Feature Coverage, Boundaries, Pairwise Combinations, Real-World Scenarios).
   - Automated integration & smoke test scripts exercising GUI workflows and computer use primitives against a test target window.

---

## Feature Inventory

Every requirement surveyed across R1, R2, and R3 is cataloged and assigned to a milestone.

| # | Feature | Description | Milestone | Source |
|---|---------|-------------|-----------|--------|
| 1 | Swarm Research Findings Report | Deliver production-grade comprehensive research document analyzing OpenClaw, Herdr, Grokbot, Codex, Claude Code, DeepSeek, and Jarvis projects | M1 | Survey R1 |
| 2 | Architectural Takeaways Synthesis | Detail concrete architectural lessons, design patterns, strengths, and failure modes across surveyed harnesses | M1 | Survey R1 |
| 3 | Embedded Async GUI HTTP/WS Engine | Embed Tokio/Axum runtime on background thread in `src/gui/server.rs` with configurable port and graceful shutdown | M2 | Survey R2 |
| 4 | Fleet Session Monitoring REST API | Expose `/api/fleet`, `/api/fleet/:id`, and `/api/telemetry` querying ALFRED's `Jobs` and multi-harness scanners | M2 | Survey R2 |
| 5 | Fleet Task Dispatch API | Expose `/api/fleet/dispatch` to spawn autonomous agent jobs (`agy`, `claude`, `opencode`, ALFRED missions) | M2 | Survey R2 |
| 6 | Interactive Stdin Unblocking API | Expose `/api/fleet/:id/stdin` to write to child process stdin and transition jobs from `blocked` to `running` | M2 | Survey R2 |
| 7 | Process Tree Kill API | Expose `/api/fleet/:id/kill` invoking Windows native `taskkill /T /F` to cleanly terminate agent processes | M2 | Survey R2 |
| 8 | Real-Time WebSocket Event Stream | Stream live job state changes, ANSI log outputs, and telemetry frames over `/ws/fleet` | M2 | Survey R2 |
| 9 | Cybernetic Command Center Dashboard | Build responsive single-page command center with session fleet cards, animated status indicators, and quick filters | M3 | Survey R2 |
| 10 | Live Terminal Log Console | Render ANSI color log viewer with autoscroll lock, line search, and buffer management in the dashboard | M3 | Survey R2 |
| 11 | Interactive Stdin Unblocking Modal | Display visual banner/modal when an agent is `blocked` allowing instant one-click operator response | M3 | Survey R2 |
| 12 | Task Dispatcher Interface | Visual modal/form in dashboard to configure harness, working directory, prompt, and autonomy level | M3 | Survey R2 |
| 13 | Windows 11 Desktop Window Launch | Launch Microsoft Edge WebView2 window or system browser fallback via `src/gui/window.rs` | M3 | Survey R2 |
| 14 | CLI `alfred gui` & TUI `/gui` Bridge | CLI command `alfred gui` and TUI slash command `/gui on|off` to control the GUI server from terminal | M3 | Survey R2 |
| 15 | Native Win32 Screen Capture Modernization | Implement sub-15ms native Win32 GDI screen capture in `src/tools/computer.rs` with in-memory PNG/base64 | M4 | Survey R3 |
| 16 | Window-Scoped Visual Capture | Implement `capture_window(hwnd)` to capture isolated target application windows with DWM bounds | M4 | Survey R3 |
| 17 | Computer Use Command Center REST/WS Endpoints | Expose `/api/computer/screenshot`, `/api/computer/windows`, `/api/computer/focus`, `/api/computer/action` | M4 | Survey R3 |
| 18 | GUI Visual Computer Use Viewport | Render live desktop/window canvas in dashboard with coordinate cursor overlay and target window picker | M4 | Survey R3 |
| 19 | Emergency Stop Kill-Switch | Provide visual panic button and global keyboard hook hook to instantly halt computer use automation | M4 | Survey R3 |
| 20 | Automated Target Window Smoke Test | Script `scripts/test_computer_use_smoke.ps1` exercising computer use primitives against a test target window | M4 | Survey R3 |
| 21 | GUI Command Center Automated Smoke Test | Script `scripts/test_gui_smoke.ps1` exercising REST/WebSocket APIs, task dispatch, and stdin unblocking | M4 | Survey R2 |
| 22 | Dual-Track Requirement Test Suite (Tiers 1-4) | Pass 100% of opaque-box E2E test suite in `TEST_READY.md` covering R1, R2, and R3 acceptance criteria | M5 | Survey R1-R3 |
| 23 | Adversarial Coverage Hardening (Tier 5) | White-box stress testing, port collision handling, DPI scaling validation, and zero compiler warnings | M5 | Survey R1-R3 |

---

## Milestones

| # | Name | Scope | Dependencies | Status |
|---|------|-------|-------------|--------|
| M1 | Deep Swarm Research & Findings Report (R1) | Features 1-2 (`docs/SWARM_RESEARCH_REPORT.md`) | none | DONE (docs/SWARM_RESEARCH_REPORT.md delivered, 994 lines) |
| M2 | Universal GUI Agent Harness Core, Server & REST/WS API (R2) | Features 3-8 (`src/gui/mod.rs`, `server.rs`, `api.rs`, `ws.rs`, `telemetry.rs`, `Cargo.toml`) | none | DONE (worker_m2_gui_core: 4e0fffdc, 12 integration tests pass) |
| M3 | Command Center Frontend Dashboard & Windows 11 Desktop Integration (R2) | Features 9-14 (`src/gui/static/`, `src/gui/window.rs`, `src/main.rs`, `src/tui.rs`) | M2 | DONE (worker_m3_frontend: ae536863, 6 dashboard tests + smoke script pass) |
| M4 | Windows Computer Use Modernization & Command Center Integration (R3) | Features 15-21 (`src/tools/computer.rs`, `src/gui/computer_api.rs`, `scripts/`) | M2, M3 | DONE (worker_m4_replacement: 1fe2f26f, 219 tests pass, test_computer_use_smoke.ps1 pass) |
| M5 | Final Milestone: Dual Track 100% E2E Pass & Adversarial Hardening | Features 22-23 (Tiers 1-4 full pass + Tier 5 adversarial verification) | M1, M2, M3, M4, TEST_READY.md | DONE (Gate PASS: Reviewers APPROVE, Auditor CLEAN, All 11 adversarial tests pass with 0 leaks, 257/257 workspace tests pass, release binary hot-swapped) |

---

## Interface Contracts

### 1. ALFRED Core `Jobs` ↔ GUI Server API (`src/gui/api.rs`)
- `GET /api/fleet`: Returns JSON array of all active and historical jobs with fields:
  `{ id: String, agent: String, prompt: String, title: String, cwd: String, status: String, pid: Option<u32>, exit_code: Option<i32>, started: String, finished: Option<String>, output_tail: String }`.
- `POST /api/fleet/dispatch`: Body: `{ agent: String, prompt: String, cwd: Option<String> }`. Returns `{ status: "ok", id: String }`.
- `POST /api/fleet/:id/stdin`: Body: `{ input: String }`. Calls `Jobs::write_stdin(&id, &input)` and transitions job from `"blocked"` to `"running"`.
- `POST /api/fleet/:id/kill`: Calls `Jobs::kill(&id)` which invokes `taskkill /PID <pid> /T /F`.
- `GET /api/telemetry`: Returns `{ cpu_usage: f32, memory_used_mb: u64, memory_total_mb: u64, os: String, uptime_sec: u64, active_jobs: usize }`.

### 2. WebSocket Real-Time Event Stream (`src/gui/ws.rs`)
- Endpoint: `ws://127.0.0.1:<port>/ws/fleet`
- Inbound frames: `{ "type": "subscribe", "job_id": "<id>" }`, `{ "type": "stdin", "job_id": "<id>", "data": "<text>" }`.
- Outbound frames:
  - `{ "type": "job_status", "job_id": "<id>", "status": "running"|"blocked"|"done"|"failed" }`
  - `{ "type": "log_chunk", "job_id": "<id>", "chunk": "<ansi_text>" }`
  - `{ "type": "telemetry", "data": { ... } }`

### 3. Windows Computer Use REST & WebSocket Contracts (`src/gui/computer_api.rs`)
- `GET /api/computer/screenshot`: Query params: `?window_id=<id>&scale=<f32>`. Returns PNG image or JSON `{ "image_base64": "...", "width": u32, "height": u32 }`.
- `GET /api/computer/windows`: Returns JSON array of visible windows: `[{ "id": u64, "title": String, "process": String, "bounds": { "x": i32, "y": i32, "width": i32, "height": i32 } }]`.
- `POST /api/computer/focus`: Body: `{ "window_id": u64 }`. Invokes `native_focus_window(hwnd)`.
- `POST /api/computer/action`: Body:
  - `{ "action": "click", "btn": "left"|"right"|"middle", "count": 1|2 }`
  - `{ "action": "move_mouse", "x": i32, "y": i32, "smooth": bool }`
  - `{ "action": "scroll", "clicks": i32 }`
  - `{ "action": "type_text", "text": String }`
  - `{ "action": "press_keys", "combo": String }`

---

## Code Layout

- `docs/SWARM_RESEARCH_REPORT.md`: Comprehensive Swarm Research & Findings Report (R1).
- `src/gui/mod.rs`: GUI harness entry point, server starter, configuration.
- `src/gui/server.rs`: Embedded Axum/Tokio HTTP server with graceful shutdown.
- `src/gui/api.rs`: Fleet REST API endpoints (fleet inspection, dispatch, stdin, kill, telemetry).
- `src/gui/ws.rs`: Real-time WebSocket multiplexer and log broadcaster.
- `src/gui/computer_api.rs`: REST and WebSocket API endpoints for Windows Computer Use.
- `src/gui/window.rs`: Windows 11 Edge WebView2 window launch and browser fallback.
- `src/gui/static/`: Embedded single-page dashboard assets (`index.html`, `app.js`, `style.css`).
- `src/tools/computer.rs`: Native Win32 GDI screenshot capture, mouse, keyboard, window enumeration/focus.
- `src/tools/agents.rs`: Multi-harness agent delegation runner.
- `src/tools/mod.rs`: `Jobs` manager, stdin handles, session scanner.
- `src/main.rs`: CLI commands (`alfred gui`).
- `src/tui.rs`: TUI slash commands (`/gui on|off`).
- `tests/gui_api_test.rs`: Automated integration tests for GUI REST endpoints.
- `tests/gui_ws_test.rs`: Automated integration tests for GUI WebSocket streaming.
- `scripts/test_gui_smoke.ps1`: Automated headless smoke test script for GUI Command Center.
- `scripts/test_computer_use_smoke.ps1`: Automated smoke test script for Windows Computer Use.
- `tests/e2e_r3_computer_use.rs`: Automated E2E verification test suite for Computer Use.
- `TEST_INFRA.md`: Dual-track opaque-box E2E testing framework.
- `TEST_READY.md`: Signal and summary of completed requirement test suite.
