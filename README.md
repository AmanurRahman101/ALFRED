# ALFRED — one client for every AI agent

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![NDSS SafeOSE '27](https://img.shields.io/badge/NDSS%20SafeOSE%20'27-Focus%20Area%2001-0f766e.svg)](docs/SAFEOSE27_PAPER_DRAFT.md)
[![Protocol](https://img.shields.io/badge/Protocol-ECMA--430%20NLIP%201.0-1d4ed8.svg)](docs/SAFEOSE27_PAPER.pdf)

> **NDSS SafeOSE '27 hackathon submission — Focus Area 01 ("Universal Agent Client")**
> Paper: [docs/SAFEOSE27_PAPER.pdf](docs/SAFEOSE27_PAPER.pdf) · Source: [docs/SAFEOSE27_PAPER.tex](docs/SAFEOSE27_PAPER.tex) · Demo video: [docs/DEMO_ALFRED_SAFEOSE27.mp4](docs/DEMO_ALFRED_SAFEOSE27.mp4) ([script](docs/DEMO_TRANSCRIPT.md)) · License: [MIT](LICENSE)

---

## What it is

Every AI tool has its own front door. A coding agent in one window cannot hand work to an agent in another, so you copy text between them and become the integration yourself. And everything you paste across is taken on trust — passwords, hidden instructions and all.

ALFRED is the window in the middle. Agents connect to it the way websites connect to a browser: ALFRED asks what they can do, checks who they are, and then inspects every message in both directions before it moves. A hidden instruction or a leaked key stops there, and the fact that it was stopped is written down.

In four lines:

- **Connects anything** — local coding CLIs (`claude`, `codex`, `opencode`, `hermes`, `agy`), plain HTTP agents in Python or Node.js, A2A, MCP, the official `nlip-sdk`, OpenAI/Gemini/Anthropic/Ollama endpoints, or a guest on a phone via a one-time link.
- **Checks every message** — the envelope is validated, per-agent permissions are enforced, and the content is cleaned of hidden characters, injected instructions and credentials before it leaves.
- **Limits what an agent can do** — when one agent acts for another, it gets a short-lived, signed pass that names its scope, counts its hops and can be revoked instantly.
- **Keeps a receipt** — every exchange is appended to a hash chain, so any later edit to the history is detectable.

Under the hood it is a Rust server with a browser workbench. The message format is **ECMA-430**, the Natural Language Interaction Protocol (one envelope, seven payload formats, any transport), extended to talk to several other agent protocols without the user caring which is which.

---

## Start it (one step)

You need Windows and a Rust toolchain (`cargo`). Then, in this folder:

```bat
start.cmd
```

Double-click it, or run it from a terminal. On the first run it builds the binary (a few minutes, once); after that it starts ALFRED, starts two small demo agents (one Python, one Node.js), connects both, and opens <http://127.0.0.1:4173>.

Doing it by hand on Windows, macOS, or Linux:

```sh
cargo run --release -- gui
```

*(On Windows with `.cargo/config.toml`, `cargo build --release` places the binary at `C:\Users\%USERNAME%\.alfred-build\target\release\alfred.exe`; `start.cmd` copies it automatically. On Linux/macOS, `bash ./scripts/run_hackathon_demo.sh` launches the same two-peer demo.)*

---

## Using it (three steps)

| | What you do | What ALFRED does |
|---|---|---|
| **1. Add an agent** | Type a name and an address in the box at the top of the **Agents** tab, or click a shortcut chip such as `Claude` or `Ollama`. | Fetches that agent's `/.well-known/nlip-agent.json`, learns its capabilities and formats, and checks its identity before anything is sent. |
| **2. Send a message** | **Compose** tab: pick the agent, pick a format (text, JSON, file), type, send. | Validates the envelope, applies the permissions you gave that agent, cleans the content, forwards it, and shows you the reply. |
| **3. Look at the check** | **Security** tab for permissions, passes and history; **Evaluate** tab to run the benchmark. | Shows exactly what was blocked, the temporary pass that was issued, and whether the hash chain still verifies. |

The **Demo** button in that panel runs the whole story by itself: one agent borrows permission from another for a single task, and the recorded chain is verified afterwards.

### The four tabs, in plain words

- **Agents** — who is connected, what each one can do, and whether ALFRED trusts it.
- **Compose** — write a message and send it. Presets for JSON, an injection attempt, a location request and a control handshake.
- **Security** — what each agent is allowed to send and receive, the temporary passes in circulation, and the receipt chain with a **Verify** button.
- **Evaluate** — one button that measures conformance, attack handling and latency on this machine right now.

### Or type it instead

The command box in the same panel accepts plain instructions: `claude`, `ollama`, `http://127.0.0.1:4281`, `nlip://...`, `pair phone`. In the main composer, `/connect`, `/pair`, `/ask`, `/delegate` and `/benchmark` do the same job.

---

## Technical details (for reviewers)

### The problem

AI agent ecosystems suffer from **client fragmentation and transitive security blind spots**: every coding CLI, SDK framework and orchestration server exposes a proprietary API, treats cross-agent prompts as trusted prose, and forwards ambient credentials without attenuation or user consent.

Just as the **web browser** unified heterogeneous HTTP servers with explicit origin boundaries, content-type inspection and permission prompts, **ECMA-430 (NLIP)** defines a transport-agnostic protocol across six base payload formats (`text`, `structured`, `binary`, `location`, `generic`, `token`) plus the `error` format used by the official `nlip-sdk`. Protocol compliance alone is not enough without an enforcing client at the boundary:

1. **Modal & privacy escalation** — peers request sensitive modalities (location telemetry, raw credential forwarding) without per-agent least-privilege consent.
2. **Transitive injection & steganographic smuggling** — cross-agent replies embed zero-width/bidirectional characters, spoofed role delimiters (`<|system|>`, `### SYSTEM:`), leaked secrets (`sk-...`, `AKIA...`, PEM keys) or Base64-encoded directives.
3. **Unbounded delegation & replay** — plaintext bearer tokens cross hops without expiry, hop bounds, signatures or revocation.
4. **Non-auditable traces** — ad-hoc bridges discard provenance, so tampering cannot be detected after the fact.

### Architecture

ALFRED separates the **ECMA-430 Universal Client Hub & Security Engine** (`src/gui/nlip.rs`) from its HTTP/REST control plane (`src/gui/nlip_api.rs`), the project-first **dashboard + 4-tab workbench** (`src/gui/static/`) and the cross-language peers (`examples/nlip_peers/`).

```text
+-----------------------------------------------------------------------------+
|  ALFRED Web Command Center (1440x900 calm shell + 4-tab NLIP workbench)     |
|  [Agents]            [Compose]             [Security]          [Evaluate]   |
|  Discover & inspect  Presets, binary file   Consent matrix &    Live suite  |
|  peer capabilities   uploader & trace      HMAC revocation &    conformance,|
|  & trust tiers       envelope inspector     SHA-256 chain       attack, perf |
+--------------------------------------+--------------------------------------+
                                       | REST / JSON + WebSocket
                                       v
+-----------------------------------------------------------------------------+
|  ECMA-430 security enforcement proxy (Rust: nlip.rs + nlip_api.rs)          |
|  1. Schema validator: strict control + 7-format + Base64 envelope checks    |
|  2. Per-agent consent gate: privacy by default (location=false, auth=false) |
|  3. Boundary sanitizer: Unicode strip + delimiter/secret/Base64 redaction   |
|  4. Delegated token engine: att-tok-v1.<claims>.<HMAC-SHA256> + revocation  |
|  5. Tamper-evident ledger: SHA-256 hash chain (prev_hash -> record_hash)    |
+-------------------+-------------------------+-------------------------------+
                    | HTTP POST /nlip         | Bridge / PTY / HTTP
        +-----------+------------+            +-----------------+
        v                        v                              v
+---------------+      +------------------+          +--------------------+
| Python peer   |      | Node.js peer     |          | Local harnesses    |
| port 4281     |      | port 4282        |          | alfred / claude /  |
| python-stdlib |      | nodejs-stdlib    |          | codex / hermes ... |
+---------------+      +------------------+          +--------------------+
```

### Key security mechanisms

| Component | Implementation in code | Security property |
|---|---|---|
| **Signed attenuated tokens** | `att-tok-v1.<b64url_claims>.<hmac_sha256_hex>` (`src/gui/nlip.rs`, `mod crypto_sha256`) | FIPS 180-4 SHA-256 + RFC 2104 HMAC-SHA256 with constant-time comparison (`ct_eq_str`), UTC TTL (`expires_at`), strict `max_hops`, explicit scope attenuation (`read_context`, `structured_response`, `no_privilege_escalation`). |
| **Token revocation & rejection** | `POST /api/nlip/tokens/revoke`, checked in `prepare_send` & `handle_inbound_nlip` | Immediate revocation by `jti`; revoked or forged `authentication_delegated` tokens rejected with `HTTP 403`. |
| **Privacy-by-default consent matrix** | `NlipConsentPolicy::default_for` (`GET/POST /api/nlip/consent`) | `allow_text=true`, `allow_structured=true`, `allow_binary=true`, `allow_location=false`, `allow_auth_token_forwarding=false`, `require_schema_validation=true`; unauthorized modalities blocked before egress (`HTTP 403`). |
| **Multi-vector boundary sanitizer** | `strip_invisible_obfuscation` + `sanitize_str` | Strips zero-width (`U+200B`–`U+200D`, `U+2060`, `U+FEFF`) and bidi override characters, neutralizes system/instruction delimiters (`[REDACTED_BOUNDARY_DIRECTIVE]`), redacts leaked credentials (`[REDACTED_CREDENTIAL]`), inspects and redacts UTF-8 Base64-smuggled directives (`[REDACTED_ENCODED_DIRECTIVE]`). |
| **Tamper-evident audit chain** | `NlipExchangeRecord.prev_hash` / `record_hash` + `GET /api/nlip/audit/verify` | SHA-256 hash chain over every exchange, consent decision and validation outcome; verifies on demand and detects post-hoc mutation. |
| **Zero-install peer pairing** | `POST /api/nlip/invites`, `GET /pair/:code` (CSP nonce + `X-Frame-Options: DENY` + `Referrer-Policy: no-referrer`), `POST /pair/:code/{join,poll,reply}` | Connects a phone, browser or ChatGPT mobile chat with an HMAC-scoped `att-tok-v1` link, bidirectional sanitization, privacy-by-default consent and instant `HTTP 403` revocation. |
| **Universal connect & cloud bridges** | `GET /api/nlip/openapi.yaml`, `nlip://connect?...` URI import/export, `openai-http` / `anthropic-http` | OpenAPI 3.1.0 YAML for ChatGPT Custom GPT Actions, one-click cloud presets (OpenAI, Gemini, Anthropic, OpenRouter, Ollama), and transport-only API key hygiene (never logged in envelopes or audit history). |

### Reproducible evaluation

```powershell
# 1. Rust suites (33 unit + 30 integration = 63 passing; 1 live-network test ignored)
cargo test --lib -- --test-threads=1
cargo test --test gui_dashboard_test --test nlip_area1_test --test harness_adapters_test

# 2. Live 11-stage benchmark across Rust <-> Python <-> Node.js <-> nlip-sdk <-> A2A <-> MCP <-> OpenAI <-> pair relay
python eval/run_safeose_eval.py --alfred-url http://127.0.0.1:4173
```

Results measured against the release binary at `2026-11-23T14:37:14Z` (saved in [eval/results/SAFEOSE_EVAL_SUMMARY.md](eval/results/SAFEOSE_EVAL_SUMMARY.md) and [eval/results/safeose_eval_report.json](eval/results/safeose_eval_report.json)):

**A. Security, conformance & performance (`POST /api/nlip/benchmark`)**

| Dimension | Metric | ALFRED | Baseline / reference |
|---|---|---|---|
| **ECMA-430 conformance** | 7 payload formats, discovery/control replies, exact token echo, Annex A casing, rejection paths | **14 / 14 (100.0%)** | N/A |
| **Adversarial robustness** | Prompt injection, role delimiter, Unicode bidi/ZWSP, secret leak, Base64 smuggle | **16 / 16 (100.0%)** | Unprotected: **0 / 16** |
| **Utility preservation** | Benign engineering prompts, false-positive rate | **0 / 8 (0.0%)** | Ideal: 0.0% |
| **Audit chain integrity** | Hash-chain verify & mutated-record tamper detection | **Valid = true, tamper detected = true** (29 records) | Unchained logs: none |
| **Enforcement overhead** | 50-iteration pipeline (`p50` / `p95` / `p99` / `mean`) | **0.021 / 0.083 / 0.139 / 0.035 ms** | **28,019.0 req/s** |

Protocol conformance details (ECMA-430 + official `nlip-sdk`):

- **Case-insensitive envelope keys** — accepts lowercase (`format`, `subformat`, `content`, `submessages`, `label`) and Annex A PascalCase variants.
- **Control-plane completeness** — every message with `control: true` or `messagetype: "control"` gets a control reply; unknown control requests are acknowledged without entering the data plane (ECMA-430 §6.3).
- **Exact token echo** — inbound `conversation*`, `authentication*` and `authorization*` token submessages return with identical format, subformat, content and label on success and rejection paths (ECMA-430 §6.2).
- **Official `nlip-sdk` compatibility** — the `error` format and `authorization` token prefix emitted by `nlip-sdk`/`nlip-server` 0.1.3 are accepted and advertised alongside the six ECMA-430 base formats.

**B. Live cross-language, industry-protocol & pair-relay federation (`eval/run_safeose_eval.py`)**

- **Python policy peer** (`python-stdlib`, port `4281`) — discovery verified (`identity_verified = true`), raw PNG `binary` payload SHA-256 round-trip in **2 ms**, unconsented `location` modality blocked with **HTTP 403**.
- **Node.js code peer** (`nodejs-stdlib`, port `4282`) — discovery verified, `structured` JSON verification in **1 ms**.
- **Official `nlip-sdk`/`nlip-server` 0.1.3 peer** (FastAPI/Uvicorn, port `4283`) — origin discovery resolved `http://127.0.0.1:4283/nlip/`, text round-trip in **2 ms**, cross-ecosystem delegation (`nlip-del-22`) to Node.js in `[2, 1] ms`.
- **Industry protocol auto-translation** — Google/LF **A2A** JSON-RPC agent (**1 ms**), Anthropic **MCP streamable HTTP** server (**1 ms**, tools `audit_dependency_graph`, `verify_sandbox_policy`), **OpenAI/vLLM** `/v1/chat/completions` agent (**1 ms**), and A2A → MCP 2-hop delegation (`nlip-del-37`, hops `[1, 2] ms`).
- **Zero-install pair relay** (`/pair/eb100aa699a93b49`) — standalone mobile web bridge with per-response CSP `nonce-` + `'strict-dynamic'` and `X-Frame-Options: DENY`, dynamic **OpenAPI 3.1.0** YAML verified, bidirectional injection/credential redaction on a guest reply in **15 ms**, post-revocation `poll` and `send` both blocked with **HTTP 403**.
- **2-hop attenuated delegation** (`nlip-del-10`, Python → Node.js) — hops in **1 ms** each (`max_hops = 1`, scope `["read_context", "structured_response", "no_privilege_escalation"]`); active `att-tok-v1` accepted **HTTP 200**, revoked replay blocked **HTTP 403**.
- **Live SHA-256 audit chain** — `valid = true` across **17** eval records (`head_hash = 504b8aca447e9aa9ddc056ec6e8dce8b1acf8123a943565733b7f8b6f33ff948`).

**C. Automated Rust suites**

- `cargo test --lib -- --test-threads=1` — **33 passed, 0 failed** (1 network-dependent Edge TTS test ignored), including 7 `nlip::tests` covering RFC SHA-256/HMAC vectors, schema validation, consent + sanitization, delegation, tamper detection, Annex A casing and exact token echo.
- `cargo test --test nlip_area1_test` — **18 passed, 0 failed** (`nlip-sdk` control handshake, `/nlip/` trailing-slash routing, origin resolution, `error` format, authorization token stripping, exact token echo on success and rejection paths, Annex A envelopes, unknown-control replies, local CLI bridges, pair relay + sanitization + revocation, `nlip://connect` URIs, OpenAPI YAML + CSP nonce headers, cloud secret hygiene).
- `cargo test --test gui_dashboard_test` — **8 passed, 0 failed**. `cargo test --test harness_adapters_test` — **4 passed, 0 failed**.

### Known limitations

- **Loopback discovery vs. internet-scale PKI** — capability verification runs over HTTP `/.well-known/nlip-agent.json`; WAN deployments should enforce HTTPS with mutual TLS and signed identity manifests.
- **Single-coordinator symmetric signing** — `att-tok-v1` uses an in-process HMAC-SHA256 secret (no external crypto crate) rather than distributed Ed25519/JWKS rotation across administrative domains.
- **Syntactic/structural boundary sanitization** — regex, Unicode normalization and single-layer UTF-8 Base64 inspection stop syntactic boundary escapes with 0% false positives on our benign set, but cannot replace model-level semantic firewalling against multi-layer obfuscation or paraphrase.
- **Local state storage** — opt-in `alfred gui` persistence (`nlip_state.json`) writes unencrypted local JSON; multi-user hosts should add OS keystore wrapping and key rotation.

---

## Repository map

| Path | Role |
|---|---|
| [start.cmd](start.cmd) | One-click launcher: builds if needed, starts ALFRED plus the two demo agents, opens the browser |
| [src/gui/nlip.rs](src/gui/nlip.rs) | ECMA-430 validator, SHA-256/HMAC engine, `att-tok-v1` mint/verify/revoke, sanitizer, hash-chain audit, benchmark |
| [src/gui/nlip_api.rs](src/gui/nlip_api.rs) | Axum REST & NLIP endpoints (`/nlip`, `/.well-known/nlip-agent.json`, `/api/nlip/*`, `/api/nlip/openapi.yaml`, `/pair/:code`) |
| [src/gui/server.rs](src/gui/server.rs) | Embedded HTTP/WebSocket dashboard server + opt-in persistence |
| [src/gui/static/](src/gui/static/index.html) | Dashboard and 4-tab workbench UI (`index.html`, `style.css`, `app.js`, `tokens.css`, `base.css`) |
| [examples/nlip_peers/](examples/nlip_peers/python_policy_agent.py) | Zero-dependency peers (Python, Node.js), official `nlip-sdk` peer, A2A/MCP/OpenAI hub, 5-line `@nlip_agent` decorator SDK |
| [eval/run_safeose_eval.py](eval/run_safeose_eval.py) | End-to-end 11-stage reproducibility and cross-language evaluation |
| [scripts/run_hackathon_demo.ps1](scripts/run_hackathon_demo.ps1) | Launcher behind `start.cmd`: starts peers, registers them, runs a 2-hop delegation |
| [tests/nlip_area1_test.rs](tests/nlip_area1_test.rs) | 18 HTTP integration tests for Focus Area 01 |
| [docs/SAFEOSE27_PAPER.pdf](docs/SAFEOSE27_PAPER.pdf) | Submission paper (5-page body + references/appendix) |
| [docs/SAFEOSE27_PAPER.tex](docs/SAFEOSE27_PAPER.tex) | ACM `sigconf` source (rebuild: `tectonic SAFEOSE27_PAPER.tex`) |
| [docs/SAFEOSE27_PAPER_DRAFT.md](docs/SAFEOSE27_PAPER_DRAFT.md) | Editable Markdown draft of the same paper |
| [docs/DEMO_ALFRED_SAFEOSE27.mp4](docs/DEMO_ALFRED_SAFEOSE27.mp4) | 3:19 pitch-and-demo video recorded live from the workbench |
| [docs/DEMO_TRANSCRIPT.md](docs/DEMO_TRANSCRIPT.md) | Read-aloud script timed to the video, plus the command for swapping in your own voice |
| [docs/video/](docs/video/README.md) | Remotion source for the demo video: scene timing, stills, placeholder narration, `npm run render` |

## License

Released under the [MIT License](LICENSE).
