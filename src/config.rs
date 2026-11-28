//! ALFRED configuration — ~/.alfred/config.toml: [brain], [autonomy], [gmail], [voice], [telegram].

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GmailConfig {
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub app_password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceConfig {
    /// Alfred reads his replies aloud.
    #[serde(default)]
    pub speak_replies: bool,
    /// Specific SAPI / neural voice name (empty = system default).
    #[serde(default)]
    pub voice_name: String,
    /// Speech rate -10..10 (0 = normal).
    #[serde(default = "default_voice_rate")]
    pub voice_rate: i32,
    /// Speech-to-text backend: "sapi" | "whisper_local" | "groq" | "openai"
    #[serde(default = "default_stt")]
    pub stt: String,
    /// Text-to-speech backend: "edge" | "sapi" | "piper" | "openai"
    #[serde(default = "default_tts")]
    pub tts: String,
    /// Continuous wake-word listening ("Alfred, ...")
    #[serde(default)]
    pub wake_word: bool,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            speak_replies: false,
            voice_name: String::new(),
            voice_rate: 0,
            stt: default_stt(),
            tts: default_tts(),
            wake_word: false,
        }
    }
}

fn default_voice_rate() -> i32 {
    0
}
fn default_stt() -> String {
    "handy".into()
}
fn default_tts() -> String {
    "edge".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutonomyConfig {
    /// L0 (Ask all), L1 (Supervised - default), L2 (Autonomous + checkpoints), L3 (Full Auto)
    #[serde(default = "default_autonomy_level")]
    pub level: String,
    #[serde(default = "default_true")]
    pub checkpoints: bool,
    #[serde(default = "default_mission_steps")]
    pub max_steps: u32,
    #[serde(default = "default_mission_minutes")]
    pub max_minutes: u32,
}

impl Default for AutonomyConfig {
    fn default() -> Self {
        Self {
            level: default_autonomy_level(),
            checkpoints: true,
            max_steps: 100,
            max_minutes: 60,
        }
    }
}

fn default_autonomy_level() -> String {
    "L1".into()
}
fn default_mission_steps() -> u32 {
    100
}
fn default_mission_minutes() -> u32 {
    60
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub bot_token: String,
    #[serde(default)]
    pub allowed_chat_ids: Vec<i64>,
    #[serde(default = "default_autonomy_level")]
    pub max_autonomy: String,
}

impl Default for TelegramConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_token: String::new(),
            allowed_chat_ids: vec![],
            max_autonomy: "L1".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub user_name: String,
    #[serde(default = "default_true")]
    pub confirm_dangerous: bool,
    #[serde(default = "default_steps")]
    pub max_tool_steps: u32,
    #[serde(default = "default_fallbacks")]
    pub fallback: Vec<String>,
    /// Stored in the [gmail] file section, not inside [brain].
    #[serde(skip)]
    pub gmail: GmailConfig,
    /// Stored in the [voice] file section.
    #[serde(skip)]
    pub voice: VoiceConfig,
    /// Stored in the [autonomy] file section.
    #[serde(skip)]
    pub autonomy: AutonomyConfig,
    /// Stored in the [telegram] file section.
    #[serde(skip)]
    pub telegram: TelegramConfig,
    /// Per-turn runtime working directory override (not persisted).
    #[serde(skip)]
    pub working_dir: Option<PathBuf>,
}

/// On-disk shape: [brain] + [gmail] + [voice] + [autonomy] + [telegram] sections.
#[derive(Serialize, Deserialize)]
struct FileConfig {
    #[serde(default)]
    brain: Config,
    #[serde(default)]
    gmail: GmailConfig,
    #[serde(default)]
    voice: VoiceConfig,
    #[serde(default)]
    autonomy: AutonomyConfig,
    #[serde(default)]
    telegram: TelegramConfig,
}

impl Default for Config {
    fn default() -> Self {
        let p = preset("meta").unwrap();
        Self {
            provider: "meta".into(),
            api_key: String::new(),
            model: p.model.into(),
            base_url: p.base_url.into(),
            user_name: String::new(),
            confirm_dangerous: true,
            max_tool_steps: 50,
            fallback: default_fallbacks(),
            gmail: GmailConfig::default(),
            voice: VoiceConfig::default(),
            autonomy: AutonomyConfig::default(),
            telegram: TelegramConfig::default(),
            working_dir: None,
        }
    }
}

fn default_provider() -> String {
    "meta".into()
}
fn default_true() -> bool {
    true
}
fn default_steps() -> u32 {
    50
}
fn default_fallbacks() -> Vec<String> {
    vec![
        "cli:claude".into(),
        "cli:codex".into(),
        "cli:opencode".into(),
        "cli:agy".into(),
    ]
}

#[derive(Debug, Clone)]
pub struct ProviderPreset {
    pub label: &'static str,
    pub base_url: &'static str,
    pub model: &'static str,
    pub key_env: &'static str,
}

pub fn cli_binary_for(provider: &str) -> Option<&'static str> {
    match provider {
        "cli:claude" => Some("claude"),
        "cli:codex" => Some("codex"),
        "cli:opencode" => Some("opencode"),
        "cli:agy" | "cli:antigravity" => Some("agy"),
        "cli:hermes" => Some("hermes"),
        _ => None,
    }
}

