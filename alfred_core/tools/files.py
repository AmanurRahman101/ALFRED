"""File tools: read, write, list, search — the butler's desk drawers."""
from __future__ import annotations

import os
import time
from pathlib import Path

from .. import ui

READ_CAP = 200_000          # bytes per read
MAX_LIST = 400
MAX_SEARCH_HITS = 50


def read_file(path: str, start_line: int = 0, end_line: int = 0) -> dict:
    p = Path(path).expanduser()
    if not p.exists():
        return {"error": f"File not found: {p}"}
    if p.is_dir():
        return {"error": f"{p} is a directory — use list_directory."}
    try:
        text = p.read_text(encoding="utf-8", errors="replace")[:READ_CAP]
    except Exception as exc:
        return {"error": str(exc)}
    lines = text.splitlines()
    start = max(int(start_line or 0), 0)
    end = int(end_line) if end_line and int(end_line) > 0 else len(lines)
    window = lines[start:end]
    numbered = [f"{start + i + 1:6} | {line}" for i, line in enumerate(window)]
    return {"path": str(p), "total_lines": len(lines), "content": "\n".join(numbered)}


def write_file(path: str, content: str, append: bool = False) -> dict:
    p = Path(path).expanduser()
    try:
        if p.exists() and p.stat().st_size > 0 and not append:
            if not ui.confirm(f"Overwrite existing file {p}?"):
                return {"refused": True, "detail": "User declined overwrite."}
        p.parent.mkdir(parents=True, exist_ok=True)
        mode = "a" if append else "w"
        with open(p, mode, encoding="utf-8") as fh:
            fh.write(content)
    except Exception as exc:
        return {"error": str(exc)}
    return {"saved": str(p), "bytes": p.stat().st_size, "appended": bool(append)}


def list_directory(path: str = "", pattern: str = "*") -> dict:
    p = Path(path or os.getcwd()).expanduser()
    if not p.exists():
        return {"error": f"Path not found: {p}"}
    entries = []
    try:
        children = sorted(p.glob(pattern), key=lambda c: (c.is_file(), c.name.lower()))
    except Exception as exc:
        return {"error": str(exc)}
    for child in children[:MAX_LIST]:
        try:
            if child.is_dir():
                entries.append(f"[dir]  {child.name}/")
            else:
                size = child.stat().st_size
                mtime = time.strftime("%Y-%m-%d %H:%M", time.localtime(child.stat().st_mtime))
                entries.append(f"       {child.name}  ({size:,} B, {mtime})")
        except OSError:
            entries.append(f"       {child.name}  (inaccessible)")
    truncated = len(children) > MAX_LIST
    return {"path": str(p), "entries": entries, "count": len(children), "truncated": truncated}


def search_files(path: str = "", pattern: str = "**/*", content_search: str = "") -> dict:
    root = Path(path or os.getcwd()).expanduser()
    if not root.exists():
        return {"error": f"Path not found: {root}"}
    hits: list[str] = []
    try:
        candidates = [c for c in root.glob(pattern) if c.is_file()]
    except Exception as exc:
        return {"error": str(exc)}

    if not content_search:
        return {"matches": [str(c) for c in candidates[:MAX_SEARCH_HITS]], "count": len(candidates)}

    needle = content_search.lower()
    for candidate in candidates[:2000]:
        if len(hits) >= MAX_SEARCH_HITS:
            break
        if candidate.stat().st_size > 1_000_000:
            continue
        try:
            text = candidate.read_text(encoding="utf-8", errors="replace").lower()
        except Exception:
            continue
        for lineno, line in enumerate(text.splitlines(), start=1):
            if needle in line and len(hits) < MAX_SEARCH_HITS:
                hits.append(f"{candidate}:{lineno}: {line.strip()[:200]}")
    return {"matches": hits, "count": len(hits)}


SCHEMAS = [
    {
        "type": "function",
        "function": {
            "name": "read_file",
            "description": "Read a text file with line numbers. Optionally return a line range.",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "start_line": {"type": "integer", "description": "1-based first line to read (optional)."},
                    "end_line": {"type": "integer", "description": "Last line to read, inclusive (optional)."},
                },
                "required": ["path"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "write_file",
            "description": "Create or overwrite a text file (parent folders are created automatically). Use append=true to add to an existing file.",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "content": {"type": "string"},
                    "append": {"type": "boolean", "description": "Append instead of overwrite (default false)."},
                },
                "required": ["path", "content"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "list_directory",
            "description": "List a folder's contents with sizes and modification times.",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Folder to list (default: current directory)."},
                    "pattern": {"type": "string", "description": "Glob filter, e.g. '*.py' (default '*')."},
                },
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "search_files",
            "description": "Find files by glob pattern and optionally grep their contents for a string.",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Folder to search (default: current)."},
                    "pattern": {"type": "string", "description": "Glob such as '**/*.py'."},
                    "content_search": {"type": "string", "description": "Case-insensitive text to find inside matching files."},
                },
            },
        },
    },
]
