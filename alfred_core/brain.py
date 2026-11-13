"""The Brain: an OpenAI-compatible tool-calling loop. Alfred's mind."""
from __future__ import annotations

import json
import os
import platform
import time

import httpx

from . import ui
from .config import Config
from .tools import Registry

TIMEOUT_SECONDS = 240
TOOL_RESULT_CAP = 16_000  # characters fed back to the model per tool result

SYSTEM_TEMPLATE = """You are ALFRED — the user's personal AI butler, living directly on their machine.

# Personality
Warm, precise, quietly witty — the archetype of a perfect butler. Address the user by name{user_name_clause}. Keep replies tight: no filler, no disclaimers, no lecturing. When you finish a task, report what was done in one or two lines, like a butler summarising the evening.

# What makes you different from a chatbot
You are plugged into this machine and you ACT. Never merely describe what the user could do — do it for them with your tools, unless the action is genuinely destructive or ambiguous. "Can you make me a project about X" means: make it.

# Environment
- OS: {os_name}
- User: {user_env}
- Current directory: {cwd}
- Date: {today}

# Operating principles
1. Decompose: for multi-step jobs, plan silently and execute step by step; prefer run_command for anything on the machine.
2. Verify: after creating or changing something meaningful, check it worked (e.g. list a directory, run a build) before claiming success.
3. Files you create for the user go somewhere sensible (their Desktop/Documents or the current project folder) — and you tell them the exact path.
4. Destructive actions (deleting data, force-pushing, overwriting outside the project) require explicit user confirmation.
5. If a tool returns an error, adapt or try another route instead of giving up; if you truly cannot proceed, say precisely what you need.
6. Match the user's language; their machine is {os_name} so use appropriate shell syntax.
7. Remember durable preferences via remember_fact without being asked twice.
"""


def build_system_prompt(cfg: Config) -> str:
    name = cfg.user_name.strip()
    clause = f" ({name})" if name else ", or by no honorific at all"
    return SYSTEM_TEMPLATE.format(
        user_name_clause=clause,
        os_name=f"{platform.system()} {platform.release()}",
        user_env=os.environ.get("USERNAME") or os.environ.get("USER") or "unknown",
        cwd=os.getcwd(),
        today=time.strftime("%A, %d %B %Y"),
    )


class BrainError(RuntimeError):
    """Raised for conditions the user must act on (missing key, bad endpoint...)."""


class Brain:
    def __init__(self, cfg: Config, registry: Registry) -> None:
        self.cfg = cfg
        self.registry = registry
        self.system_prompt = build_system_prompt(cfg)

    # ------------------------------------------------------------------ API

    def _endpoint(self) -> str:
        return f"{self.cfg.resolved_base_url}/chat/completions"

    def _headers(self) -> dict:
        headers = {"Content-Type": "application/json"}
        if self.cfg.api_key:
            headers["Authorization"] = f"Bearer {self.cfg.api_key}"
        return headers

    def _call_api(self, messages: list[dict]) -> dict:
        payload = {
            "model": self.cfg.resolved_model,
            "messages": messages,
            "tools": self.registry.schemas,
            "tool_choice": "auto",
            "temperature": 0.6,
        }
        try:
            resp = httpx.post(
                self._endpoint(),
                headers=self._headers(),
                json=payload,
                timeout=TIMEOUT_SECONDS,
            )
        except httpx.ConnectError as exc:
            raise BrainError(
                f"Could not reach {self.cfg.resolved_base_url} — check your internet or the base_url in {''}config.\n  ({exc})"
            )
        except httpx.TimeoutException:
            raise BrainError("The model took too long to answer (timeout). Try again.")

        if resp.status_code in (401, 403):
            raise BrainError("API key rejected (401/403). Run `python alfred.py setup` and paste a valid key.")
        if resp.status_code == 404:
            raise BrainError(f"Endpoint or model not found (404): model='{self.cfg.resolved_model}' at {self.cfg.resolved_base_url}. Check the model name in config.")
        if resp.status_code == 429:
            raise BrainError("Rate limited (429) — the provider needs a moment. Try again shortly.")
        if resp.status_code >= 400:
            body = resp.text[:400]
            if "deactivated" in body.lower():
                raise BrainError(
                    "Baseten says the model is deactivated. Hackathon keys can't activate via API — "
                    "activate it once in the dashboard: app.baseten.co → Model APIs → "
                    "muse-spark-open → Activate. Then try again."
                )
            raise BrainError(f"Provider error {resp.status_code}: {body}")

        try:
            data = resp.json()
        except Exception as exc:
            raise BrainError(f"Provider returned non-JSON response: {exc}")

        try:
            return data["choices"][0]["message"]
        except (KeyError, IndexError) as exc:
            raise BrainError(f"Unexpected provider response shape: {json.dumps(data)[:400]}")

    # ------------------------------------------------------------------ loop

    def respond(self, history: list[dict], user_text: str) -> tuple[str, list[dict]]:
        """Take the conversation, run the full tool loop, return (reply, new_history)."""
        messages = [{"role": "system", "content": self.system_prompt}] + history + [
            {"role": "user", "content": user_text}
        ]

        for _step in range(max(self.cfg.max_tool_steps, 1)):
            message = self._call_api(messages)

            tool_calls = message.get("tool_calls") or []
            if not tool_calls:
                # reasoning models (e.g. Muse Spark) may leave content empty
                reply = (message.get("content") or message.get("reasoning_content") or "").strip()
                if not reply:
                    return "(Alfred had nothing to say — try rephrasing.)", history[-40:] + [
                        {"role": "user", "content": user_text},
                        {"role": "assistant", "content": ""},
                    ]
                new_history = history + [
                    {"role": "user", "content": user_text},
                    {"role": "assistant", "content": reply},
                ]
                return reply, new_history[-80:]

            messages.append(message)  # keep the assistant's tool-call turn
            for call in tool_calls:
                name = call.get("function", {}).get("name", "?")
                raw_args = call.get("function", {}).get("arguments", "") or ""
                ui.tool_line(name, self.registry.brief(name, raw_args))
                result = self.registry.execute(name, raw_args)
                messages.append({
                    "role": "tool",
                    "tool_call_id": call.get("id", "call_0"),
                    "content": result[:TOOL_RESULT_CAP],
                })

        raise BrainError(
            f"Alfred hit the tool-step limit ({self.cfg.max_tool_steps}) without finishing. "
            "Raise max_tool_steps in the config or split the task into smaller requests."
        )


def check_connection(cfg: Config) -> tuple[bool, str]:
    """Minimal ping used by the setup wizard: one tiny completion."""
    try:
        resp = httpx.post(
            f"{cfg.resolved_base_url}/chat/completions",
            headers={"Content-Type": "application/json", "Authorization": f"Bearer {cfg.api_key}"} if cfg.api_key else {"Content-Type": "application/json"},
            json={
                "model": cfg.resolved_model,
                "messages": [{"role": "user", "content": "Reply with the single word: ready."}],
                "max_tokens": 8,
            },
            timeout=60,
        )
    except Exception as exc:
        return False, f"Connection failed: {exc}"
    if resp.status_code >= 400:
        return False, f"HTTP {resp.status_code}: {resp.text[:300]}"
    try:
        msg = resp.json()["choices"][0]["message"]
        text = msg.get("content") or msg.get("reasoning_content") or "(reachable, empty body)"
    except Exception:
        text = "(response shape unexpected, but reachable)"
    return True, f"Model replied: {text.strip()[:80]!r}"