pub fn providers() -> Vec<(&'static str, ProviderPreset)> {
    vec![
        (
            "cli:hermes",
            ProviderPreset {
                label: "Hermes Agent (local `hermes` CLI — no API key)",
                base_url: "cli://hermes",
                model: "hermes",
                key_env: "",
            },
        ),
        (
            "cli:claude",
            ProviderPreset {
                label: "Claude Code Subscription (local `claude` CLI — no API key)",
                base_url: "cli://claude",
                model: "sonnet",
                key_env: "",
            },
        ),
        (
            "cli:codex",
            ProviderPreset {
                label: "OpenAI Codex Subscription (local `codex` CLI — no API key)",
                base_url: "cli://codex",
                model: "o4-mini",
                key_env: "",
            },
        ),
        (
            "cli:opencode",
            ProviderPreset {
                label: "OpenCode CLI (local `opencode` CLI — no API key)",
                base_url: "cli://opencode",
                model: "opencode/iceman-free",
                key_env: "",
            },
        ),
        (
            "cli:agy",
            ProviderPreset {
                label: "Antigravity CLI (local `agy` CLI — no API key)",
                base_url: "cli://agy",
                model: "gemini-3.8-flash-low",
                key_env: "",
            },
        ),
        (
            "meta",
            ProviderPreset {
                label: "Meta Model API (Muse Spark / Muse Wonder)",
                base_url: "https://api.meta.ai/v1",
                model: "muse-spark-1.3-contributor",
                key_env: "META_MODEL_API_KEY",
            },
        ),
        (
            "baseten",
            ProviderPreset {
                label: "Baseten (DeepSeek, Llama, Qwen & more)",
                base_url: "https://inference.baseten.co/v1",
                model: "meta-models/muse-spark-open-1026",
                key_env: "BASETEN_API_KEY",
            },
        ),
        (
            "zai",
            ProviderPreset {
                label: "Z.ai (GLM)",
                base_url: "https://api.z.ai/api/paas/v4",
                model: "glm-4.6",
                key_env: "ZAI_API_KEY",
            },
        ),
        (
            "openai",
            ProviderPreset {
                label: "OpenAI",
                base_url: "https://api.openai.com/v1",
                model: "gpt-4.1",
                key_env: "OPENAI_API_KEY",
            },
        ),
        (
            "openrouter",
            ProviderPreset {
                label: "OpenRouter (100+ models, one key)",
                base_url: "https://openrouter.ai/api/v1",
                model: "anthropic/claude-sonnet-4",
                key_env: "OPENROUTER_API_KEY",
            },
        ),
        (
            "groq",
            ProviderPreset {
                label: "Groq (very fast, free tier)",
                base_url: "https://api.groq.com/openai/v1",
                model: "llama-3.3-70b-versatile",
                key_env: "GROQ_API_KEY",
            },
        ),
        (
            "ollama",
            ProviderPreset {
                label: "Ollama (local, free, no key)",
                base_url: "http://localhost:11434/v1",
                model: "llama3.2",
                key_env: "",
            },
        ),
    ]
}

pub fn preset(provider: &str) -> Option<ProviderPreset> {
    providers()
        .into_iter()
        .find(|(k, _)| *k == provider)
        .map(|(_, v)| v)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOption {
    pub provider: String,
    pub id: String,
    pub label: String,
}

impl ModelOption {
    pub fn new(
        provider: impl Into<String>,
        id: impl Into<String>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            provider: provider.into(),
            id: id.into(),
            label: label.into(),
        }
    }
}

const MODEL_CACHE_TTL_SECS: u64 = 120;

struct ModelCatalogCache {
    fetched_at: Option<std::time::Instant>,
    models: Vec<ModelOption>,
    refreshing: bool,
}

fn model_catalog_cache() -> &'static std::sync::RwLock<ModelCatalogCache> {
    static CACHE: std::sync::OnceLock<std::sync::RwLock<ModelCatalogCache>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        std::sync::RwLock::new(ModelCatalogCache {
            fetched_at: None,
            models: Vec::new(),
            refreshing: false,
        })
    })
}

fn model_refresh_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

