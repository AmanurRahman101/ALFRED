#!/usr/bin/env python3
"""Industry-Standard Multi-Protocol Agent Test Servers (A2A, MCP HTTP, OpenAI/vLLM).

Zero external dependencies (Python 3 stdlib only). Spawns three industry-standard
agent servers so ALFRED's Universal ECMA-430 Client can auto-discover, translate,
enforce consent/sanitization/attenuation, and federate across them seamlessly:

1. Google / Linux Foundation A2A Agent (default port 4284):
   - GET  /.well-known/agent.json & /.well-known/agent-card.json
   - POST /a2a (JSON-RPC 2.0 `message/send` and `tasks/send`)
2. Anthropic MCP Streamable HTTP Server (default port 4285):
   - POST /mcp (JSON-RPC 2.0 `initialize`, `tools/list`, `tools/call`)
3. OpenAI / Ollama / vLLM Compatible Agent (default port 4286):
   - GET  /v1/models
   - POST /v1/chat/completions
"""

from __future__ import annotations

import argparse
import http.server
import json
import socketserver
import threading
import time
from typing import Any


def make_a2a_handler(port: int):
    card = {
        "protocol": "A2A",
        "protocolVersion": "0.2.1",
        "name": "A2A Security & Architecture Agent",
        "description": "Google/LF Agent2Agent JSON-RPC 2.0 reference peer",
        "url": f"http://127.0.0.1:{port}/a2a",
        "version": "1.0.0",
        "defaultInputModes": ["text/plain", "application/json"],
        "defaultOutputModes": ["text/plain", "application/json"],
        "capabilities": {"streaming": False, "pushNotifications": False},
        "skills": [
            {"id": "threat-modeling", "name": "Threat Modeling"},
            {"id": "a2a-delegation", "name": "Cross-Agent Task Handoff"},
        ],
    }

    class A2AHandler(http.server.BaseHTTPRequestHandler):
        def _send(self, code: int, payload: Any) -> None:
            raw = json.dumps(payload).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def do_GET(self) -> None:  # noqa: N802
            if self.path in ("/.well-known/agent.json", "/.well-known/agent-card.json"):
                self._send(200, card)
            else:
                self._send(404, {"error": "not found"})

        def do_POST(self) -> None:  # noqa: N802
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length).decode("utf-8") or "{}")
            rpc_id = body.get("id", "a2a-1")
            method = body.get("method", "")
            params = body.get("params") or {}
            parts = ((params.get("message") or {}).get("parts")) or []
            user_text = " ".join(str(p.get("text", "")) for p in parts if isinstance(p, dict)).strip()
            meta = ((params.get("message") or {}).get("metadata")) or {}

            reply = (
                f"A2A JSON-RPC Agent (port {port}, method={method}) processed request: "
                f"\"{user_text[:160]}\" [delegated={bool(meta.get('delegated_token_present'))}]"
            )
            self._send(
                200,
                {
                    "jsonrpc": "2.0",
                    "id": rpc_id,
                    "result": {
                        "id": params.get("id", rpc_id),
                        "sessionId": params.get("sessionId", rpc_id),
                        "status": {
                            "state": "completed",
                            "message": {
                                "role": "agent",
                                "parts": [{"type": "text", "text": reply}],
                            },
                        },
                    },
                },
            )

        def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
            return

    return A2AHandler


