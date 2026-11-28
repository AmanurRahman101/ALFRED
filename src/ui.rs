//! Console presentation — TUI-style chrome: status bar, rounded panels,
//! word-wrapped replies, gold-on-dark Batman-butler theme.

pub const SILVER: &str = "\x1b[38;2;240;242;245m"; // Midnight Savile burnished silver
pub const COBALT: &str = "\x1b[38;2;126;200;242m"; // Surgical ice cobalt focus
pub const DIM: &str = "\x1b[2m";
pub const RESET: &str = "\x1b[0m";
pub const RED: &str = "\x1b[38;2;236;109;121m";
pub const GREEN: &str = "\x1b[38;2;91;199;148m";
pub const GREY: &str = "\x1b[38;2;140;140;150m";
pub const HAIRLINE: &str = "\x1b[38;2;78;80;90m";
pub const YELLOW: &str = "\x1b[38;2;226;179;84m";
#[allow(dead_code)]
pub const CYAN: &str = COBALT;

const PANEL_WIDTH: usize = 76; // inner width of reply panels (fits cleanly in 80-col terminal with frame)

/// Canonical L3 Gotham Wing Bow Tie emblem paired with the ALFRED wordmark.
pub const BANNER: &str = r#"
        ▀████████▄▄▄▄▄▄   ▄▄   ▄▄▄▄▄▄████████▀
          ▀████████████ ████ ████████████▀
            ▀██████████ ████ ██████████▀
              ▀██▀ ▀███  ▀▀  ███▀ ▀██▀

    ████   ██      ██████  █████   ██████  █████ 
   ██  ██  ██      ██      ██  ██  ██      ██  ██
   ██████  ██      █████   █████   █████   ██  ██
   ██  ██  ██      ██      ██ ██   ██      ██  ██
   ██  ██  ██████  ██      ██  ██  ██████  █████ 
"#;

/// Map any provider, CLI harness, agent, or model string to a canonical brand family key.
pub fn brand_family(id: &str) -> &'static str {
    let s = id.trim().to_ascii_lowercase();
    if s.contains("codex") {
        "codex"
    } else if s.contains("claude") || s.contains("anthropic") {
        "claude"
    } else if s == "agy" || s.contains("antigravity") || s.contains("cli:agy") || s.starts_with("agy-") || s.contains("/agy") {
        "agy"
    } else if s.contains("hermes") {
        "hermes"
    } else if s.contains("cursor") {
        "cursor"
    } else if s.contains("copilot") {
        "copilot"
    } else if s.contains("gemini") || s.contains("google") {
        "gemini"
    } else if s.contains("deepseek") {
        "deepseek"
    } else if s.contains("nemotron") || s.contains("nvidia") {
        "nvidia"
    } else if s.contains("grok") || s.contains("xai") {
        "grok"
    } else if s.contains("qwen") {
        "qwen"
    } else if s.contains("mimo") {
        "mimo"
    } else if s.contains("ollama") {
        "ollama"
    } else if s.contains("groq") {
        "groq"
    } else if s.contains("baseten") {
        "baseten"
    } else if s.contains("openrouter") {
        "openrouter"
    } else if s.contains("zai") || s.contains("z.ai") || s.contains("glm") {
        "zai"
    } else if s.contains("meta") || s.contains("llama") || s.contains("muse") {
        "meta"
    } else if s.contains("opencode") {
        "opencode"
    } else if s.contains("openai") || s.starts_with("gpt") || s == "o3" || s.starts_with("o3-") || s.starts_with("o4") {
        "openai"
    } else if s.contains("aider") {
        "aider"
    } else if s.contains("shell") || s.contains("powershell") || s.contains("bash") || s.contains("cmd") {
        "shell"
    } else if s.contains("alfred") {
        "alfred"
    } else {
        "alfred"
    }
}

