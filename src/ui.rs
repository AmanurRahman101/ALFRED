//! Console presentation — TUI-style chrome: status bar, rounded panels,
//! word-wrapped replies, gold-on-dark Batman-butler theme.

pub const GOLD: &str = "\x1b[93m"; // bright gold
pub const DIM: &str = "\x1b[2m";
pub const RESET: &str = "\x1b[0m";
pub const RED: &str = "\x1b[91m";
pub const GREEN: &str = "\x1b[92m";
pub const GREY: &str = "\x1b[90m";
pub const YELLOW: &str = "\x1b[33m";
#[allow(dead_code)]
pub const CYAN: &str = "\x1b[36m";

const PANEL_WIDTH: usize = 66; // inner width of reply panels

pub const BANNER: &str = r#"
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
"#;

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
    println!("{}{}{}", GOLD, BANNER, RESET);
    let tag = if user_name.is_empty() {
        "At your service.".to_string()
    } else {
        format!("At your service, {}.", user_name)
    };
    println!("  {}{}{}  {}· Gotham-grade butler · Win32 · /help{}{}", GOLD, tag, RESET, DIM, RESET, RESET);
    println!();
}

/// TUI status bar — shown after the banner and refreshed by /new or /cwd.
pub fn status_bar(provider: &str, model: &str) {
    let cwd = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let label = format!("^v^  ALFRED  ·  {}/{}  ·  {}", provider, model, cwd);
    let label = pad_to(&label, PANEL_WIDTH);
    let edge: String = "═".repeat(PANEL_WIDTH + 2);
    println!("{}╔{}╗", GOLD, edge);
    println!("║ {} ║", label);
    println!("╚{}╝", edge);
    println!("{}", RESET);
}

pub fn info(msg: &str) {
    println!("{}{}{}", GREY, msg, RESET);
}

pub fn ok(msg: &str) {
    println!("{}✓{} {}", GREEN, RESET, msg);
}

pub fn warn(msg: &str) {
    println!("{}![{}] {}{}", RED, RESET, msg, RESET);
}

/// Alfred's reply in a rounded TUI panel, word-wrapped, gold-titled.
pub fn alfred_says(text: &str) {
    println!();
    let title = pad_to(" ALFRED ", 16);
    let rest = PANEL_WIDTH - 16;
    let dashes: String = "─".repeat(rest);
    println!("{}╭─{}{}{}{}{}─╮", GREY, GOLD, title, GREY, dashes, RESET);
    for raw_line in text.lines() {
        for line in wrap_line(raw_line, PANEL_WIDTH) {
            println!("{}│{} {} {}│", GREY, RESET, pad_to(&line, PANEL_WIDTH), GREY);
        }
    }
    let bottom: String = "─".repeat(PANEL_WIDTH + 2);
    println!("{}╰{}╯{}", GREY, bottom, RESET);
    println!();
}

pub fn tool_line(name: &str, brief: &str) {
    let brief = brief.split_whitespace().collect::<Vec<_>>().join(" ");
    let brief: String = brief.chars().take(80).collect();
    println!("  {}⚙{} {} {}· {}{}", YELLOW, RESET, pad_to(name, 18), DIM, brief, RESET);
}

#[allow(dead_code)]
pub fn separator() {
    println!("{}{}{}", DIM, "·".repeat(PANEL_WIDTH), RESET);
}

pub fn confirm(msg: &str) -> bool {
    print!("  ? {} [y/N] ", msg);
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
    format!("{}You ›{} ", GOLD, RESET)
}
