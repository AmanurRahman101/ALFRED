"""System tools: open apps/URLs, machine introspection."""
from __future__ import annotations

import os
import platform
import shutil
import socket
import webbrowser


def open_app_or_url(target: str) -> dict:
    target = (target or "").strip()
    if not target:
        return {"error": "Provide an app path, executable name, or URL."}
    if target.lower().startswith(("http://", "https://")):
        webbrowser.open(target)
        return {"opened": target, "via": "browser"}
    try:
        if os.name == "nt":
            os.startfile(target)  # type: ignore[attr-defined]  # Windows-only API
        elif platform.system() == "Darwin":
            subprocess = __import__("subprocess")
            subprocess.run(["open", target], check=False)
        else:
            subprocess = __import__("subprocess")
            subprocess.run(["xdg-open", target], check=False)
    except Exception as exc:
        return {"error": f"Could not open '{target}': {exc}"}
    return {"opened": target}


def system_info() -> dict:
    disk = shutil.disk_usage(os.path.expanduser("~"))
    return {
        "os": f"{platform.system()} {platform.release()} ({platform.version()})",
        "machine": platform.machine(),
        "python": platform.python_version(),
        "cpu_cores": os.cpu_count(),
        "cpu_name": platform.processor() or "unknown",
        "home_disk_free_gb": round(disk.free / 1e9, 1),
        "hostname": socket.gethostname(),
        "user": os.environ.get("USERNAME") or os.environ.get("USER") or "unknown",
        "cwd": os.getcwd(),
    }


SCHEMAS = [
    {
        "type": "function",
        "function": {
            "name": "open_app_or_url",
            "description": "Open an application, file, folder, or URL on the user's machine (like double-clicking it).",
            "parameters": {"type": "object", "properties": {"target": {"type": "string"}}, "required": ["target"]},
        },
    },
    {
        "type": "function",
        "function": {
            "name": "system_info",
            "description": "Report OS, CPU, memory of free disk, user, and current directory of this machine.",
            "parameters": {"type": "object", "properties": {}},
        },
    },
]
