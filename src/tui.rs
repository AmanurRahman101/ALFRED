//! ALFRED TUI — preserves the original Bow-Tie ASCII banner, double-line status
//! bar, and dark-grey rounded `╭─ ALFRED ─╮` reply cards on the native terminal
//! background, paired with a Herder workspace/fleet sidebar, brain switcher,
//! autonomy controls, voice push-to-talk, and Telegram phone gateway.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event as CEvent, KeyCode, KeyEventKind,
    KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
    Wrap,
};
use ratatui::{DefaultTerminal, Frame};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::brain;
use crate::config::{cli_binary_for, models_for_provider, preset, providers, Config, ModelOption};
use crate::core::{ApprovalRequest, ChannelSink, Event};
use crate::memory::Memory;
use crate::tools::{self, Jobs};
use crate::ui::BANNER;
use crate::workspaces::{self, Workspace};

// ---- Classic ALFRED ANSI palette (matches src/ui.rs & alfred_core/ui.py) ---
const ACCENT: Color = Color::LightYellow; // \x1b[93m — bow-tie banner & ALFRED title only
const YELLOW: Color = Color::Yellow;      // \x1b[33m — tool gear icon / blocked
const BORDER: Color = Color::DarkGray;    // \x1b[90m — subtle grey rounded borders
const DIM: Color = Color::DarkGray;       // dim secondary text
const GREEN: Color = Color::LightGreen;   // \x1b[92m — ✓ ok / working
const RED: Color = Color::LightRed;       // \x1b[91m — ! warning / failed
const CYAN: Color = Color::Cyan;          // \x1b[36m — code / agent names
const TEXT: Color = Color::Reset;         // native terminal foreground

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const SLASH: &[(&str, &str)] = &[
    ("/models", "switch AI model (Gemini 3.8 Flash, 4 Argon, Claude 5.5, GPT…)"),
    ("/brain", "switch brain (claude/codex/opencode/agy/api)"),
    ("/tools", "toggle tool call visibility in chat (/tools on|off)"),
    ("/help", "show commands and keys"),
    ("/auto", "set autonomy level (L0/L1/L2/L3)"),
    ("/herd", "inspect running & completed agent jobs"),
    ("/log", "view full output log of a job (/log <id>)"),
    ("/kill", "stop a running job or 'all' (/kill all)"),
    ("/ws", "list or switch workspaces (/ws <path>)"),
    ("/mission", "start an autonomous multi-step mission"),
    ("/teach", "interactive lesson on any topic"),
    ("/voice", "toggle spoken replies or /voice stop"),
    ("/say", "push-to-talk (listen via microphone)"),
    ("/gmail", "connect Gmail inbox (/gmail <email> <app_password> or /gmail open)"),
    ("/telegram", "configure phone bot (/telegram token <T>)"),
    ("/memory", "show what Alfred remembers"),
    ("/side", "toggle the Herd sidebar"),
    ("/gui", "toggle or open GUI Command Center (/gui [on|off|open])"),
    ("/new", "fresh session (drop context)"),
    ("/clear", "clear the screen"),
    ("/exit", "leave"),
];

static GUI_SERVER: std::sync::Mutex<Option<alfred_gui::GuiServerHandle>> = std::sync::Mutex::new(None);

fn slash_matches(input: &str) -> Vec<&'static (&'static str, &'static str)> {
    let q = input.trim().to_lowercase();
    if !q.starts_with('/') {
        return vec![];
    }
    let mut prefix: Vec<&'static (&'static str, &'static str)> = SLASH
        .iter()
        .filter(|(c, _)| c.starts_with(q.as_str()))
        .collect();
    let bare = q.trim_start_matches('/');
    if prefix.is_empty() && !bare.is_empty() {
        for item in SLASH {
            if item.0.contains(bare) {
                prefix.push(item);
            }
        }
    }
    prefix
}

fn filtered_models(provider: &str, filter: &str) -> Vec<ModelOption> {
    let all = models_for_provider(provider);
    let q = filter.trim().to_lowercase();
    let provider_only: Vec<ModelOption> = all
        .iter()
        .filter(|m| m.provider == provider)
        .cloned()
        .collect();

    if q.is_empty() {
        return if !provider_only.is_empty() { provider_only } else { all };
    }

    let match_list = |source: &[ModelOption]| -> Vec<ModelOption> {
        let mut primary = vec![];
        let mut secondary = vec![];
        for m in source.iter().cloned() {
            let id_l = m.id.to_lowercase();
            let lbl_l = m.label.to_lowercase();
            let prov_l = m.provider.to_lowercase();
            let word_prefix = id_l.starts_with(&q)
                || lbl_l.starts_with(&q)
                || id_l.split('-').any(|part| part.starts_with(&q))
                || lbl_l
                    .split_whitespace()
                    .any(|part| part.trim_matches(|c: char| !c.is_alphanumeric()).starts_with(&q));
            if word_prefix {
                primary.push(m);
            } else if id_l.contains(&q) || lbl_l.contains(&q) || prov_l.contains(&q) {
                secondary.push(m);
            }
        }
        primary.extend(secondary);
        primary
    };

    let mut res = match_list(&provider_only);
    if res.is_empty() {
        res = match_list(&all);
    }
    res
}

const WAVES: [&str; 6] = ["▂▄▆█▆▄▂", "▄▆█▄▂▄▆", "▆█▄▂▄▆█", "█▄▂▄▆█▄", "▄▂▄▆█▄▂", "▂▄▆▄▂▄▆"];

fn voice_banner(app: &App) -> Option<(String, Color)> {
    if let Some(rest) = app.cur_tool.strip_prefix("VOICE_RX:") {
        let mut parts = rest.splitn(3, ':');
        let state = parts.next().unwrap_or("Silence");
        let level: u32 = parts.next().unwrap_or("0").parse().unwrap_or(0);
        let partial = parts.next().unwrap_or("");
        let wave = WAVES[app.tick % WAVES.len()];
        if state == "Speech" || !partial.is_empty() || level > 0 {
            let filled = ((level.clamp(10, 100) as usize) / 10).clamp(1, 10);
            let meter = format!("{}{}", "█".repeat(filled), "░".repeat(10 - filled));
            let preview = if partial.is_empty() {
                "receiving audio…".to_string()
            } else {
                partial.to_string()
            };
            return Some((
                format!("🎙 VOICE RECEIVING ● {} [{}] {}", wave, meter, preview),
                GREEN,
            ));
        } else {
            return Some((
                "🎙 LISTENING ○ ··· Speak into microphone now (Esc to cancel) ···".to_string(),
                YELLOW,
            ));
        }
    }
    if tools::voice::is_speaking() {
        let wave = WAVES[app.tick % WAVES.len()];
        return Some((
            format!("🔊 ALFRED SPEAKING ● {} (Esc or Ctrl+K to stop)", wave),
            CYAN,
        ));
    }
    if app.cfg.voice.speak_replies {
        return Some((
            "🎙 VOICE MODE ACTIVE · Replies spoken aloud · /say or /voice to speak".to_string(),
            GREEN,
        ));
    }
    None
}

// ---- state -----------------------------------------------------------------
#[derive(Clone, Copy, PartialEq)]
enum ToolState {
    Running,
    Ok,
    Failed,
}

enum Msg {
    You(String),
    Alfred(String),
    Tool { name: String, brief: String, state: ToolState },
    Notice(String),
    Warn(String),
}

enum Cmd {
    Ask(String),
    Say(u64),
    UpdateCfg(Config),
    New,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Focus {
    Input,
    Workspace,
    Herd,
}

struct App {
    cfg: Config,
    user_name: String,
    provider: String,
    model: String,
    msgs: Vec<Msg>,
    input: String,
    cursor: usize,
    scroll: usize,
    busy: bool,
    tick: usize,
    show_side: bool,
    show_tools: bool,
    focus: Focus,
    ws_idx: usize,
    herd_idx: usize,
    ws_rect: Rect,
    herd_rect: Rect,
    footer_rect: Rect,
    slash_idx: usize,
    show_brain_picker: bool,
    brain_idx: usize,
    show_model_picker: bool,
    model_idx: usize,
    model_filter: String,
    approval: Option<ApprovalRequest>,
    history: Vec<String>,
    hist_idx: Option<usize>,
    workspaces: Vec<Workspace>,
    branch: String,
    dirty: usize,
    quit: bool,
    cur_tool: String,
}

impl App {
    fn push(&mut self, m: Msg) {
        self.msgs.push(m);
        self.scroll = 0;
    }

    fn refresh_workspaces(&mut self) {
        self.workspaces = workspaces::load_workspaces();
        let (b, d) = git_status();
        self.branch = b;
        self.dirty = d;
    }

