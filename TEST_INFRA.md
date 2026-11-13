# ALFRED E2E & Integration Test Infrastructure

## 1. Overview & Architecture

ALFRED's End-to-End (E2E) verification infrastructure is built as an industry-grade, opaque-box, requirement-driven test framework. The test harness exercises ALFRED across its CLI entry points, Model Context Protocol (MCP) JSON-RPC stdio daemon, embedded Tokio/Axum HTTP & WebSocket command center server, native Win32 desktop automation surfaces, and local fleet supervisor.

### Core Architecture Components

```
                   ┌─────────────────────────────────────────────────────────┐
                   │                    Cargo Test Runner                    │
                   │       (cargo test --test e2e_* / cargo test)            │
                   └────────────────────────────┬────────────────────────────┘
                                                │
         ┌──────────────────┬───────────────────┼───────────────────┬──────────────────┐
         ▼                  ▼                   ▼                   ▼                  ▼
┌─────────────────┐┌─────────────────┐┌───────────────────┐┌─────────────────┐┌─────────────────┐
│  tests/e2e_gui  ││ tests/e2e_re-   ││   tests/e2e_r1    ││  tests/e2e_r2   ││  tests/e2e_r3   │
│  command_center ││  search_report  ││  project_session  ││  fleet_command  ││  computer_use   │
│ (R2 GUI & R3 CU)││ (R1 Swarm Rpt)  ││ (R1 Multi-Harness)││ (R2 Supervisor) ││ (R3 Win32 APIs) │
└────────┬────────┘└────────┬────────┘└─────────┬─────────┘└────────┬────────┘└────────┬────────┘
         │                  │                   │                   │                  │
         └──────────────────┼───────────────────┼───────────────────┴──────────────────┘
                            ▼                   ▼
              ┌───────────────────────────┐┌───────────────────────────┐
              │    tests/common/mod.rs    ││  docs/SWARM_RESEARCH_     │
              │  - TestSandbox (RAII)     ││  REPORT.md                │
              │  - AlfredCli (Subprocess) ││  (Comprehensive R1 Rpt)   │
              │  - McpClient (JSON-RPC)   │└───────────────────────────┘
              └─────────────┬─────────────┘
                            ▼
              ┌───────────────────────────┐
              │  ALFRED Native Binary     │
              │  (env!("CARGO_BIN_EXE..."))│
              │  - Axum / Tokio REST / WS │
              │  - Native Win32 SendInput │
              │  - Multi-Agent Jobs Fleet │
              └───────────────────────────┘
```

- **`tests/common/mod.rs`**: Shared test utilities providing RAII-based isolated sandboxes (`TestSandbox`), subprocess invocation abstraction (`AlfredCli`), and bidirectional JSON-RPC 2.0 communication over stdio pipes (`McpClient`).
- **`tests/e2e_gui_command_center.rs`**: Independent E2E integration test suite covering Requirement R2 (Universal GUI Agent Harness & Common Command Center) and Requirement R3 (Windows Computer Use Engine) across Tiers 1-4.
- **`tests/e2e_research_report.rs`**: Independent E2E verification test suite covering Requirement R1 (Deep Swarm Research and Comprehensive Findings Report) across Tiers 1-4.
- **`tests/e2e_r1_project_session.rs`**: Requirement R1 test suite for multi-harness parsing (`agy`, `claude`, `opencode`), project directory resolution, `.pbtxt` title parsing, Git worktree `.git` pointers, and workspace management.
- **`tests/e2e_r2_fleet_command.rs`**: Requirement R2 test suite for central fleet supervision, job inspection, process tree termination, and state tracking.
- **`tests/e2e_r3_computer_use.rs`**: Requirement R3 test suite for Windows 11 Computer Use: Per-Monitor V2 DPI scaling, signed wheel scrolling, native input simulation, modern window enumeration (`EnumWindows`), and error reporting.
- **`tests/e2e_r4_tool_suite.rs`**: Requirement R4 test suite for all 42 native tools, shell execution without pipe deadlocks, git timeouts, and autonomy approval checks.

---

## 2. Test Execution & Runner Commands

### Full Test Suite
Run all tests including unit tests and all E2E test suites with sequential execution to prevent Windows desktop collision:
```powershell
cargo test -- --test-threads=1
```

### Requirement-Specific Test Suites
Run individual requirement suites with verbose output:
```powershell
# Requirement R1: Deep Swarm Research & Findings Report (17 tests)
cargo test --test e2e_research_report -- --nocapture

# Requirements R2 & R3: Universal GUI Command Center & Computer Use (31 tests)
cargo test --test e2e_gui_command_center -- --nocapture

# Requirement R1 Baseline: Multi-Harness Project & Session Detection (11 tests)
cargo test --test e2e_r1_project_session -- --test-threads=1

# Requirement R2 Baseline: Central Fleet Command & Supervisor (12 tests)
cargo test --test e2e_r2_fleet_command -- --nocapture

# Requirement R3 Baseline: Windows Computer Use & Windows 11 APIs (11 tests)
cargo test --test e2e_r3_computer_use -- --nocapture

# Requirement R4: Comprehensive Tool Suite & Reliability (15 tests)
cargo test --test e2e_r4_tool_suite -- --nocapture

# Embedded Axum GUI Core REST API Integration (7 tests)
cargo test --test gui_api_test -- --nocapture

# Embedded Axum GUI WebSocket Streaming Integration (5 tests)
cargo test --test gui_ws_test -- --nocapture
```

---

## 3. Four-Tier Test Methodology

Every requirement is systematically verified across four rigorous tiers:

### Tier 1: Feature Coverage (Smoke / Baseline Happy Path)
- Validates the primary functionality of each feature under expected operating conditions (>=5 tests per feature).
- Verifies schema contracts, HTTP status codes, WebSocket frame types, and return payloads.
- Asserts baseline contracts for tool invocation, fleet scanning, window enumeration, and report structure.

