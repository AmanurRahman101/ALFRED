//! Web tools: fetch a page's readable text + keyless DuckDuckGo search.

use crate::config::truncate;
use serde_json::json;
use std::sync::OnceLock;

use super::Ctx;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) ALFRED/1.0";
const FETCH_CAP: usize = 12_000;

fn client() -> &'static reqwest::blocking::Client {
    static C: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .user_agent(UA)
            .timeout(std::time::Duration::from_secs(25))
            .build()
            .unwrap_or_default()
    })
}

fn strip_html(html: &str) -> String {
    let no_scripts = regex::Regex::new(r"(?is)<(script[^>]*>.*?</script|style[^>]*>.*?</style|noscript[^>]*>.*?</noscript|svg[^>]*>.*?</svg|head[^>]*>.*?</head)>").unwrap();
    let tags = regex::Regex::new(r"(?s)<[^>]+>").unwrap();
    let spaces = regex::Regex::new(r"\n{3,}").unwrap();
    let cleaned = no_scripts.replace_all(html, " ");
    let cleaned = tags.replace_all(&cleaned, "\n");
    let decoded = cleaned
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    spaces.replace_all(&decoded, "\n\n").trim().to_string()
}

pub fn fetch_url(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let url = args["url"].as_str().unwrap_or("").trim().to_string();
    if url.is_empty() {
        return Err("url is required".into());
    }
    let url = if url.starts_with("http://") || url.starts_with("https://") {
        url
    } else {
        format!("https://{}", url)
    };
    let resp = client()
        .get(&url)
        .timeout(std::time::Duration::from_secs(25))
        .send()
        .map_err(|e| format!("Could not fetch {}: {}", url, e))?;
    let status = resp.status().as_u16();
    if status >= 400 {
        return Ok(json!({"error": format!("HTTP {} from {}", status, url)}));
    }
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body_raw = resp.text().map_err(|e| e.to_string())?;
    let body = if ctype.contains("html") {
        strip_html(&body_raw)
    } else {
        body_raw
    };
    Ok(json!({"url": url, "status": status, "content": truncate(&body, FETCH_CAP)}))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = vec![];
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn web_search(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let query = args["query"].as_str().unwrap_or("").trim().to_string();
    if query.is_empty() {
        return Err("Empty query.".into());
    }
    let max_results = args["max_results"].as_u64().unwrap_or(5).clamp(1, 10) as usize;
    let resp = client()
        .get("https://html.duckduckgo.com/html/")
        .query(&[("q", query.as_str())])
        .send()
        .map_err(|e| format!("Search request failed: {}", e))?;
    let html = resp.text().map_err(|e| e.to_string())?;

    // NOTE: the `regex` crate has NO look-around — never use (?=...) / (?<=...).
    let link_re = regex::Regex::new(r#"(?s)class="result__a"[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#)
        .map_err(|e| format!("internal regex error: {}", e))?;
    let snippet_re = regex::Regex::new(r#"(?s)class="result__snippet"[^>]*>(.*?)</a>"#)
        .map_err(|e| format!("internal regex error: {}", e))?;
    let tag_re = regex::Regex::new(r"<[^>]+>").map_err(|e| format!("internal regex error: {}", e))?;

    let mut results: Vec<serde_json::Value> = vec![];
    for cap in link_re.captures_iter(&html) {
        if results.len() >= max_results {
            break;
        }
        let mut href = cap[1].to_string();
        href = href
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"");
        if href.contains("uddg=") {
            if let Some(start) = href.find("uddg=") {
                let rest = &href[start + 5..];
                let end = rest.find('&').unwrap_or(rest.len());
                href = percent_decode(&rest[..end]);
            }
        }
        let title = tag_re.replace_all(&cap[2], "").trim().to_string();
        // the snippet (if any) follows this result's markup
        let snippet = cap
            .get(0)
            .and_then(|m| html.get(m.end()..))
            .and_then(|rest| snippet_re.captures(rest))
            .map(|s| truncate(tag_re.replace_all(&s[1], "").trim(), 300))
            .unwrap_or_default();
        results.push(json!({
            "title": title,
            "url": href,
            "snippet": snippet
        }));
    }

    if results.is_empty() {
        return Ok(json!({
            "query": query,
            "results": [],
            "note": "No results parsed — the search page may have changed or blocked us. Try fetch_url directly."
        }));
    }
    Ok(json!({"query": query, "results": results}))
}

pub fn schemas() -> Vec<serde_json::Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "web_search",
                "description": "Search the web (DuckDuckGo, no API key needed) and return titles, URLs and snippets.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": {"type": "string"},
                        "max_results": {"type": "integer", "description": "1-10 (default 5)."}
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "fetch_url",
                "description": "Download a web page and return its readable text (scripts/styles stripped).",
                "parameters": {
                    "type": "object",
                    "properties": {"url": {"type": "string"}},
                    "required": ["url"]
                }
            }
        }),
    ]
}

pub fn brief_search(args: &serde_json::Value) -> String {
    args["query"].as_str().unwrap_or("").to_string()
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

    fn test_ctx() -> Ctx {
        Ctx {
            cfg: Config::default(),
            memory: Arc::new(Mutex::new(Memory { facts: vec![] })),
            jobs: Jobs::new(),
            sink: Arc::new(DummySink),
        }
    }

    #[test]
    fn test_web_schemas_and_brief() {
        let s = schemas();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0]["function"]["name"], "web_search");
        assert_eq!(s[1]["function"]["name"], "fetch_url");

        let b = brief_search(&json!({"query": "rust language"}));
        assert_eq!(b, "rust language");
    }

    #[test]
    fn test_strip_html() {
        let html = r#"
            <html>
                <head><title>Test Page</title><style>body { color: red; }</style></head>
                <body>
                    <script>console.log("secret");</script>
                    <h1>Hello &amp; Welcome!</h1>
                    <p>This is &quot;ALFRED&quot; &lt;butler&gt; &#39;test&#39;&nbsp;page.</p>
                    <noscript>Enable JS</noscript>
                </body>
            </html>
        "#;
        let stripped = strip_html(html);
        assert!(!stripped.contains("console.log"));
        assert!(!stripped.contains("body { color: red; }"));
        assert!(!stripped.contains("Enable JS"));
        assert!(stripped.contains("Hello & Welcome!"));
        assert!(stripped.contains("\"ALFRED\" <butler> 'test' page."));
    }

    #[test]
    fn test_percent_decode() {
        assert_eq!(percent_decode("hello+world"), "hello world");
        assert_eq!(percent_decode("hello%20world"), "hello world");
        assert_eq!(percent_decode("https%3A%2F%2Fexample.com%2Fpath"), "https://example.com/path");
        assert_eq!(percent_decode("plain_text_123"), "plain_text_123");
    }

    #[test]
    fn test_fetch_url_validation() {
        let ctx = test_ctx();
        let res = fetch_url(&ctx, &json!({"url": ""}));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("url is required"));
    }

    #[test]
    fn test_web_search_validation() {
        let ctx = test_ctx();
        let res = web_search(&ctx, &json!({"query": ""}));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("Empty query"));
    }
}


