"""git tool — version control without leaving the chat."""
from __future__ import annotations

import os
import subprocess

OPERATIONS = (
    "status add commit push pull fetch log diff branch checkout init remote stash"
).split()


def git(operation: str, args: str = "", cwd: str = "") -> dict:
    op = (operation or "").strip().lower()
    if op not in OPERATIONS:
        return {"error": f"Unsupported operation '{op}'. Choose one of: {', '.join(OPERATIONS)}."}

    workdir = cwd or os.getcwd()

    # commit is special: a bare message must become `-m`, flags pass through
    if op == "commit":
        if not args or not args.strip():
            return {"error": "Commit needs a message in 'args', e.g. args='Add login page'."}
        if args.lstrip().startswith("-"):
            import shlex
            try:
                git_args = shlex.split(args)
            except ValueError:
                git_args = args.split()
        else:
            git_args = ["-m", args]
        cmd = ["git", "commit"] + git_args
    else:
        cmd = ["git", op] + (args.split() if isinstance(args, str) else list(args))

    try:
        proc = subprocess.run(cmd, cwd=workdir, capture_output=True, timeout=120)
    except FileNotFoundError:
        return {"error": "git is not installed or not on PATH."}
    except subprocess.TimeoutExpired:
        return {"error": "git command timed out."}

    stdout = proc.stdout.decode("utf-8", errors="replace").strip()
    stderr = proc.stderr.decode("utf-8", errors="replace").strip()
    result = {"command": " ".join(cmd), "exit_code": proc.returncode, "cwd": workdir}
    if stdout:
        result["output"] = stdout[:6000]
    if stderr:
        result["error_output"] = stderr[:3000]
    return result


SCHEMA = {
    "type": "function",
    "function": {
        "name": "git",
        "description": (
            "Run a git operation in a repository: status, add, commit, push, pull, "
            "fetch, log, diff, branch, checkout, init, remote, stash. "
            "For commit, pass the message via 'args'."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "operation": {"type": "string", "enum": OPERATIONS},
                "args": {"type": "string", "description": "Extra arguments, e.g. a commit message or a branch name."},
                "cwd": {"type": "string", "description": "Repository path (default: current directory)."},
            },
            "required": ["operation"],
        },
    },
}
