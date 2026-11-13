# Vendored portable-pty

Source: https://github.com/herdrdev/herdr (`vendor/portable-pty`, Apache-2.0 project)
Upstream crate: wezterm/portable-pty 0.9.0 (MIT, see `LICENSE.md`)

ALFRED vendors this copy instead of the crates.io release because herdr's
patches harden the Windows ConPTY launch path:

- `0001 control ConPTY loading` — never load a bare `conpty.dll` from `PATH`;
  use the system ConPTY exports or an explicitly verified bundle.
- `0002 expose Windows raw command tails` — allow `cmd.exe /c` command tails
  without argv re-quoting.
- `0003 reject malformed Windows environments` — drop registry entries that
  cannot form a valid `name=value\0` environment record.

These matter for ALFRED because it spawns coding-agent CLIs inside ConPTY on
Windows. Keep this directory in sync with the upstream patch notes when
upgrading.

No other herdr code is copied. The agent state model, detection rules, and
pane API in `src/gui/agents.rs` are an independent Rust implementation of the
behavior documented at herdr.dev.
