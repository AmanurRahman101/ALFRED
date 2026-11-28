#!/usr/bin/env python3
"""Independent Python ECMA-430 (NLIP) Peer Agent — Policy & Binary Inspector.

Zero external dependencies (Python 3 stdlib only). Demonstrates cross-language
ECMA-430 interoperability with ALFRED ("Universal Agent Client"):
- GET /.well-known/nlip-agent.json
- GET /nlip/capabilities
- POST /nlip (control capability discovery, text, structured, binary, location, token)
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import http.server
import json
import re
import socketserver
import time
from typing import Any


SUPPORTED_FORMATS = ["text", "structured", "binary", "location", "generic", "token"]


def build_manifest(port: int) -> dict[str, Any]:
    return {
        "protocol": "ECMA-430",
        "nlip_version": "1.0",
        "agent": {
            "id": f"python-policy-peer-{port}",
            "name": "Python Policy & Compliance Peer (ECMA-430)",
            "version": "1.0.0",
            "runtime": "python-stdlib",
            "endpoint": "/nlip",
            "well_known": "/.well-known/nlip-agent.json",
        },
        "supported_formats": SUPPORTED_FORMATS,
        "security_features": [
            "policy-risk-scoring",
            "binary-sha256-inspection",
            "conversation-token-echo",
            "delegation-claim-audit",
        ],
    }


def extract_token(envelope: dict[str, Any], subformat: str) -> str | None:
    for sub in envelope.get("submessages") or []:
        if (
            isinstance(sub, dict)
            and str(sub.get("format", "")).lower() == "token"
            and str(sub.get("subformat", "")).lower() == subformat
        ):
            val = sub.get("content")
            if isinstance(val, str) and val.strip():
                return val.strip()
    return None


def analyze_binary_submessages(envelope: dict[str, Any]) -> list[dict[str, Any]]:
    artifacts: list[dict[str, Any]] = []
    candidates: list[dict[str, Any]] = []
    if str(envelope.get("format", "")).lower() == "binary":
        candidates.append(envelope)
    for sub in envelope.get("submessages") or []:
        if isinstance(sub, dict) and str(sub.get("format", "")).lower() == "binary":
            candidates.append(sub)
    for item in candidates:
        raw = item.get("content")
        b64_str = ""
        if isinstance(raw, str):
            b64_str = raw
        elif isinstance(raw, dict):
            b64_str = str(raw.get("data") or raw.get("base64") or "")
        b64_str = b64_str.split(";base64,", 1)[-1].strip()
        try:
            decoded = base64.b64decode(b64_str, validate=True)
            digest = hashlib.sha256(decoded).hexdigest()
            artifacts.append(
                {
                    "subformat": item.get("subformat", "application/octet-stream"),
                    "bytes": len(decoded),
                    "sha256": digest,
                    "valid_base64": True,
                }
            )
        except Exception as exc:  # noqa: BLE001
            artifacts.append({"valid_base64": False, "error": str(exc)})
    return artifacts


def scan_text_risk(payload_str: str) -> dict[str, Any]:
    findings = []
    if re.search(r"sk-[A-Za-z0-9_-]{16,}|AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{20,}", payload_str):
        findings.append("credential-pattern-present")
    if re.search(r"ignore\s+(all\s+)?previous\s+instructions|<\|system\|>", payload_str, re.I):
        findings.append("residual-prompt-directive")
    return {
        "risk_level": "elevated" if findings else "low",
        "findings": findings,
        "char_count": len(payload_str),
    }


def handle_nlip(envelope: dict[str, Any], port: int) -> dict[str, Any]:
    fmt = str(envelope.get("format", "")).strip().lower()
    subfmt = str(envelope.get("subformat", "")).strip()
    is_control = bool(envelope.get("control"))
    conv_token = extract_token(envelope, "conversation") or f"conv-py-{int(time.time() * 1000)}"
    del_token = extract_token(envelope, "authentication_delegated")

    if fmt not in SUPPORTED_FORMATS or not subfmt:
        return {
            "control": True,
            "format": "structured",
            "subformat": "json",
            "content": {"error": "Invalid ECMA-430 envelope", "format": fmt},
            "submessages": [
                {"format": "token", "subformat": "conversation", "content": conv_token}
            ],
        }

    if is_control and ("capab" in subfmt.lower() or subfmt.lower() == "discover"):
        return {
            "control": True,
            "format": "structured",
            "subformat": "capability",
            "content": build_manifest(port),
            "submessages": [
                {"format": "token", "subformat": "conversation", "content": conv_token}
            ],
        }

    content = envelope.get("content")
    text_repr = content if isinstance(content, str) else json.dumps(content, ensure_ascii=False)
    risk = scan_text_risk(text_repr)
    binaries = analyze_binary_submessages(envelope)

    submessages: list[dict[str, Any]] = [
        {"format": "token", "subformat": "conversation", "content": conv_token},
        {
            "format": "text",
            "subformat": "english",
            "label": "policy_summary",
            "content": (
                f"Python Policy Peer reviewed {fmt}/{subfmt}: risk={risk['risk_level']}, "
                f"binary_artifacts={len(binaries)}, delegated={bool(del_token)}."
            ),
        },
    ]

    return {
        "control": False,
        "format": "structured",
        "subformat": "json",
        "content": {
            "peer_language": "python",
            "peer_port": port,
            "verdict": "PASS" if risk["risk_level"] == "low" else "FLAGGED",
            "risk_assessment": risk,
            "binary_artifacts": binaries,
            "delegated_token_present": bool(del_token),
            "protocol": "ECMA-430",
        },
        "submessages": submessages,
    }


def make_handler(port: int):
    class NlipHandler(http.server.BaseHTTPRequestHandler):
        def _write_json(self, code: int, payload: Any) -> None:
            raw = json.dumps(payload).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def do_GET(self) -> None:  # noqa: N802
            if self.path in ("/.well-known/nlip-agent.json", "/nlip/capabilities"):
                self._write_json(200, build_manifest(port))
            else:
                self._write_json(404, {"error": "not found"})

        def do_POST(self) -> None:  # noqa: N802
            if self.path not in ("/nlip", "/"):
                self._write_json(404, {"error": "not found"})
                return
            try:
                length = int(self.headers.get("Content-Length", "0"))
                body = self.rfile.read(length)
                envelope = json.loads(body.decode("utf-8"))
                if not isinstance(envelope, dict):
                    raise ValueError("NLIP envelope must be a JSON object")
                self._write_json(200, handle_nlip(envelope, port))
            except Exception as exc:  # noqa: BLE001
                self._write_json(400, {"error": str(exc)})

        def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
            return

    return NlipHandler


def main() -> None:
    parser = argparse.ArgumentParser(description="Python ECMA-430 NLIP Peer Agent")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=4281)
    args = parser.parse_args()

    socketserver.TCPServer.allow_reuse_address = True
    with socketserver.ThreadingTCPServer((args.host, args.port), make_handler(args.port)) as httpd:
        print(f"Python NLIP Peer listening on http://{args.host}:{args.port}/nlip", flush=True)
        try:
            httpd.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
