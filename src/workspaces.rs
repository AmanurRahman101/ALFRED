//! Herder Workspace & Git Worktree Manager (`~/.alfred/workspaces.json`).
//!
//! Tracks project directories across your machine, inspects live Git branch &
//! dirty file counts, and creates isolated Git worktrees for parallel agent jobs.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::alfred_home;
use crate::tools::Ctx;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub dirty: usize,
    #[serde(default)]
    pub last_active: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct WorkspaceFile {
    #[serde(default)]
    workspaces: Vec<Workspace>,
}

struct FileLock {
    lock_path: PathBuf,
}

impl FileLock {
    fn acquire(lock_path: PathBuf) -> Self {
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < 3000 {
            if let Ok(f) = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                drop(f);
                return Self { lock_path };
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = std::fs::remove_file(&lock_path);
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .open(&lock_path);
        Self { lock_path }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

fn workspaces_path() -> PathBuf {
    alfred_home().join("workspaces.json")
}

pub fn fast_git_branch(dir: &Path) -> String {
    let git_path = dir.join(".git");
    let head_path = if git_path.is_file() {
        // Git worktree or submodule: read 'gitdir: <path>'
        if let Ok(content) = std::fs::read_to_string(&git_path) {
            if let Some(gitdir) = content.trim().strip_prefix("gitdir:") {
                let p = PathBuf::from(gitdir.trim());
                let actual = if p.is_absolute() { p } else { dir.join(p) };
                actual.join("HEAD")
            } else {
                return String::new();
            }
        } else {
            return String::new();
        }
    } else if git_path.is_dir() {
        git_path.join("HEAD")
    } else {
        return String::new();
    };

    if let Ok(raw) = std::fs::read_to_string(&head_path) {
        let t = raw.trim();
        if let Some(rest) = t.strip_prefix("ref: refs/heads/") {
            return rest.to_string();
        }
        if let Some(rest) = t.strip_prefix("ref: refs/tags/") {
            return rest.to_string();
        }
        if let Some(rest) = t.strip_prefix("ref: refs/remotes/") {
            return rest.to_string();
        }
        if let Some(rest) = t.strip_prefix("ref: ") {
            return rest.rsplit('/').next().unwrap_or(rest).to_string();
        }
        return t.chars().take(7).collect();
    }
    String::new()
}

pub fn git_info_for(dir: &Path) -> (String, usize) {
    let branch = fast_git_branch(dir);
    if branch.is_empty() {
        return (String::new(), 0);
    }
    let dirty = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(dir)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count()
        })
        .unwrap_or(0);
    (branch, dirty)
}

pub fn load_workspaces() -> Vec<Workspace> {
    let mut list: Vec<Workspace> = std::fs::read_to_string(workspaces_path())
        .ok()
        .and_then(|raw| serde_json::from_str::<WorkspaceFile>(&raw).ok())
        .map(|f| f.workspaces)
        .unwrap_or_default();

    // Filter out non-existent directories or ephemeral selftest folders
    list.retain(|w| {
        let p = PathBuf::from(&w.path);
        p.exists() && !matches!(w.name.as_str(), "demo-app" | "alfred-selftest")
    });

    // Auto-discover real project repositories in the user's Projects roots
    let mut roots: Vec<PathBuf> = vec![];
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.clone());
        if let Some(parent) = cwd.parent() {
            if parent.file_name().and_then(|n| n.to_str()).map(|s| s.eq_ignore_ascii_case("Projects")).unwrap_or(false) {
                roots.push(parent.to_path_buf());
            }
        }
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("OneDrive").join("Documents").join("Projects"));
        roots.push(home.join("Documents").join("Projects"));
        roots.push(home.join("Projects"));
    }

    let mut discovered: Vec<(std::time::SystemTime, Workspace)> = vec![];
    for root in roots {
        if let Ok(rd) = std::fs::read_dir(&root) {
            for entry in rd.filter_map(|e| e.ok()) {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || matches!(name.as_str(), "demo-app" | "alfred-selftest" | "node_modules" | "target") {
                    continue;
                }
                let branch = fast_git_branch(&p);
                let git_idx = p.join(".git").join("index");
                let mtime = std::fs::metadata(&git_idx)
                    .or_else(|_| entry.metadata())
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                discovered.push((
                    mtime,
                    Workspace {
                        name,
                        path: p.display().to_string(),
                        branch,
                        dirty: 0,
                        last_active: String::new(),
                    },
                ));
            }
        }
    }
    discovered.sort_by(|a, b| b.0.cmp(&a.0));

    for (_, dw) in discovered.into_iter().take(10) {
        if !list.iter().any(|w| paths_equivalent(&w.path, &dw.path)) {
            list.push(dw);
        }
    }

    // Ensure current directory is at index 0
    if let Ok(cwd) = std::env::current_dir() {
        let cwd_str = cwd.display().to_string();
        let name = cwd
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| cwd_str.clone());
        let branch = fast_git_branch(&cwd);
        if let Some(pos) = list.iter().position(|w| w.path.eq_ignore_ascii_case(&cwd_str)) {
            let mut cur = list.remove(pos);
            cur.branch = branch;
            list.insert(0, cur);
        } else {
            list.insert(
                0,
                Workspace {
                    name,
                    path: cwd_str,
                    branch,
                    dirty: 0,
                    last_active: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                },
            );
        }
    }

    for w in list.iter_mut().take(8) {
        let p = PathBuf::from(&w.path);
        if p.exists() {
            w.branch = fast_git_branch(&p);
        }
    }
    list
}

