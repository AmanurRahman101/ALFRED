"""Console presentation for ALFRED — rich if available, plain fallback."""
from __future__ import annotations

import sys

try:
    from rich.console import Console
    from rich.markdown import Markdown
    from rich.panel import Panel
    from rich.text import Text

    _console = Console()
    HAS_RICH = True
except Exception:  # pragma: no cover
    HAS_RICH = False

BANNER = r"""
      ^v^                                        ^v^

             ████▄▄            ▄▄████
             ████████▄▄    ▄▄████████
             █████████ ████ █████████
             ████████▀▀    ▀▀████████
             ████▀▀            ▀▀████

    ████   ██      ██████  █████   ██████  █████ 
   ██  ██  ██      ██      ██  ██  ██      ██  ██
   ██████  ██      █████   █████   █████   ██  ██
   ██  ██  ██      ██      ██ ██   ██      ██  ██
   ██  ██  ██████  ██      ██  ██  ██████  █████ 
"""


def banner(user_name: str) -> None:
    tag = "At your service." if not user_name else f"At your service, {user_name}."
    if HAS_RICH:
        _console.print(Text(BANNER, style="bold yellow"))
        _console.print(
            f"  [gold1]{tag}[/]  [dim]· Gotham-grade butler · Win32 · /help[/dim]\n"
        )
    else:
        print(BANNER)
        print(f"  {tag}  ·  type /help for commands\n")


def user_prompt() -> str:
    return "You › "


def alfred_says(text: str) -> None:
    if HAS_RICH:
        _console.print(Panel(Markdown(text), title="ALFRED", border_style="bright_black", padding=(0, 1)))
    else:
        print(f"\nALFRED › {text}\n")


def tool_line(name: str, brief: str) -> None:
    brief = " ".join(str(brief).split())[:110]
    if HAS_RICH:
        _console.print(f"    [yellow]⚙ {name}[/yellow] [dim]{brief}[/dim]")
    else:
        print(f"    [tool] {name}: {brief}")


def info(msg: str) -> None:
    if HAS_RICH:
        _console.print(f"[dim]{msg}[/dim]")
    else:
        print(msg)


def ok(msg: str) -> None:
    if HAS_RICH:
        _console.print(f"[green]✓[/green] {msg}")
    else:
        print(f"[ok] {msg}")


def warn(msg: str) -> None:
    if HAS_RICH:
        _console.print(f"[bold red]![/bold red] {msg}")
    else:
        print(f"[!] {msg}")


def confirm(msg: str) -> bool:
    try:
        answer = input(f"  ? {msg} [y/N] ").strip().lower()
    except (EOFError, KeyboardInterrupt):
        return False
    return answer in ("y", "yes")


def spinner(text: str):
    if HAS_RICH:
        return _console.status(f"[cyan]{text}[/cyan]", spinner="dots")
    return _NullSpinner()


class _NullSpinner:
    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False
