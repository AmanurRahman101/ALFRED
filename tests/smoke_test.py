"""Smoke test: exercise every ALFRED tool directly (no cloud brain needed)."""
from __future__ import annotations

import json
import os
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from alfred_core.memory import Memory
from alfred_core.tools import Registry

PASS, FAIL = "✓", "✗"
results: list[tuple[str, bool, str]] = []


def check(name: str, ok: bool, detail: str = "") -> None:
    results.append((name, ok, detail))
    print(f"  {PASS if ok else FAIL} {name}" + (f"  — {detail}" if detail else ""))


def run(reg: Registry, tool: str, **args):
    out = reg.execute(tool, json.dumps(args))
    return json.loads(out)


def main() -> int:
    # sandbox so we don't litter the project
    sandbox = Path(tempfile.mkdtemp(prefix="alfred-smoke-"))
    os.chdir(sandbox)
    (sandbox / "sample.txt").write_text("hello world\nalfred was here\n", encoding="utf-8")

    memory = Memory()
    reg = Registry(memory)
    check("registry built", len(reg.schemas) == 15, f"{len(reg.schemas)} tools registered")

    # shell
    r = run(reg, "run_command", command="echo butler-online")
    check("run_command echoes", r.get("exit_code") == 0 and "butler-online" in r.get("stdout", ""), r.get("stdout", r.get("error", ""))[:60])

    # files
    r = run(reg, "write_file", path="notes/todo.md", content="# Buy milk\n- [ ] call the bank\n")
    check("write_file creates nested path", "saved" in r, r.get("saved", r.get("error", "")))
    r = run(reg, "read_file", path="notes/todo.md")
    check("read_file returns content", "Buy milk" in r.get("content", ""), "")
    r = run(reg, "list_directory", path=".")
    check("list_directory", any("sample.txt" in e for e in r.get("entries", [])), "")
    r = run(reg, "search_files", path=".", pattern="**/*.md", content_search="bank")
    check("search_files greps content", r.get("count", 0) >= 1, f"{r.get('count')} hit(s)")

    # dangerous-command guard (non-interactive: confirm() returns False on EOF)
    r = run(reg, "run_command", command="Remove-Item ./x -Recurse -Force")
    check("dangerous command asks first", r.get("refused") is True, "declined non-interactively")

    # git
    r = run(reg, "git", operation="init", cwd=str(sandbox))
    check("git init", r.get("exit_code") == 0, r.get("output", r.get("error_output", ""))[:60])
    r = run(reg, "git", operation="add", args="-A", cwd=str(sandbox))
    r = run(reg, "git", operation="commit", args="smoke test commit", cwd=str(sandbox))
    check("git commit", r.get("exit_code") == 0, r.get("output", r.get("error_output", ""))[:60])

    # projects
    r = run(reg, "create_project", name="demo-app", template="python", git_init=False)
    check("create_project python", Path(r.get("project_root", ""), "main.py").exists(), r.get("project_root", r.get("error", "")))

    # pptx
    r = run(reg, "make_presentation",
            file_path="decks/alfred-demo.pptx",
            title="ALFRED Demo Deck",
            subtitle="Built by the butler, on your machine",
            slides=[
                {"title": "What is ALFRED?", "bullets": ["A personal AI butler", "Lives on your PC", "Acts, not chats"]},
                {"title": "Skills", "bullets": ["Shell & files", "Git & projects", "PowerPoint & web"], "notes": "Mention the tool loop."},
            ])
    check("make_presentation", Path(r.get("saved", "")).exists(), f"{r.get('slides')} slides")

    # system
    r = run(reg, "system_info")
    check("system_info", "os" in r and "Windows" in r.get("os", ""), r.get("os", "")[:40])

    # memory
    r = run(reg, "remember_fact", key="test-key", value="alfred rocks", category="tests")
    check("remember_fact", r.get("remembered", {}).get("key") == "test-key", "")
    r = run(reg, "recall_facts", query="test")
    check("recall_facts", r.get("count", 0) >= 1, f"{r.get('count')} fact(s)")
    r = run(reg, "forget_fact", key="test-key")
    check("forget_fact", r.get("found") is True, "")

    failures = [name for name, ok, _ in results if not ok]
    print(f"\n  {len(results) - len(failures)}/{len(results)} passed"
          + (f"  — FAILED: {failures}" if failures else "  — all tools operational."))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