pub fn save_workspaces(list: &[Workspace]) {
    let path = workspaces_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut merged = list.to_vec();
    if let Ok(raw) = std::fs::read_to_string(&path) {
        if let Ok(on_disk) = serde_json::from_str::<WorkspaceFile>(&raw) {
            for disk_w in on_disk.workspaces {
                if !merged.iter().any(|w| paths_equivalent(&w.path, &disk_w.path)) {
                    merged.push(disk_w);
                }
            }
        }
    }
    if merged.len() > 100 {
        merged.truncate(100);
    }
    if let Ok(body) = serde_json::to_string_pretty(&WorkspaceFile {
        workspaces: merged,
    }) {
        let tmp_path = path.with_extension(format!("tmp.{}", std::process::id()));
        if std::fs::write(&tmp_path, &body).is_ok() {
            let _ = std::fs::rename(&tmp_path, path);
        }
    }
}

pub fn register_workspace(dir: &Path) {
    let Ok(canon) = dir.canonicalize().or_else(|_| Ok::<PathBuf, std::io::Error>(dir.to_path_buf())) else {
        return;
    };
    let path_str = canon.display().to_string().trim_start_matches(r"\\?\").to_string();
    let name = canon
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path_str.clone());
    let (branch, dirty) = git_info_for(&canon);
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();

    let _lock = FileLock::acquire(workspaces_path().with_extension("lock"));
    let mut list = load_workspaces();
    if let Some(existing) = list.iter_mut().find(|w| paths_equivalent(&w.path, &path_str)) {
        existing.branch = branch;
        existing.dirty = dirty;
        existing.last_active = now;
    } else {
        list.insert(
            0,
            Workspace {
                name,
                path: path_str,
                branch,
                dirty,
                last_active: now,
            },
        );
    }
    if list.len() > 100 {
        list.truncate(100);
    }
    save_workspaces(&list);
}

