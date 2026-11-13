"""Memory tools: let the model store and retrieve facts about the user."""
from __future__ import annotations

from ..memory import Memory


def make_handlers(memory: Memory):
    def remember_fact(key: str, value: str, category: str = "general") -> dict:
        if not key or not value:
            return {"error": "Both key and value are required."}
        memory.remember(key, value, category)
        return {"remembered": {"key": key, "value": value, "category": category}}

    def recall_facts(query: str = "") -> dict:
        hits = memory.recall(query)
        return {"facts": hits, "count": len(hits)}

    def forget_fact(key: str) -> dict:
        removed = memory.forget(key)
        return {"forgotten": key if removed else None, "found": removed}

    return remember_fact, recall_facts, forget_fact


def schemas() -> list[dict]:
    return [
        {
            "type": "function",
            "function": {
                "name": "remember_fact",
                "description": "Persist a durable fact about the user or their setup (preferences, ongoing projects, names). Use whenever the user shares something worth remembering long-term.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "key": {"type": "string", "description": "Short slug, e.g. 'favorite-editor'."},
                        "value": {"type": "string"},
                        "category": {"type": "string", "description": "e.g. preferences, projects, people."},
                    },
                    "required": ["key", "value"],
                },
            },
        },
        {
            "type": "function",
            "function": {
                "name": "recall_facts",
                "description": "Retrieve stored facts. Empty query returns the most recent ones.",
                "parameters": {"type": "object", "properties": {"query": {"type": "string"}}},
            },
        },
        {
            "type": "function",
            "function": {
                "name": "forget_fact",
                "description": "Delete a stored fact by its key.",
                "parameters": {"type": "object", "properties": {"key": {"type": "string"}}, "required": ["key"]},
            },
        },
    ]
