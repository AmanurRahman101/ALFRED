//! Gmail tools: send, list, read — via IMAP/SMTP with an app password.
//! Setup (one time): enable 2FA on the Google account, create an app password at
//! https://myaccount.google.com/apppasswords, then set [gmail] in ~/.alfred/config.toml.

use crate::config::truncate;
use serde_json::json;

use super::Ctx;

fn gmail_setup_error() -> String {
    "Gmail IMAP credentials are not configured yet. Quick setup right inside ALFRED:\n\
     1. Type `/gmail open` (or visit https://myaccount.google.com/apppasswords) to create a 16-character Google App Password.\n\
     2. Run `/gmail you@gmail.com abcd efgh ijkl mnop` right here in ALFRED chat to save & connect your inbox!"
        .to_string()
}

fn connect_imap(
    address: &str,
    app_password: &str,
) -> Result<imap::Session<native_tls::TlsStream<std::net::TcpStream>>, String> {
    let tls = native_tls::TlsConnector::builder()
        .build()
        .map_err(|e| e.to_string())?;
    let client = imap::connect(("imap.gmail.com", 993), "imap.gmail.com", &tls)
        .map_err(|e| format!("IMAP connect failed: {}", e))?;
    let clean_pw = app_password.replace(' ', "");
    let mut session = client.login(address, &clean_pw).map_err(|(e, _)| e.to_string())?;
    session.select("INBOX").map_err(|e| e.to_string())?;
    Ok(session)
}

pub fn gmail_send(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let (address, app_password) = (&ctx.cfg.gmail.address, &ctx.cfg.gmail.app_password);
    if address.is_empty() || app_password.is_empty() {
        return Ok(json!({"error": gmail_setup_error()}));
    }
    let to = args["to"].as_str().unwrap_or("").trim().to_string();
    let subject = args["subject"].as_str().unwrap_or("(no subject)").to_string();
    let body = args["body"].as_str().unwrap_or("").to_string();
    if to.is_empty() {
        return Err("'to' address is required.".into());
    }

    use lettre::message::Mailbox;
    use lettre::Transport;
    let from: Mailbox = address.parse().map_err(|_| format!("Bad from-address: {}", address))?;
    let to_mb: Mailbox = to.parse().map_err(|_| format!("Bad to-address: {}", to))?;

    let email = lettre::Message::builder()
        .from(from)
        .to(to_mb)
        .subject(&subject)
        .body(body.clone())
        .map_err(|e| format!("Could not build email: {}", e))?;

    let sender = lettre::SmtpTransport::relay("smtp.gmail.com")
        .map_err(|e| e.to_string())?
        .credentials(lettre::transport::smtp::authentication::Credentials::new(
            address.clone(),
            app_password.replace(' ', ""),
        ))
        .build();

    match sender.send(&email) {
        Ok(_) => Ok(json!({"sent": true, "to": to, "subject": subject})),
        Err(e) => Ok(json!({"error": format!("SMTP send failed: {}", e)})),
    }
}

pub fn gmail_list(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let (address, app_password) = (&ctx.cfg.gmail.address, &ctx.cfg.gmail.app_password);
    if address.is_empty() || app_password.is_empty() {
        return Ok(json!({"error": gmail_setup_error()}));
    }
    let raw_query = args["query"].as_str().unwrap_or("ALL").trim();
    let query = if raw_query.is_empty() { "ALL".to_string() } else { raw_query.to_string() };
    let max = args["max"].as_u64().unwrap_or(5).clamp(1, 30) as usize;

    let mut session = connect_imap(address, &(app_password.replace(' ', "")))?;
    let mut ids = session.search(&query).map_err(|e| format!("IMAP search failed: {}", e))?;
    if ids.is_empty() && query.eq_ignore_ascii_case("UNSEEN") {
        ids = session.search("ALL").map_err(|e| format!("IMAP search failed: {}", e))?;
    }
    let mut seqs: Vec<u32> = ids.into_iter().collect();
    seqs.sort_unstable();
    let latest: Vec<String> = seqs
        .iter()
        .rev()
        .take(max)
        .map(|s| s.to_string())
        .collect();

    let mut messages: Vec<serde_json::Value> = vec![];
    if !latest.is_empty() {
        let joined = latest.join(",");
        let fetched = session
            .fetch(&joined, "(BODY.PEEK[HEADER.FIELDS (FROM SUBJECT DATE)])")
            .map_err(|e| format!("IMAP fetch failed: {}", e))?;
        for msg in fetched.iter() {
            let header_bytes = msg.header().unwrap_or(&[]);
            let parsed = mailparse::parse_mail(header_bytes).ok();
            let (from, subject, date) = parsed
                .map(|m| {
                    (
                        m.headers
                            .iter()
                            .find(|h| h.get_key().eq_ignore_ascii_case("from"))
                            .map(|h| h.get_value())
                            .unwrap_or_default(),
                        m.headers
                            .iter()
                            .find(|h| h.get_key().eq_ignore_ascii_case("subject"))
                            .map(|h| h.get_value())
                            .unwrap_or_else(|| "(no subject)".to_string()),
                        m.headers
                            .iter()
                            .find(|h| h.get_key().eq_ignore_ascii_case("date"))
                            .map(|h| h.get_value())
                            .unwrap_or_default(),
                    )
                })
                .unwrap_or_default();
            messages.push(json!({
                "id": msg.message,
                "from": truncate(&from, 120),
                "subject": truncate(&subject, 160),
                "date": date
            }));
        }
    }
    let _ = session.logout();
    Ok(json!({"query": query, "matching": seqs.len(), "messages": messages}))
}