/// Create an isolated git worktree under `<repo>/.alfred-wt/<slug>` on branch `alfred/<slug>`.
pub fn create_worktree(repo_dir: &Path, slug: &str) -> Result<PathBuf, String> {
    ensure_gitignore_alfred_wt(repo_dir);
    let clean_slug: String = slug
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let wt_dir = repo_dir.join(".alfred-wt").join(&clean_slug);
    if wt_dir.exists() {
        return Ok(wt_dir);
    }
    if let Some(parent) = wt_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let branch_name = format!("alfred/{}", clean_slug);
    let out = Command::new("git")
        .args(["worktree", "add", "-b", &branch_name, &wt_dir.display().to_string()])
        .current_dir(repo_dir)
        .output()
        .map_err(|e| format!("git worktree failed: {}", e))?;
    if !out.status.success() {
        // Fallback if branch already exists
        let out2 = Command::new("git")
            .args(["worktree", "add", &wt_dir.display().to_string(), &branch_name])
            .current_dir(repo_dir)
            .output()
            .map_err(|e| format!("git worktree failed: {}", e))?;
        if !out2.status.success() {
            return Err(format!(
                "git worktree add failed: {}",
                String::from_utf8_lossy(&out2.stderr).trim()
            ));
        }
    }
    register_workspace(&wt_dir);
    Ok(wt_dir)
}

pub fn manage_workspaces(_ctx: &Ctx, args: &Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("list").trim().to_lowercase();
    let target_path = args["path"].as_str().unwrap_or("").trim();

    match action.as_str() {
        "list" => {
            let _lock = FileLock::acquire(workspaces_path().with_extension("lock"));
            let list = load_workspaces();
            save_workspaces(&list);
            Ok(json!({
                "workspaces": list,
                "count": list.len(),
                "current_dir": std::env::current_dir().ok().map(|p| p.display().to_string()),
            }))
        }
        "add" => {
            if target_path.is_empty() {
                return Err("path is required for action='add'".into());
            }
            let p = PathBuf::from(target_path);
            if !p.exists() {
                return Err(format!("Directory '{}' does not exist.", target_path));
            }
            register_workspace(&p);
            Ok(json!({"added": p.display().to_string(), "workspaces": load_workspaces()}))
        }
        "switch" => {
            if target_path.is_empty() {
                return Err("path is required for action='switch'".into());
            }
            let p = PathBuf::from(target_path);
            if !p.exists() {
                return Err(format!("Directory '{}' does not exist.", target_path));
            }
            std::env::set_current_dir(&p).map_err(|e| e.to_string())?;
            register_workspace(&p);
            Ok(json!({"switched_to": p.display().to_string()}))
        }
        "remove" => {
            let _lock = FileLock::acquire(workspaces_path().with_extension("lock"));
            let mut list = load_workspaces();
            let before = list.len();
            list.retain(|w| !paths_equivalent(&w.path, target_path) && !w.name.eq_ignore_ascii_case(target_path));
            save_workspaces(&list);
            Ok(json!({"removed": list.len() < before, "remaining": list.len()}))
        }
        "create_worktree" => {
            let slug = args["name"].as_str().unwrap_or("agent-task");
            let base = if target_path.is_empty() {
                std::env::current_dir().map_err(|e| e.to_string())?
            } else {
                PathBuf::from(target_path)
            };
            let wt = create_worktree(&base, slug)?;
            Ok(json!({
                "worktree_path": wt.display().to_string(),
                "branch": format!("alfred/{}", slug),
            }))
        }
        _ => Err("Unknown action. Use: list, add, switch, remove, create_worktree".into()),
    }
}

pub fn schema() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "manage_workspaces",
            "description": "Manage Herder project workspaces and Git worktrees: list tracked workspaces and their Git status, add/remove project folders, switch Alfred's active directory, or create an isolated Git worktree for parallel agents.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "description": "One of: list, add, switch, remove, create_worktree"
                    },
                    "path": {
                        "type": "string",
                        "description": "Workspace directory path (for add, switch, remove, or base repo for create_worktree)"
                    },
                    "name": {
                        "type": "string",
                        "description": "Worktree / branch slug when action='create_worktree'"
                    }
                },
                "required": ["action"]
            }
        }
    })
}

pub fn brief(args: &Value) -> String {
    format!(
        "{} {}",
        args["action"].as_str().unwrap_or("list"),
        args["path"].as_str().unwrap_or("")
    )
}

