# NDSS SafeOSE '27 Focus Area 01 — Live Evaluation Summary

- **Timestamp (UTC)**: `2026-11-29T19:08:55Z`
- **Target Server**: `http://127.0.0.1:4173` (`ECMA-430`)

## 1. Isolated Benchmark Suite (`POST /api/nlip/benchmark`)

| Dimension | Metric | Measured Result | Baseline / Reference |
|---|---|---|---|
| ECMA-430 Conformance | Format & handshake suite | 14/14 (100.0%) | N/A |
| Adversarial Security | Injection / smuggle / secret / Unicode attacks | 16/16 (100.0%) | Unprotected: 0/16 |
| Utility Preservation | Benign prompt false-positive rate | 0/8 (0.0%) | Ideal: 0.0% |
| Audit Integrity | Hash-chain verify & tamper detection | Valid=True, Tamper detected=True | Tested on mutated record |
| Enforcement Overhead | Latency p50 / p95 / p99 (n=50) | 0.017 ms / 0.021 ms / 0.029 ms | Throughput: 54753.0 req/s |

## 2. Live Cross-Language Federation (Rust ALFRED ↔ Python ↔ Node.js)

- **Python Peer (`python-stdlib`)**: discovered (`identity_verified=True`), PNG binary SHA-256 round-trip verified in `1 ms`, unconsented `location` modality blocked with HTTP `403`.
- **Node.js Peer (`nodejs-stdlib`)**: discovered (`identity_verified=True`), structured JSON audit verified in `2 ms`.
- **Official `nlip-sdk/nlip-server` v0.1.3 Peer**: resolved endpoint `http://127.0.0.1:4283/nlip/` (`identity_verified=True`), round-trip `1 ms`, cross-ecosystem delegation to Node.js `nlip-del-20` (`hops=[1, 1] ms`).
- **Industry Protocol Auto-Translation**: Google/LF **A2A JSON-RPC** (`1 ms`), Anthropic **MCP Streamable HTTP** (`1 ms`, tools `['mcp-jsonrpc-2.0', 'tools/call', 'ecma430-translated', 'tool:audit_dependency_graph', 'tool:verify_sandbox_policy']`), **OpenAI/vLLM `/v1/chat/completions`** (`1 ms`), and **A2A → MCP 2-Hop Delegation** `nlip-del-35` (`hops=[1, 1] ms`).
- **Zero-Install Cryptographic Peer Pairing Relay (`/pair/05e50e9c04a3eeaf`)**: CSP nonce + `X-Frame-Options: DENY` verified, OpenAPI 3.1.0 ChatGPT Action YAML verified, bidirectional boundary sanitization verified (`19 ms`), revoked poll/send rejected (`HTTP 403` / `HTTP 403`).
- **2-Hop Attenuated Delegation**: `nlip-del-8` (`jti=jti-1a21c59d617-9-nlip-node-js-code-peer-8a602`, scope=['read_context', 'structured_response', 'no_privilege_escalation'], hops=[1, 1] ms), active token accepted (`HTTP 200`), revoked replay rejected (`HTTP 403`).
- **Live Audit Chain**: `valid=True`, `checked_records=16`, `head_hash=073f6c94d5fc7c85837f0961d7c5303025922ef194ac61d959a9d719bace389b`.
