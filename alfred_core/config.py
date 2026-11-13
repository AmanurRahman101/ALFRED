"""ALFRED configuration: provider presets, ~/.alfred/config.toml handling."""
from __future__ import annotations

import os
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

ALFRED_HOME = Path(os.environ.get("ALFRED_HOME", str(Path.home() / ".alfred")))
CONFIG_PATH = ALFRED_HOME / "config.toml"
MEMORY_PATH = ALFRED_HOME / "memory.json"
HISTORY_DIR = ALFRED_HOME / "history"

# OpenAI-compatible chat-completions providers. Any of these works with the
# same client code; users can also point base_url at anything compatible.
PROVIDERS: dict[str, dict] = {
    "meta": {
        "label": "Meta Model API (Muse Spark / Muse Wonder)",
        "base_url": "https://api.meta.ai/v1",
        "model": "muse-spark-1.3-contributor",
        "key_env": "META_MODEL_API_KEY",
    },
    "baseten": {
        "label": "Baseten (DeepSeek, Llama, Qwen & more)",
        "base_url": "https://inference.baseten.co/v1",
        "model": "meta-models/muse-spark-open-1026",
        "key_env": "BASETEN_API_KEY",
    },
    "zai": {
        "label": "Z.ai (GLM)",
        "base_url": "https://api.z.ai/api/paas/v4",
        "model": "glm-4.6",
        "key_env": "ZAI_API_KEY",
    },
    "openai": {
        "label": "OpenAI",
        "base_url": "https://api.openai.com/v1",
        "model": "gpt-4.1",
        "key_env": "OPENAI_API_KEY",
    },
    "openrouter": {
        "label": "OpenRouter (100+ models, one key)",
        "base_url": "https://openrouter.ai/api/v1",
        "model": "anthropic/claude-sonnet-4",
        "key_env": "OPENROUTER_API_KEY",
    },
    "groq": {
        "label": "Groq (very fast, free tier)",
        "base_url": "https://api.groq.com/openai/v1",
        "model": "llama-3.3-70b-versatile",
        "key_env": "GROQ_API_KEY",
    },
    "ollama": {
        "label": "Ollama (local, free, no key)",
        "base_url": "http://localhost:11434/v1",
        "model": "llama3.2",
        "key_env": "",
    },
}


@dataclass
class Config:
    provider: str = "zai"
    api_key: str = ""
    model: str = ""
    base_url: str = ""
    user_name: str = ""          # how Alfred should address you
    confirm_dangerous: bool = True
    max_tool_steps: int = 50
    gmail_address: str = ""      # [gmail] section (Rust edition owns these tools)
    gmail_app_password: str = ""

    @property
    def resolved_base_url(self) -> str:
        if self.base_url:
            return self.base_url.rstrip("/")
        return str(PROVIDERS.get(self.provider, {}).get("base_url", "")).rstrip("/")

    @property
    def resolved_model(self) -> str:
        if self.model:
            return self.model
        return str(PROVIDERS.get(self.provider, {}).get("model", ""))

    @property
    def is_configured(self) -> bool:
        # Ollama needs no key; everything else does.
        needs_key = bool(PROVIDERS.get(self.provider, {}).get("key_env"))
        return bool(self.resolved_base_url and self.resolved_model) and (bool(self.api_key) or not needs_key)


def load_config() -> Config:
    """Load config.toml, then let environment variables fill any gaps."""
    cfg = Config()
    file_data: dict = {}
    if CONFIG_PATH.exists():
        try:
            with open(CONFIG_PATH, "rb") as fh:
                file_data = tomllib.load(fh)
        except Exception:
            file_data = {}
    data: dict = file_data.get("brain", {})
    cfg.provider = str(data.get("provider", cfg.provider)).lower()
    cfg.base_url = str(data.get("base_url", "") or "")
    cfg.model = str(data.get("model", "") or "")
    cfg.user_name = str(data.get("user_name", "") or "")
    cfg.confirm_dangerous = bool(data.get("confirm_dangerous", True))
    cfg.max_tool_steps = int(data.get("max_tool_steps", 25))

    key_env = PROVIDERS.get(cfg.provider, {}).get("key_env", "")
    cfg.api_key = os.environ.get(key_env, "") or os.environ.get("ALFRED_API_KEY", "") or str(data.get("api_key", "") or "")

    # Gmail credentials (Rust edition section); kept on the instance for reference.
    cfg.gmail_address = str(file_data.get("gmail", {}).get("address", "") or "")
    cfg.gmail_app_password = str(file_data.get("gmail", {}).get("app_password", "") or "")
    return cfg


def save_config(cfg: Config) -> None:
    ALFRED_HOME.mkdir(parents=True, exist_ok=True)
    lines = [
        "# ALFRED configuration — edited by hand or via `python alfred.py setup`",
        "[brain]",
        f'provider = "{cfg.provider}"',
        f'model = "{cfg.model}"',
        f'base_url = "{cfg.base_url}"',
        f'user_name = "{cfg.user_name}"',
        f"confirm_dangerous = {'true' if cfg.confirm_dangerous else 'false'}",
        f"max_tool_steps = {cfg.max_tool_steps}",
        "",
        "# Store your API key here (or set the provider's key as an env var instead):",
        f'api_key = "{cfg.api_key}"',
        "",
    ]
    # Preserve the Rust edition's [gmail] section so Python saves don't drop it.
    if CONFIG_PATH.exists():
        try:
            with open(CONFIG_PATH, "rb") as fh:
                gmail = tomllib.load(fh).get("gmail", {})
            if gmail:
                lines += [
                    "",
                    "[gmail]",
                    f'address = "{gmail.get("address", "")}"',
                    f'app_password = "{gmail.get("app_password", "")}"',
                    "",
                ]
        except Exception:
            pass
    CONFIG_PATH.write_text("\n".join(lines), encoding="utf-8")
