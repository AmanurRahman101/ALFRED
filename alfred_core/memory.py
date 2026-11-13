"""ALFRED's persistent memory: facts about the user + last-session context."""
from __future__ import annotations

import json
import time
from pathlib import Path

from .config import HISTORY_DIR, MEMORY_PATH

MAX_FACTS = 500
MAX_SESSION_REPLAY = 20  # messages replayed from the previous session


class Memory:
    def __init__(self) -> None:
        self.facts: list[dict] = []
        self._load()

    # ---------- facts ----------

    def _load(self) -> None:
        if MEMORY_PATH.exists():
            try:
                data = json.loads(MEMORY_PATH.read_text(encoding="utf-8"))
                self.facts = data.get("facts", [])
            except Exception:
                self.facts = []

    def _save(self) -> None:
        MEMORY_PATH.parent.mkdir(parents=True, exist_ok=True)
        MEMORY_PATH.write_text(
            json.dumps({"facts": self.facts}, ensure_ascii=False, indent=2),
            encoding="utf-8",
        )

    def remember(self, key: str, value: str, category: str = "general") -> None:
        key = key.strip().lower()
        for fact in self.facts:
            if fact["key"] == key:
                fact.update(value=value, category=category, updated=time.time())
                break
        else:
            self.facts.append({"key": key, "value": value, "category": category, "updated": time.time()})
        if len(self.facts) > MAX_FACTS:
            self.facts = self.facts[-MAX_FACTS:]
        self._save()

    def forget(self, key: str) -> bool:
        before = len(self.facts)
        self.facts = [f for f in self.facts if f["key"] != key.strip().lower()]
        if len(self.facts) != before:
            self._save()
            return True
        return False

    def recall(self, query: str = "", limit: int = 20) -> list[dict]:
        query = query.strip().lower()
        if not query:
            return self.facts[-limit:]
        hits = [
            f for f in self.facts
            if query in f["key"] or query in f["value"].lower() or query in f["category"].lower()
        ]
        return hits[-limit:]

    # ---------- session transcripts ----------

    def save_session(self, messages: list[dict]) -> None:
        HISTORY_DIR.mkdir(parents=True, exist_ok=True)
        stamp = time.strftime("%Y%m%d-%H%M%S")
        try:
            (HISTORY_DIR / f"session-{stamp}.json").write_text(
                json.dumps(messages, ensure_ascii=False, indent=2), encoding="utf-8"
            )
            self._prune_sessions(keep=20)
        except Exception:
            pass  # transcript saving must never break the butler

    def load_last_session(self) -> list[dict]:
        """Replay the tail of the most recent session as context."""
        if not HISTORY_DIR.exists():
            return []
        try:
            newest = max(HISTORY_DIR.glob("session-*.json"), key=lambda p: p.stat().st_mtime)
            messages = json.loads(newest.read_text(encoding="utf-8"))
        except Exception:
            return []
        replay = []
        for msg in messages:
            if msg.get("role") in ("user", "assistant") and isinstance(msg.get("content"), str) and msg["content"]:
                replay.append({"role": msg["role"], "content": msg["content"][:4000]})
        return replay[-MAX_SESSION_REPLAY:]

    @staticmethod
    def _prune_sessions(keep: int) -> None:
        sessions = sorted(HISTORY_DIR.glob("session-*.json"), key=lambda p: p.stat().st_mtime)
        for old in sessions[:-keep]:
            old.unlink(missing_ok=True)