    fn on_event(&mut self, ev: Event) {
        match ev {
            Event::ToolStart { name, brief } => {
                self.cur_tool = name.clone();
                self.push(Msg::Tool { name, brief, state: ToolState::Running });
            }
            Event::ToolDone { name, ok } => {
                for m in self.msgs.iter_mut().rev() {
                    if let Msg::Tool { name: n, state, .. } = m {
                        if *n == name && *state == ToolState::Running {
                            *state = if ok { ToolState::Ok } else { ToolState::Failed };
                            break;
                        }
                    }
                }
            }
            Event::Reply(t) => self.push(Msg::Alfred(t)),
            Event::Token(_) => {}
            Event::Notice(t) => self.push(Msg::Notice(t)),
            Event::Warn(t) => self.push(Msg::Warn(t)),
            Event::Thinking(t) => self.cur_tool = t,
            Event::Done => {
                self.busy = false;
                self.cur_tool.clear();
                self.refresh_workspaces();
            }
        }
    }
}

fn git_status() -> (String, usize) {
    let run = |args: &[&str]| -> Option<String> {
        let o = std::process::Command::new("git").args(args).output().ok()?;
        if o.status.success() {
            Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
        } else {
            None
        }
    };
    let branch = run(&["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let dirty = run(&["status", "--porcelain"]).map(|s| s.lines().count()).unwrap_or(0);
    (branch, dirty)
}

// ---- text helpers ----------------------------------------------------------
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out: Vec<String> = vec![];
    for raw in text.lines() {
        if UnicodeWidthStr::width(raw) <= width {
            out.push(raw.to_string());
            continue;
        }
        let indent: String = raw.chars().take_while(|c| *c == ' ').collect();
        let mut cur = indent.clone();
        let mut cw = indent.len();
        for word in raw.trim_start().split(' ') {
            let ww = UnicodeWidthStr::width(word);
            let has = !cur.trim().is_empty();
            if cw + usize::from(has) + ww <= width {
                if has {
                    cur.push(' ');
                    cw += 1;
                }
                cur.push_str(word);
                cw += ww;
            } else {
                if has {
                    out.push(std::mem::take(&mut cur));
                }
                cur = indent.clone();
                cw = indent.len();
                if ww > width.saturating_sub(cw) {
                    for ch in word.chars() {
                        let w = ch.width().unwrap_or(0);
                        if cw + w > width {
                            out.push(std::mem::take(&mut cur));
                            cw = 0;
                        }
                        cur.push(ch);
                        cw += w;
                    }
                } else {
                    cur.push_str(word);
                    cw += ww;
                }
            }
        }
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn pad_to_width(s: &str, width: usize) -> String {
    let w = UnicodeWidthStr::width(s);
    if w >= width {
        let mut out = String::new();
        let mut cur = 0;
        for ch in s.chars() {
            let cw = ch.width().unwrap_or(0);
            if cur + cw > width {
                break;
            }
            out.push(ch);
            cur += cw;
        }
        if cur < width {
            out.push_str(&" ".repeat(width - cur));
        }
        out
    } else {
        format!("{}{}", s, " ".repeat(width - w))
    }
}

fn push_span(spans: &mut Vec<Span<'static>>, buf: &mut String, base: Style, bold: bool, code: bool) {
    if buf.is_empty() {
        return;
    }
    let mut st = base;
    if bold {
        st = st.add_modifier(Modifier::BOLD);
    }
    if code {
        st = st.fg(CYAN);
    }
    spans.push(Span::styled(std::mem::take(buf), st));
}

/// Tiny inline markdown: **bold** and `code`.
fn inline(text: &str, base: Style) -> Vec<Span<'static>> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans = vec![];
    let mut buf = String::new();
    let (mut bold, mut code) = (false, false);
    let mut i = 0;
    while i < chars.len() {
        if !code && chars[i] == '*' && chars.get(i + 1) == Some(&'*') {
            push_span(&mut spans, &mut buf, base, bold, code);
            bold = !bold;
            i += 2;
        } else if chars[i] == '`' {
            push_span(&mut spans, &mut buf, base, bold, code);
            code = !code;
            i += 1;
        } else {
            buf.push(chars[i]);
            i += 1;
        }
    }
    push_span(&mut spans, &mut buf, base, bold, code);
    spans
}

/// Render an ALFRED reply inside the classic rounded `╭─ ALFRED ────╮` panel from `src/ui.rs`.
fn render_alfred_panel(text: &str, max_width: usize, out: &mut Vec<Line<'static>>) {
    let inner_w = max_width.saturating_sub(8).clamp(24, 112);
    let title = " ALFRED ";
    let title_pad = 16usize.min(inner_w);
    let padded_title = format!("{:<width$}", title, width = title_pad);
    let dashes = "─".repeat(inner_w.saturating_sub(title_pad));

    out.push(Line::from(vec![
        Span::styled("  ╭─", Style::default().fg(BORDER)),
        Span::styled(padded_title, Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
        Span::styled(format!("{}─╮", dashes), Style::default().fg(BORDER)),
    ]));

    let mut in_code = false;
    for raw in text.lines() {
        if raw.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        let cleaned = if !in_code && raw.trim_start().starts_with('#') {
            raw.trim_start().trim_start_matches('#').trim().to_string()
        } else if !in_code {
            if let Some(rest) = raw.trim_start().strip_prefix("- ") {
                let indent = " ".repeat(raw.len() - raw.trim_start().len());
                format!("{}• {}", indent, rest)
            } else {
                raw.to_string()
            }
        } else {
            raw.to_string()
        };

        for piece in wrap(&cleaned, inner_w) {
            let plain_visible: String = piece.replace("**", "").replace('`', "");
            let vis_w = UnicodeWidthStr::width(plain_visible.as_str());
            let trailing_spaces = " ".repeat(inner_w.saturating_sub(vis_w));

            let mut row = vec![Span::styled("  │ ", Style::default().fg(BORDER))];
            if in_code {
                row.push(Span::styled(pad_to_width(&piece, inner_w), Style::default().fg(CYAN)));
            } else {
                row.extend(inline(&piece, Style::default().fg(TEXT)));
                row.push(Span::raw(trailing_spaces));
            }
            row.push(Span::styled(" │", Style::default().fg(BORDER)));
            out.push(Line::from(row));
        }
    }

    let bottom = "─".repeat(inner_w + 2);
    out.push(Line::from(Span::styled(format!("  ╰{}╯", bottom), Style::default().fg(BORDER))));
}

fn clean_tool_brief(name: &str, brief: &str) -> String {
    let t = brief.trim();
    if name == "run_command" {
        if t.starts_with("python -c") || t.starts_with("python3 -c") {
            return "python script".to_string();
        }
        if t.starts_with("powershell -Command") || t.starts_with("pwsh -c") {
            return "powershell script".to_string();
        }
    }
    t.to_string()
}

fn build_chat(app: &App, width: usize) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = vec![];

    // 1. Classic Bow-Tie + ALFRED ASCII Banner at the top of the scrollback
    for line in BANNER.lines().skip_while(|l| l.trim().is_empty()) {
        out.push(Line::from(Span::styled(line.to_string(), Style::default().fg(ACCENT))));
    }
    let tag = if app.user_name.is_empty() {
        "At your service.".to_string()
    } else {
        format!("At your service, {}.", app.user_name)
    };
    out.push(Line::from(vec![
        Span::raw("  "),
        Span::styled(tag, Style::default().fg(ACCENT)),
        Span::styled("  · Gotham-grade butler · Win32 · /help", Style::default().fg(DIM)),
    ]));
    out.push(Line::raw(""));

    // 2. Classic double-line status box (`╔═══╗`)
    let bar_w = width.saturating_sub(6).clamp(30, 68);
    let cwd = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
    let voice_tag = if app.cur_tool.starts_with("VOICE_RX:") {
        "  ·  🎙 MIC LIVE"
    } else if app.cfg.voice.speak_replies {
        "  ·  🔊 VOICE ON"
    } else {
        ""
    };
    let label = pad_to_width(
        &format!("^v^  ALFRED  ·  {}/{}{}  ·  {}", app.provider, app.model, voice_tag, cwd),
        bar_w,
    );
    let edge = "═".repeat(bar_w + 2);
    out.push(Line::from(Span::styled(format!("  ╔{}╗", edge), Style::default().fg(ACCENT))));
    out.push(Line::from(Span::styled(format!("  ║ {} ║", label), Style::default().fg(ACCENT))));
    out.push(Line::from(Span::styled(format!("  ╚{}╝", edge), Style::default().fg(ACCENT))));
    out.push(Line::raw(""));

    // 3. Messages with tool collapsing for sleek, modern appearance
    let mut idx = 0;
    while idx < app.msgs.len() {
        match &app.msgs[idx] {
            Msg::You(t) => {
                let mut first = true;
                for p in wrap(t, width.saturating_sub(10)) {
                    if first {
                        out.push(Line::from(vec![
                            Span::styled("  You › ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
                            Span::styled(p, Style::default().fg(TEXT)),
                        ]));
                        first = false;
                    } else {
                        out.push(Line::from(Span::styled(format!("        {}", p), Style::default().fg(TEXT))));
                    }
                }
                out.push(Line::raw(""));
                idx += 1;
            }
            Msg::Alfred(t) => {
                render_alfred_panel(t, width, &mut out);
                out.push(Line::raw(""));
                idx += 1;
            }
            Msg::Tool { .. } => {
                let start = idx;
                while idx < app.msgs.len() {
                    if let Msg::Tool { .. } = &app.msgs[idx] {
                        idx += 1;
                    } else {
                        break;
                    }
                }
                if !app.show_tools {
                    // Hidden by default: no tool call clutter in chat
                    continue;
                }
                let tools_slice = &app.msgs[start..idx];
                if tools_slice.len() == 1 {
                    if let Msg::Tool { name, brief, state } = &tools_slice[0] {
                        let (icon, col) = match state {
                            ToolState::Running => ("…", YELLOW),
                            ToolState::Ok => ("✓", GREEN),
                            ToolState::Failed => ("✗", RED),
                        };
                        let clean = clean_tool_brief(name, brief);
                        let b: String = clean.split_whitespace().collect::<Vec<_>>().join(" ");
                        let room = width.saturating_sub(28);
                        let b: String = b.chars().take(room).collect();
                        out.push(Line::from(vec![
                            Span::styled("    ⚙ ", Style::default().fg(YELLOW)),
                            Span::styled(format!("{:<18}", name), Style::default().fg(TEXT)),
                            Span::styled(format!("· {} ", b), Style::default().fg(DIM)),
                            Span::styled(icon, Style::default().fg(col)),
                        ]));
                    }
                } else {
                    let any_running = tools_slice.iter().any(|m| matches!(m, Msg::Tool { state: ToolState::Running, .. }));
                    let any_failed = tools_slice.iter().any(|m| matches!(m, Msg::Tool { state: ToolState::Failed, .. }));
                    let total = tools_slice.len();

                    let mut names: Vec<&str> = Vec::new();
                    for m in tools_slice {
                        if let Msg::Tool { name, .. } = m {
                            if !names.contains(&name.as_str()) {
                                names.push(name.as_str());
                            }
                        }
                    }
                    let names_summary = names.join(", ");

                    if any_running {
                        if let Some(Msg::Tool { name: cur_name, brief: cur_brief, .. }) = tools_slice.iter().rev().find(|m| matches!(m, Msg::Tool { state: ToolState::Running, .. })) {
                            let clean = clean_tool_brief(cur_name, cur_brief);
                            let b: String = clean.split_whitespace().collect::<Vec<_>>().join(" ");
                            let room = width.saturating_sub(42);
                            let b: String = b.chars().take(room).collect();
                            out.push(Line::from(vec![
                                Span::styled("    ⚙ ", Style::default().fg(YELLOW)),
                                Span::styled(format!("{} steps · {} ", total, cur_name), Style::default().fg(TEXT)),
                                Span::styled(format!("({}) ", b), Style::default().fg(DIM)),
                                Span::styled("…", Style::default().fg(YELLOW)),
                            ]));
                        }
                    } else {
                        let (icon, col) = if any_failed {
                            ("✗", RED)
                        } else {
                            ("✓", GREEN)
                        };
                        let room = width.saturating_sub(32);
                        let names_str: String = names_summary.chars().take(room).collect();
                        let status_note = if any_failed { " (some failed)" } else { "" };
                        out.push(Line::from(vec![
                            Span::styled("    ⚙ ", Style::default().fg(YELLOW)),
                            Span::styled(format!("{} actions: ", total), Style::default().fg(TEXT).add_modifier(Modifier::BOLD)),
                            Span::styled(names_str, Style::default().fg(DIM)),
                            Span::styled(status_note, Style::default().fg(if any_failed { RED } else { DIM })),
                            Span::styled(format!(" {}", icon), Style::default().fg(col)),
                        ]));
                    }
                }
            }
            Msg::Notice(t) => {
                for p in wrap(t, width.saturating_sub(4)) {
                    out.push(Line::from(Span::styled(format!("  {}", p), Style::default().fg(DIM))));
                }
                idx += 1;
            }
            Msg::Warn(t) => {
                for p in wrap(t, width.saturating_sub(6)) {
                    out.push(Line::from(vec![
                        Span::styled("  ! ", Style::default().fg(RED).add_modifier(Modifier::BOLD)),
                        Span::styled(p, Style::default().fg(RED)),
                    ]));
                }
                out.push(Line::raw(""));
                idx += 1;
            }
        }
    }
    if let Some((vbanner, vcol)) = voice_banner(app) {
        if app.cur_tool.starts_with("VOICE_RX:") || tools::voice::is_speaking() {
            out.push(Line::from(Span::styled(
                format!("  {}", vbanner),
                Style::default().fg(vcol).add_modifier(Modifier::BOLD),
            )));
        }
    }
    if app.busy && !app.cur_tool.starts_with("VOICE_RX:") {
        let what = if app.cur_tool.is_empty() { "Alfred is on it".to_string() } else { format!("running {}", app.cur_tool) };
        out.push(Line::from(Span::styled(
            format!("  {} {}…", SPINNER[app.tick % SPINNER.len()], what),
            Style::default().fg(CYAN),
        )));
    }
    out
}

// ---- drawing ---------------------------------------------------------------
fn panel(title: &str) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .title(Span::styled(format!(" {} ", title), Style::default().fg(ACCENT)))
}

fn short_cwd() -> String {
    let cwd = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
    match std::env::current_dir().ok().and_then(|p| p.file_name().map(|s| s.to_string_lossy().to_string())) {
        Some(n) => n,
        None => cwd,
    }
}

fn draw(f: &mut Frame, app: &mut App, jobs: &Jobs) {
    let area = f.area();
    // The composer grows with the draft so multi-line prompts stay readable.
    let composer_width = area.width.saturating_sub(2).max(8) as usize;
    let composer_lines = wrap(&app.input, composer_width).len().clamp(1, 6) as u16;
    let composer_height = composer_lines + 2;
    let rows = Layout::vertical([
        Constraint::Min(6),
        Constraint::Length(composer_height),
        Constraint::Length(1),
    ])
    .split(area);

    // middle: conversation + optional Herder sidebar
    let show_side = app.show_side && area.width >= 96;
    let mid = if show_side {
        Layout::horizontal([Constraint::Min(44), Constraint::Length(36)]).split(rows[0])
    } else {
        Layout::horizontal([Constraint::Min(44)]).split(rows[0])
    };

    // chat canvas
    let inner = mid[0];
    let lines = build_chat(app, inner.width as usize);
    let total_lines = lines.len();
    let h = inner.height as usize;
    let max_scroll = total_lines.saturating_sub(h);
    app.scroll = app.scroll.min(max_scroll);
    let start = total_lines.saturating_sub(h + app.scroll);
    let visible: Vec<Line> = lines.into_iter().skip(start).take(h).collect();
    f.render_widget(Paragraph::new(visible), inner);

    // Claude Code-style vertical scrollbar + top/bottom scroll indicators
    if max_scroll > 0 {
        let mut sb_state = ScrollbarState::new(max_scroll + 1).position(start);
        let sb = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(Some("▲"))
            .end_symbol(Some("▼"))
            .track_symbol(Some("│"))
            .track_style(Style::default().fg(BORDER))
            .thumb_symbol("┃")
            .thumb_style(Style::default().fg(ACCENT));
        f.render_stateful_widget(sb, inner, &mut sb_state);

        if start > 0 {
            let tag = format!(" ▲ {} above (↑ / Wheel) ", start);
            let w = tag.chars().count() as u16;
            let r = Rect::new(
                inner.x + inner.width.saturating_sub(w + 2),
                inner.y,
                w.min(inner.width),
                1,
            );
            f.render_widget(
                Paragraph::new(Span::styled(tag, Style::default().fg(ACCENT))),
                r,
            );
        }
        if app.scroll > 0 {
            let tag = format!(" ▼ {} below (↓ / Wheel / End) ", app.scroll);
            let w = tag.chars().count() as u16;
            let r = Rect::new(
                inner.x + inner.width.saturating_sub(w + 2),
                inner.y + inner.height.saturating_sub(1),
                w.min(inner.width),
                1,
            );
            f.render_widget(
                Paragraph::new(Span::styled(tag, Style::default().fg(ACCENT))),
                r,
            );
        }
    }

    // sidebar (Herder workspace + fleet)
    if show_side {
        let ws_height = (app.workspaces.len().clamp(1, 6) as u16) + 4;
        let side = Layout::vertical([Constraint::Length(ws_height), Constraint::Min(5)]).split(mid[1]);
        app.ws_rect = side[0];
        app.herd_rect = side[1];

        let ws_focused = app.focus == Focus::Workspace;
        let ws_title = if ws_focused {
            "Workspace · [↑/↓ select · Enter switch · Esc back]"
        } else {
            "Workspace (click to switch · /ws)"
        };
        let ws_block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(if ws_focused { CYAN } else { BORDER }))
            .title(Span::styled(
                format!(" {} ", ws_title),
                Style::default().fg(if ws_focused { CYAN } else { TEXT }),
            ));
        let wi = ws_block.inner(side[0]);
        f.render_widget(ws_block, side[0]);

        let active_name = short_cwd();
        let mut wl = vec![
            Line::from(vec![
                Span::styled("▸ ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
                Span::styled(format!("{:<15}", active_name), Style::default().fg(TEXT).add_modifier(Modifier::BOLD)),
                Span::styled(" (active)", Style::default().fg(GREEN)),
            ]),
        ];
        if app.branch.is_empty() {
            wl.push(Line::from(Span::styled("  no git repo", Style::default().fg(DIM))));
        } else {
            wl.push(Line::from(vec![
                Span::styled("  branch ", Style::default().fg(DIM)),
                Span::styled(app.branch.clone(), Style::default().fg(CYAN)),
                Span::styled(
                    if app.dirty > 0 { format!(" · {} dirty", app.dirty) } else { " · clean".into() },
                    Style::default().fg(if app.dirty > 0 { YELLOW } else { GREEN }),
                ),
            ]));
        }

        let others: Vec<_> = app.workspaces.iter().filter(|w| w.name != active_name).collect();
        for (i, other) in others.iter().take(5).enumerate() {
            let is_selected = ws_focused && app.ws_idx == i;
            let (prefix, row_style) = if is_selected {
                ("▸ ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD))
            } else {
                ("  ", Style::default().fg(TEXT))
            };
            let branch_str = if other.branch.is_empty() { String::new() } else { format!("({}) ", other.branch) };
            wl.push(Line::from(vec![
                Span::styled(prefix, row_style),
                Span::styled(format!("{:<14} ", other.name), row_style),
                Span::styled(branch_str, Style::default().fg(CYAN)),
                Span::styled("[switch]", Style::default().fg(if is_selected { ACCENT } else { DIM })),
            ]));
        }
        f.render_widget(Paragraph::new(wl), wi);

        let list = jobs.list();
        let active_cnt = list.iter().filter(|j| j.status == "running" || j.status == "blocked").count();
        let herd_focused = app.focus == Focus::Herd;
        let herd_title = if herd_focused {
            "Herd · [↑/↓ select · Enter log · 'k' kill · Esc back]".to_string()
        } else if active_cnt > 0 {
            format!("Herd · {} active (click to inspect)", active_cnt)
        } else {
            "Herd (click to view logs · /herd)".to_string()
        };
        let hb = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(if herd_focused { CYAN } else { BORDER }))
            .title(Span::styled(
                format!(" {} ", herd_title),
                Style::default().fg(if herd_focused { CYAN } else { TEXT }),
            ));
        let hi = hb.inner(side[1]);
        f.render_widget(hb, side[1]);

        let mut hl: Vec<Line> = vec![];
        if list.is_empty() {
            hl.push(Line::from(Span::styled("Idle — no active agents.", Style::default().fg(DIM))));
            hl.push(Line::from(Span::styled("Subagents spawned via delegate_task", Style::default().fg(DIM))));
            hl.push(Line::from(Span::styled("or /mission appear here.", Style::default().fg(DIM))));
            hl.push(Line::from(Span::styled("Click to view past logs (/herd).", Style::default().fg(DIM))));
        }
        let list_rev: Vec<_> = list.iter().rev().collect();
        let max_items = ((hi.height as usize) / 3).max(1);
        for (i, j) in list_rev.iter().take(max_items).enumerate() {
            let is_selected = herd_focused && app.herd_idx == i;
            let (icon, label, col) = match j.status.as_str() {
                "running" => ("●", "WORKING", GREEN),
                "blocked" => ("▲", "BLOCKED", YELLOW),
                "done" => ("✓", "READY", CYAN),
                "stopped" | "killed" => ("■", "STOPPED", DIM),
                "failed" => ("✗", "FAILED", RED),
                "timeout" => ("⏰", "TIMEOUT", YELLOW),
                _ => ("▲", "ERROR", RED),
            };
            let prefix = if is_selected { "▸" } else { " " };
            let agent_short: String = j.agent.chars().take(11).collect();
            hl.push(Line::from(vec![
                Span::styled(format!("{} ", prefix), Style::default().fg(if is_selected { ACCENT } else { TEXT })),
                Span::styled(format!("{} ", icon), Style::default().fg(col)),
                Span::styled(format!("{:<11} ", agent_short), Style::default().fg(CYAN).add_modifier(Modifier::BOLD)),
                Span::styled(format!("{:<7} ", label), Style::default().fg(col)),
                Span::styled("[log]", Style::default().fg(if is_selected { ACCENT } else { DIM })),
            ]));
            let title_clean: String = j.prompt.split_whitespace().collect::<Vec<_>>().join(" ");
            let title_trunc: String = title_clean.chars().take(hi.width.saturating_sub(4) as usize).collect();
            hl.push(Line::from(Span::styled(
                format!("  ▸ {}", title_trunc),
                Style::default().fg(if is_selected { TEXT } else { DIM }),
            )));
            let action_raw = j
                .output_tail
                .split_once(" — ")
                .map(|(_, a)| a)
                .unwrap_or(&j.output_tail);
            let p: String = action_raw.split_whitespace().collect::<Vec<_>>().join(" ");
            let p: String = p.chars().take(hi.width.saturating_sub(4) as usize).collect();
            hl.push(Line::from(Span::styled(format!("    {}", p), Style::default().fg(DIM))));
        }
        f.render_widget(Paragraph::new(hl), hi);
    }

    // composer (shows live voice-receiving indicator when microphone is active)
    let (comp_title, comp_border_col, comp_title_col) = if let Some((vb, vc)) = voice_banner(app) {
        if app.cur_tool.starts_with("VOICE_RX:") || tools::voice::is_speaking() {
            (format!(" {} ", vb), vc, vc)
        } else if app.busy {
            (" Alfred is on it… ".to_string(), BORDER, ACCENT)
        } else {
            (format!(" You ›  [{}] ", vb), GREEN, ACCENT)
        }
    } else if app.busy {
        (" Alfred is on it… ".to_string(), BORDER, ACCENT)
    } else {
        (" You › ".to_string(), BORDER, ACCENT)
    };
    let cblock = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(comp_border_col))
        .title(Span::styled(
            comp_title,
            Style::default().fg(comp_title_col).add_modifier(Modifier::BOLD),
        ));
    let ci = cblock.inner(rows[1]);
    f.render_widget(cblock, rows[1]);
    let w = ci.width.max(1) as usize;
    f.render_widget(
        Paragraph::new(Span::styled(app.input.clone(), Style::default().fg(TEXT)))
            .wrap(Wrap { trim: false }),
        ci,
    );
    if app.approval.is_none() && !app.show_brain_picker && !app.show_model_picker {
        let byte = byte_idx(&app.input, app.cursor);
        let before = &app.input[..byte];
        let wrapped = wrap(before, w);
        let visible_rows = ci.height.max(1) as usize;
        let row_off = wrapped.len().saturating_sub(1).min(visible_rows - 1);
        let last_width = wrapped
            .last()
            .map(|line| UnicodeWidthStr::width(line.as_str()))
            .unwrap_or(0);
        let cursor_x = ci.x + last_width.min(w.saturating_sub(1)) as u16;
        let cursor_y = ci.y + row_off as u16;
        f.set_cursor_position((cursor_x, cursor_y));
    }

    // slash palette (auto-highlights matching command, ↑/↓ to select, Enter to run)
    if app.input.starts_with('/') && !app.input.contains(' ') && app.approval.is_none() && !app.show_brain_picker && !app.show_model_picker {
        let matches = slash_matches(&app.input);
        if !matches.is_empty() {
            let shown_matches: Vec<&(&str, &str)> = matches.into_iter().take(10).collect();
            let sel_idx = app.slash_idx.min(shown_matches.len().saturating_sub(1));
            let hgt = shown_matches.len() as u16 + 2;
            let r = Rect::new(rows[1].x + 1, rows[1].y.saturating_sub(hgt), 64.min(area.width.saturating_sub(2)), hgt);
            f.render_widget(Clear, r);
            let b = panel("Commands (↑/↓ select · Enter run)");
            let bi = b.inner(r);
            f.render_widget(b, r);
            let ls: Vec<Line> = shown_matches
                .iter()
                .enumerate()
                .map(|(i, (c, d))| {
                    let sel = i == sel_idx;
                    let prefix = if sel { "▸ " } else { "  " };
                    Line::from(vec![
                        Span::styled(prefix, Style::default().fg(ACCENT)),
                        Span::styled(
                            format!("{:<10}", c),
                            Style::default()
                                .fg(if sel { ACCENT } else { CYAN })
                                .add_modifier(if sel { Modifier::BOLD } else { Modifier::empty() }),
                        ),
                        Span::styled(*d, Style::default().fg(if sel { TEXT } else { DIM })),
                    ])
                })
                .collect();
            f.render_widget(Paragraph::new(ls), bi);
        }
    }

    // footer
    app.footer_rect = rows[2];
    let foot = format!(
        "  Enter send · Shift+Enter/Ctrl+J newline · PgUp/PgDn scroll · Ctrl+W workspace · Ctrl+H herd · Ctrl+P brain · Auto: {} · /help",
        app.cfg.autonomy.level
    );
    f.render_widget(Paragraph::new(Span::styled(foot, Style::default().fg(DIM))), rows[2]);

    // Model Switcher Modal (/models or Ctrl+M)
    if app.show_model_picker {
        let matched = filtered_models(&app.provider, &app.model_filter);
        let mw = 76.min(area.width.saturating_sub(4));
        let max_rows = 13usize;
        let mh = ((matched.len().clamp(1, max_rows) as u16) + 5).min(area.height.saturating_sub(2));
        let r = Rect::new(area.x + (area.width - mw) / 2, area.y + (area.height.saturating_sub(mh)) / 2, mw, mh);
        f.render_widget(Clear, r);
        let b = panel("Select Model (type to filter · ↑/↓ move · Enter select · Esc close)");
        let bi = b.inner(r);
        f.render_widget(b, r);

        let mut ls: Vec<Line> = vec![
            Line::from(vec![
                Span::styled("  Search › ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
                Span::styled(
                    if app.model_filter.is_empty() {
                        "(type model name, e.g. flash, argon, sonnet, opus…)".to_string()
                    } else {
                        app.model_filter.clone()
                    },
                    Style::default().fg(if app.model_filter.is_empty() { DIM } else { TEXT }),
                ),
            ]),
            Line::from(Span::styled("  ──────────────────────────────────────────────────────────────────────", Style::default().fg(BORDER))),
        ];

        if matched.is_empty() {
            ls.push(Line::from(Span::styled("  No models match your filter.", Style::default().fg(DIM))));
        } else {
            let sel_idx = app.model_idx.min(matched.len().saturating_sub(1));
            let offset = sel_idx.saturating_sub(max_rows - 1);
            for (i, m) in matched.iter().enumerate().skip(offset).take(max_rows) {
                let sel = i == sel_idx;
                let is_active = m.id == app.model && m.provider == app.provider;
                let prefix = if sel { "▸ " } else { "  " };
                ls.push(Line::from(vec![
                    Span::styled(prefix, Style::default().fg(ACCENT)),
                    Span::styled(
                        format!("{:<25}", m.id),
                        Style::default()
                            .fg(if sel { ACCENT } else { CYAN })
                            .add_modifier(if sel { Modifier::BOLD } else { Modifier::empty() }),
                    ),
                    Span::styled(
                        format!("[{:<10}] ", m.provider),
                        Style::default().fg(if is_active { GREEN } else { DIM }),
                    ),
                    Span::styled(
                        if is_active { format!("✓ {}", m.label) } else { m.label.to_string() },
                        Style::default().fg(if is_active { GREEN } else { TEXT }),
                    ),
                ]));
            }
        }
        f.render_widget(Paragraph::new(ls), bi);
    }

    // Brain Switcher Modal (Ctrl+P or /brain)
    if app.show_brain_picker {
        let all = providers();
        let mw = 68.min(area.width.saturating_sub(4));
        let mh = (all.len() as u16 + 4).min(area.height.saturating_sub(2));
        let r = Rect::new(area.x + (area.width - mw) / 2, area.y + (area.height.saturating_sub(mh)) / 2, mw, mh);
        f.render_widget(Clear, r);
        let b = panel("Select Brain (↑/↓ Enter, Esc close)");
        let bi = b.inner(r);
        f.render_widget(b, r);
        let mut ls: Vec<Line> = vec![];
        let max_rows = mh.saturating_sub(4).max(1) as usize;
        let offset = app.brain_idx.saturating_sub(max_rows.saturating_sub(1));
        for (i, (key, pr)) in all.iter().enumerate().skip(offset).take(max_rows) {
            let sel = i == app.brain_idx;
            let avail = if let Some(bin) = cli_binary_for(key) {
                if which::which(bin).is_ok() { "✓ installed" } else { "not on PATH" }
            } else if key == &"ollama" {
                "local"
            } else {
                "API"
            };
            let prefix = if sel { "▸ " } else { "  " };
            ls.push(Line::from(vec![
                Span::styled(prefix, Style::default().fg(ACCENT)),
                Span::styled(
                    format!("{:<14}", key),
                    Style::default()
                        .fg(if sel { ACCENT } else { CYAN })
                        .add_modifier(if sel { Modifier::BOLD } else { Modifier::empty() }),
                ),
                Span::styled(format!("[{:<11}] ", avail), Style::default().fg(if avail == "✓ installed" { GREEN } else { DIM })),
                Span::styled(pr.label, Style::default().fg(TEXT)),
            ]));
        }
        f.render_widget(Paragraph::new(ls), bi);
    }

    // approval modal
    if let Some(req) = &app.approval {
        let mw = 64.min(area.width.saturating_sub(4));
        let body = wrap(&req.prompt, mw.saturating_sub(4) as usize);
        let mh = (body.len() as u16 + 4).min(area.height.saturating_sub(2));
        let r = Rect::new(area.x + (area.width - mw) / 2, area.y + (area.height.saturating_sub(mh)) / 2, mw, mh);
        f.render_widget(Clear, r);
        let b = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(ACCENT))
            .title(Span::styled(" ? Confirm ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)));
        let bi = b.inner(r);
        f.render_widget(b, r);
        let mut ls: Vec<Line> = body.into_iter().map(|l| Line::from(Span::styled(l, Style::default().fg(TEXT)))).collect();
        ls.push(Line::raw(""));
        ls.push(Line::from(vec![
            Span::styled("[y] ", Style::default().fg(GREEN).add_modifier(Modifier::BOLD)),
            Span::styled("Proceed    ", Style::default().fg(TEXT)),
            Span::styled("[N] ", Style::default().fg(RED).add_modifier(Modifier::BOLD)),
            Span::styled("Decline", Style::default().fg(TEXT)),
        ]));
        f.render_widget(Paragraph::new(ls), bi);
    }
}

// ---- input -----------------------------------------------------------------
fn byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map(|(i, _)| i).unwrap_or(s.len())
}

fn switch_brain(app: &mut App, key: &str, tx: &Sender<Cmd>) {
    let Some(pr) = preset(key) else {
        app.push(Msg::Warn(format!(
            "Unknown brain '{}'. Options: cli:claude, cli:codex, cli:opencode, cli:agy, meta, openai, openrouter, groq, zai, ollama",
            key
        )));
        return;
    };
    app.cfg.provider = key.to_string();
    app.cfg.base_url = pr.base_url.to_string();
    app.cfg.model = pr.model.to_string();
    app.provider = app.cfg.provider.clone();
    app.model = app.cfg.resolved_model();
    let _ = app.cfg.save();
    let _ = tx.send(Cmd::UpdateCfg(app.cfg.clone()));
    app.push(Msg::Notice(format!("✓ Brain switched to {} (model: {})", app.provider, app.model)));

    // Immediately open the Model Picker for the newly selected brain if it offers multiple models
    let avail_models = filtered_models(&app.provider, "");
    if avail_models.len() > 1 {
        app.show_model_picker = true;
        app.model_filter.clear();
        app.model_idx = avail_models
            .iter()
            .position(|m| m.id == app.model && m.provider == app.provider)
            .unwrap_or(0);
    }
}

fn switch_model(app: &mut App, m: &ModelOption, tx: &Sender<Cmd>) {
    if m.provider != app.cfg.provider {
        app.cfg.provider = m.provider.to_string();
        if let Some(pr) = preset(m.provider) {
            app.cfg.base_url = pr.base_url.to_string();
        }
    }
    app.cfg.model = m.id.to_string();
    app.provider = app.cfg.provider.clone();
    app.model = app.cfg.resolved_model();
    let _ = app.cfg.save();
    let _ = tx.send(Cmd::UpdateCfg(app.cfg.clone()));
    app.push(Msg::Notice(format!(
        "✓ Model switched to {} ({}) on {}",
        app.model, m.label, app.provider
    )));
}

fn slash(app: &mut App, line: &str, tx: &Sender<Cmd>, memory: &Arc<Mutex<Memory>>, jobs: &Jobs) {
    let (raw_name, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    // Auto-resolve partial slash commands (e.g. /m -> /models, /mo -> /models, /b -> /brain, /bra -> /brain)
    let resolved_name = if SLASH.iter().any(|(c, _)| *c == raw_name)
        || matches!(raw_name, "/quit" | "/q" | "/model" | "/jobs" | "/stop" | "/workspaces")
    {
        raw_name
    } else if let Some((matched, _)) = slash_matches(raw_name).first() {
        matched
    } else {
        raw_name
    };

    match resolved_name {
        "/exit" | "/quit" | "/q" => app.quit = true,
        "/help" => {
            let mut t = String::from("Commands:\n");
            for (c, d) in SLASH {
                t.push_str(&format!("  {:<10} {}\n", c, d));
            }
            t.push_str("\nKeys: Enter send · Shift+Enter or Ctrl+J newline · ↑/↓ history · PgUp/PgDn scroll · Tab complete\n      Ctrl+P brain · Ctrl+M models · Ctrl+B sidebar · Ctrl+W workspace · Ctrl+H herd · Ctrl+K stop all · Ctrl+C exit");
            app.push(Msg::Notice(t));
        }
        "/models" | "/model" => {
            if rest.is_empty() {
                app.show_model_picker = true;
                app.model_filter.clear();
                let list = filtered_models(&app.provider, "");
                app.model_idx = list
                    .iter()
                    .position(|m| m.id == app.model && m.provider == app.provider)
                    .unwrap_or(0);
            } else {
                let matches = filtered_models(&app.provider, rest);
                if let Some(exact) = matches.iter().find(|m| m.id.eq_ignore_ascii_case(rest)) {
                    switch_model(app, exact, tx);
                } else if matches.len() == 1 {
                    switch_model(app, &matches[0], tx);
                } else if !matches.is_empty() {
                    app.show_model_picker = true;
                    app.model_filter = rest.to_string();
                    app.model_idx = 0;
                } else {
                    // Allow custom model ID directly
                    app.cfg.model = rest.to_string();
                    app.model = app.cfg.resolved_model();
                    let _ = app.cfg.save();
                    let _ = tx.send(Cmd::UpdateCfg(app.cfg.clone()));
                    app.push(Msg::Notice(format!("✓ Model set to {} on {}", app.model, app.provider)));
                }
            }
        }
        "/brain" => {
            if rest.is_empty() {
                app.show_brain_picker = true;
            } else {
                switch_brain(app, rest, tx);
            }
        }
        "/auto" => {
            let lvl = rest.to_uppercase();
            if matches!(lvl.as_str(), "L0" | "L1" | "L2" | "L3") {
                app.cfg.autonomy.level = lvl.clone();
                let _ = app.cfg.save();
                let _ = tx.send(Cmd::UpdateCfg(app.cfg.clone()));
                app.push(Msg::Notice(format!("✓ Autonomy level set to {}", lvl)));
            } else {
                app.push(Msg::Notice(format!(
                    "Current autonomy: {} (Use `/auto L0` Ask, `/auto L1` Supervised, `/auto L2` Autonomous, `/auto L3` Full Auto)",
                    app.cfg.autonomy.level
                )));
            }
        }
        "/herd" | "/jobs" => {
            let list = jobs.list();
            if list.is_empty() {
                app.push(Msg::Notice("No delegated jobs recorded yet.".into()));
            } else {
                let mut out = String::from("Herder Agent Fleet:\n");
                for j in list.iter().rev().take(15) {
                    out.push_str(&format!(
                        "  • {} [{}] ({}) @ {} — {}\n",
                        j.id,
                        j.status.to_uppercase(),
                        j.agent,
                        j.cwd,
                        j.started
                    ));
                }
                out.push_str("Use `/log <id>` to inspect output or `/kill <id|all>` to stop.");
                app.push(Msg::Notice(out));
            }
        }
        "/log" => {
            if rest.is_empty() {
                if let Some(last) = jobs.list().last() {
                    if let Some((id, log)) = jobs.read_log(&last.id) {
                        app.push(Msg::Notice(format!("── Log: {} ──\n{}", id, crate::config::truncate(&log, 3000))));
                    }
                } else {
                    app.push(Msg::Notice("Usage: /log <job_id>".into()));
                }
            } else if let Some((id, log)) = jobs.read_log(rest) {
                app.push(Msg::Notice(format!("── Log: {} ──\n{}", id, crate::config::truncate(&log, 3000))));
            } else {
                app.push(Msg::Warn(format!("No job matching '{}'.", rest)));
            }
        }
        "/kill" | "/stop" => {
            tools::voice::stop_speaking();
            let target = if rest.is_empty() { "all" } else { rest };
            match jobs.kill(target) {
                Ok(k) => app.push(Msg::Notice(format!("✓ Stopped {} job(s): {:?} (and halted active speech)", k.len(), k))),
                Err(e) => app.push(Msg::Warn(e)),
            }
        }
        "/ws" | "/workspaces" => {
            if rest.is_empty() {
                app.refresh_workspaces();
                let mut out = String::from("Tracked Workspaces:\n");
                for w in &app.workspaces {
                    out.push_str(&format!(
                        "  • {:<18} ({}) — {}\n",
                        w.name,
                        if w.branch.is_empty() { "no-git" } else { &w.branch },
                        w.path
                    ));
                }
                out.push_str("Switch with `/ws <path>`");
                app.push(Msg::Notice(out));
            } else {
                let p = std::path::PathBuf::from(rest);
                if p.exists() && std::env::set_current_dir(&p).is_ok() {
                    workspaces::register_workspace(&p);
                    app.refresh_workspaces();
                    app.push(Msg::Notice(format!("✓ Switched workspace to {}", p.display())));
                } else {
                    app.push(Msg::Warn(format!("Could not switch to '{}'", rest)));
                }
            }
        }
        "/mission" => {
            if rest.is_empty() {
                let ms = crate::autonomy::load_missions();
                if ms.is_empty() {
                    app.push(Msg::Notice("Usage: /mission <goal> — starts a planned, verified autonomous mission.".into()));
                } else {
                    for m in ms.iter().take(5) {
                        app.push(Msg::Notice(format!("• {} [{}]: {}", m.id, m.status, m.goal)));
                    }
                }
            } else {
                let prompt = format!(
                    "Start an autonomous mission using manage_missions(action='start', goal={:?}), execute each step carefully, verify the result, update steps with manage_missions(action='update_step'), and provide a concise final report.",
                    rest
                );
                app.push(Msg::You(format!("/mission {}", rest)));
                app.busy = true;
                let _ = tx.send(Cmd::Ask(prompt));
            }
        }
        "/teach" => {
            if rest.is_empty() {
                app.push(Msg::Notice("Usage: /teach <topic> (e.g. `/teach rust ownership` or `/teach system design`)".into()));
            } else {
                let prompt = format!(
                    "Teach me about {:?} using the teach_topic tool, then walk me through the mental model, diagram, and a quick practice question.",
                    rest
                );
                app.push(Msg::You(format!("/teach {}", rest)));
                app.busy = true;
                let _ = tx.send(Cmd::Ask(prompt));
            }
        }
        "/voice" => {
            match rest {
                "" | "toggle" => {
                    app.cfg.voice.speak_replies = !app.cfg.voice.speak_replies;
                    let _ = app.cfg.save();
                    let _ = tx.send(Cmd::UpdateCfg(app.cfg.clone()));
                    if app.cfg.voice.speak_replies {
                        app.push(Msg::Notice(
                            "🎙 Voice Mode ON — spoken replies enabled & microphone listening started (speak now, or press Esc to cancel mic).".into(),
                        ));
                        if !app.busy {
                            tools::voice::stop_speaking();
                            app.busy = true;
                            app.cur_tool = "VOICE_RX:Silence:0:".into();
                            let _ = tx.send(Cmd::Say(8));
                        }
                    } else {
                        tools::voice::stop_speaking();
                        app.push(Msg::Notice("✓ Voice Mode OFF.".into()));
                    }
                }
                "on" => {
                    app.cfg.voice.speak_replies = true;
                    let _ = app.cfg.save();
                    let _ = tx.send(Cmd::UpdateCfg(app.cfg.clone()));
                    app.push(Msg::Notice(
                        "🎙 Voice Mode ON — spoken replies enabled & microphone listening started (speak now!).".into(),
                    ));
                    if !app.busy {
                        tools::voice::stop_speaking();
                        app.busy = true;
                        app.cur_tool = "VOICE_RX:Silence:0:".into();
                        let _ = tx.send(Cmd::Say(8));
                    }
                }
                "off" | "stop" => {
                    tools::voice::stop_speaking();
                    app.cfg.voice.speak_replies = false;
                    let _ = app.cfg.save();
                    let _ = tx.send(Cmd::UpdateCfg(app.cfg.clone()));
                    app.push(Msg::Notice("✓ Voice stopped / disabled.".into()));
                }
                "list" => match tools::voice::installed_voices() {
                    Ok(vs) => app.push(Msg::Notice(format!("Installed voices: {}", vs.join(", ")))),
                    Err(e) => app.push(Msg::Warn(e)),
                },
                _ => app.push(Msg::Notice("Usage: /voice [on|off|stop|list] or /say for push-to-talk".into())),
            }
        }
        "/say" => {
            if app.busy {
                app.push(Msg::Notice("Wait for the current request to finish first.".into()));
            } else {
                tools::voice::stop_speaking();
                app.busy = true;
                app.cur_tool = "VOICE_RX:Silence:0:".into();
                let _ = tx.send(Cmd::Say(8));
            }
        }
        "/gmail" => {
            if rest.eq_ignore_ascii_case("open") {
                let _ = open::that("https://myaccount.google.com/apppasswords");
                app.push(Msg::Notice("✓ Opened https://myaccount.google.com/apppasswords in your browser. Once you copy your 16-character App Password, run: `/gmail you@gmail.com abcd efgh ijkl mnop`".into()));
            } else if let Some((addr, pw)) = rest.split_once(' ') {
                let addr = addr.trim();
                let pw = pw.trim();
                if addr.contains('@') && !pw.is_empty() {
                    app.cfg.gmail.address = addr.to_string();
                    app.cfg.gmail.app_password = pw.to_string();
                    let _ = app.cfg.save();
                    let _ = tx.send(Cmd::UpdateCfg(app.cfg.clone()));
                    app.push(Msg::Notice(format!("✓ Gmail connected for {}! You can now ask ALFRED to check, read, or send emails.", addr)));
                } else {
                    app.push(Msg::Notice("Usage: `/gmail you@gmail.com abcd efgh ijkl mnop` (or `/gmail open` to generate a Google App Password)".into()));
                }
            } else {
                let status = if app.cfg.gmail.address.is_empty() {
                    "not configured".to_string()
                } else {
                    format!("connected ({})", app.cfg.gmail.address)
                };
                app.push(Msg::Notice(format!(
                    "Gmail status: {}\n1. Run `/gmail open` to create a 16-char Google App Password\n2. Run `/gmail you@gmail.com abcd efgh ijkl mnop` to link your inbox.",
                    status
                )));
            }
        }
        "/telegram" => {
            if let Some(tok) = rest.strip_prefix("token ") {
                app.cfg.telegram.bot_token = tok.trim().to_string();
                app.cfg.telegram.enabled = true;
                let _ = app.cfg.save();
                app.push(Msg::Notice("✓ Telegram bot token saved & enabled. Restart Alfred or run `alfred telegram` to connect.".into()));
            } else {
                app.push(Msg::Notice(format!(
                    "Telegram gateway: enabled={} · allowed_chats={:?}\nSet token with: /telegram token <BOT_TOKEN>",
                    app.cfg.telegram.enabled, app.cfg.telegram.allowed_chat_ids
                )));
            }
        }
        "/new" => {
            let _ = tx.send(Cmd::New);
            app.msgs.clear();
            app.push(Msg::Notice("✓ Fresh session. Alfred has amnesia (the useful kind).".into()));
        }
        "/clear" => app.msgs.clear(),
        "/tools" => {
            match rest {
                "on" | "true" | "show" => {
                    app.show_tools = true;
                    app.push(Msg::Notice("✓ Tool calls in chat: ON (visible)".into()));
                }
                "off" | "false" | "hide" => {
                    app.show_tools = false;
                    app.push(Msg::Notice("✓ Tool calls in chat: OFF (hidden — clean dialogue)".into()));
                }
                _ => {
                    app.show_tools = !app.show_tools;
                    let s = if app.show_tools { "ON (visible)" } else { "OFF (hidden — clean dialogue)" };
                    app.push(Msg::Notice(format!("✓ Tool calls in chat: {} (toggle with `/tools`)", s)));
                }
            }
        }
        "/side" => app.show_side = !app.show_side,
        "/gui" => {
            match rest {
                "on" | "start" => {
                    let mut guard = GUI_SERVER.lock().unwrap();
                    if let Some(ref h) = *guard {
                        app.push(Msg::Notice(format!("✓ GUI server is already running at {}", h.url())));
                    } else {
                        let gui_cfg = alfred_gui::GuiConfig::default();
                        let jobs_inst = std::sync::Arc::new(alfred_gui::Jobs::new());
                        let backend = std::sync::Arc::new(crate::chat_backend::AlfredChatBackend::new(
                            app.cfg.clone(),
                            memory.clone(),
                            jobs.clone(),
                        ));
                        match alfred_gui::start_gui_server_with_chat(jobs_inst, gui_cfg, backend) {
                            Ok(h) => {
                                let url = h.url();
                                *guard = Some(h);
                                app.push(Msg::Notice(format!("✓ GUI Command Center running at {}\nUse `/gui open` to view in browser, `/gui off` to stop.", url)));
                            }
                            Err(e) => {
                                app.push(Msg::Warn(format!("Failed to start GUI server: {}", e)));
                            }
                        }
                    }
                }
                "off" | "stop" => {
                    let mut guard = GUI_SERVER.lock().unwrap();
                    if let Some(h) = guard.take() {
                        h.shutdown();
                        app.push(Msg::Notice("✓ GUI Command Center stopped.".into()));
                    } else {
                        app.push(Msg::Notice("GUI server is not currently running.".into()));
                    }
                }
                "open" => {
                    let mut guard = GUI_SERVER.lock().unwrap();
                    if let Some(ref h) = *guard {
                        let url = h.url();
                        let _ = alfred_gui::launch_desktop_window(&url);
                        app.push(Msg::Notice(format!("✓ Opened GUI Command Center ({})", url)));
                    } else {
                        let mut gui_cfg = alfred_gui::GuiConfig::default();
                        gui_cfg.open_window = true;
                        let jobs_inst = std::sync::Arc::new(alfred_gui::Jobs::new());
                        let backend = std::sync::Arc::new(crate::chat_backend::AlfredChatBackend::new(
                            app.cfg.clone(),
                            memory.clone(),
                            jobs.clone(),
                        ));
                        match alfred_gui::start_gui_server_with_chat(jobs_inst, gui_cfg, backend) {
                            Ok(h) => {
                                let url = h.url();
                                *guard = Some(h);
                                app.push(Msg::Notice(format!("✓ Started and opened GUI Command Center at {}", url)));
                            }
                            Err(e) => {
                                app.push(Msg::Warn(format!("Failed to start GUI server: {}", e)));
                            }
                        }
                    }
                }
                _ => {
                    let guard = GUI_SERVER.lock().unwrap();
                    if let Some(ref h) = *guard {
                        app.push(Msg::Notice(format!(
                            "GUI Command Center status: RUNNING at {}\nCommands: `/gui open` (launch window), `/gui off` (stop server)",
                            h.url()
                        )));
                    } else {
                        app.push(Msg::Notice(
                            "GUI Command Center status: STOPPED\nCommands: `/gui on` (start server), `/gui open` (start and open in browser)".into()
                        ));
                    }
                }
            }
        }
        "/memory" => {
            let facts = memory.lock().map(|m| m.recall("", 30)).unwrap_or_default();
            if facts.is_empty() {
                app.push(Msg::Notice("(no facts stored yet)".into()));
            }
            for f in facts {
                app.push(Msg::Notice(format!("• [{}] {}: {}", f.category, f.key, f.value)));
            }
        }
        other => app.push(Msg::Warn(format!("Unknown command {}. Try /help", other))),
    }
}

fn submit(app: &mut App, tx: &Sender<Cmd>, memory: &Arc<Mutex<Memory>>, jobs: &Jobs) {
    let mut line = app.input.trim().to_string();
    if line.is_empty() {
        return;
    }
    // If the user typed a slash prefix (like `/m`, `/mo`, `/b`, `/bra`) and pressed Enter,
    // automatically resolve it to the currently highlighted command in the slash popup!
    if line.starts_with('/') && !line.contains(' ') {
        let matches: Vec<&(&str, &str)> = slash_matches(&line).into_iter().take(10).collect();
        if !matches.is_empty() {
            let idx = app.slash_idx.min(matches.len() - 1);
            line = matches[idx].0.to_string();
        }
    }
    app.input.clear();
    app.cursor = 0;
    app.slash_idx = 0;
    app.hist_idx = None;
    if app.history.last() != Some(&line) {
        app.history.push(line.clone());
    }
    if line.starts_with('/') {
        slash(app, &line, tx, memory, jobs);
        return;
    }
    if app.busy {
        app.push(Msg::Notice("Alfred is still working — one request at a time for now.".into()));
        app.input = line;
        app.cursor = app.input.chars().count();
        return;
    }
    app.push(Msg::You(line.clone()));
    app.busy = true;
    let _ = tx.send(Cmd::Ask(line));
}

fn in_rect(col: u16, row: u16, r: Rect) -> bool {
    r.width > 0 && r.height > 0 && col >= r.x && col < r.x.saturating_add(r.width) && row >= r.y && row < r.y.saturating_add(r.height)
}

fn on_mouse_click(
    app: &mut App,
    col: u16,
    row: u16,
    tx: &Sender<Cmd>,
    memory: &Arc<Mutex<Memory>>,
    jobs: &Jobs,
) {
    // 1. Did the user click inside Workspace panel?
    if app.show_side && in_rect(col, row, app.ws_rect) {
        app.focus = Focus::Workspace;
        let inner_y = row.saturating_sub(app.ws_rect.y + 1);
        let active_name = short_cwd();
        let others: Vec<_> = app.workspaces.iter().filter(|w| w.name != active_name).collect();
        // Line 0 is active workspace, Line 1 is branch
        // Line 2.. are the other workspaces
        if inner_y >= 2 {
            let idx = (inner_y - 2) as usize;
            if let Some(target_ws) = others.get(idx) {
                app.ws_idx = idx;
                let name = target_ws.name.clone();
                let path_buf = std::path::PathBuf::from(&target_ws.path);
                drop(others);
                if std::env::set_current_dir(&path_buf).is_ok() {
                    workspaces::register_workspace(&path_buf);
                    app.refresh_workspaces();
                    app.push(Msg::Notice(format!("✓ Switched active workspace to {} ({})", name, path_buf.display())));
                } else {
                    app.push(Msg::Warn(format!("Could not switch to {}", path_buf.display())));
                }
            }
        }
        return;
    }

    // 2. Did the user click inside Herd panel?
    if app.show_side && in_rect(col, row, app.herd_rect) {
        app.focus = Focus::Herd;
        let inner_y = row.saturating_sub(app.herd_rect.y + 1);
        let list = jobs.list();
        let list_rev: Vec<_> = list.iter().rev().collect();
        let job_idx = (inner_y / 3) as usize;
        if let Some(j) = list_rev.get(job_idx) {
            app.herd_idx = job_idx;
            if let Some((id, log)) = jobs.read_log(&j.id) {
                let tail = crate::config::truncate(&log, 4000);
                app.push(Msg::Notice(format!("── Job Log: {} ({}) [{}] ──\n{}", id, j.agent, j.status.to_uppercase(), tail)));
            } else {
                app.push(Msg::Notice(format!("── Job: {} ({}) [{}] ──\nPrompt: {}\nOutput tail: {}", j.id, j.agent, j.status, j.prompt, j.output_tail)));
            }
        } else if list.is_empty() {
            app.push(Msg::Notice("Herder fleet is idle. Parallel subagents spawned via `delegate_task` will appear here.".into()));
        }
        return;
    }

    // 3. Did the user click inside Footer bar?
    if in_rect(col, row, app.footer_rect) {
        if col >= 14 && col < 34 {
            app.show_side = true;
            app.focus = Focus::Workspace;
        } else if col >= 34 && col < 48 {
            app.show_side = true;
            app.focus = Focus::Herd;
        } else if col >= 48 && col < 60 {
            app.show_model_picker = !app.show_model_picker;
            app.model_filter.clear();
            app.model_idx = 0;
        } else if col >= 60 && col < 74 {
            app.show_brain_picker = !app.show_brain_picker;
        } else if col >= 74 && col < 84 {
            app.show_tools = !app.show_tools;
            let s = if app.show_tools { "ON (visible)" } else { "OFF (hidden)" };
            app.push(Msg::Notice(format!("✓ Tool calls in chat: {}", s)));
        } else if col >= 84 {
            slash(app, "/help", tx, memory, jobs);
        }
        return;
    }

    // 4. Click elsewhere returns focus to chat input
    app.focus = Focus::Input;
}

fn on_key(app: &mut App, key: crossterm::event::KeyEvent, tx: &Sender<Cmd>, memory: &Arc<Mutex<Memory>>, jobs: &Jobs) {
    if let Some(req) = app.approval.take() {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                let _ = req.reply.send(true);
                app.push(Msg::Notice("✓ approved".into()));
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Enter => {
                let _ = req.reply.send(false);
                app.push(Msg::Notice("✗ declined".into()));
            }
            _ => app.approval = Some(req),
        }
        return;
    }

    if app.show_model_picker {
        let matched = filtered_models(&app.provider, &app.model_filter);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => app.show_model_picker = false,
            KeyCode::Up => app.model_idx = app.model_idx.saturating_sub(1),
            KeyCode::Down => {
                if !matched.is_empty() {
                    app.model_idx = (app.model_idx + 1).min(matched.len() - 1);
                }
            }
            KeyCode::Backspace => {
                app.model_filter.pop();
                app.model_idx = 0;
            }
            KeyCode::Char('c') if ctrl => app.show_model_picker = false,
            KeyCode::Char(c) if !ctrl => {
                app.model_filter.push(c);
                app.model_idx = 0;
            }
            KeyCode::Enter => {
                app.show_model_picker = false;
                if let Some(m) = matched.get(app.model_idx.min(matched.len().saturating_sub(1))) {
                    switch_model(app, m, tx);
                }
            }
            _ => {}
        }
        return;
    }

    if app.show_brain_picker {
        let all = providers();
        match key.code {
            KeyCode::Esc => app.show_brain_picker = false,
            KeyCode::Up => app.brain_idx = app.brain_idx.saturating_sub(1),
            KeyCode::Down => app.brain_idx = (app.brain_idx + 1).min(all.len().saturating_sub(1)),
            KeyCode::Enter => {
                app.show_brain_picker = false;
                if let Some((k, _)) = all.get(app.brain_idx) {
                    switch_brain(app, k, tx);
                }
            }
            _ => {}
        }
        return;
    }

    if app.focus == Focus::Workspace {
        match key.code {
            KeyCode::Esc => {
                app.focus = Focus::Input;
            }
            KeyCode::Up => {
                app.ws_idx = app.ws_idx.saturating_sub(1);
            }
            KeyCode::Down => {
                let active_name = short_cwd();
                let others_cnt = app.workspaces.iter().filter(|w| w.name != active_name).count();
                if others_cnt > 0 {
                    app.ws_idx = (app.ws_idx + 1).min(others_cnt - 1);
                }
            }
            KeyCode::Enter => {
                let active_name = short_cwd();
                let others: Vec<_> = app.workspaces.iter().filter(|w| w.name != active_name).collect();
                if let Some(target_ws) = others.get(app.ws_idx) {
                    let name = target_ws.name.clone();
                    let path_buf = std::path::PathBuf::from(&target_ws.path);
                    drop(others);
                    if std::env::set_current_dir(&path_buf).is_ok() {
                        workspaces::register_workspace(&path_buf);
                        app.refresh_workspaces();
                        app.push(Msg::Notice(format!("✓ Switched active workspace to {} ({})", name, path_buf.display())));
                    } else {
                        app.push(Msg::Warn(format!("Could not switch to {}", path_buf.display())));
                    }
                }
                app.focus = Focus::Input;
            }
            KeyCode::Tab => {
                app.focus = Focus::Herd;
            }
            _ => {}
        }
        return;
    }

    if app.focus == Focus::Herd {
        match key.code {
            KeyCode::Esc => {
                app.focus = Focus::Input;
            }
            KeyCode::Up => {
                app.herd_idx = app.herd_idx.saturating_sub(1);
            }
            KeyCode::Down => {
                let list = jobs.list();
                if !list.is_empty() {
                    app.herd_idx = (app.herd_idx + 1).min(list.len() - 1);
                }
            }
            KeyCode::Enter => {
                let list = jobs.list();
                let list_rev: Vec<_> = list.iter().rev().collect();
                if let Some(j) = list_rev.get(app.herd_idx) {
                    if let Some((id, log)) = jobs.read_log(&j.id) {
                        let tail = crate::config::truncate(&log, 4000);
                        app.push(Msg::Notice(format!("── Job Log: {} ({}) [{}] ──\n{}", id, j.agent, j.status.to_uppercase(), tail)));
                    } else {
                        app.push(Msg::Notice(format!("── Job: {} ({}) [{}] ──\nPrompt: {}\nOutput tail: {}", j.id, j.agent, j.status, j.prompt, j.output_tail)));
                    }
                }
                app.focus = Focus::Input;
            }
            KeyCode::Char('k') | KeyCode::Delete => {
                let list = jobs.list();
                let list_rev: Vec<_> = list.iter().rev().collect();
                if let Some(j) = list_rev.get(app.herd_idx) {
                    let _ = jobs.kill(&j.id);
                    app.push(Msg::Notice(format!("🛑 Stopped job {} ({}).", j.id, j.agent)));
                }
                app.focus = Focus::Input;
            }
            KeyCode::Tab => {
                app.focus = Focus::Input;
            }
            _ => {}
        }
        return;
    }

    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let slash_active = app.input.starts_with('/') && !app.input.contains(' ');
    let slash_len = if slash_active {
        slash_matches(&app.input).len().min(10)
    } else {
        0
    };

    match key.code {
        KeyCode::Char('j') if ctrl => {
            let b = byte_idx(&app.input, app.cursor);
            app.input.insert(b, '\n');
            app.cursor += 1;
            app.slash_idx = 0;
        }
        KeyCode::Char('c') if ctrl => app.quit = true,
        KeyCode::Char('b') if ctrl => app.show_side = !app.show_side,
        KeyCode::Char('w') if ctrl => {
            if app.focus == Focus::Workspace {
                app.focus = Focus::Input;
            } else {
                app.show_side = true;
                app.focus = Focus::Workspace;
            }
        }
        KeyCode::Char('h') if ctrl => {
            if app.focus == Focus::Herd {
                app.focus = Focus::Input;
            } else {
                app.show_side = true;
                app.focus = Focus::Herd;
            }
        }
        KeyCode::Char('p') if ctrl => app.show_brain_picker = !app.show_brain_picker,
        KeyCode::Char('m') if ctrl => {
            app.show_model_picker = !app.show_model_picker;
            app.model_filter.clear();
            app.model_idx = 0;
        }
        KeyCode::Char('k') if ctrl => {
            tools::voice::stop_speaking();
            let killed = jobs.kill("all").unwrap_or_default();
            app.push(Msg::Notice(format!("🛑 Kill switch: stopped {} background job(s) and halted speech.", killed.len())));
        }
        KeyCode::Char('l') if ctrl => app.msgs.clear(),
        KeyCode::Enter => {
            if key.modifiers.contains(KeyModifiers::SHIFT) || key.modifiers.contains(KeyModifiers::ALT) {
                let b = byte_idx(&app.input, app.cursor);
                app.input.insert(b, '\n');
                app.cursor += 1;
                app.slash_idx = 0;
            } else {
                submit(app, tx, memory, jobs);
            }
        }
        KeyCode::Esc => {
            if tools::voice::is_listening() || tools::voice::is_speaking() {
                tools::voice::stop_speaking();
            }
            app.input.clear();
            app.cursor = 0;
            app.slash_idx = 0;
        }
        KeyCode::Tab => {
            if slash_len > 0 {
                let matches = slash_matches(&app.input);
                if let Some((c, _)) = matches.get(app.slash_idx.min(slash_len - 1)) {
                    app.input = format!("{} ", c);
                    app.cursor = app.input.chars().count();
                    app.slash_idx = 0;
                }
            } else if app.input.is_empty() && app.show_side {
                app.focus = Focus::Workspace;
            }
        }
        KeyCode::Backspace => {
            if app.cursor > 0 {
                let b = byte_idx(&app.input, app.cursor - 1);
                app.input.remove(b);
                app.cursor -= 1;
                app.slash_idx = 0;
            }
        }
        KeyCode::Delete => {
            if app.cursor < app.input.chars().count() {
                let b = byte_idx(&app.input, app.cursor);
                app.input.remove(b);
                app.slash_idx = 0;
            }
        }
        KeyCode::Left => app.cursor = app.cursor.saturating_sub(1),
        KeyCode::Right => app.cursor = (app.cursor + 1).min(app.input.chars().count()),
        KeyCode::Home => {
            if app.input.is_empty() {
                app.scroll = usize::MAX;
            } else {
                app.cursor = 0;
            }
        }
        KeyCode::End => {
            if app.input.is_empty() {
                app.scroll = 0;
            } else {
                app.cursor = app.input.chars().count();
            }
        }
        KeyCode::Up => {
            if slash_len > 0 {
                app.slash_idx = app.slash_idx.saturating_sub(1);
            } else if ctrl || key.modifiers.contains(KeyModifiers::SHIFT) {
                app.scroll = app.scroll.saturating_add(3);
            } else if !app.history.is_empty() {
                let i = app.hist_idx.map(|i| i.saturating_sub(1)).unwrap_or(app.history.len() - 1);
                app.hist_idx = Some(i);
                app.input = app.history[i].clone();
                app.cursor = app.input.chars().count();
            }
        }
        KeyCode::Down => {
            if slash_len > 0 {
                app.slash_idx = (app.slash_idx + 1).min(slash_len - 1);
            } else if ctrl || key.modifiers.contains(KeyModifiers::SHIFT) {
                if app.scroll > 0 {
                    app.scroll = app.scroll.saturating_sub(3);
                }
            } else if let Some(i) = app.hist_idx {
                if i + 1 < app.history.len() {
                    app.hist_idx = Some(i + 1);
                    app.input = app.history[i + 1].clone();
                } else {
                    app.hist_idx = None;
                    app.input.clear();
                }
                app.cursor = app.input.chars().count();
            }
        }
        KeyCode::PageUp => app.scroll = app.scroll.saturating_add(12),
        KeyCode::PageDown => app.scroll = app.scroll.saturating_sub(12),
        KeyCode::Char(c) if !ctrl => {
            let b = byte_idx(&app.input, app.cursor);
            app.input.insert(b, c);
            app.cursor += 1;
            app.slash_idx = 0;
        }
        _ => {}
    }
}

// ---- entry -----------------------------------------------------------------
pub fn run(cfg: Config, fresh: bool) -> anyhow::Result<()> {
    let memory = Arc::new(Mutex::new(Memory::load()));
    let (sink, erx, arx) = ChannelSink::new();
    let jobs = Jobs::new();

    // Start background Telegram phone gateway if enabled
    crate::telegram::spawn_background(cfg.clone(), memory.clone(), jobs.clone(), Some(sink.clone()));

    let mut history: Vec<serde_json::Value> = if fresh { vec![] } else { memory.lock().unwrap().load_last_session() };

    let (branch, dirty) = git_status();
    let ws_list = workspaces::load_workspaces();
    let mut app = App {
        user_name: cfg.user_name.clone(),
        provider: cfg.provider.clone(),
        model: cfg.resolved_model(),
        cfg: cfg.clone(),
        msgs: vec![],
        input: String::new(),
        cursor: 0,
        scroll: 0,
        busy: false,
        tick: 0,
        show_side: true,
        show_tools: false,
        focus: Focus::Input,
        ws_idx: 0,
        herd_idx: 0,
        ws_rect: Rect::default(),
        herd_rect: Rect::default(),
        footer_rect: Rect::default(),
        slash_idx: 0,
        show_brain_picker: false,
        brain_idx: 0,
        show_model_picker: false,
        model_idx: 0,
        model_filter: String::new(),
        approval: None,
        history: vec![],
        hist_idx: None,
        workspaces: ws_list,
        branch,
        dirty,
        quit: false,
        cur_tool: String::new(),
    };
    if !history.is_empty() {
        let recent: Vec<&serde_json::Value> = history.iter().rev().take(40).collect();
        let mut restored = 0usize;
        for m in recent.into_iter().rev() {
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("");
            let content = m.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
            if content.is_empty() {
                continue;
            }
            match role {
                "user" => {
                    app.msgs.push(Msg::You(content.to_string()));
                    restored += 1;
                }
                "assistant" => {
                    app.msgs.push(Msg::Alfred(content.to_string()));
                    restored += 1;
                }
                _ => {}
            }
        }
        if restored > 0 {
            app.msgs.push(Msg::Notice(format!(
                "[resumed {} earlier message{} — /new to start clean]",
                restored,
                if restored == 1 { "" } else { "s" }
            )));
        } else {
            app.msgs.push(Msg::Notice("[resumed context from your last session — /new to start clean]".into()));
        }
    }

    // worker thread: owns the brain + conversation history
    let (tx, rx): (Sender<Cmd>, Receiver<Cmd>) = channel();
    let worker_mem = memory.clone();
    let mut worker_cfg = cfg.clone();
    let worker_jobs = jobs.clone();
    let worker_sink = sink.clone();
    std::thread::spawn(move || {
        let registry = tools::all_tools();
        let schemas = tools::schemas(&registry);
        let mut the_brain = brain::new_brain(&worker_cfg, schemas.clone());

        while let Ok(cmd) = rx.recv() {
            match cmd {
                Cmd::New => {
                    history.clear();
                    the_brain = brain::new_brain(&worker_cfg, schemas.clone());
                }
                Cmd::UpdateCfg(new_cfg) => {
                    worker_cfg = new_cfg;
                    the_brain = brain::new_brain(&worker_cfg, schemas.clone());
                }
                Cmd::Say(secs) => {
                    let ctx = tools::Ctx {
                        cfg: worker_cfg.clone(),
                        memory: worker_mem.clone(),
                        jobs: worker_jobs.clone(),
                        sink: worker_sink.clone(),
                    };
                    match tools::voice::listen(&ctx, &serde_json::json!({"max_seconds": secs})) {
                        Ok(v) => {
                            let heard = v["heard"].as_str().unwrap_or("").trim().to_string();
                            if heard.is_empty() {
                                ctx.sink.emit(Event::Notice("🎙 Nothing heard — try /say again or type.".into()));
                                ctx.sink.emit(Event::Done);
                            } else {
                                ctx.sink.emit(Event::Notice(format!("🎙 Heard: \"{}\"", heard)));
                                match brain::respond(&ctx, &the_brain, &registry, &mut history, &heard) {
                                    Ok(reply) => {
                                        if let Ok(m) = worker_mem.lock() {
                                            m.save_session(&history);
                                        }
                                        ctx.sink.emit(Event::Reply(reply.clone()));
                                        if worker_cfg.voice.speak_replies {
                                            let vc = worker_cfg.voice.clone();
                                            std::thread::spawn(move || {
                                                let _ = tools::voice::speak_text(&reply, &vc);
                                            });
                                        }
                                    }
                                    Err(e) => ctx.sink.emit(Event::Warn(e.to_string())),
                                }
                                ctx.sink.emit(Event::Done);
                            }
                        }
                        Err(e) => {
                            ctx.sink.emit(Event::Warn(e));
                            ctx.sink.emit(Event::Done);
                        }
                    }
                }
                Cmd::Ask(text) => {
                    let ctx = tools::Ctx {
                        cfg: worker_cfg.clone(),
                        memory: worker_mem.clone(),
                        jobs: worker_jobs.clone(),
                        sink: worker_sink.clone(),
                    };
                    match brain::respond(&ctx, &the_brain, &registry, &mut history, &text) {
                        Ok(reply) => {
                            if let Ok(m) = worker_mem.lock() {
                                m.save_session(&history);
                            }
                            ctx.sink.emit(Event::Reply(reply.clone()));
                            if worker_cfg.voice.speak_replies {
                                let vc = worker_cfg.voice.clone();
                                std::thread::spawn(move || {
                                    let _ = tools::voice::speak_text(&reply, &vc);
                                });
                            }
                        }
                        Err(e) => ctx.sink.emit(Event::Warn(e.to_string())),
                    }
                    ctx.sink.emit(Event::Done);
                }
            }
        }
    });

    let mut terminal: DefaultTerminal = ratatui::init();
    let _ = crossterm::execute!(std::io::stdout(), EnableMouseCapture);
    let result = (|| -> anyhow::Result<()> {
        loop {
            while let Ok(ev) = erx.try_recv() {
                app.on_event(ev);
            }
            if app.approval.is_none() {
                if let Ok(req) = arx.try_recv() {
                    app.approval = Some(req);
                }
            }
            for r in jobs.drain_reports() {
                app.push(Msg::Notice(format!("📬 {}", r)));
            }
            terminal.draw(|f| draw(f, &mut app, &jobs))?;
            if event::poll(Duration::from_millis(60))? {
                match event::read()? {
                    CEvent::Key(k) if k.kind == KeyEventKind::Press => on_key(&mut app, k, &tx, &memory, &jobs),
                    CEvent::Mouse(m) => match m.kind {
                        MouseEventKind::Down(MouseButton::Left) => {
                            on_mouse_click(&mut app, m.column, m.row, &tx, &memory, &jobs);
                        }
                        MouseEventKind::ScrollUp => {
                            if app.show_model_picker {
                                app.model_idx = app.model_idx.saturating_sub(1);
                            } else if app.show_brain_picker {
                                app.brain_idx = app.brain_idx.saturating_sub(1);
                            } else {
                                app.scroll = app.scroll.saturating_add(3);
                            }
                        }
                        MouseEventKind::ScrollDown => {
                            if app.show_model_picker {
                                let matched = filtered_models(&app.provider, &app.model_filter);
                                if !matched.is_empty() {
                                    app.model_idx = (app.model_idx + 1).min(matched.len() - 1);
                                }
                            } else if app.show_brain_picker {
                                let all = providers();
                                app.brain_idx = (app.brain_idx + 1).min(all.len().saturating_sub(1));
                            } else {
                                app.scroll = app.scroll.saturating_sub(3);
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            app.tick = app.tick.wrapping_add(1);
            if app.quit {
                break;
            }
        }
        Ok(())
    })();
    let _ = crossterm::execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_respects_width() {
        for l in wrap("the quick brown fox jumps over the lazy dog again and again", 20) {
            assert!(UnicodeWidthStr::width(l.as_str()) <= 20, "too wide: {l:?}");
        }
    }

    #[test]
    fn wrap_hard_splits_long_words() {
        let out = wrap(&"x".repeat(50), 16);
        assert!(out.len() >= 4);
        assert!(out.iter().all(|l| l.chars().count() <= 16));
    }

    #[test]
    fn wrap_keeps_blank_lines() {
        assert_eq!(wrap("a\n\nb", 20), vec!["a", "", "b"]);
    }

    #[test]
    fn inline_strips_markers() {
        let s: String = inline("a **bold** and `code`", Style::default()).iter().map(|s| s.content.to_string()).collect();
        assert_eq!(s, "a bold and code");
    }

    #[test]
    fn byte_idx_handles_multibyte() {
        assert_eq!(byte_idx("héllo", 2), 3);
        assert_eq!(byte_idx("abc", 9), 3);
    }

    #[test]
    fn tool_state_updates_on_done() {
        let mut app = App {
            cfg: Config::default(),
            user_name: String::new(),
            provider: String::new(),
            model: String::new(),
            msgs: vec![],
            input: String::new(),
            cursor: 0,
            scroll: 0,
            busy: true,
            tick: 0,
            show_side: true,
            show_tools: false,
            focus: Focus::Input,
            ws_idx: 0,
            herd_idx: 0,
            ws_rect: Rect::default(),
            herd_rect: Rect::default(),
            footer_rect: Rect::default(),
            slash_idx: 0,
            show_brain_picker: false,
            brain_idx: 0,
            show_model_picker: false,
            model_idx: 0,
            model_filter: String::new(),
            approval: None,
            history: vec![],
            hist_idx: None,
            workspaces: vec![],
            branch: String::new(),
            dirty: 0,
            quit: false,
            cur_tool: String::new(),
        };
        app.on_event(Event::ToolStart { name: "git".into(), brief: "status".into() });
        app.on_event(Event::ToolDone { name: "git".into(), ok: true });
        assert!(matches!(app.msgs[0], Msg::Tool { state: ToolState::Ok, .. }));
    }

    #[test]
    fn slash_matches_prioritizes_models_on_m_and_mo() {
        let m_matches = slash_matches("/m");
        assert!(!m_matches.is_empty());
        assert_eq!(m_matches[0].0, "/models");
        assert!(m_matches.iter().any(|(c, _)| *c == "/mission"));
        assert!(m_matches.iter().any(|(c, _)| *c == "/memory"));

        let mo_matches = slash_matches("/mo");
        assert_eq!(mo_matches.len(), 1);
        assert_eq!(mo_matches[0].0, "/models");

        let bra_matches = slash_matches("/bra");
        assert_eq!(bra_matches[0].0, "/brain");
    }

    #[test]
    fn test_clean_tool_brief_simplifies_inline_scripts() {
        assert_eq!(
            clean_tool_brief("run_command", "python -c \"import imaplib; ...\""),
            "python script"
        );
        assert_eq!(
            clean_tool_brief("run_command", "powershell -Command Get-Process"),
            "powershell script"
        );
        assert_eq!(
            clean_tool_brief("run_command", "cargo test --release"),
            "cargo test --release"
        );
        assert_eq!(
            clean_tool_brief("gmail_list", "ALL"),
            "ALL"
        );
    }

    #[test]
    fn test_build_chat_collapses_multiple_consecutive_tools() {
        let app = App {
            cfg: Config::default_with_provider(),
            user_name: "Bruce".into(),
            provider: "test".into(),
            model: "test-model".into(),
            msgs: vec![
                Msg::You("Check emails and documents".into()),
                Msg::Tool { name: "gmail_list".into(), brief: "ALL".into(), state: ToolState::Ok },
                Msg::Tool { name: "run_command".into(), brief: "python -c ...".into(), state: ToolState::Ok },
                Msg::Tool { name: "gmail_read".into(), brief: "12345".into(), state: ToolState::Ok },
                Msg::Alfred("Done, sir.".into()),
            ],
            input: String::new(),
            cursor: 0,
            scroll: 0,
            busy: false,
            tick: 0,
            show_side: false,
            show_tools: true,
            focus: Focus::Input,
            ws_idx: 0,
            herd_idx: 0,
            ws_rect: Rect::default(),
            herd_rect: Rect::default(),
            footer_rect: Rect::default(),
            slash_idx: 0,
            show_brain_picker: false,
            brain_idx: 0,
            show_model_picker: false,
            model_idx: 0,
            model_filter: String::new(),
            approval: None,
            history: vec![],
            hist_idx: None,
            workspaces: vec![],
            branch: String::new(),
            dirty: 0,
            quit: false,
            cur_tool: String::new(),
        };

        let lines = build_chat(&app, 100);
        // Find line containing tool output
        let tool_lines: Vec<_> = lines
            .iter()
            .filter(|l| l.to_string().contains("⚙"))
            .collect();
        // 3 consecutive tools should collapse into 1 summary line when show_tools is true!
        assert_eq!(tool_lines.len(), 1, "Expected 1 collapsed tool line, found: {:?}", tool_lines);
        let summary_text = tool_lines[0].to_string();
        assert!(summary_text.contains("3 actions"), "Text was: {}", summary_text);
        assert!(summary_text.contains("gmail_list"), "Text was: {}", summary_text);
        assert!(summary_text.contains("gmail_read"), "Text was: {}", summary_text);
    }

    #[test]
    fn test_build_chat_hides_tools_by_default() {
        let app = App {
            cfg: Config::default_with_provider(),
            user_name: "Bruce".into(),
            provider: "test".into(),
            model: "test-model".into(),
            msgs: vec![
                Msg::You("Check emails".into()),
                Msg::Tool { name: "gmail_list".into(), brief: "ALL".into(), state: ToolState::Ok },
                Msg::Alfred("You have 3 new messages, sir.".into()),
            ],
            input: String::new(),
            cursor: 0,
            scroll: 0,
            busy: false,
            tick: 0,
            show_side: false,
            show_tools: false,
            focus: Focus::Input,
            ws_idx: 0,
            herd_idx: 0,
            ws_rect: Rect::default(),
            herd_rect: Rect::default(),
            footer_rect: Rect::default(),
            slash_idx: 0,
            show_brain_picker: false,
            brain_idx: 0,
            show_model_picker: false,
            model_idx: 0,
            model_filter: String::new(),
            approval: None,
            history: vec![],
            hist_idx: None,
            workspaces: vec![],
            branch: String::new(),
            dirty: 0,
            quit: false,
            cur_tool: String::new(),
        };

        let lines = build_chat(&app, 100);
        let tool_lines: Vec<_> = lines
            .iter()
            .filter(|l| l.to_string().contains("⚙"))
            .collect();
        assert_eq!(tool_lines.len(), 0, "Expected 0 tool lines when show_tools is false");
    }

    fn test_app() -> App {
        App {
            cfg: Config::default_with_provider(),
            user_name: "Bruce".into(),
            provider: "test".into(),
            model: "test-model".into(),
            msgs: vec![],
            input: String::new(),
            cursor: 0,
            scroll: 0,
            busy: false,
            tick: 0,
            show_side: false,
            show_tools: false,
            focus: Focus::Input,
            ws_idx: 0,
            herd_idx: 0,
            ws_rect: Rect::default(),
            herd_rect: Rect::default(),
            footer_rect: Rect::default(),
            slash_idx: 0,
            show_brain_picker: false,
            brain_idx: 0,
            show_model_picker: false,
            model_idx: 0,
            model_filter: String::new(),
            approval: None,
            history: vec![],
            hist_idx: None,
            workspaces: vec![],
            branch: String::new(),
            dirty: 0,
            quit: false,
            cur_tool: String::new(),
        }
    }

    #[test]
    fn shift_enter_and_ctrl_j_insert_newlines() {
        let mut app = test_app();
        let (tx, _rx) = channel();
        let memory = Arc::new(Mutex::new(Memory::load()));
        let jobs = Jobs::new();

        on_key(
            &mut app,
            crossterm::event::KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
            &tx,
            &memory,
            &jobs,
        );
        on_key(
            &mut app,
            crossterm::event::KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT),
            &tx,
            &memory,
            &jobs,
        );
        on_key(
            &mut app,
            crossterm::event::KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE),
            &tx,
            &memory,
            &jobs,
        );
        on_key(
            &mut app,
            crossterm::event::KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
            &tx,
            &memory,
            &jobs,
        );

        assert_eq!(app.input, "a\nb\n");
        assert_eq!(app.cursor, 4);
    }

    #[test]
    fn up_recalls_history_at_empty_prompt() {
        let mut app = test_app();
        app.history = vec!["first request".into(), "second request".into()];
        let (tx, _rx) = channel();
        let memory = Arc::new(Mutex::new(Memory::load()));
        let jobs = Jobs::new();

        on_key(
            &mut app,
            crossterm::event::KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
            &tx,
            &memory,
            &jobs,
        );
        assert_eq!(app.input, "second request");
        assert_eq!(app.hist_idx, Some(1));

        on_key(
            &mut app,
            crossterm::event::KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
            &tx,
            &memory,
            &jobs,
        );
        assert!(app.input.is_empty());
        assert_eq!(app.hist_idx, None);
    }
}
