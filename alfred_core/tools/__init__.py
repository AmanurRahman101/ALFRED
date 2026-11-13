"""Tool registry — every skill Alfred knows, wired to its schema and handler."""
from __future__ import annotations

import json

from .. import ui
from ..memory import Memory
from . import files, git_tools, memory_tools, projects, pptx_tool, shell, system, web


class Registry:
    def __init__(self, memory: Memory) -> None:
        self._handlers: dict[str, callable] = {}
        self._schemas: list[dict] = []

        self._add(shell.SCHEMA, shell.run_command)
        for schema, handler in zip(files.SCHEMAS, [files.read_file, files.write_file, files.list_directory, files.search_files]):
            self._add(schema, handler)
        self._add(git_tools.SCHEMA, git_tools.git)
        self._add(projects.SCHEMA, projects.create_project)
        self._add(pptx_tool.SCHEMA, pptx_tool.make_presentation)
        for schema, handler in zip(web.SCHEMAS, [web.web_search, web.fetch_url]):
            self._add(schema, handler)
        for schema, handler in zip(system.SCHEMAS, [system.open_app_or_url, system.system_info]):
            self._add(schema, handler)
        remember, recall, forget = memory_tools.make_handlers(memory)
        for schema, handler in zip(memory_tools.schemas(), [remember, recall, forget]):
            self._add(schema, handler)

    def _add(self, schema: dict, handler: callable) -> None:
        name = schema["function"]["name"]
        self._handlers[name] = handler
        self._schemas.append(schema)

    @property
    def schemas(self) -> list[dict]:
        return self._schemas

    def execute(self, name: str, arguments_json: str) -> str:
        """Run a tool call; always returns a JSON string (errors included)."""
        if name not in self._handlers:
            return json.dumps({"error": f"Unknown tool '{name}'."})
        try:
            args = json.loads(arguments_json) if arguments_json and arguments_json.strip() else {}
        except json.JSONDecodeError as exc:
            return json.dumps({"error": f"Bad tool arguments (invalid JSON): {exc}"})
        if not isinstance(args, dict):
            return json.dumps({"error": "Tool arguments must be a JSON object."})

        try:
            result = self._handlers[name](**args)
        except TypeError as exc:
            result = {"error": f"Wrong arguments for {name}: {exc}"}
        except Exception as exc:  # a butler never crashes the house
            result = {"error": f"{type(exc).__name__}: {exc}"}
        return json.dumps(result, ensure_ascii=False, default=str)

    @staticmethod
    def brief(name: str, arguments_json: str) -> str:
        """Short human-readable hint of what a tool call is doing."""
        try:
            args = json.loads(arguments_json or "{}")
        except Exception:
            args = {}
        for key in ("command", "path", "query", "url", "target", "name", "operation", "title"):
            if key in args:
                value = str(args[key])
                return value[:100]
        return json.dumps(args)[:100]