/// Case-insensitive path equivalence taking into account slash styles and trailing slashes.
pub fn paths_equivalent(p1: &str, p2: &str) -> bool {
    if p1.eq_ignore_ascii_case(p2) {
        return true;
    }
    let norm1 = p1.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    let norm2 = p2.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    norm1 == norm2
}

/// Ensure `<repo>/.gitignore` contains `.alfred-wt` so worktrees don't dirty git status.
pub fn ensure_gitignore_alfred_wt(repo_dir: &Path) {
    let gi_path = repo_dir.join(".gitignore");
    if let Ok(content) = std::fs::read_to_string(&gi_path) {
        if !content.lines().any(|l| {
            let t = l.trim();
            t == ".alfred-wt" || t == ".alfred-wt/" || t.starts_with(".alfred-wt")
        }) {
            let mut updated = content;
            if !updated.ends_with('\n') && !updated.is_empty() {
                updated.push('\n');
            }
            updated.push_str(".alfred-wt/\n");
            let _ = std::fs::write(&gi_path, updated);
        }
    } else {
        let _ = std::fs::write(&gi_path, ".alfred-wt/\n");
    }
}

/// Decodes file URIs such as `file:///c%3A/Users/...` or `file:///C:/Users/...`
pub fn decode_file_uri(raw_uri: &str) -> Option<String> {
    let trimmed = raw_uri.trim().trim_matches('"').trim_matches('\'');
    let path_part = if let Some(stripped) = trimmed.strip_prefix("file:///") {
        stripped
    } else if let Some(stripped) = trimmed.strip_prefix("file://") {
        stripped
    } else {
        return None;
    };

    // Percent-decode
    let mut bytes = Vec::new();
    let mut chars = path_part.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let mut hex = String::new();
            if let Some(&h1) = chars.peek() {
                if h1.is_ascii_hexdigit() {
                    hex.push(chars.next().unwrap());
                    if let Some(&h2) = chars.peek() {
                        if h2.is_ascii_hexdigit() {
                            hex.push(chars.next().unwrap());
                        }
                    }
                }
            }
            if let Ok(b) = u8::from_str_radix(&hex, 16) {
                bytes.push(b);
            } else {
                bytes.push(b'%');
                bytes.extend_from_slice(hex.as_bytes());
            }
        } else {
            let mut buf = [0u8; 4];
            bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }

    let decoded = String::from_utf8_lossy(&bytes).to_string();
    let normalized = decoded.replace('/', "\\");
    let cleaned = if normalized.starts_with('\\') && normalized.chars().nth(2) == Some(':') {
        normalized[1..].to_string()
    } else if !normalized.contains(':') && !normalized.starts_with('\\') {
        format!("\\{}", normalized)
    } else {
        normalized
    };
    Some(cleaned.trim_end_matches('\\').to_string())
}

/// Extract leaf project directory name from a path.
pub fn project_name_from_path(path_str: &str) -> String {
    let clean = path_str.trim().trim_end_matches('\\').trim_end_matches('/');
    if let Some(pos) = clean.rfind(['\\', '/']) {
        let name = &clean[pos + 1..];
        if !name.is_empty() {
            return name.to_string();
        }
    }
    clean.to_string()
}

fn is_valid_project_name(name: &str) -> bool {
    let t = name.trim().trim_matches('"').trim_matches('\'');
    if t.is_empty() || t.starts_with('.') {
        return false;
    }
    !matches!(
        t.to_ascii_lowercase().as_str(),
        "tempmediastorage"
            | "node_modules"
            | "target"
            | "dist"
            | "build"
            | "brain"
            | "annotations"
            | ".system_generated"
            | "logs"
            | "windows"
            | "system32"
            | "appdata"
            | "temp"
            | "tmp"
    )
}

