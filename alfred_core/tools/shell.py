"""run_command — execute anything on the user's machine (the butler's core skill)."""
from __future__ import annotations

import os
import re
import subprocess

from .. import ui

MAX_OUTPUT_CHARS = 8000
DEFAULT_TIMEOUT = 120
MAX_TIMEOUT = 600

# Patterns that deserve a "are you sure?" before firing.
DANGEROUS = re.compile(
    r"\b(rm\s+-[rf]{1,2}\b|format\s+[a-z]:|del\s+/[sq]|rd\s+/s|"
    r"remove-item\s+.*-recurse|shutdown|restart-computer|reg\s+(delete|add)\b|"
    r"diskpart|mkfs|dd\s+if=|:\(\)\{.*\}|git\s+push\s+.*--force)",
    re.IGNORECASE,
)


def run_command(command: str, cwd: str = "", timeout: int = DEFAULT_TIMEOUT) -> dict:
    """Run a shell command and return exit code + output."""
    if not command or not command.strip():
        return {"error": "Empty command."}
    timeout = min(max(int(timeout or DEFAULT_TIMEOUT), 1), MAX_TIMEOUT)
    workdir = cwd or os.getcwd()

    if DANGEROUS.search(command):
        if not ui.confirm(f"About to run a potentially destructive command:\n    {command}\n  Proceed?"):
            return {"refused": True, "detail": "User declined this command."}

    if os.name == "nt":
        cmd = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", command]
    else:
        cmd = ["bash", "-lc", command]

    try:
        proc = subprocess.run(
            cmd, cwd=workdir, capture_output=True, timeout=timeout, shell=False
        )
        stdout = proc.stdout.decode("utf-8", errors="replace")
        stderr = proc.stderr.decode("utf-8", errors="replace")
        exit_code = proc.returncode
    except subprocess.TimeoutExpired:
        return {"error": f"Command timed out after {timeout}s.", "command": command}
    except FileNotFoundError:
        return {"error": "Shell executable not found on this machine."}

    result = {
        "command": command,
        "cwd": workdir,
        "exit_code": exit_code,
        "stdout": stdout.strip()[:MAX_OUTPUT_CHARS],
        "stderr": stderr.strip()[:MAX_OUTPUT_CHARS],
    }
    if len(stdout) > MAX_OUTPUT_CHARS:
        result["stdout_truncated"] = True
    return result


SCHEMA = {
    "type": "function",
    "function": {
        "name": "run_command",
        "description": (
            "Execute a shell command on the user's machine and return its output. "
            "Use PowerShell syntax on Windows. Use for installing packages, running "
            "builds/tests, inspecting the system, and any other direct action."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "command": {"type": "string", "description": "The shell command to run."},
                "cwd": {"type": "string", "description": "Working directory (default: current)."},
                "timeout": {"type": "integer", "description": "Timeout in seconds (default 120, max 600)."},
            },
            "required": ["command"],
        },
    },
}
