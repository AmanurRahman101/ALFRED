# ALFRED — your personal AI butler 🦇

An agent that lives on your machine. Not a chatbot: Alfred **acts** — runs commands,
works with files, drives git, scaffolds projects, builds PowerPoint decks, searches
the web, reads/sends Gmail, screenshots, clipboard, desktop notifications, drives
other CLI coding agents, and remembers facts about you between sessions.

**Core: Rust** (`alfred.exe`). The original Python edition (`alfred.py`) is kept
working as a fallback — same config, same memory files.

```
      ^v^
        [bow tie]
ALFRED — at your service
```

## Setup (once)

```powershell
cargo build --release        # produces target\release\alfred.exe
.\target\release\alfred.exe setup
```

The wizard asks which cloud brain to use, pastes your API key (stored locally in
`~/.alfred/config.toml`), and tests the connection. Keys can also come from env vars.

**Supported providers** (any OpenAI-compatible endpoint):

| Provider | Key env | Notes |
|----------|---------|-------|
| Meta Model API | `META_MODEL_API_KEY` | Muse Spark / Wonder — key from [dev.meta.ai](https://dev.meta.ai) |
| Baseten | `BASETEN_API_KEY` | Hackathon keys: model must be activated in the dashboard first |
| Z.ai (GLM) | `ZAI_API_KEY` | `glm-4.6` |
| OpenAI | `OPENAI_API_KEY` | |
| OpenRouter | `OPENROUTER_API_KEY` | one key, hundreds of models |
| Groq | `GROQ_API_KEY` | fast, free tier |
| Ollama | — | local & free |

## Daily use

```powershell
alfred                      # interactive session (resumes last conversation)
alfred --new                # fresh session
alfred "make a 5-slide deck about Mars colonization"
alfred setup                # reconfigure
alfred --selftest           # offline tool test (no cloud needed)
```

REPL commands: `/help` `/memory` `/new` `/exit`

## What Alfred can do — 35 tools

| Area | Tools |
|------|-------|
| Machine | `run_command` (PowerShell/bash), `open_app_or_url`, `system_info`, `list_processes`, `kill_process` (confirm-first) |
| GUI (computer use) | `move_mouse`, `click`, `type_text`, `press_keys`, `scroll`, `list_windows`, `focus_window` — pair with `take_screenshot` |
| Delegation | `delegate_task` (background jobs to claude/codex/opencode/zcode/gemini/grok/muse/antigravity/aider; desktop+voice report on completion), `check_jobs` |
| Files | `read_file`, `write_file`, `list_directory`, `search_files` |
| Code | `git` (status/commit/push/...), `create_project` (python/node/static_web) |
| Documents | `make_presentation` (.pptx, pure Rust, 16:9 navy/gold) |
| Web | `web_search` (keyless DuckDuckGo), `fetch_url` |
| Desktop | `clipboard_get/set`, `take_screenshot`, `notify` (Windows balloon) |
| Gmail | `gmail_send`, `gmail_list`, `gmail_read` (IMAP/SMTP + app password) |
| Voice | `speak` (offline Windows TTS), `listen` (offline mic dictation, experimental) |
| You | `remember_fact` / `recall_facts` / `forget_fact` — persists in `~/.alfred/memory.json` |

## Voice

Alfred talks and listens — fully offline via Windows' built-in speech engine, no
cloud audio, no keys.

```text
/voice            toggle spoken replies (auto-speak every answer)
/voice list       show installed voices
/voice name <n>   pick a voice (persisted)
/voice rate <n>   speech rate -10..10 (persisted)
/say              push-to-talk: speak, he transcribes and answers
```

Or just ask: *"say good evening"*, *"listen to me"*. Config lives in
`~/.alfred/config.toml`:

```toml
[voice]
speak_replies = false
voice_name = ""
voice_rate = 0
```

## Gmail one-time setup

1. Enable 2-Step Verification on the Google account
2. Create an App Password: [myaccount.google.com/apppasswords](https://myaccount.google.com/apppasswords)
3. Add to `~/.alfred/config.toml`:

```toml
[gmail]
address = "you@gmail.com"
app_password = "abcd efgh ijkl mnop"
```

## Safety

Destructive commands (`rm -rf`, `Remove-Item -Recurse`, force-push, `taskkill`...)
ask for confirmation first — toggle `confirm_dangerous` in `~/.alfred/config.toml`.
Overwrites of non-empty files ask too.

## Layout

```
src/                        Rust butler
  main.rs                   entry, REPL, setup wizard, selftest
  brain.rs                  cloud tool-calling loop (the mind)
  config.rs                 providers + ~/.alfred/config.toml
  memory.rs                 facts + session transcripts
  ui.rs                     Batman/gold banner with bow tie
  tools/                    the 24 skills
alfred.py + alfred_core/    original Python edition (fallback)
tests/smoke_test.py         Python-edition tool test
scripts/activate_baseten.py wake a deactivated Baseten model
```

Build artifacts live outside OneDrive: `C:\Users\rahma\.alfred-build\target`.

## Roadmap ideas

Voice in/out · background scheduled tasks · your own skills as new tools ·
richer memory (embeddings) · tray icon · MCP client support.
