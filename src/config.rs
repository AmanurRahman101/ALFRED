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
    /// Text-to-speech backend: "sapi" | "winrt" | "piper" | "openai"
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
    "sapi".into()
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

#[derive(Debug, Clone)]
pub struct ModelOption {
    pub provider: &'static str,
    pub id: &'static str,
    pub label: &'static str,
}

/// Catalog of selectable models across CLI subscription brains and HTTP APIs.
/// Places models for `active_provider` at the top of the list.
pub fn models_for_provider(active_provider: &str) -> Vec<ModelOption> {
    let all = vec![
        // Antigravity CLI (cli:agy) — exact IDs from `agy models`
        ModelOption { provider: "cli:agy", id: "gemini-3.8-flash-low", label: "Gemini 3.8 Flash (Low) · Ultra-fast" },
        ModelOption { provider: "cli:agy", id: "gemini-3.8-flash-medium", label: "Gemini 3.8 Flash (Medium) · Fast & balanced" },
        ModelOption { provider: "cli:agy", id: "gemini-3.8-flash-high", label: "Gemini 3.8 Flash (High) · Deep flash reasoning" },
        ModelOption { provider: "cli:agy", id: "gemini-4-argon-low", label: "Gemini 4 Argon (Low) · Fast frontier" },
        ModelOption { provider: "cli:agy", id: "gemini-4-argon-medium", label: "Gemini 4 Argon (Medium) · Balanced frontier" },
        ModelOption { provider: "cli:agy", id: "gemini-4-argon-high", label: "Gemini 4 Argon (High) · Max reasoning" },
        ModelOption { provider: "cli:agy", id: "claude-sonnet-5-5-low", label: "Claude Sonnet 5.5 (Low) · Fast coding" },
        ModelOption { provider: "cli:agy", id: "claude-sonnet-5-5-medium", label: "Claude Sonnet 5.5 (Medium) · Balanced coding" },
        ModelOption { provider: "cli:agy", id: "claude-sonnet-5-5-high", label: "Claude Sonnet 5.5 (High) · Deep coding" },
        ModelOption { provider: "cli:agy", id: "claude-opus-5-5-low", label: "Claude Opus 5.5 (Low) · Fast frontier" },
        ModelOption { provider: "cli:agy", id: "claude-opus-5-5-medium", label: "Claude Opus 5.5 (Medium) · Frontier balanced" },
        ModelOption { provider: "cli:agy", id: "claude-opus-5-5-high", label: "Claude Opus 5.5 (High) · Max frontier" },
        ModelOption { provider: "cli:agy", id: "gpt-oss-120b-medium", label: "GPT-OSS 120B (Medium) · Open weights" },
        // Claude Code CLI (cli:claude)
        ModelOption { provider: "cli:claude", id: "sonnet", label: "Claude Sonnet (Fast daily driver)" },
        ModelOption { provider: "cli:claude", id: "opus", label: "Claude Opus (Deep reasoning)" },
        ModelOption { provider: "cli:claude", id: "haiku", label: "Claude Haiku (Instant / lightweight)" },
        // OpenAI Codex CLI (cli:codex)
        ModelOption { provider: "cli:codex", id: "o4-mini", label: "OpenAI o4-mini (Fast coding)" },
        ModelOption { provider: "cli:codex", id: "o3", label: "OpenAI o3 (Deep reasoning)" },
        ModelOption { provider: "cli:codex", id: "gpt-4.1", label: "GPT-4.1 (General flagship)" },
        // Hermes Agent CLI (cli:hermes)
        ModelOption { provider: "cli:hermes", id: "hermes", label: "Hermes Default · Autonomous agent" },
        // OpenCode CLI (cli:opencode) — exact free models from `opencode models`
        ModelOption { provider: "cli:opencode", id: "opencode/iceman-free", label: "OpenCode Iceman Free · Fast & capable (Default)" },
        ModelOption { provider: "cli:opencode", id: "opencode/deepseek-v4.1-flash-free", label: "DeepSeek v4.1 Flash Free · Fast coding & reasoning" },
        ModelOption { provider: "cli:opencode", id: "opencode/glm-5.3-flash-free", label: "GLM 5.3 Flash Free · Fast multilingual & coding" },
        ModelOption { provider: "cli:opencode", id: "opencode/mimo-v2.6-flash-free", label: "MiMo v2.6 Flash Free · Fast general" },
        ModelOption { provider: "cli:opencode", id: "opencode/beam-free", label: "OpenCode Beam Free · Lightweight" },
        ModelOption { provider: "cli:opencode", id: "opencode/big-pickle", label: "OpenCode Big Pickle · Free frontier" },
        ModelOption { provider: "cli:opencode", id: "opencode/crouton-alpha-free", label: "OpenCode Crouton Alpha Free" },
        ModelOption { provider: "cli:opencode", id: "opencode/flint-40b-free", label: "OpenCode Flint 40B Free" },
        ModelOption { provider: "cli:opencode", id: "opencode/inkling-2-small-free", label: "OpenCode Inkling 2 Small Free · Instant" },
        ModelOption { provider: "cli:opencode", id: "opencode/nemotron-3.5-lightning-free", label: "Nemotron 3.5 Lightning Free · Ultra-fast" },
        ModelOption { provider: "cli:opencode", id: "opencode/nemotron-3.5-super-vl-free", label: "Nemotron 3.5 Super VL Free · Vision & reasoning" },
        // Cloud / Local APIs
        ModelOption { provider: "meta", id: "muse-spark-1.3-contributor", label: "Meta Muse Spark 1.3" },
        ModelOption { provider: "openai", id: "gpt-4.1", label: "OpenAI GPT-4.1 (API)" },
        ModelOption { provider: "openai", id: "gpt-4.1-mini", label: "OpenAI GPT-4.1 Mini (API · Fast)" },
        ModelOption { provider: "groq", id: "llama-3.3-70b-versatile", label: "Groq Llama 3.3 70B (Ultra-fast API)" },
        ModelOption { provider: "openrouter", id: "anthropic/claude-sonnet-4", label: "OpenRouter Claude Sonnet 4" },
        ModelOption { provider: "zai", id: "glm-4.6", label: "Z.ai GLM-4.6" },
        ModelOption { provider: "ollama", id: "llama3.2", label: "Ollama Llama 3.2 (Local)" },
    ];

    let mut primary: Vec<ModelOption> = vec![];
    let mut others: Vec<ModelOption> = vec![];
    for m in all {
        if m.provider == active_provider {
            primary.push(m);
        } else {
            others.push(m);
        }
    }
    primary.extend(others);
    primary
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
}