pub fn gmail_read(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let (address, app_password) = (&ctx.cfg.gmail.address, &ctx.cfg.gmail.app_password);
    if address.is_empty() || app_password.is_empty() {
        return Ok(json!({"error": gmail_setup_error()}));
    }
    let id = args["id"].as_u64().unwrap_or(0);
    if id == 0 {
        return Err("Numeric message id is required (from gmail_list).".into());
    }
    let mut session = connect_imap(address, app_password)?;
    let fetched = session
        .fetch(id.to_string().as_str(), "(BODY.PEEK[])")
        .map_err(|e| format!("IMAP fetch failed: {}", e))?;
    let mut result = serde_json::Value::Null;
    if let Some(msg) = fetched.iter().next() {
        if let Some(body) = msg.body() {
            if let Ok(parsed) = mailparse::parse_mail(body) {
                let subject = parsed
                    .headers
                    .iter()
                    .find(|h| h.get_key().eq_ignore_ascii_case("subject"))
                    .map(|h| h.get_value())
                    .unwrap_or_else(|| "(no subject)".to_string());
                let from = parsed
                    .headers
                    .iter()
                    .find(|h| h.get_key().eq_ignore_ascii_case("from"))
                    .map(|h| h.get_value())
                    .unwrap_or_default();
                let text = parsed.get_body().unwrap_or_default();
                result = json!({
                    "id": id,
                    "from": truncate(&from, 200),
                    "subject": truncate(&subject, 300),
                    "body": truncate(&text, 8000)
                });
            }
        }
    }
    let _ = session.logout();
    if result.is_null() {
        Ok(json!({"error": format!("Message {} not found.", id)}))
    } else {
        Ok(result)
    }
}

pub fn schemas() -> Vec<serde_json::Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "gmail_send",
                "description": "Send an email from the user's Gmail account.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "to": {"type": "string"},
                        "subject": {"type": "string"},
                        "body": {"type": "string", "description": "Plain-text body."}
                    },
                    "required": ["to", "subject", "body"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "gmail_list",
                "description": "List recent emails matching an IMAP search query (e.g. 'UNSEEN', 'FROM \"someone\"', 'SINCE 01-Jan-2026'). Returns senders, subjects, ids.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string", "description": "IMAP search criteria (default UNSEEN)."},
                        "max": {"type": "integer", "description": "Max messages (default 10)."}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "gmail_read",
                "description": "Read one email's full body by its numeric id (from gmail_list).",
                "parameters": {
                    "type": "object",
                    "properties": {"id": {"type": "integer"}},
                    "required": ["id"]
                }
            }
        }),
    ]
}

pub fn brief_send(args: &serde_json::Value) -> String {
    format!("→ {} \"{}\"", args["to"].as_str().unwrap_or(""), args["subject"].as_str().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::core::{Event, Sink};
    use crate::memory::Memory;
    use crate::tools::Jobs;
    use std::sync::{Arc, Mutex};

    struct DummySink;
    impl Sink for DummySink {
        fn emit(&self, _event: Event) {}
        fn approve(&self, _prompt: &str) -> bool {
            true
        }
    }

    fn test_ctx(configured: bool) -> Ctx {
        let mut cfg = Config::default();
        if configured {
            cfg.gmail.address = "butler@gmail.com".into();
            cfg.gmail.app_password = "abcd efgh ijkl mnop".into();
        }
        Ctx {
            cfg,
            memory: Arc::new(Mutex::new(Memory { facts: vec![] })),
            jobs: Jobs::new(),
            sink: Arc::new(DummySink),
        }
    }

    #[test]
    fn test_gmail_schemas_and_brief() {
        let s = schemas();
        assert_eq!(s.len(), 3);
        assert_eq!(s[0]["function"]["name"], "gmail_send");
        assert_eq!(s[1]["function"]["name"], "gmail_list");
        assert_eq!(s[2]["function"]["name"], "gmail_read");

        let b = brief_send(&json!({"to": "wayne@enterprises.com", "subject": "Quarterly Report"}));
        assert_eq!(b, "→ wayne@enterprises.com \"Quarterly Report\"");
    }

    #[test]
    fn test_gmail_unconfigured_error_handling() {
        let ctx = test_ctx(false);

        // Send unconfigured
        let res_send = gmail_send(&ctx, &json!({"to": "test@test.com", "subject": "Hi", "body": "Hello"})).unwrap();
        assert!(res_send["error"].as_str().unwrap().contains("credentials are not configured"));

        // List unconfigured
        let res_list = gmail_list(&ctx, &json!({})).unwrap();
        assert!(res_list["error"].as_str().unwrap().contains("credentials are not configured"));

        // Read unconfigured
        let res_read = gmail_read(&ctx, &json!({"id": 101})).unwrap();
        assert!(res_read["error"].as_str().unwrap().contains("credentials are not configured"));
    }

    #[test]
    fn test_gmail_send_validation() {
        let ctx = test_ctx(true);
        // Missing "to"
        let res = gmail_send(&ctx, &json!({"to": "", "subject": "Hi", "body": "Hello"}));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("'to' address is required"));
    }
}