### Tier 2: Boundary & Corner Cases
- Stresses limits, extreme inputs, and failure modes (>=5 tests per feature):
  - Missing or corrupt metadata files, empty strings, nonexistent IDs (e.g. nonexistent job ID for stdin/kill).
  - Malformed JSON payloads and rejected dangerous keys (hard refusal of Windows/Super keys).
  - Mouse coordinates beyond physical monitor limits (-5000, 99999) and mouse wheel clamping ([-30, 30]).
  - Signed 32-bit mouse wheel deltas (negative clicks for scroll down without unsigned overflow).
  - Large multiline stdin buffers (>16KB) without buffer truncation or pipe deadlocks.
  - Port collision handling and sequential escalation (4173..4180).
  - Minimum report length (>500 lines, >40KB) and markdown header nesting integrity.

### Tier 3: Cross-Feature Combinations & Integration Workflows
- Exercises multi-module workflows where features interact:
  - Enumerating visible windows -> targeting window bounds -> focusing window -> typing text.
  - Spawning background jobs -> inspecting fleet status -> unblocking interactive stdin -> terminating process trees.
  - Live system telemetry tracking across active job lifecycles.
  - Real-time WebSocket event streaming paired with REST task dispatching.
  - Research report architectural blueprint mapped to target ALFRED implementation modules.

### Tier 4: Real-World Workloads & Stress
- Simulates production load and concurrent operations:
  - Full desktop command center operator workflow (fleet query -> window search -> coordinate focus -> click -> scroll -> type).
  - High-throughput fleet inspection and telemetry bursts (25-30 rapid consecutive queries) without lock contention.
  - Complete interactive stdin agent unblocking lifecycle from dispatch to termination.
  - Synthetic search and decision-matrix extraction over research report artifacts.

---

## 4. Feature Coverage Matrix & Traceability

| Feature ID | Req | Feature Description | Milestone | Primary Test Binary | Test Tier | Status |
|---|---|---|---|---|---|---|
| F-01 | R1 | Swarm Research Findings Report Artifact (`docs/SWARM_RESEARCH_REPORT.md`) | M1 | `e2e_research_report` | T1, T2 | PASS |
| F-02 | R1 | Architectural Takeaways & Synthesis (OSC 7501, PTY, Prompt Caching, UIA) | M1 | `e2e_research_report` | T1, T3, T4 | PASS |
| F-03 | R2 | Embedded Tokio/Axum HTTP & WebSocket Server (`src/gui/server.rs`) | M2 | `e2e_gui_command_center` | T1, T2 | PASS |
| F-04 | R2 | Fleet Session Monitoring REST API (`GET /api/fleet`) | M2 | `e2e_gui_command_center` | T1, T3, T4 | PASS |
| F-05 | R2 | Fleet Task Dispatch API (`POST /api/fleet/dispatch`) | M2 | `e2e_gui_command_center` | T1, T2, T3 | PASS |
| F-06 | R2 | Interactive Stdin Unblocking API (`POST /api/fleet/:id/stdin`) | M2 | `e2e_gui_command_center` | T1, T2, T3, T4 | PASS |
| F-07 | R2 | Process Tree Termination API (`POST /api/fleet/:id/kill`) | M2 | `e2e_gui_command_center` | T1, T2, T3 | PASS |
| F-08 | R2 | Real-Time WebSocket Event Stream (`/ws/fleet` frames) | M2 | `e2e_gui_command_center` | T1, T3 | PASS |
| F-09 | R2 | Live System Telemetry API (`GET /api/telemetry`) | M2 | `e2e_gui_command_center` | T1, T3, T4 | PASS |
| F-10 | R2 | Command Center Dashboard Surface (`src/gui/static/`) | M3 | `e2e_gui_command_center` | T1, T4 | PASS |
| F-11 | R3 | Modern Window Listing via `EnumWindows` & DWM Bounds | M4 | `e2e_gui_command_center` | T1, T3, T4 | PASS |
| F-12 | R3 | Reliable Window Focusing via `AttachThreadInput` | M4 | `e2e_gui_command_center` | T1, T3 | PASS |
| F-13 | R3 | Native Win32 `SendInput` Mouse Navigation & Clicking | M4 | `e2e_gui_command_center` | T1, T2, T4 | PASS |
| F-14 | R3 | Unicode Keyboard Text Injection (`KEYEVENTF_UNICODE`) | M4 | `e2e_gui_command_center` | T1, T2, T4 | PASS |
| F-15 | R3 | Signed 32-bit Wheel Scrolling Delta (negative clicks down) | M4 | `e2e_gui_command_center` | T1, T2 | PASS |
| F-16 | R3 | Dangerous Super/Windows Key Safety Guard Rail | M4 | `e2e_gui_command_center` | T2 | PASS |
| F-17 | R3 | Screen Capture Contract (`take_screenshot`) | M4 | `e2e_gui_command_center` | T1 | PASS |
| F-18 | R1 | Multi-Harness Session Scanner (`agy`, `claude`, `opencode`) | Baseline | `e2e_r1_project_session` | T1, T2, T4 | PASS |
| F-19 | R2 | Central Fleet Command & Jobs Snapshot | Baseline | `e2e_r2_fleet_command` | T1, T3, T4 | PASS |
| F-20 | R3 | High-DPI Per-Monitor V2 Coordinate Geometry | Baseline | `e2e_r3_computer_use` | T1, T3 | PASS |
| F-21 | R4 | Comprehensive 42 Native Tools Inventory & Reliability | Baseline | `e2e_r4_tool_suite` | T1, T2, T3, T4 | PASS |
