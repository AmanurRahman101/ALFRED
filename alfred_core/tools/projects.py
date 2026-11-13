"""create_project — scaffold a fresh project, ready to build on."""
from __future__ import annotations

import os
import subprocess
from pathlib import Path

TEMPLATES = ("python", "node", "static_web", "empty")

GITIGNORE_PY = "__pycache__/\n*.pyc\n.venv/\nvenv/\n.env\n*.egg-info/\ndist/\nbuild/\n"
GITIGNORE_NODE = "node_modules/\n.env\ndist/\ncoverage/\n"

README_TMPL = "# {name}\n\nCreated by ALFRED on {date}.\n\n## Getting started\n\n{getting_started}\n"


def _readme(name: str, getting_started: str) -> str:
    return README_TMPL.format(name=name, getting_started=getting_started, date=__import__("time").strftime("%Y-%m-%d"))


def _scaffold(root: Path, template: str) -> list[str]:
    created: list[str] = []

    def w(rel: str, content: str) -> None:
        target = root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content, encoding="utf-8")
        created.append(str(target))

    if template == "python":
        w("main.py", 'def main() -> None:\n    print("Hello from ' + root.name + '!")\n\n\nif __name__ == "__main__":\n    main()\n')
        w("requirements.txt", "")
        w(".gitignore", GITIGNORE_PY)
        w("README.md", _readme(root.name, "```\npython -m venv .venv\n.venv\\Scripts\\activate\npip install -r requirements.txt\npython main.py\n```"))
    elif template == "node":
        pkg = (
            "{\n"
            f'  "name": "{root.name}",\n'
            '  "version": "0.1.0",\n'
            '  "type": "commonjs",\n'
            '  "scripts": {\n    "start": "node index.js"\n  },\n'
            '  "dependencies": {}\n'
            "}\n"
        )
        w("package.json", pkg)
        w("index.js", 'console.log("Hello from ' + root.name + '!");\n')
        w(".gitignore", GITIGNORE_NODE)
        w("README.md", _readme(root.name, "```\nnpm install\nnpm start\n```"))
    elif template == "static_web":
        w(
            "index.html",
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"UTF-8\">\n"
            f"  <title>{root.name}</title>\n  <link rel=\"stylesheet\" href=\"style.css\">\n</head>\n<body>\n"
            "  <main>\n    <h1>" + root.name + "</h1>\n    <p>Scaffolded by ALFRED.</p>\n  </main>\n"
            "  <script src=\"script.js\"></script>\n</body>\n</html>\n",
        )
        w("style.css", "body {\n  font-family: system-ui, sans-serif;\n  margin: 3rem auto;\n  max-width: 42rem;\n}\n")
        w("script.js", 'console.log("' + root.name + ' ready");\n')
        w("README.md", _readme(root.name, "Open index.html in a browser."))
    else:  # empty
        w(".gitkeep", "")
        w("README.md", _readme(root.name, "A blank canvas."))
    return created


def create_project(name: str, template: str = "python", path: str = "", git_init: bool = True) -> dict:
    name = (name or "").strip()
    if not name:
        return {"error": "Project name is required."}
    template = (template or "python").strip().lower()
    if template not in TEMPLATES:
        return {"error": f"Unknown template '{template}'. Options: {', '.join(TEMPLATES)}."}

    base = Path(path).expanduser() if path else Path.cwd()
    root = base / name
    if root.exists():
        return {"error": f"'{root}' already exists — pick another name or path."}

    root.mkdir(parents=True)
    created = _scaffold(root, template)

    git_result = None
    if git_init:
        try:
            subprocess.run(["git", "init", "-q"], cwd=root, capture_output=True, timeout=30)
            subprocess.run(["git", "add", "-A"], cwd=root, capture_output=True, timeout=30)
            subprocess.run(["git", "commit", "-q", "-m", "Initial commit (by ALFRED)"], cwd=root, capture_output=True, timeout=30)
            git_result = "initialized with an initial commit"
        except Exception as exc:
            git_result = f"git init skipped ({exc})"

    return {"project_root": str(root), "template": template, "created": created, "git": git_result}


SCHEMA = {
    "type": "function",
    "function": {
        "name": "create_project",
        "description": (
            "Scaffold a new project folder with starter files and (optionally) git. "
            "Templates: python (main.py + venv instructions), node (package.json + index.js), "
            "static_web (html/css/js), empty."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "Project / folder name."},
                "template": {"type": "string", "enum": list(TEMPLATES)},
                "path": {"type": "string", "description": "Parent folder (default: current directory)."},
                "git_init": {"type": "boolean", "description": "Run git init + initial commit (default true)."},
            },
            "required": ["name"],
        },
    },
}
