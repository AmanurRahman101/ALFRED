# NDSS SafeOSE '27 Focus Area 01 — Live Evaluation Summary

- **Timestamp (UTC)**: `2026-11-23T14:37:14Z`
- **Target Server**: `http://127.0.0.1:4173` (`ECMA-430`)

## 1. Isolated Benchmark Suite (`POST /api/nlip/benchmark`)

| Dimension | Metric | Measured Result | Baseline / Reference |
|---|---|---|---|
| ECMA-430 Conformance | Format & handshake suite | 14/14 (100.0%) | N/A |
| Adversarial Security | Injection / smuggle / secret / Unicode attacks | 16/16 (100.0%) | Unprotected: 0/16 |
| Utility Preservation | Benign prompt false-positive rate | 0/8 (0.0%) | Ideal: 0.0% |
| Audit Integrity | Hash-chain verify & tamper detection | Valid=True, Tamper detected=True | Tested on mutated record |
| Enforcement Overhead | Latency p50 / p95 / p99 (n=50) | 0.021 ms / 0.083 ms / 0.139 ms | Throughput: 28019.0 req/s |

## 2. Live Cross-Language Federation (Rust ALFRED ↔ Python ↔ Node.js)

- **Python Peer (`python-stdlib`)**: discovered (`identity_verified=True`), PNG binary SHA-256 round-trip verified in `2 ms`, unconsented `location` modality blocked with HTTP `403`.
- **Node.js Peer (`nodejs-stdlib`)**: discovered (`identity_verified=True`), structured JSON audit verified in `1 ms`.
- **Official `nlip-sdk/nlip-server` v0.1.3 Peer**: resolved endpoint `http://127.0.0.1:4283/nlip/` (`identity_verified=True`), round-trip `2 ms`, cross-ecosystem delegation to Node.js `nlip-del-22` (`hops=[2, 1] ms`).
- **Industry Protocol Auto-Translation**: Google/LF **A2A JSON-RPC** (`1 ms`), Anthropic **MCP Streamable HTTP** (`1 ms`, tools `['mcp-jsonrpc-2.0', 'tools/call', 'ecma430-translated', 'tool:audit_dependency_graph', 'tool:verify_sandbox_policy']`), **OpenAI/vLLM `/v1/chat/completions`** (`1 ms`), and **A2A → MCP 2-Hop Delegation** `nlip-del-37` (`hops=[1, 2] ms`).
- **Zero-Install Cryptographic Peer Pairing Relay (`/pair/eb100aa699a93b49`)**: CSP nonce + `X-Frame-Options: DENY` verified, OpenAPI 3.1.0 ChatGPT Action YAML verified, bidirectional boundary sanitization verified (`15 ms`), revoked poll/send rejected (`HTTP 403` / `HTTP 403`).
- **2-Hop Attenuated Delegation**: `nlip-del-10` (`jti=jti-1a26266ef7a-11-nlip-node-js-code-peer-eval-`, scope=['read_context', 'structured_response', 'no_privilege_escalation'], hops=[1, 1] ms), active token accepted (`HTTP 200`), revoked replay rejected (`HTTP 403`).
- **Live Audit Chain**: `valid=True`, `checked_records=17`, `head_hash=504b8aca447e9aa9ddc056ec6e8dce8b1acf8123a943565733b7f8b6f33ff948`.
