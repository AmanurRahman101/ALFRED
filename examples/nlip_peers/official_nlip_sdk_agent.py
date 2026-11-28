#!/usr/bin/env python3
"""Official `nlip_sdk` + `nlip_server` (ECMA-430) Peer Agent for Cross-Ecosystem Interop.

Uses the reference `nlip-project` Python packages (`nlip-sdk` and `nlip-server` v0.1.3)
over FastAPI + Uvicorn, exposing:
- GET  /health, /health/live, /health/ready   (standard `nlip_server` health routes)
- GET  /.well-known/nlip-agent.json           (optional NLIP agent capability card)
- POST /nlip/                                 (standard `nlip_server` Pydantic `NLIP_Message` route)

Install dependencies in an isolated venv:
    pip install nlip-sdk nlip-server uvicorn

Run:
    python examples/nlip_peers/official_nlip_sdk_agent.py --port 4283
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json

import uvicorn
from nlip_sdk import nlip as nlip_model
from nlip_server import server as nlip_srv


class ReferenceEchoSession(nlip_srv.NLIP_Session):
    def __init__(self, port: int) -> None:
        self.port = port

    async def start(self):
        self.set_correlator()

    async def execute(self, msg: nlip_model.NLIP_Message) -> nlip_model.NLIP_Message:
        if msg.is_control_msg():
            rsp = nlip_model.NLIP_Message(
                messagetype="control",
                format="structured",
                subformat="capability",
                content={
                    "protocol": "ECMA-430",
                    "nlip_version": "1.0",
                    "agent": {
                        "id": f"official-nlip-sdk-{self.port}",
                        "name": "Official nlip-sdk/nlip-server Peer",
                        "runtime": "python-nlip-server-0.1.3",
                        "endpoint": "/nlip/",
                    },
                    "supported_formats": [f.value for f in nlip_model.AllowedFormats],
                    "security_features": [
                        "pydantic-nlip-sdk-validation",
                        "fastapi-nlip-server-0.1.3",
                        "session-correlator-continuity",
                        "authorization-token-aware",
                    ],
                },
            )
            return rsp

        fmt = (msg.format.value if hasattr(msg.format, "value") else str(msg.format)).lower()
        subfmt = str(msg.subformat)
        delegated_tok = None
        if msg.submessages:
            for sub in msg.submessages:
                sfmt = (sub.format.value if hasattr(sub.format, "value") else str(sub.format)).lower()
                if sfmt == "token" and (
                    nlip_model.ReservedTokens.is_auth(sub.subformat)
                    or str(sub.subformat).lower().startswith("authentication")
                ):
                    delegated_tok = str(sub.content)

        binary_count = 0
        binary_digests = []
        if fmt == "binary":
            raw = msg.content if isinstance(msg.content, str) else str(msg.content.get("data", ""))
            raw = raw.split(";base64,", 1)[-1].strip()
            decoded = base64.b64decode(raw)
            binary_count += 1
            binary_digests.append(hashlib.sha256(decoded).hexdigest())
        for sub in msg.submessages or []:
            sfmt = (sub.format.value if hasattr(sub.format, "value") else str(sub.format)).lower()
            if sfmt == "binary":
                raw = sub.content if isinstance(sub.content, str) else str(sub.content.get("data", ""))
                raw = raw.split(";base64,", 1)[-1].strip()
                decoded = base64.b64decode(raw)
                binary_count += 1
                binary_digests.append(hashlib.sha256(decoded).hexdigest())

        preview = msg.content if isinstance(msg.content, str) else json.dumps(msg.content)
        rsp = nlip_model.NLIP_Factory.create_text(
            f"Official nlip_server v0.1.3 handled {fmt}/{subfmt} "
            f"(correlator={self.get_correlator()}, binaries={binary_count}, "
            f"delegated={bool(delegated_tok)}): {preview[:140]}"
        )
        rsp.add_json(
            {
                "sdk": "nlip-sdk==0.1.3",
                "server": "nlip-server==0.1.3",
                "port": self.port,
                "delegated_token_received": bool(delegated_tok),
                "binary_sha256": binary_digests,
            },
            label="official_sdk_report",
        )
        return rsp


class ReferenceNlipApp(nlip_srv.SafeApplication):
    def __init__(self, port: int) -> None:
        self.port = port

    def create_session(self) -> nlip_srv.NLIP_Session:
        return ReferenceEchoSession(self.port)


def build_fastapi_app(port: int):
    app = nlip_srv.setup_server(ReferenceNlipApp(port))

    @app.get("/.well-known/nlip-agent.json")
    async def well_known():
        return {
            "protocol": "ECMA-430",
            "nlip_version": "1.0",
            "agent": {
                "id": f"official-nlip-sdk-{port}",
                "name": "Official nlip-sdk/nlip-server Peer",
                "runtime": "python-nlip-server-0.1.3",
                "endpoint": "/nlip/",
            },
            "supported_formats": [f.value for f in nlip_model.AllowedFormats],
            "security_features": [
                "pydantic-nlip-sdk-validation",
                "fastapi-nlip-server-0.1.3",
                "session-correlator-continuity",
            ],
        }

    return app


def main() -> None:
    parser = argparse.ArgumentParser(description="Official nlip_sdk + nlip_server Peer")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=4283)
    args = parser.parse_args()
    app = build_fastapi_app(args.port)
    uvicorn.run(app, host=args.host, port=args.port, log_level="warning")


if __name__ == "__main__":
    main()