fn static_fallback_models() -> Vec<ModelOption> {
    vec![
        // Antigravity CLI (cli:agy)
        ModelOption::new("cli:agy", "gemini-4-hydrogen-low", "Gemini 4 Hydrogen (Low) · Ultra-fast"),
        ModelOption::new("cli:agy", "gemini-4-hydrogen-medium", "Gemini 4 Hydrogen (Medium) · Fast & balanced"),
        ModelOption::new("cli:agy", "gemini-4-hydrogen-high", "Gemini 4 Hydrogen (High) · Deep reasoning"),
        ModelOption::new("cli:agy", "gemini-4-hydrogen-xhigh", "Gemini 4 Hydrogen (XHigh) · Max reasoning"),
        ModelOption::new("cli:agy", "gemini-pro-orchestrator-g1-pro", "Orchestrator (Argon) · Multi-step planning"),
        ModelOption::new("cli:agy", "gemini-3.8-flash-low", "Gemini 3.8 Flash (Low) · Ultra-fast"),
        ModelOption::new("cli:agy", "gemini-3.8-flash-medium", "Gemini 3.8 Flash (Medium) · Fast & balanced"),
        ModelOption::new("cli:agy", "gemini-3.8-flash-high", "Gemini 3.8 Flash (High) · Deep flash reasoning"),
        ModelOption::new("cli:agy", "gemini-4-argon-low", "Gemini 4 Argon (Low) · Fast frontier"),
        ModelOption::new("cli:agy", "gemini-4-argon-medium", "Gemini 4 Argon (Medium) · Balanced frontier"),
        ModelOption::new("cli:agy", "gemini-4-argon-high", "Gemini 4 Argon (High) · Max reasoning"),
        ModelOption::new("cli:agy", "claude-sonnet-5-5-low", "Claude Sonnet 5.5 (Low) · Fast coding"),
        ModelOption::new("cli:agy", "claude-sonnet-5-5-medium", "Claude Sonnet 5.5 (Medium) · Balanced coding"),
        ModelOption::new("cli:agy", "claude-sonnet-5-5-high", "Claude Sonnet 5.5 (High) · Deep coding"),
        ModelOption::new("cli:agy", "claude-opus-5-5-low", "Claude Opus 5.5 (Low) · Fast frontier"),
        ModelOption::new("cli:agy", "claude-opus-5-5-medium", "Claude Opus 5.5 (Medium) · Frontier balanced"),
        ModelOption::new("cli:agy", "claude-opus-5-5-high", "Claude Opus 5.5 (High) · Max frontier"),
        ModelOption::new("cli:agy", "gpt-oss-120b-medium", "GPT-OSS 120B (Medium) · Open weights"),
        // Claude Code CLI (cli:claude)
        ModelOption::new("cli:claude", "sonnet", "Claude Sonnet (Fast daily driver)"),
        ModelOption::new("cli:claude", "opus", "Claude Opus (Deep reasoning)"),
        ModelOption::new("cli:claude", "haiku", "Claude Haiku (Instant / lightweight)"),
        // OpenAI Codex CLI (cli:codex)
        ModelOption::new("cli:codex", "o4-mini", "OpenAI o4-mini (Fast coding)"),
        ModelOption::new("cli:codex", "o3", "OpenAI o3 (Deep reasoning)"),
        ModelOption::new("cli:codex", "gpt-4.1", "GPT-4.1 (General flagship)"),
        // Hermes Agent CLI (cli:hermes)
        ModelOption::new("cli:hermes", "hermes", "Hermes Default · Autonomous agent"),
        // OpenCode CLI (cli:opencode) — exact free models from `opencode models`
        ModelOption::new("cli:opencode", "opencode/iceman-free", "OpenCode Iceman Free · Fast & capable (Default)"),
        ModelOption::new("cli:opencode", "opencode/deepseek-v4.1-flash-free", "DeepSeek v4.1 Flash Free · Fast coding & reasoning"),
        ModelOption::new("cli:opencode", "opencode/glm-5.3-flash-free", "GLM 5.3 Flash Free · Fast multilingual & coding"),
        ModelOption::new("cli:opencode", "opencode/mimo-v2.6-flash-free", "MiMo v2.6 Flash Free · Fast general"),
        ModelOption::new("cli:opencode", "opencode/beam-free", "OpenCode Beam Free · Lightweight"),
        ModelOption::new("cli:opencode", "opencode/big-pickle", "OpenCode Big Pickle · Free frontier"),
        ModelOption::new("cli:opencode", "opencode/crouton-alpha-free", "OpenCode Crouton Alpha Free"),
        ModelOption::new("cli:opencode", "opencode/flint-40b-free", "OpenCode Flint 40B Free"),
        ModelOption::new("cli:opencode", "opencode/inkling-2-small-free", "OpenCode Inkling 2 Small Free · Instant"),
        ModelOption::new("cli:opencode", "opencode/nemotron-3.5-lightning-free", "Nemotron 3.5 Lightning Free · Ultra-fast"),
        ModelOption::new("cli:opencode", "opencode/nemotron-3.5-super-vl-free", "Nemotron 3.5 Super VL Free · Vision & reasoning"),
        // Cloud / Local APIs
        ModelOption::new("meta", "muse-spark-1.3-contributor", "Meta Muse Spark 1.3"),
        ModelOption::new("openai", "gpt-4.1", "OpenAI GPT-4.1 (API)"),
        ModelOption::new("openai", "gpt-4.1-mini", "OpenAI GPT-4.1 Mini (API · Fast)"),
        ModelOption::new("groq", "llama-3.3-70b-versatile", "Groq Llama 3.3 70B (Ultra-fast API)"),
        ModelOption::new("openrouter", "anthropic/claude-sonnet-4", "OpenRouter Claude Sonnet 4"),
        ModelOption::new("zai", "glm-4.6", "Z.ai GLM-4.6"),
        ModelOption::new("ollama", "llama3.2", "Ollama Llama 3.2 (Local)"),
    ]
}

fn run_cli_capture(bin: &str, args: &[&str], timeout_ms: u64) -> Option<String> {
    let resolved = which::which(bin).ok()?;
    let mut cmd = std::process::Command::new(&resolved);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let reader_handle = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = String::new();
        let mut r = stdout;
        let _ = r.read_to_string(&mut buf);
        buf
    });
    if let Some(stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut sink = Vec::new();
            let mut r = stderr;
            let _ = r.read_to_end(&mut sink);
        });
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = reader_handle.join().unwrap_or_default();
                return if status.success() && !out.trim().is_empty() {
                    Some(out)
                } else {
                    None
                };
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                return None;
            }
        }
    }
}

