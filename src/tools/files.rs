//! File tools: read, write, list, search — the butler's desk drawers.

use crate::config::truncate;
use serde_json::json;
use std::path::{Path, PathBuf};

use super::Ctx;

const READ_CAP: u64 = 500_000;
const OFFICE_READ_CAP: u64 = 50_000_000;
const MAX_LIST: usize = 400;
const MAX_HITS: usize = 50;

fn decode_xml_entities(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn extract_xml_paragraphs(xml: &str, text_open: &str, text_close: &str, para_close: &str) -> String {
    let mut lines: Vec<String> = vec![];
    for para in xml.split(para_close) {
        let mut p_text = String::new();
        let mut rem = para;
        while let Some(idx) = rem.find(text_open) {
            let after = &rem[idx + text_open.len()..];
            // Ensure tag matches either `>` or ` ...>`
            if !after.starts_with('>') && !after.starts_with(' ') {
                rem = after;
                continue;
            }
            let Some(gt) = after.find('>') else { break };
            let body = &after[gt + 1..];
            let Some(end) = body.find(text_close) else { break };
            p_text.push_str(&decode_xml_entities(&body[..end]));
            rem = &body[end + text_close.len()..];
        }
        let trimmed = p_text.trim();
        if !trimmed.is_empty() {
            lines.push(trimmed.to_string());
        }
    }
    lines.join("\n")
}

fn extract_office_text(path: &Path, ext: &str) -> Result<String, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Failed to open Office archive: {}", e))?;

    match ext {
        "pptx" => {
            let mut slide_names: Vec<(usize, String)> = vec![];
            for i in 0..archive.len() {
                if let Ok(f) = archive.by_index(i) {
                    let name = f.name().to_string();
                    if let Some(rest) = name.strip_prefix("ppt/slides/slide") {
                        if let Some(num_str) = rest.strip_suffix(".xml") {
                            if let Ok(num) = num_str.parse::<usize>() {
                                slide_names.push((num, name));
                            }
                        }
                    }
                }
            }
            slide_names.sort_by_key(|(n, _)| *n);
            let mut out = String::new();
            for (num, name) in slide_names {
                if let Ok(mut f) = archive.by_name(&name) {
                    let mut xml = String::new();
                    let _ = f.read_to_string(&mut xml);
                    let slide_text = extract_xml_paragraphs(&xml, "<a:t", "</a:t>", "</a:p>");
                    out.push_str(&format!("=== Slide {} ===\n{}\n\n", num, slide_text));
                }
            }
            Ok(out)
        }
        "docx" => {
            let mut f = archive
                .by_name("word/document.xml")
                .map_err(|e| format!("Missing word/document.xml: {}", e))?;
            let mut xml = String::new();
            let _ = f.read_to_string(&mut xml);
            Ok(extract_xml_paragraphs(&xml, "<w:t", "</w:t>", "</w:p>"))
        }
        "xlsx" => {
            let mut out = String::new();
            if let Ok(mut f) = archive.by_name("xl/sharedStrings.xml") {
                let mut xml = String::new();
                let _ = f.read_to_string(&mut xml);
                let strings = extract_xml_paragraphs(&xml, "<t", "</t>", "</si>");
                if !strings.is_empty() {
                    out.push_str("=== Workbook Shared Strings ===\n");
                    out.push_str(&strings);
                    out.push_str("\n\n");
                }
            }
            Ok(out)
        }
        _ => Err("Unsupported Office extension".into()),
    }
}

