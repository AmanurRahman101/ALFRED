#!/usr/bin/env python
"""ALFRED — your personal AI butler, living on this machine.

Usage:
  python alfred.py                  interactive session
  python alfred.py "make a deck"    one-shot request
  python alfred.py setup            (re)configure provider / key / model
  python alfred.py --new            start a fresh session (forget last context)
"""
from __future__ import annotations

import argparse
import sys
from datetime import datetime

from alfred_core import ui
from alfred_core.brain import Brain, BrainError
from alfred_core.config import CONFIG_PATH, load_config, save_config
from alfred_core.memory import Memory
from alfred_core.setup_wizard import run_setup
from alfred_core.tools import Registry

HELP_TEXT = """
  /help     show this list          /new    fresh session (drop context)
  /memory   show stored facts       /exit   (or Ctrl+C) leave

  Everything else you type is a request to Alfred. He can run commands,
  read/write files, use git, scaffold projects, build .pptx decks, search
  the web, open apps, and remember facts about you.
"""


def handle_slash(cmd: str, memory: Memory) -> bool:
    """True if the input was a REPL command and is fully handled."""
    name, _, rest = cmd.partition(" ")
    if name in ("/exit", "/quit", "/q"):
        raise SystemExit(0)
    if name == "/help":
        ui.info(HELP_TEXT)
    elif name == "/new":
        return "NEW_SESSION"
    elif name == "/memory":
        facts = memory.recall(limit=30)
        if not facts:
            ui.info("  (no facts stored yet)")
        for fact in facts:
            ui.info(f"  • [{fact['category']}] {fact['key']}: {fact['value']}")
    else:
        ui.warn(f"Unknown command {name}. Try /help")
    return False


def repl(cfg, memory: Memory, fresh: bool) -> None:
    registry = Registry(memory)
    brain = Brain(cfg, registry)
    history = [] if fresh else memory.load_last_session()
    if history:
        ui.info(f"  [resumed context from your last session — /new to start clean]")

    while True:
        try:
            user_text = input(ui.user_prompt()).strip()
        except (KeyboardInterrupt, EOFError):
            ui.info("\n  Alfred: Very good, shutting down. Good night.")
            break
        if not user_text:
            continue
        if user_text.startswith("/"):
            result = handle_slash(user_text, memory)
            if result == "NEW_SESSION":
                history = []
                ui.ok("Fresh session. Alfred has amnesia (the useful kind).")
            continue

        try:
            with ui.spinner("Alfred is on it..."):
                reply, history = brain.respond(history, user_text)
            ui.alfred_says(reply)
            memory.save_session(history)
        except BrainError as exc:
            ui.warn(str(exc))
        except KeyboardInterrupt:
            ui.info("  (interrupted — Alfred stands by)")


def main() -> None:
    parser = argparse.ArgumentParser(description="ALFRED — personal AI butler")
    parser.add_argument("prompt", nargs="*", help="One-shot request for Alfred.")
    parser.add_argument("--setup", action="store_true", help="Run the setup wizard.")
    parser.add_argument("--new", action="store_true", help="Start a fresh session (no last-session context).")
    parser.add_argument("--version", action="store_true")
    args = parser.parse_args()

    if args.version:
        print(f"ALFRED v{__import__('alfred_core').__version__}")
        return

    cfg = load_config()
    memory = Memory()

    # First run convenience: a key supplied via the environment gets persisted
    # to ~/.alfred/config.toml so later runs need nothing.
    if cfg.api_key and (
        not CONFIG_PATH.exists()
        or 'api_key = ""' in CONFIG_PATH.read_text(encoding="utf-8")
    ):
        save_config(cfg)

    if args.setup:
        run_setup(cfg)
        return

    if not cfg.is_configured:
        ui.warn("Alfred's brain is not connected yet (no provider/key configured).")
        if args.prompt or not sys.stdin.isatty():
            ui.info("  Run the setup wizard first:  python alfred.py setup")
            sys.exit(1)
        run_setup(cfg)
        cfg = load_config()
        return

    ui.banner(cfg.user_name)

    if args.prompt:
        registry = Registry(memory)
        brain = Brain(cfg, registry)
        history = [] if args.new else memory.load_last_session()
        try:
            with ui.spinner("Alfred is on it..."):
                reply, history = brain.respond(history, " ".join(args.prompt))
            ui.alfred_says(reply)
            memory.save_session(history)
        except BrainError as exc:
            ui.warn(str(exc))
            sys.exit(1)
        return

    repl(cfg, memory, fresh=args.new)


if __name__ == "__main__":
    main()
