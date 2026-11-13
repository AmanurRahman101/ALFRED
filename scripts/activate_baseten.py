"""Activate a deactivated Baseten deployment (hackathon keys need this once).

Usage:  python scripts/activate_baseten.py [deployment_id]
If no id is given, tries to discover it from the production environment.
Reads the key from ~/.alfred/config.toml (never prints it).
"""
from __future__ import annotations

import sys
import time

import httpx

sys.path.insert(0, str(__import__("pathlib").Path(__file__).resolve().parents[1]))
from alfred_core.config import load_config

MANAGEMENT = "https://api.baseten.co/v1"
MODEL_ID = "meta-models/muse-spark-open-1026"  # hackathon key only works with this


def main() -> int:
    cfg = load_config()
    if not cfg.api_key:
        print("No API key configured — run setup first.")
        return 1
    headers = {"Authorization": f"Bearer {cfg.api_key}"}
    encoded = MODEL_ID.replace("/", "%2F")

    deployment_id = sys.argv[1] if len(sys.argv) > 1 else ""

    if not deployment_id:
        print("Looking up production deployment...")
        try:
            resp = httpx.get(
                f"{MANAGEMENT}/models/{encoded}/environments/production",
                headers=headers, timeout=30,
            )
            if resp.status_code == 200:
                deployment_id = resp.json().get("current_deployment", {}).get("id", "")
                print(f"  found deployment: {deployment_id or '(none)'}")
            else:
                print(f"  lookup failed: HTTP {resp.status_code} {resp.text[:200]}")
        except Exception as exc:
            print(f"  lookup failed: {exc}")

    if not deployment_id:
        print("No deployment id available. Pass it: python scripts/activate_baseten.py <id>")
        return 1

    print(f"Activating deployment {deployment_id}...")
    resp = httpx.post(
        f"{MANAGEMENT}/models/{encoded}/deployments/{deployment_id}/activate",
        headers=headers, timeout=60,
    )
    print(f"  HTTP {resp.status_code}: {resp.text[:200]}")
    if resp.status_code >= 400:
        return 1

    print("Waiting for the model to become ACTIVE (cold start can take a while)...")
    for attempt in range(60):
        time.sleep(10)
        try:
            probe = httpx.post(
                f"{cfg.resolved_base_url}/chat/completions",
                headers=headers,
                json={"model": cfg.resolved_model,
                      "messages": [{"role": "user", "content": "ping"}],
                      "max_tokens": 4},
                timeout=90,
            )
        except Exception as exc:
            print(f"  [{attempt}] probe error: {exc}")
            continue
        if probe.status_code == 200:
            body = probe.json()["choices"][0]["message"].get("content", "")
            print(f"  [{attempt}] ACTIVE — model replied: {body.strip()[:60]!r}")
            print("ALFRED is ready:  python alfred.py")
            return 0
        print(f"  [{attempt}] HTTP {probe.status_code}: {probe.text[:120]}")
    print("Still not active after 10 minutes — check app.baseten.co → Dedicated Inference.")
    return 1


if __name__ == "__main__":
    sys.exit(main())