pub fn read_file(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let raw_path = args["path"].as_str().unwrap_or("");
    if raw_path.is_empty() {
        return Err("path is required".into());
    }
    let path = ctx.resolve_path(raw_path)?;
    if path.as_os_str().is_empty() {
        return Err("path is required".into());
    }
    if !path.exists() {
        return Ok(json!({"error": format!("File not found: {}", path.display())}));
    }
    if path.is_dir() {
        return Ok(json!({"error": format!("{} is a directory — use list_directory.", path.display())}));
    }
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let text = if matches!(ext.as_str(), "pptx" | "docx" | "xlsx") {
        if meta.len() > OFFICE_READ_CAP {
            return Ok(json!({"error": format!("Office file too large ({} bytes).", meta.len())}));
        }
        extract_office_text(&path, &ext)?
    } else {
        if meta.len() > READ_CAP {
            return Ok(json!({"error": format!("File too large ({} bytes) — read a range or use run_command.", meta.len())}));
        }
        std::fs::read_to_string(&path).unwrap_or_else(|e| format!("[not utf-8: {}]", e))
    };

    let lines: Vec<&str> = text.lines().collect();
    let start = args["start_line"].as_u64().unwrap_or(0).saturating_sub(0) as usize;
    let end = args["end_line"].as_u64().map(|v| v as usize).unwrap_or(lines.len());
    let start = start.min(lines.len());
    let end = end.min(lines.len()).max(start);
    let mut out = String::new();
    for (i, line) in lines[start..end].iter().enumerate() {
        out.push_str(&format!("{:6} | {}\n", start + i + 1, line));
    }
    Ok(json!({"path": path.display().to_string(), "total_lines": lines.len(), "content": out.trim_end()}))
}

pub fn write_file(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let raw_path = args["path"].as_str().unwrap_or("");
    if raw_path.is_empty() {
        return Err("path is required".into());
    }
    let path = ctx.resolve_path(raw_path)?;
    let content = args["content"].as_str().unwrap_or("");
    let append = args["append"].as_bool().unwrap_or(false);
    if path.as_os_str().is_empty() {
        return Err("path is required".into());
    }
    if path.exists() && !append && std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > 0 {
        if !crate::autonomy::should_auto_approve(&ctx.cfg.autonomy.level)
            && !ctx.sink.approve(&format!("Overwrite existing file {}?", path.display()))
        {
            return Ok(json!({"refused": true, "detail": "User declined overwrite."}));
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let n = if append {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| e.to_string())?;
        f.write_all(content.as_bytes()).map_err(|e| e.to_string())?;
        content.len()
    } else {
        std::fs::write(&path, content).map_err(|e| e.to_string())?;
        content.len()
    };
    Ok(json!({"saved": path.display().to_string(), "bytes": n, "appended": append}))
}

fn wildcard_match(name: &str, pattern: &str) -> bool {
    // simple * and ? matcher, case-insensitive
    let n = name.to_lowercase();
    let p = pattern.to_lowercase();
    let pats: Vec<&str> = p.split('*').collect();
    let mut pos = 0usize;
    for (i, seg) in pats.iter().enumerate() {
        if seg.is_empty() {
            continue;
        }
        if i == 0 {
            if !n.starts_with(seg) {
                return false;
            }
            pos = seg.len();
        } else if i == pats.len() - 1 {
            // last segment must match a suffix — find it at or after pos
            match n[pos..].rfind(seg) {
                Some(idx) => pos += idx + seg.len(),
                None => return false,
            }
        } else {
            match n[pos..].find(seg) {
                Some(idx) => pos += idx + seg.len(),
                None => return false,
            }
        }
    }
    if !p.ends_with('*') && pats.last().map(|s| !s.is_empty()).unwrap_or(false) {
        // started with non-wildcard start… suffix handled above; ensure nothing left only if pattern had no trailing *
        let last = pats.last().unwrap();
        return n.ends_with(last) || pos >= n.len();
    }
    true
}

fn should_match(name: &str, pattern: &str) -> bool {
    if pattern == "*" || pattern.is_empty() {
        return true;
    }
    if pattern.contains('?') || pattern.contains('*') {
        wildcard_match(name, pattern)
    } else {
        name.to_lowercase().contains(&pattern.to_lowercase())
    }
}

pub fn list_directory(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let path_str = args["path"].as_str().unwrap_or("");
    let pattern = args["pattern"].as_str().unwrap_or("*").to_string();
    let path = if path_str.is_empty() {
        ctx.working_dir()?
    } else {
        ctx.resolve_path(path_str)?
    };
    if !path.exists() {
        return Ok(json!({"error": format!("Path not found: {}", path.display())}));
    }
    let mut entries: Vec<String> = vec![];
    let mut count = 0usize;
    let rd = std::fs::read_dir(&path).map_err(|e| e.to_string())?;
    let mut items: Vec<(bool, String, u64, String)> = vec![];
    for entry in rd.filter_map(|e| e.ok()) {
        count += 1;
        let name = entry.file_name().to_string_lossy().to_string();
        if !should_match(&name, &pattern) {
            continue;
        }
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(|t| {
                let dt: chrono::DateTime<chrono::Local> = t.into();
                dt.format("%Y-%m-%d %H:%M").to_string()
            })
            .unwrap_or_default();
        items.push((is_dir, name, size, mtime));
    }
    items.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    for (is_dir, name, size, mtime) in items.iter().take(MAX_LIST) {
        if *is_dir {
            entries.push(format!("[dir]  {}/", name));
        } else {
            entries.push(format!("       {}  ({} bytes, {})", name, size, mtime));
        }
    }
    Ok(json!({
        "path": path.display().to_string(),
        "entries": entries,
        "count": count,
        "truncated": items.len() > MAX_LIST
    }))
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 || out.len() > 2000 {
        return;
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.filter_map(|e| e.ok()) {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" || name == "__pycache__" || name == "target" {
                continue;
            }
            if path.is_dir() {
                walk(&path, depth + 1, out);
            } else {
                out.push(path);
            }
        }
    }
}