/// Parses `agy models` stdout (`<id>\t<label>` or `<id>  <label>`), ignoring status banners.
pub fn parse_agy_models_output(output: &str) -> Vec<ModelOption> {
    let mut out = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with("---")
            || line.starts_with("===")
        {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("fetching ")
            || lower.starts_with("available models")
            || lower == "id\tlabel"
            || lower == "model\tlabel"
        {
            continue;
        }
        let (id, label) = if let Some((left, right)) = line.split_once('\t') {
            (left.trim(), right.trim())
        } else if let Some((left, right)) = line.split_once("  ") {
            (left.trim(), right.trim())
        } else {
            let mut parts = line.split_whitespace();
            let first = parts.next().unwrap_or("").trim();
            if first.is_empty() || !(first.contains('-') || first.contains('/') || first.contains('.')) {
                continue;
            }
            let rest = parts.collect::<Vec<_>>().join(" ");
            let label = if rest.is_empty() { first.to_string() } else { rest };
            out.push(ModelOption::new("cli:agy", first, label));
            continue;
        };
        if id.is_empty() || id.contains(' ') {
            continue;
        }
        let clean_label = if label.is_empty() { id } else { label };
        out.push(ModelOption::new("cli:agy", id, clean_label));
    }
    dedupe_models(out)
}

fn discover_agy_models() -> Vec<ModelOption> {
    if let Some(out) = run_cli_capture("agy", &["models"], 4500) {
        let parsed = parse_agy_models_output(&out);
        if !parsed.is_empty() {
            return parsed;
        }
    }
    Vec::new()
}

