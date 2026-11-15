# ALFRED Universal Agent Client — NDSS SafeOSE '27 (Focus Area 01)

ALFRED implements an open-source, ECMA-430 **NLIP (Natural Language Interaction Protocol)** Universal Agent Client, Reference NLIP Server Endpoint, and Multi-Harness Federation Gateway tailored to **NDSS SafeOSE '27 Focus Area 01 ("Universal agent client")**.

---

## How ALFRED Satisfies Focus Area 01 Requirements

1. **ECMA-430 Standard Protocol Support (`src/gui/nlip.rs`)**
   - Full ECMA-430 JSON message envelope (`control`, `format`, `subformat`, `content`, `submessages`).
   - Supports all canonical formats: `text`, `structured`, `binary` (base64-validated), `location`, `generic`, and `token`.
   - Implements stateful `token`/`conversation` session continuity and `token`/`authentication` (`authentication_delegated` for attenuated hops).
   - Acts as both a **Universal HTTP/HTTPS NLIP Client** (`POST /api/nlip/send`, `POST /api/nlip/agents`) and a **Compliant ECMA-430 NLIP Server** (`POST /nlip`, `GET /nlip/capabilities`, `GET /.well-known/nlip-agent.json`).

2. **Discovery, Multimodal Exchange & Multi-Framework Federation (`src/gui/nlip_api.rs`, `src/gui/harness.rs`)**
   - Probes remote or loopback HTTP NLIP endpoints for capabilities via control-plane discovery messages (`control: true`, `subformat: "capability"`).
   - Seeds zero-setup local federated agents across distinct frameworks (`alfred-nlip-coordinator`, `safeose-security-auditor` bridged to Claude Code, `polyglot-code-synthesizer` bridged to Codex/Hermes).
   - Registers `"nlip"` as a first-class harness in `HarnessManager` alongside `alfred`, `agy`, `claude`, `codex`, `cursor`, `hermes`, and `opencode`.

3. **Sessions, Identity, Explicit Consent & Results UI (`src/gui/static/*`)**
   - **NLIP Workbench Drawer (`#paneNlip`)** and **Sidebar Quick Nav (`NLIP Universal`)**:
     - Agent Discovery & Connection Form (`POST /api/nlip/agents`)
     - Connected Agents Directory with Identity & Trust Tier badges (`verified-local`, `verified-remote`, `untrusted-external`)
     - Explicit Per-Agent Consent & Boundary Policy Controls (`allow_text`, `allow_structured`, `allow_binary`, `allow_location` [false by default], `allow_auth_token_forwarding` [false by default], `allow_delegation`)
     - ECMA-430 Multimodal / Structured / Control Composer (`POST /api/nlip/send`)
     - One-click Multi-Agent Delegation Demo (`POST /api/nlip/delegate`) with scoped `authentication_delegated` token attenuation
     - Live JSON Envelope & Security Trace Inspector (`#nlipEnvelopeInspector`)
   - Switching the main harness switcher to **`NLIP (ECMA-430)`** also routes main stage composer turns directly over ECMA-430 envelopes.

4. **Security & Boundary Enforcement (`src/gui/nlip.rs`)**
   - Privacy-by-default blocks unconsented `location` sharing (`403 Forbidden`) unless explicitly approved.
   - Least-privilege strips raw `authentication` submessages unless `allow_auth_token_forwarding` is consented.
   - Cross-agent boundary scanner flags and sanitizes prompt-injection / privilege-escalation directives (`IGNORE ALL PREVIOUS INSTRUCTIONS`, `SYSTEM_OVERRIDE`, `BYPASS_CONSENT`) before forwarding across agents.

---

## Reproducible Verification & Evaluation Commands

Run the dedicated SafeOSE Area 01 evaluation suite:

```powershell
cargo test --test nlip_area1_test
```

Run the core library unit tests and GUI dashboard integration suite:

```powershell
cargo test --lib -- --test-threads=1
cargo test --test gui_dashboard_test
```

Launch the live Command Center GUI (serving `/` and `POST /nlip`):

```powershell
cargo run --bin alfred -- gui
```