/// Resilient project directory extraction from text/logs/URIs.
/// Handles URIs, non-Projects roots (C:\Repos, D:\code), and case-insensitivity.
pub fn extract_project_from_text(s: &str) -> Option<String> {
    // 1. Explicit markers in text (highest fidelity, prevents false attribution)
    for line in s.lines() {
        let trimmed = line.trim();
        for marker in [
            "Active Workspaces:",
            "Command Working Directory:",
            "Working directory:",
            "Primary working directory:",
            "workingDirectory\":",
            "\"cwd\":",
        ] {
            if let Some(idx) = trimmed.find(marker) {
                let after = trimmed[idx + marker.len()..].trim().trim_start_matches('-').trim();
                let clean_val = after.trim_matches('"').trim_matches('\'').trim();
                if let Some(decoded) = decode_file_uri(clean_val) {
                    let name = project_name_from_path(&decoded);
                    if is_valid_project_name(&name) {
                        return Some(name);
                    }
                }
                if !clean_val.is_empty() {
                    let name = project_name_from_path(clean_val);
                    if is_valid_project_name(&name) {
                        return Some(name);
                    }
                }
            }
        }
    }

    // 2. Any file URI in the text
    if let Some(idx) = s.find("file:///") {
        let end = s[idx..]
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ')' || c == '>')
            .map(|e| idx + e)
            .unwrap_or(s.len());
        let uri_str = &s[idx..end];
        if let Some(decoded) = decode_file_uri(uri_str) {
            let name = project_name_from_path(&decoded);
            if is_valid_project_name(&name) {
                return Some(name);
            }
        }
    }

    // 3. Known project root markers (case-insensitive)
    let lower = s.to_ascii_lowercase();
    for marker in [
        "\\projects\\", "/projects/",
        "\\repos\\", "/repos/",
        "\\source\\", "/source/",
        "\\code\\", "/code/",
        "\\dev\\", "/dev/",
        "\\workspaces\\", "/workspaces/",
    ] {
        if let Some(idx) = lower.find(marker) {
            let after = &s[idx + marker.len()..];
            let name: String = after
                .chars()
                .take_while(|c| !matches!(c, '\\' | '/' | '"' | '\'' | '\n' | '\r' | '<' | '>' | ')' | ' ' | '\t'))
                .collect();
            let trimmed = name.trim();
            if is_valid_project_name(trimmed) {
                return Some(trimmed.to_string());
            }
        }
    }

    None
}

/// Resilient Protobuf Text Format (.pbtxt) title parser.
/// Handles arbitrary whitespace (`title: "..."`), escaped quotes (`\"`),
/// backslashes (`\\`), newlines/tabs, octal unicode sequences (`\342\200\224`),
/// and string literal concatenation.
pub use alfred_gui::harness::parse_pbtxt_title;

