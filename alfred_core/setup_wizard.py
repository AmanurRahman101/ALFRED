"""First-run setup: pick a provider, paste a key, test, save."""
from __future__ import annotations

from . import ui
from .brain import check_connection
from .config import CONFIG_PATH, PROVIDERS, Config, save_config


def run_setup(cfg: Config) -> Config:
    ui.info("Setting up your butler. You can re-run this any time with `python alfred.py setup`.\n")
    ui.info("Which cloud brain should power ALFRED?\n")
    keys = list(PROVIDERS.keys())
    for i, key in enumerate(keys, start=1):
        ui.info(f"  {i}. {PROVIDERS[key]['label']}  [dim]default model: {PROVIDERS[key]['model']}[/dim]")

    raw = input("\nChoice [1]: ").strip() or "1"
    try:
        provider = keys[int(raw) - 1]
    except (ValueError, IndexError):
        provider = keys[0]

    preset = PROVIDERS[provider]
    cfg.provider = provider
    cfg.base_url = preset["base_url"]
    cfg.model = preset["model"]

    if preset["key_env"]:
        ui.info(f"\nPaste your API key for {preset['label']} (it is stored locally in ~/.alfred/config.toml):")
        cfg.api_key = input("key › ").strip()
    else:
        cfg.api_key = ""

    ui.info(f"\nModel to use [{cfg.model}] (Enter to keep): ")
    override = input("model › ").strip()
    if override:
        cfg.model = override

    ui.info("\nWhat should Alfred call you? (Enter to skip): ")
    cfg.user_name = input("name › ").strip()

    ui.info("\nTesting the connection...")
    good, detail = check_connection(cfg)
    if good:
        ui.ok(detail)
    else:
        ui.warn(detail)
        ui.info("Saved anyway — fix the key/model later and test with `python alfred.py setup`.")

    save_config(cfg)
    ui.ok(f"Configuration saved to {CONFIG_PATH}")
    return cfg