/// Parses `~/.codex/models_cache.json` and optional configured default model from `config.toml`.
pub fn parse_codex_models_cache(raw_json: &str, configured_default: Option<&str>) -> Vec<ModelOption> {
    let mut out = Vec::new();
    if let Some(def) = configured_default.map(str::trim).filter(|s| !s.is_empty()) {
        out.push(ModelOption::new(
            "cli:codex",
            def,
            format!("{} · Configured default", def),
        ));
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw_json) {
        if let Some(items) = v.get("models").and_then(|m| m.as_array()) {
            for item in items {
                let vis = item.get("visibility").and_then(|x| x.as_str()).unwrap_or("list");
                if vis == "hide" {
                    continue;
                }
                let Some(slug) = item.get("slug").and_then(|x| x.as_str()).map(str::trim) else {
                    continue;
                };
                if slug.is_empty() {
                    continue;
                }
                let display = item
                    .get("display_name")
                    .and_then(|x| x.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(slug);
                let desc = item
                    .get("description")
                    .and_then(|x| x.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let label = match desc {
                    Some(d) => format!("{} · {}", display, truncate(d, 72)),
                    None => display.to_string(),
                };
                out.push(ModelOption::new("cli:codex", slug, label));
            }
        }
    }
    dedupe_models(out)
}

fn discover_codex_models() -> Vec<ModelOption> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let codex_dir = home.join(".codex");
    let configured_default = std::fs::read_to_string(codex_dir.join("config.toml"))
        .ok()
        .and_then(|raw| toml::from_str::<toml::Value>(&raw).ok())
        .and_then(|v| v.get("model").and_then(|m| m.as_str()).map(|s| s.to_string()));
    let cache_json = std::fs::read_to_string(codex_dir.join("models_cache.json")).unwrap_or_default();
    parse_codex_models_cache(&cache_json, configured_default.as_deref())
}

/// Parses `~/.claude/settings.json` for active configured Claude / gateway models.
pub fn parse_claude_settings_models(raw_json: &str) -> (Vec<ModelOption>, Option<(String, String)>) {
    let mut out = Vec::new();
    let mut gateway: Option<(String, String)> = None;
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw_json) else {
        return (out, None);
    };
    let mut push_id = |id_opt: Option<&str>, note: &str| {
        if let Some(id) = id_opt.map(str::trim).filter(|s| !s.is_empty()) {
            out.push(ModelOption::new("cli:claude", id, format!("{} ({})", id, note)));
        }
    };
    push_id(v.get("model").and_then(|x| x.as_str()), "Active in Claude settings");
    if let Some(env) = v.get("env").and_then(|x| x.as_object()) {
        push_id(
            env.get("ANTHROPIC_MODEL").and_then(|x| x.as_str()),
            "ANTHROPIC_MODEL",
        );
        push_id(
            env.get("ANTHROPIC_DEFAULT_OPUS_MODEL").and_then(|x| x.as_str()),
            "Default Opus",
        );
        push_id(
            env.get("ANTHROPIC_DEFAULT_SONNET_MODEL").and_then(|x| x.as_str()),
            "Default Sonnet",
        );
        push_id(
            env.get("ANTHROPIC_DEFAULT_HAIKU_MODEL").and_then(|x| x.as_str()),
            "Default Haiku",
        );
        if let Some(base) = env
            .get("ANTHROPIC_BASE_URL")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let token = env
                .get("ANTHROPIC_AUTH_TOKEN")
                .or_else(|| env.get("ANTHROPIC_API_KEY"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            gateway = Some((base.trim_end_matches('/').to_string(), token));
        }
    }
    (dedupe_models(out), gateway)
}

fn discover_claude_models() -> Vec<ModelOption> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let settings_path = home.join(".claude").join("settings.json");
    let raw = match std::fs::read_to_string(&settings_path) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let (mut found, gateway) = parse_claude_settings_models(&raw);
    if let Some((base, token)) = gateway {
        let url = if base.ends_with("/v1") {
            format!("{}/models", base)
        } else {
            format!("{}/v1/models", base)
        };
        if let Ok(client) = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_millis(600))
            .build()
        {
            let mut req = client.get(&url);
            if !token.is_empty() {
                req = req.bearer_auth(&token);
            }
            if let Ok(resp) = req.send() {
                if resp.status().is_success() {
                    if let Ok(v) = resp.json::<serde_json::Value>() {
                        if let Some(arr) = v.get("data").and_then(|x| x.as_array()) {
                            for item in arr.iter().take(25) {
                                if let Some(id) = item.get("id").and_then(|x| x.as_str()) {
                                    found.push(ModelOption::new(
                                        "cli:claude",
                                        id,
                                        format!("{} · Gateway model", id),
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    dedupe_models(found)
}

fn discover_opencode_models() -> Vec<ModelOption> {
    let mut out = Vec::new();
    let mut candidates = Vec::new();
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".config").join("opencode").join("opencode.json"));
    }
    if let Some(cfg_dir) = dirs::config_dir() {
        candidates.push(cfg_dir.join("opencode").join("opencode.json"));
    }
    for path in candidates {
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        for key in ["model", "small_model"] {
            if let Some(id) = v.get(key).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                out.push(ModelOption::new(
                    "cli:opencode",
                    id,
                    format!("{} · Configured OpenCode", id),
                ));
            }
        }
        if let Some(provs) = v.get("provider").and_then(|x| x.as_object()) {
            for (prov_name, prov_val) in provs {
                if let Some(models) = prov_val.get("models").and_then(|x| x.as_object()) {
                    for (m_id, m_val) in models {
                        let full_id = if m_id.contains('/') {
                            m_id.clone()
                        } else {
                            format!("{}/{}", prov_name, m_id)
                        };
                        let name = m_val
                            .get("name")
                            .and_then(|x| x.as_str())
                            .unwrap_or(&full_id)
                            .to_string();
                        out.push(ModelOption::new("cli:opencode", full_id, name));
                    }
                }
            }
        }
    }
    dedupe_models(out)
}

fn discover_ollama_models() -> Vec<ModelOption> {
    let host = std::env::var("OLLAMA_HOST").unwrap_or_else(|_| "http://127.0.0.1:11434".to_string());
    let base = if host.starts_with("http://") || host.starts_with("https://") {
        host.trim_end_matches('/').to_string()
    } else {
        format!("http://{}", host.trim_end_matches('/'))
    };
    let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_millis(550))
        .build()
    else {
        return Vec::new();
    };
    let Ok(resp) = client.get(format!("{}/api/tags", base)).send() else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(v) = resp.json::<serde_json::Value>() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(arr) = v.get("models").and_then(|x| x.as_array()) {
        for item in arr.iter().take(30) {
            if let Some(name) = item.get("name").and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                out.push(ModelOption::new("ollama", name, format!("Ollama {} (Local)", name)));
            }
        }
    }
    dedupe_models(out)
}

fn discover_http_api_models(saved_cfg: Option<&Config>) -> Vec<ModelOption> {
    let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_millis(1400))
        .build()
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (prov_key, p) in providers() {
        if p.key_env.is_empty() || p.base_url.is_empty() || p.base_url.starts_with("cli://") {
            continue;
        }
        let key = saved_cfg
            .filter(|c| c.provider == prov_key && !c.api_key.is_empty())
            .map(|c| c.api_key.clone())
            .or_else(|| std::env::var(p.key_env).ok().filter(|s| !s.trim().is_empty()));
        let Some(api_key) = key else {
            continue;
        };
        let url = format!("{}/models", p.base_url.trim_end_matches('/'));
        let Ok(resp) = client.get(&url).bearer_auth(&api_key).send() else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(v) = resp.json::<serde_json::Value>() else {
            continue;
        };
        let Some(arr) = v.get("data").and_then(|x| x.as_array()) else {
            continue;
        };
        let limit = if prov_key == "openrouter" { 30 } else { 40 };
        for item in arr.iter().take(limit) {
            let Some(id) = item.get("id").and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let name = item
                .get("name")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != id)
                .map(|n| format!("{} · {}", n, p.label))
                .unwrap_or_else(|| format!("{} ({})", id, p.label));
            out.push(ModelOption::new(prov_key, id, name));
        }
    }
    dedupe_models(out)
}

/// Deduplicates models by `(provider, id)` while preserving first-seen order.
pub fn dedupe_models(models: Vec<ModelOption>) -> Vec<ModelOption> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(models.len());
    for m in models {
        let key = (m.provider.clone(), m.id.clone());
        if seen.insert(key) {
            out.push(m);
        }
    }
    out
}

