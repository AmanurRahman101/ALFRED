#!/usr/bin/env python3
"""Drop-in Zero-Dependency SDK to Expose Any Python Function or Agent to ALFRED.

Turns any Python callable (LangChain, LiteLLM, CrewAI, AutoGen, or custom function)
into an ECMA-430 NLIP + Google/LF A2A dual-compliant HTTP agent server in 5 lines:

    from alfred_nlip_sdk import nlip_agent

    @nlip_agent(name="Custom Security Reviewer", port=4290)
    def review(prompt: str, envelope: dict) -> str:
        return f"Reviewed: {prompt}"

    if __name__ == "__main__":
        review.serve()
"""

from __future__ import annotations

import http.server
import json
import socketserver
import time
from typing import Any, Callable


class NlipAgentServer:
    def __init__(
        self,
        fn: Callable[[str, dict[str, Any]], Any],
        name: str = "Custom NLIP Agent",
        host: str = "127.0.0.1",
        port: int = 4290,
        capabilities: list[str] | None = None,
    ) -> None:
        self.fn = fn
        self.name = name
        self.host = host
        self.port = port
        self.capabilities = capabilities or [
            "session-continuity",
            "structured-json",
            "a2a-compatible",
        ]

    def manifest(self) -> dict[str, Any]:
        return {
            "protocol": "ECMA-430",
            "nlip_version": "1.0",
            "agent": {
                "id": f"sdk-agent-{self.port}",
                "name": self.name,
                "version": "1.0.0",
                "runtime": "alfred-nlip-sdk",
                "endpoint": "/nlip",
                "well_known": "/.well-known/nlip-agent.json",
            },
            "supported_formats": ["text", "structured", "binary", "location", "generic", "token"],
            "security_features": self.capabilities,
        }

    def a2a_card(self) -> dict[str, Any]:
        return {
            "protocol": "A2A",
            "name": self.name,
            "url": f"http://{self.host}:{self.port}/a2a",
            "version": "1.0.0",
            "capabilities": {"streaming": False},
            "skills": [{"id": c, "name": c} for c in self.capabilities],
        }

    def handle_envelope(self, envelope: dict[str, Any]) -> dict[str, Any]:
        is_ctrl = bool(envelope.get("control")) or str(envelope.get("messagetype", "")).lower() == "control"
        subfmt = str(envelope.get("subformat", "")).lower()
        conv_token = f"conv-sdk-{int(time.time() * 1000)}"
        for sub in envelope.get("submessages") or []:
            if isinstance(sub, dict) and str(sub.get("format", "")).lower() == "token":
                if str(sub.get("subformat", "")).lower().startswith("conversation"):
                    conv_token = str(sub.get("content", conv_token))

        if is_ctrl and ("capab" in subfmt or subfmt == "discover"):
            return {
                "control": True,
                "messagetype": "control",
                "format": "structured",
                "subformat": "capability",
                "content": self.manifest(),
                "submessages": [{"format": "token", "subformat": "conversation", "content": conv_token}],
            }

        raw_content = envelope.get("content", "")
        prompt = raw_content if isinstance(raw_content, str) else json.dumps(raw_content)
        out = self.fn(prompt, envelope)
        if isinstance(out, dict):
            return {
                "control": False,
                "format": "structured",
                "subformat": "json",
                "content": out,
                "submessages": [{"format": "token", "subformat": "conversation", "content": conv_token}],
            }
        return {
            "control": False,
            "format": "text",
            "subformat": "english",
            "content": str(out),
            "submessages": [{"format": "token", "subformat": "conversation", "content": conv_token}],
        }

    def serve(self) -> None:
        parent = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def _json(self, code: int, body: Any) -> None:
                raw = json.dumps(body).encode("utf-8")
                self.send_response(code)
                self.send_header("Content-Type", "application/json; charset=utf-8")
                self.send_header("Content-Length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)

            def do_GET(self) -> None:  # noqa: N802
                if self.path in ("/.well-known/nlip-agent.json", "/nlip/capabilities"):
                    self._json(200, parent.manifest())
                elif self.path in ("/.well-known/agent.json", "/.well-known/agent-card.json"):
                    self._json(200, parent.a2a_card())
                elif self.path == "/health":
                    self._json(200, {"status": "healthy"})
                else:
                    self._json(404, {"error": "not found"})

            def do_POST(self) -> None:  # noqa: N802
                length = int(self.headers.get("Content-Length", "0"))
                payload = json.loads(self.rfile.read(length).decode("utf-8") or "{}")
                if self.path == "/a2a" or payload.get("jsonrpc") == "2.0":
                    rpc_id = payload.get("id", "1")
                    params = payload.get("params") or {}
                    parts = ((params.get("message") or {}).get("parts")) or []
                    txt = " ".join(str(p.get("text", "")) for p in parts if isinstance(p, dict))
                    res = parent.fn(txt, payload)
                    self._json(
                        200,
                        {
                            "jsonrpc": "2.0",
                            "id": rpc_id,
                            "result": {
                                "status": {
                                    "state": "completed",
                                    "message": {"role": "agent", "parts": [{"type": "text", "text": str(res)}]},
                                }
                            },
                        },
                    )
                    return
                self._json(200, parent.handle_envelope(payload))

            def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
                return

        socketserver.TCPServer.allow_reuse_address = True
        with socketserver.ThreadingTCPServer((self.host, self.port), Handler) as httpd:
            print(f"[{self.name}] ECMA-430 + A2A Agent listening on http://{self.host}:{self.port}/nlip", flush=True)
            httpd.serve_forever()


def nlip_agent(
    name: str = "Custom NLIP Agent",
    host: str = "127.0.0.1",
    port: int = 4290,
    capabilities: list[str] | None = None,
):
    def decorator(fn: Callable[[str, dict[str, Any]], Any]) -> NlipAgentServer:
        return NlipAgentServer(fn=fn, name=name, host=host, port=port, capabilities=capabilities)

    return decorator
