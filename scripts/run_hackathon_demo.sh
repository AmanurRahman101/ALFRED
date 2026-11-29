#!/usr/bin/env bash
# Cross-platform (Linux/macOS) one-command NDSS SafeOSE '27 Focus Area 01 demo launcher for ALFRED.
set -euo pipefail

ALFRED_URL="${ALFRED_URL:-http://127.0.0.1:4173}"
PYTHON_PORT="${PYTHON_PORT:-4281}"
NODE_PORT="${NODE_PORT:-4282}"
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

PIDS=()
cleanup() {
  for pid in "${PIDS[@]:-}"; do
    kill "$pid" 2>/dev/null || true
  done
}
trap cleanup EXIT

is_ready() {
  curl -fsS --max-time 2 "$1" >/dev/null 2>&1
}

if ! is_ready "${ALFRED_URL}/.well-known/nlip-agent.json"; then
  echo "[1/5] Starting ALFRED GUI server via cargo run --release -- gui --no-open ..."
  (cd "$ROOT_DIR" && cargo run --release -- gui --no-open >/tmp/alfred-demo.log 2>&1) &
  PIDS+=($!)
  for _ in $(seq 1 60); do
    if is_ready "${ALFRED_URL}/.well-known/nlip-agent.json"; then break; fi
    sleep 0.5
  done
  if ! is_ready "${ALFRED_URL}/.well-known/nlip-agent.json"; then
    echo "ALFRED failed to start. Check /tmp/alfred-demo.log" >&2
    exit 1
  fi
else
  echo "[1/5] Using running ALFRED server at ${ALFRED_URL}"
fi

PY_URL="http://127.0.0.1:${PYTHON_PORT}"
NODE_URL="http://127.0.0.1:${NODE_PORT}"

if ! is_ready "${PY_URL}/.well-known/nlip-agent.json"; then
  echo "[2/5] Launching Python ECMA-430 Policy Peer on ${PY_URL} ..."
  python3 "${ROOT_DIR}/examples/nlip_peers/python_policy_agent.py" --port "${PYTHON_PORT}" >/dev/null 2>&1 &
  PIDS+=($!)
fi

if ! is_ready "${NODE_URL}/.well-known/nlip-agent.json"; then
  echo "[2/5] Launching Node.js ECMA-430 Code Peer on ${NODE_URL} ..."
  node "${ROOT_DIR}/examples/nlip_peers/node_code_agent.mjs" --port "${NODE_PORT}" >/dev/null 2>&1 &
  PIDS+=($!)
fi

sleep 0.8

echo "[3/5] Registering Python & Node.js peers via POST /api/nlip/agents ..."
PY_ID="$(curl -fsS -X POST "${ALFRED_URL}/api/nlip/agents" \
  -H 'Content-Type: application/json' \
  -d "{\"name\":\"Python Policy Peer\",\"endpoint\":\"${PY_URL}\",\"harness_bridge\":\"python-stdlib\"}" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["agent"]["id"])')"

NODE_ID="$(curl -fsS -X POST "${ALFRED_URL}/api/nlip/agents" \
  -H 'Content-Type: application/json' \
  -d "{\"name\":\"Node.js Code Peer\",\"endpoint\":\"${NODE_URL}\",\"harness_bridge\":\"nodejs-stdlib\"}" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["agent"]["id"])')"

echo "[4/5] Running live 2-hop attenuated delegation (Python -> Node.js) ..."
curl -fsS -X POST "${ALFRED_URL}/api/nlip/delegate" \
  -H 'Content-Type: application/json' \
  -d "{\"source_agent_id\":\"${PY_ID}\",\"target_agent_id\":\"${NODE_ID}\",\"task\":\"Verify ECMA-430 boundary hygiene across runtimes\"}" >/dev/null

echo "[5/5] Demo environment live!"
echo ""
echo "  ALFRED Dashboard : ${ALFRED_URL}/"
echo "  Python Peer      : ${PY_URL} (${PY_ID})"
echo "  Node.js Peer     : ${NODE_URL} (${NODE_ID})"
echo ""
echo "Quick walkthrough inside ALFRED:"
echo "  1. Type /connect claude or /pair Friend's Phone directly in the main chat box."
echo "  2. Click the target agent pill in the composer toolbar to chat directly with any connected peer."
echo "  3. Type /benchmark to run the live SafeOSE conformance, security & latency suite inline."
echo "  4. Click 'Agents' in the top bar to manage consent toggles, revoke HMAC tokens, and verify the SHA-256 audit chain."
echo ""
read -r -p "Press Enter to stop temporary demo peers..."