pub fn search_files(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let path_str = args["path"].as_str().unwrap_or("");
    let pattern = args["pattern"].as_str().unwrap_or("**/*").to_string();
    let content_search = args["content_search"].as_str().unwrap_or("").to_string();
    let root = if path_str.is_empty() {
        ctx.working_dir()?
    } else {
        ctx.resolve_path(path_str)?
    };
    if !root.exists() {
        return Ok(json!({"error": format!("Path not found: {}", root.display())}));
    }
    // strip leading **/ from pattern for name matching
    let name_pattern = pattern.trim_start_matches("**/").split('/').last().unwrap_or("*").to_string();

    let mut files: Vec<PathBuf> = vec![];
    walk(&root, 0, &mut files);

    if content_search.is_empty() {
        let matches: Vec<String> = files
            .iter()
            .filter(|p| should_match(&p.file_name().unwrap_or_default().to_string_lossy(), &name_pattern))
            .take(MAX_HITS)
            .map(|p| p.display().to_string())
            .collect();
        return Ok(json!({"matches": matches, "count": matches.len()}));
    }

    let needle = content_search.to_lowercase();
    let mut hits: Vec<String> = vec![];
    for file in files {
        if hits.len() >= MAX_HITS {
            break;
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
        if !should_match(&name, &name_pattern) {
            continue;
        }
        let meta = match std::fs::metadata(&file) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.len() > 1_000_000 {
            continue;
        }
        let text = match std::fs::read_to_string(&file) {
            Ok(t) => t,
            Err(_) => continue,
        };
        for (lineno, line) in text.lines().enumerate() {
            if line.to_lowercase().contains(&needle) && hits.len() < MAX_HITS {
                hits.push(format!("{}:{}: {}", file.display(), lineno + 1, truncate(line.trim(), 200)));
            }
        }
    }
    Ok(json!({"matches": hits, "count": hits.len()}))
}

pub fn schemas() -> Vec<serde_json::Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read a text, code, PowerPoint (.pptx), Word (.docx), or Excel (.xlsx) file with line numbers. Natively extracts slides from .pptx and text from .docx.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "start_line": {"type": "integer", "description": "1-based first line (optional)."},
                        "end_line": {"type": "integer", "description": "Last line, inclusive (optional)."}
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Create or overwrite a text file (parent folders created automatically). Use append=true to add to an existing file.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "content": {"type": "string"},
                        "append": {"type": "boolean", "description": "Append instead of overwrite (default false)."}
                    },
                    "required": ["path", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_directory",
                "description": "List a folder's contents with sizes and modification times.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "Folder to list (default: current)."},
                        "pattern": {"type": "string", "description": "Glob filter, e.g. '*.py' (default '*')."}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "search_files",
                "description": "Find files by glob pattern and optionally grep their contents for a string.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "Folder to search (default: current)."},
                        "pattern": {"type": "string", "description": "Glob such as '**/*.py'."},
                        "content_search": {"type": "string", "description": "Case-insensitive text to find inside matching files."}
                    }
                }
            }
        }),
    ]
}