/// Resolve brand family for a `(provider, model)` pair, letting multi-model harnesses
/// display each model's originating vendor while preserving harness branding (e.g. Codex).
pub fn model_brand_family(provider: &str, model: &str) -> &'static str {
    let p = brand_family(provider);
    if matches!(p, "agy" | "opencode" | "openrouter" | "baseten") {
        let m = brand_family(model);
        if m != "alfred" {
            return m;
        }
    }
    if p != "alfred" {
        p
    } else {
        brand_family(model)
    }
}

/// Width-safe terminal glyph representing a harness, provider, or model vendor.
pub fn brand_glyph_for_family(family: &str) -> &'static str {
    match family {
        "codex" => ">_",
        "claude" => "✳",
        "agy" => "Λ",
        "hermes" => "⚚",
        "opencode" => "▣",
        "gemini" => "✦",
        "openai" => "✿",
        "ollama" => "◎",
        "meta" => "∞",
        "deepseek" => "∿",
        "nvidia" => "◈",
        "zai" => "⊿",
        "groq" => "◔",
        "baseten" => "▛",
        "openrouter" => "⎇",
        "cursor" => "▸",
        "copilot" => "◍",
        "grok" => "⊘",
        "qwen" => "⬡",
        "mimo" => "◇",
        "aider" => "⊞",
        "shell" => "$_",
        "alfred" => "▸▮◂",
        _ => "◆",
    }
}

/// Convenience helper: resolve glyph directly from any provider, model, or agent identifier.
pub fn brand_glyph(id: &str) -> &'static str {
    brand_glyph_for_family(brand_family(id))
}

/// Savile-Row bespoke RGB tint tuned for `#000000` / `#0f0f11` dark surfaces.
pub fn brand_rgb(family: &str) -> (u8, u8, u8) {
    match family {
        "codex" | "openai" => (138, 226, 178),
        "claude" => (234, 168, 124),
        "agy" => (126, 200, 242),
        "gemini" => (144, 184, 255),
        "hermes" => (226, 179, 84),
        "opencode" => (216, 220, 228),
        "deepseek" => (118, 174, 255),
        "nvidia" => (148, 218, 128),
        "meta" => (125, 184, 255),
        "ollama" => (240, 242, 245),
        "baseten" => (108, 226, 208),
        "zai" => (186, 178, 255),
        "groq" => (242, 160, 140),
        "openrouter" => (196, 168, 255),
        "qwen" => (172, 158, 255),
        "mimo" => (160, 214, 240),
        "grok" => (210, 214, 222),
        _ => (240, 242, 245),
    }
}

pub fn init_console() {
    let _ = enable_ansi_support::enable_ansi_support();
}

