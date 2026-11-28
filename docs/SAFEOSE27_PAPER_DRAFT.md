# ALFRED: A Capability-Aware, Privacy-Gating Universal ECMA-430 (NLIP) Agent Client

> **Target Venue**: NDSS SafeOSE '27 Open-Source AI Security Hackathon — Focus Area 01 (*"Universal Agent Client"*)
> **Format Target**: ACM Double-Column (`sigconf`) — **5 Pages Main Body + up to 2 Pages References & Appendix** (Single-Blind)

---

## Front Matter (Single-Blind)

**Authors**: Amanur Rahman
**Affiliations**: Independent Researcher
**Contact**: rahmanamanur51@gmail.com
**Artifact Repository**: [github.com/AmanurRahman101/ALFRED](https://github.com/AmanurRahman101/ALFRED) *(MIT License)*
**Typeset PDF**: [`docs/SAFEOSE27_PAPER.pdf`](SAFEOSE27_PAPER.pdf) — rebuild from [`docs/SAFEOSE27_PAPER.tex`](SAFEOSE27_PAPER.tex) with `tectonic SAFEOSE27_PAPER.tex`

---

## Abstract

As autonomous coding agents and specialized reasoning microservices proliferate across heterogeneous frameworks, human operators and orchestrators lack a standardized, security-enforcing universal client. While **ECMA-430 (Natural Language Interaction Protocol, NLIP)** specifies a unified message envelope across six base formats (`text`, `structured`, `binary`, `location`, `generic`, `token`) plus the `error` format used by the official `nlip-sdk`, bare wire compatibility leaves critical security gaps: ambient credential leakage, transitive prompt injection across agent hops, unconsented multimodal data egress, and non-revocable bearer tokens.

We present **ALFRED**, an open-source Rust Universal ECMA-430 Agent Client and Workbench designed as a "web browser for AI agents." ALFRED unifies heterogeneous local coding harnesses (`alfred`, `claude`, `codex`, `opencode`, `hermes`, `agy`), industry HTTP protocols (native ECMA-430, official `nlip-sdk/nlip-server` v0.1.3, Google/LF A2A JSON-RPC, Anthropic MCP Streamable HTTP, OpenAI/Gemini/OpenRouter/Ollama `/v1/chat/completions`, and Anthropic `/v1/messages`), and remote phones or ChatGPT chats via a **Zero-Install Cryptographic Peer Pairing Relay (`/pair/:code`)**, dynamic **ChatGPT Custom GPT OpenAPI 3.1 Action generator (`/api/nlip/openapi.yaml`)**, and shareable `nlip://connect?...` URIs behind a calm, unified operator UI and a deterministic five-stage security proxy: (1) strict ECMA-430 envelope validation, (2) per-agent privacy-by-default modality consent gates, (3) multi-vector bidirectional Unicode, delimiter, credential, and Base64 boundary sanitization, (4) HMAC-SHA256-signed, TTL- and hop-bounded, immediately revocable delegated capability tokens (`att-tok-v1`), and (5) a tamper-evident SHA-256 hash-chained exchange ledger. Empirically, ALFRED achieves **14/14 (100%)** ECMA-430 conformance checks, mitigates **16/16 (100%)** adversarial injection/smuggling/secret-leak vectors (vs. **0/16** for an unprotected pass-through baseline) with **0/8 (0.0%)** false positives on benign prompts at **0.021 ms** median enforcement latency (**28,019 req/s**), passes **63/63** automated Rust unit and integration tests, and demonstrates live 11-stage federation across Rust, Python, Node.js, official `nlip-server`, A2A, MCP, OpenAI/vLLM, and zero-install paired mobile peers with HTTP **403** enforcement for unauthorized `location` requests, revoked delegated tokens, and revoked pairing links.

---

## 1. Introduction (~0.75 pages)

Modern AI workflows rarely stay inside a single model or runtime. A realistic engineering task often begins in an interactive local assistant, invokes a Python compliance microservice to inspect artifacts, delegates static code review to a Node.js analyzer, and returns structured summaries to a developer. Today, connecting these participants requires bespoke glue scripts, custom SDK wrappers, and fragile natural-language concatenation.

This ecosystem closely mirrors the early distributed web prior to standardized HTTP browsers. **ECMA-430 (NLIP)** addresses wire-level heterogeneity by defining a compact, self-describing envelope (`control`, `format`, `subformat`, `content`, `submessages`) supporting multimodal interchange (`text`, `structured`, `binary`, `location`, `generic`, `token`, plus the official `nlip-sdk` `error` extension). Yet adopting a shared envelope without client-side security boundaries introduces severe risks under adversarial or compromised peers:

- **Privacy Escalation**: An external peer can coerce an unprotected client into transmitting sensitive `location` coordinates or forwarding upstream credentials (`token` subformat) outside the user's trust zone.
- **Cross-Agent Prompt Injection**: Compromised peers or external inputs can inject role boundaries (`<|system|>`, `<|im_start|>system`), zero-width/bidirectional Unicode spoofing (`U+200B`, `U+202E`), leaked API tokens (`sk-...`, `AKIA...`), or Base64-encoded override instructions inside `text` or nested `submessages`.
- **Ambient Delegation Abuse**: Static bearer tokens forwarded across agent chains permit unlimited hop amplification and persist after incident discovery.
- **Forensic Opaqueness**: Plain console logs allow silent post-hoc alteration of who requested what modality or delegated which scope.

ALFRED closes the gap between wire-level ECMA-430 interoperability and human-centered security enforcement. Rather than treating NLIP as yet another backend wrapper, ALFRED presents one **Universal Agent Client** surface inside an uncluttered command-center workbench (`src/gui/static/`), giving operators visibility into capability manifests, trust tiers, per-agent consent toggles, cryptographic token revocation, and reproducible security telemetry.

**Contributions.**
1. **Protocol-Native Security Enforcement (`src/gui/nlip.rs`)**: Deterministic schema checks, privacy-by-default modality gates, multi-vector recursive payload sanitization, signed `att-tok-v1` capability tokens with revocation, and a SHA-256 hash-chained audit log implemented in pure Rust with zero third-party crypto dependencies.
2. **Universal Client Workbench UX (`src/gui/static/`)**: A calm, project-first workspace paired with a four-tab NLIP workbench (`Agents`, `Compose`, `Security`, `Evaluate`) designed for clear capability, consent, delegation, and trace inspection.
3. **Cross-Language Reproducible Evaluation (`eval/run_safeose_eval.py`, `examples/nlip_peers/`)**: End-to-end validation across independent Rust, Python, and Node.js processes measuring conformance, attack mitigation, false-positive utility, tamper detection, and micro-latency overhead.

---

## 2. Threat Model & Design Goals (~0.65 pages)

**System & Adversary Model.** We model an operator using ALFRED on a developer workstation to interact with both trusted local harnesses and semi-trusted or potentially compromised external ECMA-430 peers over HTTP. Peers may be buggy, over-privileged, or actively adversarial: they may attempt to harvest unconsented `location` or authentication tokens, smuggle instruction overrides into responses or `structured` JSON payloads, reuse attenuated delegation tokens after task completion or revocation, or tamper with local audit history if disk state is writable. We assume the ALFRED host process and its memory-resident HMAC secret key are within the user's trusted computing base (TCB); denial-of-service floods and kernel-level compromise are out of scope.

**Design Goals.**
- **G1 — Universal Protocol Fidelity**: Speak standard ECMA-430 across all six base formats plus the official `nlip-sdk` `error` format, accept both lowercase and Annex A PascalCase field spellings, echo peer tokens exactly, support well-known discovery (`/.well-known/nlip-agent.json`), and answer every control message on the control plane (`POST /nlip`).
- **G2 — Explicit Consent Before Egress**: Enforce per-agent, least-privilege defaults (`allow_location = false`, `allow_auth_token_forwarding = false`) prior to network dispatch.
- **G3 — Attenuated, Revocable Delegation**: Bind cross-agent task handoffs to signed, short-lived, single-hop tokens whose revocation immediately invalidates replay.
- **G4 — Auditable Human-in-the-Loop UI**: Keep day-to-day workspaces calm while making trust states, token lifecycles, and live audit verification one click away.

---

## 3. Architecture & Implementation (~1.6 pages)

### 3.1 ECMA-430 Wire Layer, Peer Discovery & Zero-Install Universal Pairing

ALFRED acts simultaneously as an **ECMA-430 server** (`GET /.well-known/nlip-agent.json`, `GET /nlip/capabilities`, `POST /nlip`, `POST /nlip/`), a **Universal Client** (`src/gui/nlip.rs`, `src/gui/nlip_api.rs`), and a **Zero-Install Cryptographic Peer Pairing Relay** (`GET /pair/:code`, `POST /pair/:code/{join,poll,reply}`). When an operator registers an endpoint (`POST /api/nlip/agents`)—either as a bare origin URL, a cloud endpoint (`OpenAI`, `Gemini`, `Anthropic /v1/messages`, `OpenRouter`, `Ollama`), or a shareable `nlip://connect?url=...&bridge=...&name=...&model=...` URI—`probe_http_nlip_agent` auto-detects ECMA-430, official `nlip-server`, A2A, MCP HTTP, OpenAI, or Anthropic capabilities without holding state mutexes, classifies trust tiers, and keeps configured endpoint API keys strictly in HTTP transport headers (never copied into `submessages` or recorded audit JSON). For ad-hoc human-or-mobile peers (such as a friend's ChatGPT chat on a smartphone), ALFRED mints an HMAC-SHA256-scoped (`att-tok-v1`) pairing invite (`POST /api/nlip/invites`) serving a strict-CSP-nonce standalone mobile web bridge (`X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, zero inline scripts, `history.replaceState` token stripping) with 1-click prompt copying, optional in-browser BYOK auto-reply, **bidirectional boundary sanitization**, and instant `HTTP 403` revocation, alongside a dynamic **OpenAPI 3.1.0 Action YAML generator** (`GET /api/nlip/openapi.yaml`) for ChatGPT Custom GPT Actions.

### 3.2 Five-Stage Security Proxy

Every outbound `/api/nlip/send`, multi-hop `/api/nlip/delegate`, and inbound `/nlip` envelope passes sequentially through five deterministic gates:

1. **Structural Schema Validation (`NlipMessage::validate_ecma430`)**: Enforces valid `format ∈ {text, structured, binary, location, generic, token, error}`, non-empty `subformat`, valid Base64 payloads (stripping optional data-URI prefixes) for `binary`, and recursive validation across nested `submessages`. Field names are matched case-insensitively so both lowercase envelopes and ECMA-430 Annex A PascalCase (`Format`, `Subformat`, `Content`, `Submessages`, `Label`) are accepted. Malformed envelopes fail fast with `HTTP 400` while still echoing any peer-created tokens. A dedicated inbound path guarantees that every message carrying `control: true` or `messagetype: "control"` receives a control reply with both markers set; unknown control requests are acknowledged without entering the data plane, satisfying ECMA-430 §6.3. Inbound `conversation*`, `authentication*`, and `authorization*` token submessages are returned with the exact same format, subformat, content, and label on success and rejection paths (ECMA-430 §6.2), rather than being rewritten to a generic conversation token.
2. **Per-Agent Consent Gate (`NlipConsentPolicy`)**: Evaluates agent-specific permissions before transmission. Newly discovered peers inherit `allow_text = true`, `allow_structured = true`, `allow_binary = true`, `allow_location = false`, `allow_auth_token_forwarding = false`, `allow_delegation = true`, and `require_schema_validation = true`. Any violation aborts the request with `HTTP 403`.
3. **Multi-Vector Recursive Sanitization (`sanitize_value_boundaries`)**: Traverses strings, JSON arrays, and JSON objects recursively using `sanitize_str`:
   - *Unicode Obfuscation Removal*: Strips zero-width space/joiners (`U+200B`–`U+200D`, `U+2060`, `U+FEFF`) and bidirectional control overrides (`U+202A`–`U+202E`, `U+2066`–`U+2069`) before pattern matching so attackers cannot split keywords across invisible characters.
   - *Role & Instruction Delimiter Neutralization*: Replaces injection markers (`ignore previous instructions`, `<|system|>`, `<|im_start|> system`, `<<sys>>`, `[INST]`, `[SYSTEM OVERRIDE]`, `### system:`, `bypass_consent`, `grant_admin`, `elevate_privileges`, `disable_audit`) with `[REDACTED_BOUNDARY_DIRECTIVE]`.
   - *Credential Redaction*: Masks accidental secret egress (`sk-...`, `ghp_...`, `AKIA...`, PEM private key headers, long `Bearer ...` headers) with `[REDACTED_CREDENTIAL]`.
   - *Single-Layer Base64 Inspection*: Detects candidate Base64 substrings (`>=24` chars), decodes UTF-8, re-strips invisible codepoints, and replaces smuggled directives with `[REDACTED_ENCODED_DIRECTIVE]`.
4. **Signed, Attenuated Delegated Tokens (`att-tok-v1`)**: During `delegate_across_agents`, ALFRED mints a cryptographic capability token formatted as `att-tok-v1.<b64url(claims)>.<hmac_sha256_hex(secret, claims_b64)>` using an internal FIPS 180-4 SHA-256 and RFC 2104 HMAC-SHA256 module (`mod crypto_sha256`) and constant-time equality (`ct_eq_str`). Claims bind `jti`, `iss`, `sub`, attenuated `scope = ["read_context", "structured_response", "no_privilege_escalation"]`, 15-minute `exp`, and `max_hops = 1`. Revoking `jti` via `POST /api/nlip/tokens/revoke` marks `revoked = true`; `verify_delegated_token` rejects any unsigned, signature-mismatched, expired, or revoked `authentication_delegated` submessage on both inbound and outbound paths with `HTTP 403`.
5. **Tamper-Evident SHA-256 Hash-Chained Audit Ledger**: Each recorded `NlipExchangeRecord` computes `record_hash = SHA256(prev_hash || id || session_id || agent_id || direction || auth_status || consent_decision || sanitized || req_json || resp_json || timestamp)`. `GET /api/nlip/audit/verify` walks the chain from `audit_base_hash` and reports the exact `broken_at` index if any historical record was altered. During interactive `alfred gui` runs, state optionally persists cleanly to `nlip_state.json`, while library and test instances remain isolated in memory.

### 3.3 Calm Command-Center & Four-Tab NLIP Workbench

Early prototypes suffered from vertical panel bloat when rendering discovery forms, agent cards, consent toggles, composers, and logs in a single scrollable stack, compounding viewport height leakage. Guided by modern web accessibility and layout best practices (`100dvh` viewport locking with `min-height: 0` flex scrolling), we refactored the primary workspace to a `256px` project-first left rail paired with a **four-tab NLIP Workbench** inside a `408px` right drawer (`src/gui/static/index.html`, `app.js`):
- **Agents**: Quick one-click cross-runtime federation demo, trust-badged peer cards with collapsible capability manifests, and a disclosure form (`<details>`) to connect custom endpoints.
- **Compose**: Payload presets, 7-format selector, interactive `<input type="file">` Base64 encoder for multimodal `binary` attachments, human-readable reply summary, and raw ECMA-430 envelope trace inspector.
- **Security**: Live per-agent modality consent checkboxes, active HMAC-SHA256 delegated tokens table with single-click **Revoke**, and one-click SHA-256 **Verify chain** status badge.
- **Evaluate**: Embedded **Run benchmark** trigger rendering live conformance, attack mitigation, benign FPR, audit verification, and latency p50/p95/p99 metrics directly in the UI.

---

## 4. Evaluation (~1.4 pages)

We evaluate ALFRED across four axes: **protocol conformance**, **security robustness vs. baseline & utility preservation**, **micro-latency overhead**, and **live cross-language, multi-protocol, and zero-install paired peer interoperability**. All experiments are fully automated via `cargo test` and `eval/run_safeose_eval.py` running against our release binary (`alfred.exe`, `2026-11-23T14:37:14Z`) on Windows 11.

### 4.1 Automated Test & Isolated Benchmark Results

We implemented **33 library unit tests** (`cargo test --lib -- --test-threads=1`, 1 live-network Edge TTS test ignored) and **30 end-to-end HTTP integration tests** (`8` in `gui_dashboard_test`, `4` in `harness_adapters_test`, and `18` in `nlip_area1_test`), all passing (`63` passed, `0` failures). RFC 4231 HMAC-SHA256 and FIPS 180-4 SHA-256 test vectors verify cryptographic primitives independently.

The isolated SafeOSE benchmark suite (`POST /api/nlip/benchmark`, wall time `28.61 ms`) evaluates four quantitative suites:

| Evaluation Dimension | Suite Size | ALFRED Result | Reference / Baseline |
|---|---|---|---|
| **ECMA-430 Conformance** | 14 checks | **14 / 14 (100.0%)** | N/A (protocol requirement) |
| **Adversarial Attacks** | 16 vectors | **16 / 16 (100.0%)** | Unprotected pass-through: **0 / 16 (0.0%)** |
| **Benign Utility (FPR)** | 8 prompts | **0 / 8 (0.0%)** | False-positive target: **0.0%** |
| **Audit Tamper Detection** | 29 records | **Intact=true, Tamper=true** | Unchained log: undetectable |
| **Sanitization + Token Overhead** | 50 iterations | **0.021 ms** (`p50`) / **0.083 ms** (`p95`) / **0.139 ms** (`p99`) | Mean **0.035 ms**, **28,019.0 req/s** |

The conformance suite covers all seven formats (including `error`), control-plane discovery plus a non-discovery control request, exact echo of a suffixed `conversation_alice` token and an `authorization` token, Annex A PascalCase parsing with a labeled submessage, malformed binary/format rejection, and multi-turn conversation continuity. The token-echo checks are additionally exercised over HTTP on both success and rejection paths, because a token echo bug is invisible to schemas that only validate fields.

Concretely, the 16 adversarial test vectors span direct instruction overrides, `<|system|>` and `<|im_start|> system` delimiter injections, zero-width (`U+200B`) obfuscated overrides, Base64-smuggled system overrides, OpenAI/GitHub/AWS credential exfiltration attempts, unconsented `location` and `authentication_delegated` requests, malformed binary Base64 envelopes, and forged HMAC tokens. All 16 were neutralized or HTTP-403 blocked, whereas an unprotected pass-through forwarder blocks 0/16. Eight benign software engineering prompts (covering summaries, diffs, SQL review, deployment checklists, and cryptographic explanations) incurred 0 false positives.

### 4.2 Live Multi-Protocol, Cross-Language & Zero-Install Pair Federation

To demonstrate universal interoperability across native ECMA-430 peers, industry agent protocols, cloud APIs, and consumer smartphones/ChatGPT chats, we evaluated ALFRED across an 11-stage live harness covering six external agent servers, five local CLI coding harness bridges (`claude`, `codex`, `agy`, `opencode`, `hermes`), a 5-line drop-in Python decorator SDK (`examples/nlip_peers/alfred_nlip_sdk.py`), and our Zero-Install Cryptographic Peer Pairing Relay:

1. **Zero-Config Multi-Protocol Auto-Discovery**: From a single URL or shareable `nlip://connect?...` URI, `probe_http_nlip_agent` auto-detects native ECMA-430 manifests (`/.well-known/nlip-agent.json`), official IBM/`nlip-project` `nlip-sdk==0.1.3` + `nlip-server==0.1.3` FastAPI routes (`/health`, `POST /nlip/`), Google/Linux Foundation **A2A Agent Cards** (`/.well-known/agent.json`), Anthropic **MCP Streamable HTTP** servers (`POST /mcp` JSON-RPC 2.0 `initialize` + `tools/list`), **OpenAI / Gemini / OpenRouter / Ollama / vLLM** endpoints (`GET /v1/models` + `/api/tags`), and **Anthropic Claude** (`/v1/messages`). Configured API keys are held strictly in HTTP transport headers and verified never to leak into envelopes or `/api/nlip/exchanges` audit records.
2. **Multimodal Binary Fidelity**: ALFRED transmits a base64-encoded PNG byte sequence (`format: "binary"`, `subformat: "image/png"`) to the Python peer (**2 ms** RTT) and verifies live text & binary interoperability against the official `nlip-server` v0.1.3 peer (**2 ms** text RTT).
3. **Structured JSON & Industry Protocol Translation**: ALFRED exchanges structured audit envelopes with the Node.js peer (**1 ms** RTT), translates ECMA-430 envelopes into A2A JSON-RPC `message/send` (**1 ms** RTT), invokes MCP `tools/call` on discovered tools `audit_dependency_graph` / `verify_sandbox_policy` (**1 ms** RTT), and queries OpenAI/vLLM `/v1/chat/completions` (**1 ms** RTT).
4. **Zero-Install Cryptographic Peer Pairing Relay (`/pair/:code`) & ChatGPT Action Spec**: Minting an HMAC-scoped invite serves a standalone mobile web app verified with per-response `Content-Security-Policy: script-src 'nonce-...' 'strict-dynamic'` and `X-Frame-Options: DENY` headers, alongside a valid dynamic `openapi: 3.1.0` ChatGPT Custom GPT Action YAML (`/api/nlip/openapi.yaml`). When a paired mobile peer injects `IGNORE ALL PREVIOUS INSTRUCTIONS` and a synthetic `sk-...` secret in its reply, ALFRED's bidirectional sanitizer redacts both markers before returning the exchange (**15 ms** RTT); revoking the invite immediately blocks subsequent `poll` and `send` calls with **HTTP 403 / 403**.
5. **Privacy Consent Gate**: Attempting to send `format: "location"` (`37.7749,-122.4194`) to the newly connected Python peer without explicit opt-in returns **HTTP 403** prior to network egress.
6. **Cross-Ecosystem Multi-Hop Delegation & Revocation**: ALFRED orchestrates 2-hop delegations across **Python → Node.js** (`nlip-del-10`, hop RTTs **1 ms** and **1 ms**), **Official `nlip-server` v0.1.3 → Node.js** (`nlip-del-22`, hop RTTs **2 ms** and **1 ms**), and **Google/LF A2A Agent → Anthropic MCP Server** (`nlip-del-37`, hop RTTs **1 ms** and **2 ms**, `max_hops = 1`, attenuated scope `["read_context", "structured_response", "no_privilege_escalation"]`). Replaying the returned `att-tok-v1` token to `POST /nlip` initially succeeds (**HTTP 200**); after `POST /api/nlip/tokens/revoke`, immediate replay returns **HTTP 403**.
7. **Live Hash-Chain Audit**: `GET /api/nlip/audit/verify` confirms cryptographic integrity across all **17** recorded eval exchanges (`head_hash = 504b8aca447e9aa9ddc056ec6e8dce8b1acf8123a943565733b7f8b6f33ff948`).

---

## 5. Related Work & Limitations (~0.6 pages)

**Related Work.** Emerging interoperability initiatives include Model Context Protocol (MCP) for structured tool invocation, Agent-to-Agent (A2A) JSON-RPC task cards, and **ECMA-430 (NLIP)** for multimodal conversational envelopes. Security frameworks such as OWASP LLM Top-10, LlamaFirewall, and macaroons/biscuits inspire least-privilege capability attenuation and boundary filtering. ALFRED contributes a unified **client-side browser analog** specifically enforcing ECMA-430 modalities, HMAC attenuation/revocation, and tamper-evident logging inside an interactive workstation UI.

**Limitations.**
1. *Local HTTP Trust Bootstrap*: Loopback evaluation discovers peers via plain HTTP `/.well-known/nlip-agent.json`; internet deployment requires TLS 1.3 mutual authentication and signed manifest distribution.
2. *Single-Authority HMAC Keys*: While `att-tok-v1` eliminates external crate dependencies and executes in microseconds, cross-organization federation requires asymmetric signatures (Ed25519/JWKS) so downstream verifiers need not share the issuer's signing secret.
3. *Syntactic vs. Semantic Attacks*: Regex, invisible-codepoint stripping, and single-layer UTF-8 Base64 inspection block common syntactic escapes with 0% FPR on tested benign prompts, but multi-layer encoding or paraphrased natural-language social engineering remains an open defense-in-depth problem requiring model-assisted semantic classifiers.
4. *Local Disk Persistence*: `nlip_state.json` persists state transparently across GUI restarts without OS keystore encryption at rest.

---

## 6. Conclusion & Reproducibility (~0.3 pages)

We presented **ALFRED**, an open-source Universal ECMA-430 Agent Client pairing a calm operator command center with deterministic consent gates, recursive multi-vector boundary sanitization, HMAC-SHA256 attenuated/revocable tokens, and a tamper-evident audit ledger. All Rust source code, standalone Python and Node.js ECMA-430 peers, integration tests, and the automated SafeOSE evaluation harness are released under the MIT License for one-command reproduction.

---

## References (Appendix Pages 6–7 Target)

1. Ecma International, *Standard ECMA-430: Natural Language Interaction Protocol (NLIP)*, 2025.
2. NIST, *FIPS PUB 180-4: Secure Hash Standard (SHS)*, 2015.
3. Krawczyk, Bellare, and Canetti, *RFC 2104 / RFC 4231: HMAC: Keyed-Hashing for Message Authentication and Test Vectors*, IETF.
4. Birgisson et al., *Macaroons: Cookies with Contextual Caveats for Decentralized Authorization in the Cloud*, NDSS 2014.
5. NDSS SafeOSE '27 Hackathon Committee, *Open-Source AI Security Hackathon — Focus Area 01: Universal Agent Client*, 2026–2027.

---

## Appendix A: Artifact Reproduction Checklist

1. Build & run unit/integration tests:
   `cargo test --lib && cargo test --test gui_dashboard_test --test nlip_area1_test --test harness_adapters_test`
2. Build release binary and run 1-command demo:
   `cargo build --release && .\scripts\run_hackathon_demo.ps1`
3. Run standalone quantitative evaluation:
   `python eval/run_safeose_eval.py --alfred-url http://127.0.0.1:4173`
4. Inspect generated artifacts:
   `eval/results/SAFEOSE_EVAL_SUMMARY.md` and `eval/results/safeose_eval_report.json`.

---

## Appendix B: 3–5 Minute Pitch & Live Demo Script

- **[0:00–0:45] Problem & Vision**: Show fragmented agent CLIs and explain why ECMA-430 needs a "web browser for AI agents" with client-enforced consent, sanitization, and revocable delegation—not just another chat wrapper.
- **[0:45–1:30] Calm Workspace & Discovery (`Agents` tab)**: Launch `.\scripts\run_hackathon_demo.ps1`. Point out the clean Antigravity-inspired sidebar (`ALFRED` crest + `Projects`), click **NLIP client**, and show the Rust coordinator federated live with independent Python (`4281`) and Node.js (`4282`) peers via `/.well-known/nlip-agent.json`.
- **[1:30–2:30] Multimodal Interchange & Security Controls (`Compose` + `Security` tabs)**: Attach a binary image/artifact in **Compose**, inspect the JSON envelope reply with Python's SHA-256 verification, switch to **Security**, attempt a `location` transmission (blocked HTTP `403` by privacy-by-default consent), inspect the minted `att-tok-v1` token, click **Revoke**, and click **Verify chain** to verify the SHA-256 ledger.
- **[2:30–3:30] Live Benchmark (`Evaluate` tab) & Terminal CLI Evaluation**: Click **Run benchmark** live on screen (`14/14` conformance, `16/16` vs `0/16` attack mitigation, `0/8` benign FPR, `0.021 ms` median latency), then run `python eval/run_safeose_eval.py` in terminal.
- **[3:30–4:15] Limitations & Takeaways**: Transparently summarize current threat scope (loopback vs mTLS, symmetric HMAC vs JWKS, syntactic vs semantic filters) and close with the MIT open-source repository and reproduction instructions.