pub fn brief_read(args: &serde_json::Value) -> String {
    args["path"].as_str().unwrap_or("").to_string()
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::core::{Event, Sink};
    use crate::memory::Memory;
    use crate::tools::Jobs;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    struct TestSink {
        approved: AtomicBool,
        approval_calls: AtomicUsize,
    }

    impl Sink for TestSink {
        fn emit(&self, _event: Event) {}
        fn approve(&self, _prompt: &str) -> bool {
            self.approval_calls.fetch_add(1, Ordering::SeqCst);
            self.approved.load(Ordering::SeqCst)
        }
    }

    fn test_ctx(autonomy_level: &str, user_approved: bool) -> (Ctx, Arc<TestSink>) {
        let mut cfg = Config::default();
        cfg.autonomy.level = autonomy_level.to_string();
        let sink = Arc::new(TestSink {
            approved: AtomicBool::new(user_approved),
            approval_calls: AtomicUsize::new(0),
        });
        (
            Ctx {
                cfg,
                memory: Arc::new(Mutex::new(Memory { facts: vec![] })),
                jobs: Jobs::new(),
                sink: sink.clone(),
            },
            sink,
        )
    }

    #[test]
    fn test_write_file_autonomy_approval() {
        let temp_dir = std::env::temp_dir().join(format!("alfred_test_files_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let test_file = temp_dir.join("autonomy_test.txt");
        let _ = std::fs::write(&test_file, "initial data");

        // 1. Under L1 with user declining -> refused
        let (ctx_l1_declined, sink1) = test_ctx("L1", false);
        let res = write_file(
            &ctx_l1_declined,
            &json!({"path": test_file.to_str().unwrap(), "content": "overwritten"}),
        )
        .unwrap();
        assert_eq!(res["refused"], true);
        assert_eq!(sink1.approval_calls.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read_to_string(&test_file).unwrap(), "initial data");

        // 2. Under L1 with user approving -> succeeds
        let (ctx_l1_approved, sink2) = test_ctx("L1", true);
        let res2 = write_file(
            &ctx_l1_approved,
            &json!({"path": test_file.to_str().unwrap(), "content": "overwritten data"}),
        )
        .unwrap();
        assert_eq!(res2["saved"], test_file.display().to_string());
        assert_eq!(sink2.approval_calls.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read_to_string(&test_file).unwrap(), "overwritten data");

        // 3. Under L3 (Full Auto) -> auto-approves without calling sink.approve
        let (ctx_l3, sink3) = test_ctx("L3", false);
        let res3 = write_file(
            &ctx_l3,
            &json!({"path": test_file.to_str().unwrap(), "content": "auto overwritten"}),
        )
        .unwrap();
        assert_eq!(res3["saved"], test_file.display().to_string());
        assert_eq!(sink3.approval_calls.load(Ordering::SeqCst), 0); // Must NOT have prompted user!
        assert_eq!(std::fs::read_to_string(&test_file).unwrap(), "auto overwritten");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