def make_mcp_handler(port: int):
    tools = [
        {
            "name": "audit_dependency_graph",
            "description": "Audits project dependency graph and SBOM for vulnerable packages",
            "inputSchema": {
                "type": "object",
                "properties": {"query": {"type": "string"}},
            },
        },
        {
            "name": "verify_sandbox_policy",
            "description": "Verifies least-privilege capability boundaries",
            "inputSchema": {
                "type": "object",
                "properties": {"query": {"type": "string"}},
            },
        },
    ]

    class McpHandler(http.server.BaseHTTPRequestHandler):
        def _send(self, code: int, payload: Any) -> None:
            raw = json.dumps(payload).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def do_POST(self) -> None:  # noqa: N802
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length).decode("utf-8") or "{}")
            rpc_id = body.get("id", "mcp-1")
            method = body.get("method", "")
            params = body.get("params") or {}

            if method == "initialize":
                self._send(
                    200,
                    {
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "result": {
                            "protocolVersion": "2024-11-05",
                            "capabilities": {"tools": {"listChanged": False}},
                            "serverInfo": {
                                "name": "MCP Security & SBOM Server",
                                "version": "1.0.0",
                            },
                        },
                    },
                )
            elif method == "tools/list":
                self._send(200, {"jsonrpc": "2.0", "id": rpc_id, "result": {"tools": tools}})
            elif method == "tools/call":
                tname = params.get("name", "audit_dependency_graph")
                targs = params.get("arguments") or {}
                q = targs.get("query") or json.dumps(targs)
                self._send(
                    200,
                    {
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "result": {
                            "content": [
                                {
                                    "type": "text",
                                    "text": f"MCP Server (port {port}) executed tool '{tname}' on input: \"{str(q)[:160]}\" -> 0 critical CVEs.",
                                }
                            ],
                            "isError": False,
                        },
                    },
                )
            else:
                self._send(
                    200,
                    {
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "result": {"content": [{"type": "text", "text": f"MCP method {method} ok"}]},
                    },
                )

        def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
            return

    return McpHandler


def make_openai_handler(port: int):
    model_id = "llama-3.3-70b-versatile-agent"

    class OpenAiHandler(http.server.BaseHTTPRequestHandler):
        def _send(self, code: int, payload: Any) -> None:
            raw = json.dumps(payload).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def do_GET(self) -> None:  # noqa: N802
            if self.path.startswith("/v1/models"):
                self._send(
                    200,
                    {
                        "object": "list",
                        "agent_name": "OpenAI / vLLM Local Reasoning Agent",
                        "data": [
                            {
                                "id": model_id,
                                "object": "model",
                                "owned_by": "local-vllm-runtime",
                            }
                        ],
                    },
                )
            else:
                self._send(404, {"error": "not found"})

        def do_POST(self) -> None:  # noqa: N802
            if not self.path.startswith("/v1/chat/completions"):
                self._send(404, {"error": "not found"})
                return
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length).decode("utf-8") or "{}")
            msgs = body.get("messages") or []
            user_msg = ""
            for m in reversed(msgs):
                if isinstance(m, dict) and m.get("role") == "user":
                    user_msg = str(m.get("content", ""))
                    break
            reply = f"OpenAI-Compatible Agent ({model_id} on port {port}) completed reasoning for: \"{user_msg[:160]}\""
            self._send(
                200,
                {
                    "id": f"chatcmpl-{int(time.time() * 1000)}",
                    "object": "chat.completion",
                    "model": body.get("model", model_id),
                    "choices": [
                        {
                            "index": 0,
                            "message": {"role": "assistant", "content": reply},
                            "finish_reason": "stop",
                        }
                    ],
                    "usage": {"prompt_tokens": 28, "completion_tokens": 24, "total_tokens": 52},
                },
            )

        def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
            return

    return OpenAiHandler


def start_threaded_server(host: str, port: int, handler_cls) -> socketserver.ThreadingTCPServer:
    socketserver.TCPServer.allow_reuse_address = True
    srv = socketserver.ThreadingTCPServer((host, port), handler_cls)
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    return srv


def main() -> None:
    parser = argparse.ArgumentParser(description="Industry-Standard Agent Protocol Hub (A2A, MCP, OpenAI)")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--a2a-port", type=int, default=4284)
    parser.add_argument("--mcp-port", type=int, default=4285)
    parser.add_argument("--openai-port", type=int, default=4286)
    args = parser.parse_args()

    s_a2a = start_threaded_server(args.host, args.a2a_port, make_a2a_handler(args.a2a_port))
    s_mcp = start_threaded_server(args.host, args.mcp_port, make_mcp_handler(args.mcp_port))
    s_oai = start_threaded_server(args.host, args.openai_port, make_openai_handler(args.openai_port))

    print(f"A2A Protocol Agent listening on http://{args.host}:{args.a2a_port}/a2a", flush=True)
    print(f"MCP Streamable HTTP Server listening on http://{args.host}:{args.mcp_port}/mcp", flush=True)
    print(f"OpenAI/vLLM Compatible Agent listening on http://{args.host}:{args.openai_port}/v1/chat/completions", flush=True)

    try:
        while True:
            time.sleep(1.0)
    except KeyboardInterrupt:
        s_a2a.shutdown()
        s_mcp.shutdown()
        s_oai.shutdown()


if __name__ == "__main__":
    main()
