# ALFRED Universal Agent Client — NDSS SafeOSE '27 (Focus Area 01)

ALFRED implements an open-source, ECMA-430 **NLIP (Natural Language Interaction Protocol)** Universal Agent Client, Reference NLIP Server Endpoint, Zero-Install Cryptographic Peer Pairing Relay, and Multi-Protocol Federation Gateway tailored to **NDSS SafeOSE '27 Focus Area 01 ("Universal agent client")**.

---

## How ALFRED Satisfies Focus Area 01 Requirements

1. **ECMA-430 Standard Protocol & Multi-Protocol Interoperability ([src/gui/nlip.rs](file:///c:/Users/rahma/OneDrive/Documents/Projects/ALFRED/src/gui/nlip.rs))**
   - Full ECMA-430 JSON message envelope (`control`, `messagetype`, `format`, `subformat`, `content`, `submessages`) across all six canonical formats (`text`, `structured`, `binary` with base64 validation, `location`, `generic`, `token`) plus `error`.
   - Acts simultaneously as a **Universal HTTP/HTTPS Client** (`POST /api/nlip/agents`, `POST /api/nlip/send`, `POST /api/nlip/delegate`) and a **Compliant ECMA-430 Server** (`POST /nlip`, `POST /nlip/`, `GET /nlip/capabilities`, `GET /.well-known/nlip-agent.json`).
   - Auto-discovers and translates across native ECMA-430 peers, official `nlip-sdk/nlip-server` v0.1.3 (FastAPI), Google/LF **A2A** (`/.well-known/agent.json`), Anthropic **MCP Streamable HTTP** (`tools/list`, `tools/call`), **OpenAI / Gemini / OpenRouter / Ollama / vLLM** (`/v1/chat/completions`), **Anthropic** (`/v1/messages`), shareable `nlip://connect?...` URIs, and local coding CLI bridges (`claude`, `codex`, `agy`, `opencode`, `hermes`, `cursor`, `alfred`).

2. **Calm Shared Workspace & Command-First Agent UX ([src/gui/static/](file:///c:/Users/rahma/OneDrive/Documents/Projects/ALFRED/src/gui/static/index.html))**
   - No separate protocol-jargon silo: the main workspace composer lets operators switch target agent via a native `popover` target selector (`#pillHarness` → `#workspaceAgentPopover`), address peers inline (`@agent <msg>`), or connect/pair/benchmark in one line (`/connect <url|claude|ollama|openai KEY>`, `/pair <name>`, `/delegate <task>`, `/benchmark`).
   - On-demand **Agents** workbench drawer exposes per-agent consent toggles, HMAC-SHA256 delegation token revocation, SHA-256 hash-chain verification, multimodal envelope composer with binary file upload, and live SafeOSE benchmarking.

3. **Zero-Install Cryptographic Peer Pairing & ChatGPT OpenAPI 3.1 Actions ([src/gui/nlip_api.rs](file:///c:/Users/rahma/OneDrive/Documents/Projects/ALFRED/src/gui/nlip_api.rs))**
   - `POST /api/nlip/invites` mints an HMAC-SHA256-scoped (`att-tok-v1`) pairing link serving a standalone, strict-CSP-nonce mobile web bridge at `GET /pair/:code` (`X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, zero inline JS) with bidirectional boundary sanitization and instant `HTTP 403` revocation.
   - `GET /api/nlip/openapi.yaml` dynamically generates an OpenAPI 3.1.0 schema ready for ChatGPT Custom GPT Actions.

4. **Five-Stage Security Boundary Enforcement ([src/gui/nlip.rs](file:///c:/Users/rahma/OneDrive/Documents/Projects/ALFRED/src/gui/nlip.rs))**
   - Privacy-by-default blocks unconsented `location` sharing (`HTTP 403`) and strips upstream `authentication`/`authorization` submessages unless explicitly consented; configured endpoint API keys stay strictly in HTTP transport headers and never appear in envelopes or audit records.
   - Recursive multi-vector sanitizer strips zero-width/bidirectional Unicode, neutralizes role/instruction boundary overrides, redacts leaked secrets, and inspects single-layer UTF-8 Base64-smuggled directives.
   - Pure-Rust FIPS 180-4 SHA-256 and RFC 2104 HMAC-SHA256 powers revocable `att-tok-v1` delegation tokens and a tamper-evident hash-chained exchange ledger (`GET /api/nlip/audit/verify`).

---

## Reproducible Verification & Paper Artifacts

- **Submission Paper**: [docs/SAFEOSE27_PAPER.pdf](file:///c:/Users/rahma/OneDrive/Documents/Projects/ALFRED/docs/SAFEOSE27_PAPER.pdf) ([LaTeX source](file:///c:/Users/rahma/OneDrive/Documents/Projects/ALFRED/docs/SAFEOSE27_PAPER.tex) · [Markdown draft](file:///c:/Users/rahma/OneDrive/Documents/Projects/ALFRED/docs/SAFEOSE27_PAPER_DRAFT.md))
- **Demo Video**: [docs/DEMO_ALFRED_SAFEOSE27.mp4](file:///c:/Users/rahma/OneDrive/Documents/Projects/ALFRED/docs/DEMO_ALFRED_SAFEOSE27.mp4) ([transcript](file:///c:/Users/rahma/OneDrive/Documents/Projects/ALFRED/docs/DEMO_TRANSCRIPT.md))
- **Automated Rust Tests (63 passing)**:
  ```sh
  cargo test --lib -- --test-threads=1
  cargo test --test gui_dashboard_test --test nlip_area1_test --test harness_adapters_test
  ```
- **One-Click Launch**:
  - Windows: `start.cmd` (or `.\scripts\run_hackathon_demo.ps1`)
  - Linux / macOS: `bash ./scripts/run_hackathon_demo.sh` (or `cargo run --release -- gui`)
- **11-Stage Live Multi-Runtime Evaluation**:
  ```sh
  python eval/run_safeose_eval.py --alfred-url http://127.0.0.1:4173
  ```