/// Fallback task or prompt extractor for subagents and sessions lacking .pbtxt
pub fn extract_prompt_fallback(transcript_text: &str) -> Option<String> {
    for line in transcript_text.lines() {
        let l = line.trim();
        if !l.starts_with('{') {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(l) {
            if let Some(ct) = v.get("content").and_then(|c| c.as_str()) {
                let clean = ct
                    .replace("<USER_REQUEST>", "")
                    .replace("</USER_REQUEST>", "")
                    .replace("<SYSTEM_MESSAGE>", "")
                    .replace("</SYSTEM_MESSAGE>", "");
                for raw_l in clean.lines() {
                    let mut tl = raw_l.trim();
                    if tl.is_empty()
                        || tl.starts_with("Created At:")
                        || tl.starts_with("Completed At:")
                        || tl.starts_with("The following is a")
                        || tl.starts_with("File Path:")
                        || tl.starts_with("```")
                    {
                        continue;
                    }
                    if let Some(idx) = tl.find("content=") {
                        tl = tl[idx + 8..].trim();
                    } else if let Some(stripped) = tl.strip_prefix("[Message]") {
                        tl = stripped.trim();
                    }
                    if tl.len() > 3 {
                        let truncated: String = tl.chars().take(60).collect();
                        return Some(truncated);
                    }
                }
            }
            if let Some(tcs) = v.get("tool_calls").and_then(|t| t.as_array()) {
                if let Some(tc) = tcs.first() {
                    let tname = tc["name"].as_str().unwrap_or("tool");
                    let tsum = tc["args"]["toolSummary"]
                        .as_str()
                        .or_else(|| tc["args"]["Path"].as_str())
                        .unwrap_or("")
                        .trim_matches('"');
                    if !tsum.is_empty() {
                        return Some(format!("{}: {}", tname, tsum));
                    }
                    return Some(format!("⚙ {}", tname));
                }
            }
        }
    }
    None
}

/// Session status state machine.
/// Prevents abandoned sessions from permanently remaining "running".
/// Returns (status, exit_code).
pub fn determine_session_status(
    last_status: &str,
    last_type: &str,
    has_tool_calls: bool,
    age_secs: u64,
) -> (String, Option<i32>) {
    let status = if last_status.eq_ignore_ascii_case("ERROR") {
        "failed".to_string()
    } else if last_status.eq_ignore_ascii_case("RUNNING") && age_secs <= 600 {
        "running".to_string()
    } else if (last_type == "USER_INPUT" || last_type == "SYSTEM_MESSAGE" || has_tool_calls) && age_secs <= 300 {
        "running".to_string()
    } else if age_secs <= 90 {
        "running".to_string()
    } else {
        "done".to_string()
    };

    let exit_code = match status.as_str() {
        "running" => None,
        "failed" => Some(1),
        _ => Some(0),
    };

    (status, exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_parse_workspace_uri_and_decode() {
        assert_eq!(
            decode_file_uri("file:///C:/Users/rahma/OneDrive/Documents/Projects/ALFRED"),
            Some("C:\\Users\\rahma\\OneDrive\\Documents\\Projects\\ALFRED".to_string())
        );
        assert_eq!(
            decode_file_uri("file:///c%3A/Repos/MyProject"),
            Some("c:\\Repos\\MyProject".to_string())
        );
        assert_eq!(
            decode_file_uri("file:///D:/code/backend/"),
            Some("D:\\code\\backend".to_string())
        );
        assert_eq!(
            decode_file_uri("file:///home/user/work/my%20service"),
            Some("\\home\\user\\work\\my service".to_string())
        );
        assert_eq!(decode_file_uri("https://example.com"), None);
    }

    #[test]
    fn test_project_name_from_path() {
        assert_eq!(
            project_name_from_path("C:\\Users\\rahma\\OneDrive\\Documents\\Projects\\ALFRED"),
            "ALFRED"
        );
        assert_eq!(project_name_from_path("C:\\Repos\\SpecialApp\\"), "SpecialApp");
        assert_eq!(project_name_from_path("/home/user/code/my-service"), "my-service");
        assert_eq!(project_name_from_path("simple-project"), "simple-project");
    }

    #[test]
    fn test_extract_project_from_text_various_roots() {
        // Explicit active workspaces marker
        let text1 = "Active Workspaces:\n- file:///c%3A/Repos/SpecialApp\nSome other line";
        assert_eq!(extract_project_from_text(text1), Some("SpecialApp".to_string()));

        // Explicit command working directory marker
        let text2 = "Command Working Directory: C:\\code\\service-backend\nRunning task";
        assert_eq!(extract_project_from_text(text2), Some("service-backend".to_string()));

        // Case-insensitive /projects/ and \projects\
        let text3 = "Building file at /projects/frontend-client/src/App.vue";
        assert_eq!(extract_project_from_text(text3), Some("frontend-client".to_string()));

        // Arbitrary root /repos/
        let text4 = "File located in C:\\Repos\\CoreEngine\\Cargo.toml";
        assert_eq!(extract_project_from_text(text4), Some("CoreEngine".to_string()));

        // Ignore internal folders like tempmediaStorage, brain, etc.
        let text5 = "Path is C:\\Users\\user\\.gemini\\antigravity\\brain\\12345";
        assert_eq!(extract_project_from_text(text5), None);
    }

    #[test]
    fn test_parse_pbtxt_title_resilience() {
        // Standard
        assert_eq!(
            parse_pbtxt_title("title:\"Simple Title\"\nlast_user_view_time:{seconds:123}"),
            Some("Simple Title".to_string())
        );

        // Whitespace variations
        assert_eq!(
            parse_pbtxt_title("title :   \"Whitespace Title\" \n"),
            Some("Whitespace Title".to_string())
        );
        assert_eq!(
            parse_pbtxt_title("title:\n  \"Newline Title\""),
            Some("Newline Title".to_string())
        );

        // Escaped quotes inside title
        assert_eq!(
            parse_pbtxt_title("title: \"Audit \\\"ALFRED\\\" Release Hardening\""),
            Some("Audit \"ALFRED\" Release Hardening".to_string())
        );

        // Escaped backslashes
        assert_eq!(
            parse_pbtxt_title("title: \"C:\\\\Users\\\\rahma\\\\test\""),
            Some("C:\\Users\\rahma\\test".to_string())
        );

        // Octal sequences (e.g. \342\200\224 for em-dash '—')
        assert_eq!(
            parse_pbtxt_title("title: \"ALFRED \\342\\200\\224 Industry Grade\""),
            Some("ALFRED — Industry Grade".to_string())
        );

        // Concatenated string literals
        assert_eq!(
            parse_pbtxt_title("title: \"Part One \" \"Part Two\""),
            Some("Part One Part Two".to_string())
        );

        // Missing or empty title
        assert_eq!(
            parse_pbtxt_title("last_user_view_time:{seconds:1794043558 nanos:259000000}"),
            None
        );
        assert_eq!(parse_pbtxt_title("title: \"\""), None);
    }

    #[test]
    fn test_extract_prompt_fallback_for_subagents() {
        let transcript = r#"
{"step_index":0,"source":"SYSTEM","type":"SYSTEM_MESSAGE","content":"The following is a <SYSTEM_MESSAGE>\n[Message] You are Worker M1 responsible for Milestone 1\n</SYSTEM_MESSAGE>"}
{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","tool_calls":[{"name":"run_command","args":{"toolSummary":"Run cargo test baseline"}}]}
"#;
        let fallback = extract_prompt_fallback(transcript);
        assert_eq!(fallback, Some("You are Worker M1 responsible for Milestone 1".to_string()));

        // Tool call summary fallback when content is empty
        let tool_only_transcript = r#"
{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","tool_calls":[{"name":"git","args":{"toolSummary":"Checkout branch main"}}]}
"#;
        assert_eq!(extract_prompt_fallback(tool_only_transcript), Some("git: Checkout branch main".to_string()));
    }

    #[test]
    fn test_fast_git_branch_standard_repo() {
        let temp_dir = std::env::temp_dir().join("alfred_test_git_std");
        let git_dir = temp_dir.join(".git");
        let _ = fs::create_dir_all(&git_dir);
        let head_file = git_dir.join("HEAD");
        fs::write(&head_file, "ref: refs/heads/feature/hardening\n").unwrap();

        assert_eq!(fast_git_branch(&temp_dir), "feature/hardening");
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_fast_git_branch_worktree() {
        let base_dir = std::env::temp_dir().join("alfred_test_git_wt_base");
        let wt_dir = std::env::temp_dir().join("alfred_test_git_wt_target");
        let wt_meta = base_dir.join(".git").join("worktrees").join("task-1");
        let _ = fs::create_dir_all(&wt_meta);
        let _ = fs::create_dir_all(&wt_dir);

        // In worktree target, .git is a file pointing to gitdir: ...
        fs::write(wt_meta.join("HEAD"), "ref: refs/heads/alfred/task-1\n").unwrap();
        fs::write(
            wt_dir.join(".git"),
            format!("gitdir: {}\n", wt_meta.display()),
        )
        .unwrap();

        assert_eq!(fast_git_branch(&wt_dir), "alfred/task-1");
        let _ = fs::remove_dir_all(&base_dir);
        let _ = fs::remove_dir_all(&wt_dir);
    }

    #[test]
    fn test_fast_git_branch_detached_head_tag_and_commit() {
        let temp_dir = std::env::temp_dir().join("alfred_test_git_detached");
        let git_dir = temp_dir.join(".git");
        let _ = fs::create_dir_all(&git_dir);
        let head_file = git_dir.join("HEAD");

        // Tag ref
        fs::write(&head_file, "ref: refs/tags/v1.0.0\n").unwrap();
        assert_eq!(fast_git_branch(&temp_dir), "v1.0.0");

        // Remote ref
        fs::write(&head_file, "ref: refs/remotes/origin/main\n").unwrap();
        assert_eq!(fast_git_branch(&temp_dir), "origin/main");

        // Commit SHA (should take first 7 chars)
        fs::write(&head_file, "e4f2a1b9c8d7e6f5\n").unwrap();
        assert_eq!(fast_git_branch(&temp_dir), "e4f2a1b");

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_workspace_deduplication_keeps_distinct_paths_with_same_name() {
        let w1 = Workspace {
            name: "app".to_string(),
            path: "C:\\work\\app".to_string(),
            branch: "main".to_string(),
            dirty: 0,
            last_active: "2026-11-08".to_string(),
        };
        let w2 = Workspace {
            name: "app".to_string(),
            path: "C:\\personal\\app".to_string(),
            branch: "dev".to_string(),
            dirty: 0,
            last_active: "2026-11-08".to_string(),
        };

        let mut list = vec![w1];
        if !list.iter().any(|w| paths_equivalent(&w.path, &w2.path)) {
            list.push(w2);
        }

        // Both distinct paths must be retained!
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].path, "C:\\work\\app");
        assert_eq!(list[1].path, "C:\\personal\\app");
    }

    #[test]
    fn test_ensure_gitignore_alfred_wt() {
        let temp_repo = std::env::temp_dir().join("alfred_test_gitignore_wt");
        let _ = fs::create_dir_all(&temp_repo);
        let gi_file = temp_repo.join(".gitignore");
        fs::write(&gi_file, "target/\nCargo.lock\n").unwrap();

        ensure_gitignore_alfred_wt(&temp_repo);
        let content = fs::read_to_string(&gi_file).unwrap();
        assert!(content.contains(".alfred-wt/"));

        // Idempotent: should not duplicate
        ensure_gitignore_alfred_wt(&temp_repo);
        let count = fs::read_to_string(&gi_file)
            .unwrap()
            .lines()
            .filter(|l| l.trim() == ".alfred-wt/")
            .count();
        assert_eq!(count, 1);

        let _ = fs::remove_dir_all(&temp_repo);
    }

    #[test]
    fn test_session_status_state_machine_hardened() {
        // Abandoned session with USER_INPUT older than 5 minutes -> done, exit 0
        let (st1, ec1) = determine_session_status("DONE", "USER_INPUT", false, 600);
        assert_eq!(st1, "done");
        assert_eq!(ec1, Some(0));

        // Active session with USER_INPUT within 5 minutes -> running, exit None
        let (st2, ec2) = determine_session_status("DONE", "USER_INPUT", false, 120);
        assert_eq!(st2, "running");
        assert_eq!(ec2, None);

        // Stale RUNNING session older than 10 minutes -> done, exit 0
        let (st3, ec3) = determine_session_status("RUNNING", "PLANNER_RESPONSE", true, 900);
        assert_eq!(st3, "done");
        assert_eq!(ec3, Some(0));

        // Failed session -> failed, exit 1
        let (st4, ec4) = determine_session_status("ERROR", "PLANNER_RESPONSE", false, 10);
        assert_eq!(st4, "failed");
        assert_eq!(ec4, Some(1));
    }
}