/// Merges live-discovered provider models with static defaults: providers with live entries keep
/// only their discovered catalog (unless `append_fallback` merges static entries), ensuring newly
/// added or retired models in CLIs like `cli:agy` sync cleanly.
pub fn merge_discovered_with_fallbacks(
    discovered_by_provider: Vec<(&str, Vec<ModelOption>, bool)>,
    fallbacks: Vec<ModelOption>,
) -> Vec<ModelOption> {
    let mut merged = Vec::new();
    let mut replaced_exclusive = std::collections::HashSet::new();
    for (prov, items, exclusive) in discovered_by_provider {
        if !items.is_empty() {
            if exclusive {
                replaced_exclusive.insert(prov.to_string());
            }
            merged.extend(items);
        }
    }
    for m in fallbacks {
        if replaced_exclusive.contains(&m.provider) {
            continue;
        }
        merged.push(m);
    }
    dedupe_models(merged)
}

fn load_saved_config_lightweight() -> Option<Config> {
    let path = config_path();
    let raw = std::fs::read_to_string(path).ok()?;
    let file: FileConfig = toml::from_str(&raw).ok()?;
    Some(file.brain)
}

fn discover_all_models() -> Vec<ModelOption> {
    let fallbacks = static_fallback_models();
    let saved_cfg = load_saved_config_lightweight();
    let (agy, codex, claude, opencode, ollama, http_apis) = std::thread::scope(|s| {
        let h_agy = s.spawn(discover_agy_models);
        let h_codex = s.spawn(discover_codex_models);
        let h_claude = s.spawn(discover_claude_models);
        let h_opencode = s.spawn(discover_opencode_models);
        let h_ollama = s.spawn(discover_ollama_models);
        let h_http = s.spawn(|| discover_http_api_models(saved_cfg.as_ref()));
        (
            h_agy.join().unwrap_or_default(),
            h_codex.join().unwrap_or_default(),
            h_claude.join().unwrap_or_default(),
            h_opencode.join().unwrap_or_default(),
            h_ollama.join().unwrap_or_default(),
            h_http.join().unwrap_or_default(),
        )
    });
    let mut entries: Vec<(&str, Vec<ModelOption>, bool)> = vec![
        ("cli:agy", agy, true),
        ("cli:codex", codex, false),
        ("cli:claude", claude, false),
        ("cli:opencode", opencode, false),
        ("ollama", ollama, false),
    ];
    let mut all = merge_discovered_with_fallbacks(entries.drain(..).collect(), fallbacks);
    all.extend(http_apis);
    dedupe_models(all)
}

/// Spawns a non-blocking background refresh of the model catalog when stale or empty.
pub fn warm_model_catalog_async() {
    if cfg!(test) {
        return;
    }
    if let Ok(mut guard) = model_catalog_cache().write() {
        if guard.refreshing {
            return;
        }
        guard.refreshing = true;
    } else {
        return;
    }
    std::thread::spawn(|| {
        let _ = refresh_models_catalog();
    });
}

/// Forces a synchronous re-scan of local CLIs, configs, and configured model APIs.
pub fn refresh_models_catalog() -> Vec<ModelOption> {
    if cfg!(test) {
        return static_fallback_models();
    }
    let _serial = model_refresh_lock().lock();
    let fresh = discover_all_models();
    if let Ok(mut guard) = model_catalog_cache().write() {
        guard.fetched_at = Some(std::time::Instant::now());
        guard.models = fresh.clone();
        guard.refreshing = false;
    }
    fresh
}

fn cached_models() -> Vec<ModelOption> {
    if cfg!(test) {
        return static_fallback_models();
    }
    if let Ok(guard) = model_catalog_cache().read() {
        if let Some(fetched) = guard.fetched_at {
            let fresh_enough =
                fetched.elapsed() < std::time::Duration::from_secs(MODEL_CACHE_TTL_SECS);
            if !fresh_enough && !guard.refreshing {
                drop(guard);
                warm_model_catalog_async();
                if let Ok(r) = model_catalog_cache().read() {
                    if !r.models.is_empty() {
                        return r.models.clone();
                    }
                }
            } else if !guard.models.is_empty() {
                return guard.models.clone();
            }
        }
    }
    refresh_models_catalog()
}

/// Sorts `models` so models belonging to `active_provider` appear first, preserving relative order.
pub fn sort_models_for_provider(models: Vec<ModelOption>, active_provider: &str) -> Vec<ModelOption> {
    let mut primary = Vec::new();
    let mut others = Vec::new();
    for m in models {
        if m.provider == active_provider {
            primary.push(m);
        } else {
            others.push(m);
        }
    }
    primary.extend(others);
    primary
}

/// Catalog of selectable models across CLI subscription brains and HTTP APIs.
/// Uses cached dynamic discovery and places models for `active_provider` first.
pub fn models_for_provider(active_provider: &str) -> Vec<ModelOption> {
    sort_models_for_provider(cached_models(), active_provider)
}

pub fn alfred_home() -> PathBuf {
    if let Ok(p) = std::env::var("ALFRED_HOME") {
        return PathBuf::from(p);
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".alfred")
}

pub fn config_path() -> PathBuf {
    alfred_home().join("config.toml")
}

pub fn memory_path() -> PathBuf {
    alfred_home().join("memory.json")
}

pub fn history_dir() -> PathBuf {
    alfred_home().join("history")
}