/// Greedy word-wrap; hard-splits words longer than the width.
fn wrap_line(line: &str, width: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut current = String::new();
    for word in line.split(' ') {
        if word.chars().count() > width {
            // flush what we have, then hard-split the monster
            if !current.is_empty() {
                out.push(current.clone());
                current.clear();
            }
            let chars: Vec<char> = word.chars().collect();
            for chunk in chars.chunks(width) {
                out.push(chunk.iter().collect());
            }
            continue;
        }
        let projected = if current.is_empty() {
            word.chars().count()
        } else {
            current.chars().count() + 1 + word.chars().count()
        };
        if projected > width && !current.is_empty() {
            out.push(current.clone());
            current = word.to_string();
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
    }
    out.push(current);
    out
}

fn pad_to(line: &str, width: usize) -> String {
    let len = line.chars().count();
    if len >= width {
        let truncated: String = line.chars().take(width).collect();
        truncated
    } else {
        format!("{:<width$}", line, width = width)
    }
}

pub fn banner(user_name: &str) {
    println!("{}{}{}", SILVER, BANNER, RESET);
    let tag = if user_name.is_empty() {
        "At your service.".to_string()
    } else {
        format!("At your service, {}.", user_name)
    };
    println!(
        "  ▸▮◂  {}{}{}  {}· Midnight Savile · Win32 · /help{}",
        SILVER, tag, RESET, GREY, RESET
    );
    println!();
}

/// Shortens a filesystem path keeping the rightmost segments (`…\Projects\ALFRED`).
fn shorten_cwd_tail(path: &str, max_chars: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max_chars || max_chars < 6 {
        return chars.into_iter().take(max_chars).collect();
    }
    let tail: String = chars[chars.len() - (max_chars - 1)..].iter().collect();
    format!("…{}", tail)
}

/// Classic CLI status bar — Midnight Savile single-line hairline card with brand glyph.
pub fn status_bar(provider: &str, model: &str) {
    let cwd_full = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let p_fam = brand_family(provider);
    let m_fam = model_brand_family(provider, model);
    let p_glyph = brand_glyph_for_family(p_fam);
    let m_glyph = brand_glyph_for_family(m_fam);
    let route = if p_fam != m_fam {
        format!("{} {} -> {} {}", p_glyph, provider, m_glyph, model)
    } else {
        format!("{} {}/{}", p_glyph, provider, model)
    };
    let prefix = format!("▸▮◂ ALFRED  ·  {}  ·  ", route);
    let cwd_room = PANEL_WIDTH.saturating_sub(prefix.chars().count());
    let cwd = shorten_cwd_tail(&cwd_full, cwd_room.max(12));
    let label = format!("{}{}", prefix, cwd);
    let label = pad_to(&label, PANEL_WIDTH);
    let edge: String = "─".repeat(PANEL_WIDTH + 2);
    println!("{}╭{}╮{}", HAIRLINE, edge, RESET);
    println!(
        "{}│ {}{} {}│{}",
        HAIRLINE, SILVER, label, HAIRLINE, RESET
    );
    println!("{}╰{}╯{}", HAIRLINE, edge, RESET);
    println!();
}

pub fn info(msg: &str) {
    println!("{}{}{}", GREY, msg, RESET);
}

pub fn ok(msg: &str) {
    println!("{}✓{} {}", GREEN, RESET, msg);
}

pub fn warn(msg: &str) {
    println!("{}!{} {}{}", RED, RESET, msg, RESET);
}

/// Alfred's reply in a rounded Midnight Savile hairline panel.
pub fn alfred_says(text: &str) {
    println!();
    let title = pad_to(" ▸▮◂ ALFRED ", 18);
    let rest = PANEL_WIDTH - 18;
    let dashes: String = "─".repeat(rest);
    println!("{}╭─{}{}{}{}{}─╮", HAIRLINE, SILVER, title, HAIRLINE, dashes, RESET);
    for raw_line in text.lines() {
        for line in wrap_line(raw_line, PANEL_WIDTH) {
            println!("{}│{} {} {}│{}", HAIRLINE, RESET, pad_to(&line, PANEL_WIDTH), HAIRLINE, RESET);
        }
    }
    let bottom: String = "─".repeat(PANEL_WIDTH + 2);
    println!("{}╰{}╯{}", HAIRLINE, bottom, RESET);
    println!();
}

pub fn tool_line(name: &str, brief: &str) {
    let brief = brief.split_whitespace().collect::<Vec<_>>().join(" ");
    let brief: String = brief.chars().take(80).collect();
    println!("  {}⚙{} {} {}· {}{}", YELLOW, RESET, pad_to(name, 18), DIM, brief, RESET);
}

#[allow(dead_code)]
pub fn separator() {
    println!("{}{}{}", HAIRLINE, "─".repeat(PANEL_WIDTH), RESET);
}

pub fn confirm(msg: &str) -> bool {
    print!("  {}?{} {} [y/N] ", COBALT, RESET, msg);
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return false;
    }
    let a = answer.trim().to_lowercase();
    a == "y" || a == "yes"
}

pub fn user_prompt() -> String {
    format!("{}Operator ›{} ", COBALT, RESET)
}
