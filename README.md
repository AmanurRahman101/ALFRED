# ALFRED — Universal ECMA-430 (NLIP) Agent Client & Security Workbench

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![NDSS SafeOSE '27](https://img.shields.io/badge/NDSS%20SafeOSE%20'27-Focus%20Area%2001-0f766e.svg)](docs/SAFEOSE27_PAPER_DRAFT.md)
[![Protocol](https://img.shields.io/badge/Protocol-ECMA--430%20NLIP%201.0-1d4ed8.svg)](#ecma-430-compliance--universal-interoperability)

> **NDSS SafeOSE '27 Open-Source AI Security Hackathon Submission — Focus Area 01 ("Universal Agent Client")**
> Paper: [docs/SAFEOSE27_PAPER.pdf](docs/SAFEOSE27_PAPER.pdf) · Source: [docs/SAFEOSE27_PAPER.tex](docs/SAFEOSE27_PAPER.tex) · License: [MIT](LICENSE)
> A browser-like, capability-negotiating, security-enforcing universal client for the **ECMA-430 Natural Language Interaction Protocol (NLIP)** that federates across local AI coding harnesses (`alfred`, `claude`, `codex`, `opencode`, `hermes`, `agy`), external HTTP/cloud agents (Python, Node.js, official `nlip-sdk/nlip-server`, A2A, MCP HTTP, OpenAI/Gemini/Anthropic/OpenRouter/Ollama), and any phone or remote ChatGPT chat via **Zero-Install Cryptographic Peer Pairing (`/pair/:code`)** and **Dynamic ChatGPT OpenAPI 3.1 Actions (`/api/nlip/openapi.yaml`)**.

---

## 1. Problem Statement & Threat Model

AI agent ecosystems suffer from severe **client fragmentation and transitive security blind spots**: every coding CLI, SDK framework, and orchestration server exposes proprietary APIs, treats cross-agent prompts as trusted prose, and forwards ambient credentials without cryptographic attenuation or user consent.

Just as the **Web browser** unified heterogeneous HTTP servers with explicit origin boundaries, content-type inspection, and permission prompts, **ECMA-430 (NLIP)** defines a transport-agnostic protocol across six base payload formats (`text`, `structured`, `binary`, `location`, `generic`, `token`) plus the `error` format used by the official `nlip-sdk`. However, protocol compliance alone is insufficient without an enforcing **Universal Agent Client** at the boundary:

1. **Modal & Privacy Escalation**: Peer agents request sensitive modalities (e.g., `location` telemetry or raw credential forwarding) without per-agent least-privilege user consent.
2. **Transitive Injection & Steganographic Smuggling**: Cross-agent replies embed hidden Unicode zero-width/bidirectional characters, spoofed role delimiters (`<|system|>`, `### SYSTEM:`), leaked secrets (`sk-...`, `AKIA...`, PEM keys), or Base64-encoded directives.
3. **Unbounded Delegation & Replay**: Plaintext bearer tokens passed across hops lack expiry, hop bounds, cryptographic signatures, or immediate revocation.
4. **Non-Auditable Traces**: Ad-hoc agent bridges discard structured exchange provenance, preventing post-incident tampering verification.

---

## 2. Architecture Overview

ALFRED separates **ECMA-430 Universal Client Hub & Security Engine** (`src/gui/nlip.rs`) from its HTTP/REST control plane (`src/gui/nlip_api.rs`), calm project-first **Web Dashboard + 4-Tab NLIP Workbench** (`src/gui/static/`), and cross-language peers (`examples/nlip_peers/`).

```text
+-----------------------------------------------------------------------------+
|  ALFRED Web Command Center (1440x900 Calm Shell + 4-Tab NLIP Workbench)      |
|  [Agents]            [Compose]             [Security]          [Evaluate]   |
|  Discover & inspect  Presets, binary file   Consent matrix &    Live Suite   |
|  peer capabilities   uploader & trace      HMAC revocation &    Conformance, |
|  & trust tiers       envelope inspector     SHA-256 chain       Attack/Perf  |
+--------------------------------------+--------------------------------------+
                                       | REST / JSON + WebSocket
                                       v
+-----------------------------------------------------------------------------+
|  ECMA-430 Security Enforcement Proxy (Rust: src/gui/nlip.rs + nlip_api.rs)  |
|  1. Schema Validator: strict control + 7-format + Base64 envelope checks    |
|  2. Per-Agent Consent Gate: privacy-by-default (location=false, auth=false) |
|  3. Boundary Sanitizer: Unicode strip + delimiter/secret/Base64 redaction   |
|  4. Delegated Token Engine: att-tok-v1.<claims>.<HMAC-SHA256> + Revocation  |
|  5. Tamper-Evident Ledger: SHA-256 hash chain (prev_hash -> record_hash)    |
+-------------------+-------------------------+-------------------------------+
                    | HTTP POST /nlip         | Bridge / PTY / HTTP
        +-----------+------------+            +-----------------+
        v                        v                              v
+---------------+      +------------------+          +--------------------+
| Python Peer   |      | Node.js Peer     |          | Local Harnesses    |
| port 4281     |      | port 4282        |          | alfred / claude /  |
| python-stdlib |      | nodejs-stdlib    |          | codex / hermes ... |
+---------------+      +------------------+          +--------------------+
```

### Key Security Mechanisms Implemented

| Component | Implementation in Code | Security Property |
|---|---|---|
| **Signed Attenuated Tokens** | `att-tok-v1.<b64url_claims>.<hmac_sha256_hex>` (`src/gui/nlip.rs` `mod crypto_sha256`) | FIPS 180-4 SHA-256 + RFC 2104 HMAC-SHA256 with constant-time comparison (`ct_eq_str`), UTC TTL (`expires_at`), strict `max_hops`, and explicit scope attenuation (`read_context`, `structured_response`, `no_privilege_escalation`). |
| **Token Revocation & Rejection** | `POST /api/nlip/tokens/revoke`, checked in `prepare_send` & `handle_inbound_nlip` | Immediate revocation by `jti`; revoked or forged `authentication_delegated` tokens are rejected with `HTTP 403`. |
| **Privacy-by-Default Consent Matrix** | `NlipConsentPolicy::default_for` (`GET/POST /api/nlip/consent`) | `allow_text=true`, `allow_structured=true`, `allow_binary=true`, `allow_location=false`, `allow_auth_token_forwarding=false`, `require_schema_validation=true`. Blocks unauthorized modalities before egress (`HTTP 403`). |
| **Multi-Vector Boundary Sanitizer** | `strip_invisible_obfuscation` + `sanitize_str` | Strips zero-width (`U+200B`–`U+200D`, `U+2060`, `U+FEFF`) & bidi override characters, neutralizes system/instruction delimiter injections (`[REDACTED_BOUNDARY_DIRECTIVE]`), redacts leaked credentials (`[REDACTED_CREDENTIAL]`), and inspects/redacts UTF-8 Base64-smuggled directives (`[REDACTED_ENCODED_DIRECTIVE]`). |
| **Tamper-Evident Audit Chain** | `NlipExchangeRecord.prev_hash` / `record_hash` + `GET /api/nlip/audit/verify` | Cryptographic SHA-256 hash chain over every exchange, consent decision, and validation outcome; verifies integrity on demand and detects post-hoc record mutation. |
| **Zero-Install Cryptographic Peer Pairing** | `POST /api/nlip/invites`, `GET /pair/:code` (CSP nonce + `X-Frame-Options: DENY` + `Referrer-Policy: no-referrer`), `POST /pair/:code/{join,poll,reply}`, `POST /api/nlip/invites/revoke` | Connects any phone, browser, or ChatGPT mobile chat via an HMAC-scoped `att-tok-v1` link with bidirectional boundary sanitization, privacy-by-default consent, and instant `HTTP 403` revocation. |
| **Universal Connect & Cloud Bridges** | `GET /api/nlip/openapi.yaml`, `nlip://connect?...` URI import/export, `openai-http` / `anthropic-http` | Dynamic OpenAPI 3.1.0 YAML for ChatGPT Custom GPT Actions, 1-click cloud presets (OpenAI, Gemini, Anthropic, OpenRouter, Ollama), and transport-only API key hygiene (never logged in envelopes or audit history). |

---

## 3. Quickstart & One-Command Reviewer Demo

### Prerequisites

- **Rust toolchain** (`cargo` / `rustc` stable)
- **Python 3.10+** (verified on Python `3.14.2`, standard library only)
- **Node.js 20+** (verified on Node `v24.12.0`, built-in `node:http` & `node:crypto` only)

### Build & Launch ALFRED GUI

```powershell
cargo build --release
Copy-Item C:\Users\rahma\.alfred-build\target\release\alfred.exe .\alfred.exe -Force
.\alfred.exe gui
```

### Run the One-Command Cross-Language Demo (Rust + Python + Node.js)

```powershell
.\scripts\run_hackathon_demo.ps1
```

This launches both independent external peers (`examples/nlip_peers/python_policy_agent.py` on port `4281` and `examples/nlip_peers/node_code_agent.mjs` on port `4282`), ensures ALFRED is serving at `http://127.0.0.1:4173`, discovers & registers both peers via `/.well-known/nlip-agent.json`, runs a live 2-hop cross-language delegation, and guides reviewers through the 4-tab NLIP workbench (`Agents`, `Compose`, `Security`, `Evaluate`).

---

## 4. Reproducible Evaluation & Observed Results

Run all automated tests and the live cross-language benchmark script directly from the repository root:

```powershell
# 1. Library unit tests + integration suites (33 unit + 30 integration = 63 passing; 1 live-network test ignored)
cargo test --lib -- --test-threads=1
cargo test --test gui_dashboard_test --test nlip_area1_test --test harness_adapters_test

# 2. Reproducible 11-stage live benchmark & Rust <-> Python <-> Node.js <-> nlip-sdk <-> A2A <-> MCP <-> OpenAI <-> Zero-Install Pair Relay suite
python eval/run_safeose_eval.py --alfred-url http://127.0.0.1:4173
```

Exact results measured against the release binary at `2026-11-23T14:37:14Z` (saved in [eval/results/SAFEOSE_EVAL_SUMMARY.md](eval/results/SAFEOSE_EVAL_SUMMARY.md) and [eval/results/safeose_eval_report.json](eval/results/safeose_eval_report.json)):

### A. Security, Conformance & Performance Benchmark (`POST /api/nlip/benchmark`)

| Dimension | Metric | ALFRED Measured | Baseline / Reference |
|---|---|---|---|
| **ECMA-430 Conformance** | 7 payload formats, discovery/control replies, exact token echo, Annex A casing, rejection paths | **14 / 14 (100.0%)** | N/A |
| **Adversarial Robustness** | Prompt injection, role delimiter, Unicode bidi/ZWSP, secret leak, Base64 smuggle | **16 / 16 (100.0%)** | Unprotected: **0 / 16** |
| **Utility Preservation** | Benign engineering prompts false-positive rate | **0 / 8 (0.0%)** | Ideal: 0.0% |
| **Audit Chain Integrity** | Hash-chain verify & mutated-record tamper detection | **Valid = true, Tamper detected = true** (29 records) | Unchained logs: none |
| **Enforcement Overhead** | 50-iteration pipeline (`p50` / `p95` / `p99` / `mean`) | **0.021 / 0.083 / 0.139 / 0.035 ms** | **28,019.0 req/s** |

**Protocol conformance details (ECMA-430 + official `nlip-sdk`):**

- **Case-insensitive envelope keys**: accepts both lowercase (`format`, `subformat`, `content`, `submessages`, `label`) and Annex A PascalCase (`Format`, `Subformat`, `Content`, `Submessages`, `Label`) spellings.
- **Control-plane completeness**: every message with `control: true` or `messagetype: "control"` receives a control reply with `control: true` and `messagetype: "control"`; unknown control requests are acknowledged without entering the data plane (ECMA-430 §6.3).
- **Exact token echo**: inbound `conversation*`, `authentication*`, and `authorization*` token submessages are returned with the exact same format, subformat, content, and label on success and rejection paths (ECMA-430 §6.2), instead of being rewritten to a generic `conversation` token.
- **Official `nlip-sdk` compatibility**: the `error` format and `authorization` token prefix emitted by `nlip-sdk`/`nlip-server` 0.1.3 are accepted and advertised alongside the six ECMA-430 base formats.

### B. Live Cross-Language, Industry Protocol & Zero-Install Pair Federation (`eval/run_safeose_eval.py`)

- **Python Policy Peer (`python-stdlib`, port `4281`)**: Capability discovery verified (`identity_verified = true`), raw PNG `binary` payload SHA-256 digest verified round-trip in **2 ms**, unconsented `location` modality blocked with **HTTP 403**.
- **Node.js Code Peer (`nodejs-stdlib`, port `4282`)**: Capability discovery verified (`identity_verified = true`), `structured` JSON verification completed in **1 ms**.
- **Official `nlip-sdk/nlip-server` v0.1.3 Peer (FastAPI/Uvicorn, port `4283`)**: Smart origin discovery resolved to `http://127.0.0.1:4283/nlip/` (`identity_verified = true`), text round-trip verified in **2 ms**, and live cross-ecosystem delegation (`nlip-del-22`) to Node.js completed in `[2, 1] ms`.
- **Industry Protocol Auto-Translation (`A2A`, `MCP HTTP`, `OpenAI/vLLM`)**: Auto-discovered Google/LF **A2A JSON-RPC Agent** (`1 ms`), Anthropic **MCP Streamable HTTP Server** (`1 ms`, tools `audit_dependency_graph`, `verify_sandbox_policy`), **OpenAI/vLLM `/v1/chat/completions` Agent** (`1 ms`), and **A2A → MCP 2-Hop Delegation** (`nlip-del-37`, hops `[1, 2] ms`).
- **Zero-Install Cryptographic Peer Pairing Relay (`/pair/eb100aa699a93b49`)**: Standalone mobile web bridge verified (`Content-Security-Policy` with per-response `nonce-` + `'strict-dynamic'`, `X-Frame-Options: DENY`), dynamic **OpenAPI 3.1.0 ChatGPT Action YAML** (`/api/nlip/openapi.yaml`) verified, bidirectional prompt-injection & credential redaction verified on guest reply in **15 ms**, and post-revocation `poll` and `send` both blocked with **HTTP 403**.
- **2-Hop Attenuated Delegation (`nlip-del-10`, Python -> Node.js)**: Hops completed in **1 ms** and **1 ms** (`max_hops = 1`, attenuated scope `["read_context", "structured_response", "no_privilege_escalation"]`); active `att-tok-v1` accepted with **HTTP 200**, revoked token replay blocked with **HTTP 403**.
- **Live SHA-256 Audit Chain**: `valid = true` across **17** eval records (`head_hash = 504b8aca447e9aa9ddc056ec6e8dce8b1acf8123a943565733b7f8b6f33ff948`).

### C. Automated Rust Verification Suites

- `cargo test --lib -- --test-threads=1`: **33 passed, 0 failed** (1 network-dependent Edge TTS test ignored), including 7 `nlip::tests` covering RFC SHA-256/HMAC vectors, schema validation, privacy consent + sanitization, delegation, tamper detection, Annex A casing, and exact token echo.
- `cargo test --test nlip_area1_test`: **18 passed, 0 failed** (including official `nlip-sdk` `messagetype: "control"`, `/nlip/` trailing-slash routing, origin resolution, `error` format, `authorization` token stripping, exact `conversation_*`/`authorization` token echo on success and rejection paths, Annex A PascalCase envelopes, unknown-control replies, 1-click local industry CLI harness bridges, zero-install pair relay + bidirectional sanitization + revocation, `nlip://connect` URI + OpenAPI 3.1 YAML + CSP nonce headers, and cloud secret audit hygiene)
- `cargo test --test gui_dashboard_test`: **8 passed, 0 failed**
- `cargo test --test harness_adapters_test`: **4 passed, 0 failed**

---

## 5. Known Limitations & Responsible Disclosure Scope

- **Loopback Discovery vs. Internet-Scale PKI**: The demo verifies capabilities over HTTP `/.well-known/nlip-agent.json`; WAN deployments should enforce HTTPS with mutual TLS and signed identity manifests.
- **Single-Coordinator Symmetric Signing**: `att-tok-v1` uses an in-process HMAC-SHA256 secret (zero external crypto crate dependencies) rather than distributed Ed25519/JWKS rotation across independent administrative domains.
- **Syntactic/Structural Boundary Sanitization**: Regex, Unicode normalization, and single-layer UTF-8 Base64 inspection block syntactic boundary escapes with 0% false positives on our benign set, but cannot substitute for model-level semantic firewalls on multi-layer obfuscated or paraphrased natural-language attacks.
- **Local State Storage**: Opt-in `alfred gui` persistence (`nlip_state.json`) writes unencrypted local JSON state; production multi-user hosts should add OS keystore wrapping and key rotation.

---

## 6. Repository Map

| Path | Role |
|---|---|
| [src/gui/nlip.rs](src/gui/nlip.rs) | ECMA-430 protocol validator, SHA-256/HMAC-SHA256 engine, `att-tok-v1` mint/verify/revoke, sanitizer, hash-chain audit, benchmark |
| [src/gui/nlip_api.rs](src/gui/nlip_api.rs) | Axum REST & NLIP endpoints (`/nlip`, `/.well-known/nlip-agent.json`, `/api/nlip/*`, `/api/nlip/openapi.yaml`, `/pair/:code`) |
| [src/gui/server.rs](src/gui/server.rs) | Embedded HTTP/WebSocket dashboard server + opt-in persistence trigger |
| [src/gui/static/](src/gui/static/index.html) | Calm Antigravity-inspired sidebar + 4-tab NLIP workbench UI (`index.html`, `style.css`, `app.js`, `tokens.css`, `base.css`) |
| [examples/nlip_peers/](examples/nlip_peers/python_policy_agent.py) | Zero-dependency ECMA-430 peers (Python, Node.js), official `nlip-sdk/nlip-server` v0.1.3 peer, industry protocol hub (`A2A`, `MCP`, `OpenAI`), and 5-line `@nlip_agent` decorator SDK ([alfred_nlip_sdk.py](examples/nlip_peers/alfred_nlip_sdk.py)) |
| [eval/run_safeose_eval.py](eval/run_safeose_eval.py) | End-to-end 11-stage automated reproducibility & cross-language evaluation script |
| [scripts/run_hackathon_demo.ps1](scripts/run_hackathon_demo.ps1) | One-command reviewer demo launcher |
| [tests/nlip_area1_test.rs](tests/nlip_area1_test.rs) | 18 HTTP integration tests for Focus Area 01 |
| [docs/SAFEOSE27_PAPER.tex](docs/SAFEOSE27_PAPER.tex) | ACM `sigconf` LaTeX source for the hackathon paper (rebuild: `tectonic SAFEOSE27_PAPER.tex`) |
| [docs/SAFEOSE27_PAPER.pdf](docs/SAFEOSE27_PAPER.pdf) | Typeset submission paper: 5-page body + references/appendix, plus the 3–5 min pitch script |
| [docs/SAFEOSE27_PAPER_DRAFT.md](docs/SAFEOSE27_PAPER_DRAFT.md) | Editable Markdown draft of the same paper + appendix + 3–5 min pitch script |

## License

Released under the [MIT License](LICENSE).