impl Config {
    pub fn load() -> Result<Self> {
        let path = config_path();
        if path.exists() {
            let raw = std::fs::read_to_string(&path).context("reading config.toml")?;
            let file: FileConfig = toml::from_str(&raw).context("parsing config.toml")?;
            let mut cfg = file.brain;
            cfg.gmail = file.gmail;
            cfg.voice = file.voice;
            // Never start with voice mode enabled by default; only enable when user activates /voice
            cfg.voice.speak_replies = false;
            cfg.autonomy = file.autonomy;
            cfg.telegram = file.telegram;
            // environment fills gaps (provider key first, then generic)
            if let Some(p) = preset(&cfg.provider) {
                if !p.key_env.is_empty() {
                    if let Ok(v) = std::env::var(p.key_env) {
                        if cfg.api_key.is_empty() {
                            cfg.api_key = v;
                        }
                    }
                }
            }
            if cfg.api_key.is_empty() {
                if let Ok(v) = std::env::var("ALFRED_API_KEY") {
                    cfg.api_key = v;
                }
            }
            Ok(cfg)
        } else {
            Ok(Self::default_with_provider())
        }
    }

    /// Defaults matching the fresh-install experience.
    pub fn default_with_provider() -> Self {
        let mut cfg = Self::default();
        if let Some(p) = preset(&cfg.provider) {
            if !p.key_env.is_empty() {
                if let Ok(v) = std::env::var(p.key_env) {
                    cfg.api_key = v;
                }
            }
        }
        // If no HTTP API key is present, automatically select the first installed CLI subscription brain.
        if cfg.api_key.is_empty() {
            for cli_prov in ["cli:claude", "cli:codex", "cli:opencode", "cli:agy"] {
                if let Some(bin) = cli_binary_for(cli_prov) {
                    if which::which(bin).is_ok() {
                        if let Some(pr) = preset(cli_prov) {
                            cfg.provider = cli_prov.into();
                            cfg.base_url = pr.base_url.into();
                            cfg.model = pr.model.into();
                            break;
                        }
                    }
                }
            }
        }
        cfg
    }

    pub fn save(&self) -> Result<()> {
        let path = config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut persisted_voice = self.voice.clone();
        persisted_voice.speak_replies = false;
        let file = FileConfig {
            brain: self.clone(),
            gmail: self.gmail.clone(),
            voice: persisted_voice,
            autonomy: self.autonomy.clone(),
            telegram: self.telegram.clone(),
        };
        let body = toml::to_string_pretty(&file)?;
        let header = "# ALFRED configuration — edited by hand or via `alfred setup`\n\n";
        std::fs::write(&path, header.to_string() + &body)?;
        Ok(())
    }

    pub fn is_cli_brain(&self) -> bool {
        self.provider.starts_with("cli:") || self.base_url.starts_with("cli://")
    }

    pub fn resolved_base_url(&self) -> String {
        if !self.base_url.is_empty() {
            self.base_url.trim_end_matches('/').to_string()
        } else {
            preset(&self.provider)
                .map(|p| p.base_url.to_string())
                .unwrap_or_default()
        }
    }

    pub fn resolved_model(&self) -> String {
        if self.provider == "cli:agy" && (self.model.is_empty() || self.model == "agy") {
            return "gemini-3.8-flash-low".to_string();
        }
        if self.provider == "cli:claude" && (self.model.is_empty() || self.model == "claude-code") {
            return "sonnet".to_string();
        }
        if self.provider == "cli:codex" && (self.model.is_empty() || self.model == "codex-cli") {
            return "o4-mini".to_string();
        }
        if self.provider == "cli:opencode" && (self.model.is_empty() || self.model == "opencode") {
            return "opencode/iceman-free".to_string();
        }
        if self.provider == "cli:hermes" && (self.model.is_empty() || self.model == "hermes-agent") {
            return "hermes".to_string();
        }
        if !self.model.is_empty() {
            self.model.clone()
        } else {
            preset(&self.provider).map(|p| p.model.to_string()).unwrap_or_default()
        }
    }

    pub fn is_configured(&self) -> bool {
        if let Some(bin) = cli_binary_for(&self.provider) {
            return which::which(bin).is_ok();
        }
        let needs_key = preset(&self.provider).map(|p| !p.key_env.is_empty()).unwrap_or(true);
        !self.resolved_base_url().is_empty()
            && !self.resolved_model().is_empty()
            && (!needs_key || !self.api_key.is_empty())
    }
}

