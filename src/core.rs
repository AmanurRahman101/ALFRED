//! Alfred Core — the seam between the engine (brain + tools) and any front end.
//!
//! The engine never prints or reads stdin. It emits [`Event`]s and asks a
//! [`Sink`] for approvals. The classic console, the TUI, Telegram and the
//! voice loop each provide their own `Sink`.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// Where a request came from. The policy engine caps autonomy per origin.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Console,
    Tui,
    Voice,
    Telegram,
    Mcp,
    Scheduler,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum Event {
    /// Incremental token delta streamed during a reply.
    Token(String),
    /// Brain is working (shown as a spinner).
    Thinking(String),
    ToolStart { name: String, brief: String },
    ToolDone { name: String, ok: bool },
    Reply(String),
    Notice(String),
    Warn(String),
    /// The current request finished (success or failure).
    Done,
}

/// Front-end contract.
pub trait Sink: Send + Sync {
    fn emit(&self, event: Event);
    /// Ask the human to approve a risky action. Blocks until answered.
    fn approve(&self, prompt: &str) -> bool;
}

/// Classic line-mode console (original behaviour).
pub struct ConsoleSink;

impl Sink for ConsoleSink {
    fn emit(&self, event: Event) {
        match event {
            Event::ToolStart { name, brief } => crate::ui::tool_line(&name, &brief),
            Event::Notice(t) => crate::ui::info(&t),
            Event::Warn(t) => crate::ui::warn(&t),
            Event::Reply(t) => crate::ui::alfred_says(&t),
            Event::Token(_) | Event::Thinking(_) | Event::ToolDone { .. } | Event::Done => {}
        }
    }
    fn approve(&self, prompt: &str) -> bool {
        crate::ui::confirm(prompt)
    }
}

/// A pending approval shown by a front end.
pub struct ApprovalRequest {
    pub prompt: String,
    pub reply: Sender<bool>,
}

/// Channel-backed sink used by the TUI: events flow to the render loop, and
/// approvals block the calling tool thread until the user answers.
pub struct ChannelSink {
    events: Mutex<Sender<Event>>,
    approvals: Mutex<Sender<ApprovalRequest>>,
}

impl ChannelSink {
    pub fn new() -> (Arc<Self>, Receiver<Event>, Receiver<ApprovalRequest>) {
        let (etx, erx) = channel();
        let (atx, arx) = channel();
        (
            Arc::new(Self { events: Mutex::new(etx), approvals: Mutex::new(atx) }),
            erx,
            arx,
        )
    }
}

impl Sink for ChannelSink {
    fn emit(&self, event: Event) {
        if let Ok(tx) = self.events.lock() {
            let _ = tx.send(event);
        }
    }
    fn approve(&self, prompt: &str) -> bool {
        let (rtx, rrx) = channel();
        let sent = self
            .approvals
            .lock()
            .map(|tx| tx.send(ApprovalRequest { prompt: prompt.to_string(), reply: rtx }).is_ok())
            .unwrap_or(false);
        if !sent {
            return false;
        }
        // Deny if nobody answers within 5 minutes.
        rrx.recv_timeout(std::time::Duration::from_secs(300)).unwrap_or(false)
    }
}