pub fn check_connection(cfg: &Config) -> Result<String> {
    if let Some(bin) = cli_binary_for(&cfg.provider) {
        match which::which(bin) {
            Ok(p) => return Ok(format!("CLI brain '{}' found at {}", bin, p.display())),
            Err(_) => return Err(anyhow!("CLI binary '{}' is not on PATH.", bin)),
        }
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("Content-Type", "application/json".parse()?);
    if !cfg.api_key.is_empty() {
        headers.insert(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {}", cfg.api_key).parse()?,
        );
    }
    let payload = serde_json::json!({
        "model": cfg.resolved_model(),
        "messages": [{"role": "user", "content": "Reply with the single word: ready."}],
        "max_tokens": 8,
    });
    let resp = client
        .post(format!("{}/chat/completions", cfg.resolved_base_url()))
        .headers(headers)
        .json(&payload)
        .send()?;
    let status = resp.status();
    let text = resp.text()?;
    if status.as_u16() >= 400 {
        return Err(anyhow!("HTTP {}: {}", status, truncate(&text, 300)));
    }
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    let content = v["choices"][0]["message"]["content"]
        .as_str()
        .or_else(|| v["choices"][0]["message"]["reasoning_content"].as_str())
        .unwrap_or("(reachable, empty body)");
    Ok(format!("Model replied: {:?}", truncate(content, 80)))
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_truncate_helper() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("exact_len", 9), "exact_len");
        assert_eq!(truncate("longer_than_ten", 5), "longe…");
    }

    #[test]
    fn test_config_defaults() {
        let cfg = Config::default();
        assert_eq!(cfg.autonomy.level, "L1");
        assert_eq!(cfg.voice.stt, "handy");
        assert_eq!(cfg.voice.tts, "sapi");
        assert_eq!(cfg.voice.speak_replies, false);
        assert!(cfg.confirm_dangerous);
    }

    #[test]
    fn test_is_cli_brain() {
        let mut cfg = Config::default();
        cfg.provider = "openrouter".into();
        assert!(!cfg.is_cli_brain());

        cfg.provider = "cli:claude".into();
        assert!(cfg.is_cli_brain());

        cfg.provider = "cli:agy".into();
        assert!(cfg.is_cli_brain());
    }

    #[test]
    fn test_resolved_model_fallbacks() {
        let mut cfg = Config::default();
        cfg.provider = "cli:agy".into();
        cfg.model = "".into();
        assert_eq!(cfg.resolved_model(), "gemini-3.8-flash-low");

        cfg.provider = "cli:claude".into();
        assert_eq!(cfg.resolved_model(), "sonnet");

        cfg.provider = "cli:codex".into();
        assert_eq!(cfg.resolved_model(), "o4-mini");

        cfg.provider = "cli:opencode".into();
        assert_eq!(cfg.resolved_model(), "opencode/iceman-free");

        cfg.provider = "custom".into();
        cfg.model = "my-special-model".into();
        assert_eq!(cfg.resolved_model(), "my-special-model");
    }

    #[test]
    fn test_parse_agy_models_output_detects_hydrogen_and_orchestrator() {
        let sample = "\
Fetching available models...
gemini-4-hydrogen-low\tGemini 4 Hydrogen (Low)
gemini-4-hydrogen-xhigh\tGemini 4 Hydrogen (XHigh)
gemini-pro-orchestrator-g1-pro\tOrchestrator (Argon)
gemini-4-hydrogen-xhigh\tDuplicate should be dropped
# comment line
---
";
        let parsed = parse_agy_models_output(sample);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].provider, "cli:agy");
        assert_eq!(parsed[0].id, "gemini-4-hydrogen-low");
        assert_eq!(parsed[1].id, "gemini-4-hydrogen-xhigh");
        assert_eq!(parsed[1].label, "Gemini 4 Hydrogen (XHigh)");
        assert_eq!(parsed[2].id, "gemini-pro-orchestrator-g1-pro");
        assert_eq!(parsed[2].label, "Orchestrator (Argon)");
    }

    #[test]
    fn test_parse_codex_models_cache_filters_visibility_and_default() {
        let json = r#"{
            "models": [
                { "slug": "gpt-reserve", "display_name": "GPT-Reserve", "description": "Hidden", "visibility": "hide" },
                { "slug": "gpt-6-luna", "display_name": "GPT-6 Luna", "description": "Latest agentic model", "visibility": "list" }
            ]
        }"#;
        let parsed = parse_codex_models_cache(json, Some("gpt-6.1-terra"));
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, "gpt-6.1-terra");
        assert!(parsed[0].label.contains("Configured default"));
        assert_eq!(parsed[1].id, "gpt-6-luna");
        assert!(parsed[1].label.contains("Latest agentic model"));
    }

    #[test]
    fn test_parse_claude_settings_models_extracts_gateway_and_model() {
        let json = r#"{
            "env": {
                "ANTHROPIC_BASE_URL": "http://localhost:20128",
                "ANTHROPIC_AUTH_TOKEN": "sk-test",
                "ANTHROPIC_MODEL": "baseten/meta-models/muse-spark-open-1026"
            },
            "model": "sonnet"
        }"#;
        let (models, gw) = parse_claude_settings_models(json);
        assert_eq!(models[0].id, "sonnet");
        assert_eq!(models[1].id, "baseten/meta-models/muse-spark-open-1026");
        assert_eq!(
            gw,
            Some(("http://localhost:20128".to_string(), "sk-test".to_string()))
        );
    }

    #[test]
    fn test_merge_discovered_exclusive_replaces_stale_provider_models() {
        let live_agy = vec![ModelOption::new("cli:agy", "gemini-5-nova", "Gemini 5 Nova")];
        let merged = merge_discovered_with_fallbacks(
            vec![("cli:agy", live_agy, true)],
            static_fallback_models(),
        );
        let agy_ids: Vec<&str> = merged
            .iter()
            .filter(|m| m.provider == "cli:agy")
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(agy_ids, vec!["gemini-5-nova"]);
        assert!(merged.iter().any(|m| m.provider == "cli:claude"));
    }

    #[test]
    fn test_sort_models_for_provider_puts_active_first() {
        let sorted = sort_models_for_provider(static_fallback_models(), "cli:codex");
        assert_eq!(sorted[0].provider, "cli:codex");
    }
}

