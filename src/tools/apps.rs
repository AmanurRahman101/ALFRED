//! Persistent application index.
//!
//! Scanning the Start Menu, the registry, the AppsFolder and PATH on every
//! request is slow. This module builds that map once, caches it in
//! `~/.alfred/apps.json`, refreshes it when it is stale or when a lookup
//! misses, and resolves fuzzy names ("chrome", "vs code", "calc") to a launch
//! target in microseconds.

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::system::run_ps;
use super::Ctx;

/// Bump when discovery or alias rules change so old caches rebuild.
const INDEX_VERSION: u32 = 1;
/// A week-old index is still useful, but a background refresh keeps it honest.
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Minimum score accepted for an automatic launch.
const LAUNCH_THRESHOLD: i32 = 600;

static BUILD_LOCK: Mutex<()> = Mutex::new(());
static REFRESHING: AtomicBool = AtomicBool::new(false);
static LAST_MISS_REFRESH: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppEntry {
    pub name: String,
    /// Absolute path, `.lnk` / `.url`, or a UWP AppID.
    pub target: String,
    /// shortcut | url | uwp | app_path | path
    pub kind: String,
    /// Where the entry came from (for ranking and debugging).
    pub source: String,
    #[serde(default)]
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppIndex {
    pub version: u32,
    pub built_at: u64,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub apps: Vec<AppEntry>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AppMatch {
    pub entry: AppEntry,
    pub score: i32,
}

pub fn index_path() -> PathBuf {
    crate::config::alfred_home().join("apps.json")
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "localhost".into())
}

fn load_from(path: &Path) -> Option<AppIndex> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<AppIndex>(&raw).ok()
}

fn is_stale(index: &AppIndex) -> bool {
    now_epoch().saturating_sub(index.built_at) > MAX_AGE.as_secs()
}

/// Loads the cached index if it is usable; builds one on first use.
pub fn ensure_index() -> Result<AppIndex, String> {
    let path = index_path();
    if let Some(index) = load_from(&path) {
        if index.version == INDEX_VERSION && index.hostname == hostname() {
            if is_stale(&index) {
                refresh_in_background();
            }
            return Ok(index);
        }
    }
    build_and_save()
}

/// Rebuilds the index unconditionally.
pub fn refresh() -> Result<AppIndex, String> {
    build_and_save_inner(true)
}

fn refresh_in_background() {
    if REFRESHING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let _ = refresh();
        REFRESHING.store(false, Ordering::SeqCst);
    });
}

/// A miss may mean an app was installed recently. Rescan, but at most once
/// every five minutes so typos cannot cause repeated multi-second scans.
fn refresh_after_miss() {
    let now = now_epoch();
    let last = LAST_MISS_REFRESH.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 300 {
        return;
    }
    if LAST_MISS_REFRESH
        .compare_exchange(last, now, Ordering::SeqCst, Ordering::Relaxed)
        .is_ok()
    {
        refresh_in_background();
    }
}

/// Builds a fresh index (unless a concurrent build already produced one) and
/// writes it atomically.
pub fn build_and_save() -> Result<AppIndex, String> {
    build_and_save_inner(false)
}

fn build_and_save_inner(force: bool) -> Result<AppIndex, String> {
    let _guard = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let path = index_path();
    if !force {
        if let Some(index) = load_from(&path) {
            if index.version == INDEX_VERSION && index.hostname == hostname() {
                return Ok(index);
            }
        }
    }

    let mut apps = Vec::new();
    let mut warnings = Vec::new();

    scan_start_menu(&mut apps, &mut warnings);
    scan_path(&mut apps);
    scan_shell_apps(&mut apps, &mut warnings);

    let mut seen = HashSet::new();
    apps.retain(|a| seen.insert(format!("{}\u{1f}{}", a.kind, a.target.to_ascii_lowercase())));
    for app in &mut apps {
        app.aliases = aliases_for(&app.name);
    }

    apps.sort_by(|a, b| {
        source_bonus(b)
            .cmp(&source_bonus(a))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    let index = AppIndex {
        version: INDEX_VERSION,
        built_at: now_epoch(),
        hostname: hostname(),
        apps,
        warnings,
    };

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create app index directory: {}", e))?;
    }
    let json = serde_json::to_string_pretty(&index)
        .map_err(|e| format!("Could not serialise app index: {}", e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("Could not write app index: {}", e))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("Could not save app index: {}", e))?;

    Ok(index)
}

fn scan_start_menu(apps: &mut Vec<AppEntry>, warnings: &mut Vec<String>) {
    let menus = [
        (
            std::env::var_os("APPDATA").map(|p| {
                PathBuf::from(p)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
            }),
            "user-start-menu",
        ),
        (
            std::env::var_os("ProgramData").map(|p| {
                PathBuf::from(p)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
            }),
            "system-start-menu",
        ),
    ];

    for (dir, source) in menus {
        let Some(dir) = dir else { continue };
        if !dir.is_dir() {
            continue;
        }
        if let Err(e) = walk_links(&dir, source, apps) {
            warnings.push(format!("Start Menu scan failed for {}: {}", dir.display(), e));
        }
    }
}

fn walk_links(dir: &Path, source: &str, out: &mut Vec<AppEntry>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if path.is_dir() {
            let _ = walk_links(&path, source, out);
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "lnk" | "url" | "appref-ms") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let name = stem.trim();
        if name.is_empty() || is_noise_name(name) {
            continue;
        }
        out.push(AppEntry {
            name: name.to_string(),
            target: path.to_string_lossy().to_string(),
            kind: if ext == "url" { "url" } else { "shortcut" }.to_string(),
            source: source.to_string(),
            aliases: Vec::new(),
        });
    }
    Ok(())
}

fn is_noise_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [
        "uninstall",
        "readme",
        "release notes",
        "license",
        "documentation",
        "website",
        "homepage",
    ]
    .iter()
    .any(|needle| l.contains(needle))
}

fn scan_path(apps: &mut Vec<AppEntry>) {
    let Some(path) = std::env::var_os("PATH") else {
        return;
    };
    let mut seen = HashSet::new();
    for raw in std::env::split_paths(&path) {
        let trimmed = raw.to_string_lossy();
        let trimmed = trimmed.trim().trim_matches('"');
        if trimmed.is_empty() {
            continue;
        }
        let dir = PathBuf::from(trimmed);
        if !dir.is_dir() {
            continue;
        }
        let lowered = dir.to_string_lossy().to_ascii_lowercase();
        if lowered.contains("\\windowsapps") {
            // Store apps are already covered by Get-StartApps.
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "exe" | "cmd" | "bat") {
                continue;
            }
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let key = stem.to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            apps.push(AppEntry {
                name: stem.to_string(),
                target: p.to_string_lossy().to_string(),
                kind: "path".to_string(),
                source: "path".to_string(),
                aliases: Vec::new(),
            });
        }
    }
}

/// Queries AppsFolder (UWP + registered Win32) and App Paths in one PowerShell
/// pass. Failure is non-fatal: the Start Menu and PATH results still work.
#[cfg(windows)]
fn scan_shell_apps(apps: &mut Vec<AppEntry>, warnings: &mut Vec<String>) {
    let script = r#"
$ErrorActionPreference='SilentlyContinue'
$items = New-Object System.Collections.Generic.List[object]
Get-StartApps | ForEach-Object {
  if ($_.Name -and $_.AppID) {
    $items.Add([pscustomobject]@{ n=$_.Name; t=$_.AppID; k='uwp' })
  }
}
$roots = @(
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths',
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths'
)
foreach ($r in $roots) {
  Get-ChildItem $r | ForEach-Object {
    $p = (Get-ItemProperty $_.PSPath).'(default)'
    if ($p) {
      $items.Add([pscustomobject]@{ n=($_.PSChildName -replace '\.exe$',''); t=$p; k='app_path' })
    }
  }
}
$lines = @($items | ForEach-Object { $_ | ConvertTo-Json -Compress })
Write-Output ('[' + ($lines -join ',') + ']')
"#;

    let raw = match run_ps(script, 60) {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("Shell app scan failed: {}", e));
            return;
        }
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let rows: Vec<ShellApp> = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("Could not parse shell app list: {}", e));
            return;
        }
    };

    for row in rows {
        let name = row.n.trim();
        let target = row.t.trim();
        if name.is_empty() || target.is_empty() || is_noise_name(name) {
            continue;
        }
        // Get-StartApps occasionally returns an executable path for Win32 apps;
        // launch those directly instead of through AppsFolder.
        let kind = if row.k == "uwp" && !looks_like_path(target) {
            "uwp"
        } else {
            "app_path"
        };
        apps.push(AppEntry {
            name: name.to_string(),
            target: target.to_string(),
            kind: kind.to_string(),
            source: "apps-folder".to_string(),
            aliases: Vec::new(),
        });
    }
}

#[cfg(not(windows))]
fn scan_shell_apps(_apps: &mut Vec<AppEntry>, _warnings: &mut Vec<String>) {}

#[derive(Debug, Deserialize)]
struct ShellApp {
    n: String,
    t: String,
    #[serde(default)]
    k: String,
}

fn looks_like_path(s: &str) -> bool {
    (s.len() > 2 && s.as_bytes()[1] == b':') || s.starts_with("\\\\") || s.contains('\\')
}

fn source_bonus(entry: &AppEntry) -> i32 {
    match entry.source.as_str() {
        "user-start-menu" => 60,
        "system-start-menu" => 50,
        "apps-folder" => 40,
        "path" => 10,
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------

pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

fn compact(s: &str) -> String {
    normalize(s).replace(' ', "")
}

fn strip_vendor(name: &str) -> Option<String> {
    const VENDORS: &[&str] = &[
        "microsoft ",
        "google ",
        "windows ",
        "apple ",
        "adobe ",
        "mozilla ",
    ];
    let lower = name.to_ascii_lowercase();
    VENDORS.iter().find_map(|v| {
        lower
            .strip_prefix(v)
            .map(|rest| rest.trim().to_string())
            .filter(|rest| !rest.is_empty())
    })
}

fn before_paren(name: &str) -> Option<String> {
    let cut = name.find('(')?;
    let head = name[..cut].trim();
    if head.len() >= 2 {
        Some(head.to_string())
    } else {
        None
    }
}

fn aliases_for(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(v) = strip_vendor(name) {
        out.push(v);
    }
    if let Some(v) = before_paren(name) {
        out.push(v);
    }

    let norm = normalize(name);
    const RULES: &[(&str, &[&str])] = &[
        ("visual studio code", &["vs code", "vscode", "vsc"]),
        ("microsoft edge", &["edge", "msedge"]),
        ("google chrome", &["chrome"]),
        ("microsoft word", &["word", "winword"]),
        ("microsoft excel", &["excel"]),
        ("microsoft powerpoint", &["powerpoint", "ppt"]),
        ("microsoft outlook", &["outlook"]),
        ("microsoft teams", &["teams"]),
        ("windows terminal", &["terminal", "wt"]),
        ("command prompt", &["cmd"]),
        ("file explorer", &["explorer", "files"]),
        ("task manager", &["taskmgr"]),
        ("snipping tool", &["snip"]),
        ("calculator", &["calc"]),
        ("paint", &["mspaint"]),
        ("control panel", &["control"]),
        ("windows security", &["defender", "security"]),
        ("media player", &["music", "video"]),
    ];
    let padded = format!(" {} ", norm);
    for (needle, aliases) in RULES {
        if padded.contains(&format!(" {} ", needle)) {
            out.extend(aliases.iter().map(|s| s.to_string()));
        }
    }

    out.retain(|a| !a.trim().is_empty() && normalize(a) != norm);
    out.sort();
    out.dedup();
    out
}

fn initials(norm: &str) -> String {
    norm.split_whitespace()
        .filter_map(|w| w.chars().next())
        .collect()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().take(64).collect();
    let b: Vec<char> = b.chars().take(64).collect();
    let n = a.len();
    let m = b.len();
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    // Optimal string alignment: insert, delete, substitute, and transpose.
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=m {
        d[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            let mut best = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[n][m]
}

fn similarity(a: &str, b: &str) -> f64 {
    let max = a.chars().count().max(b.chars().count());
    if max == 0 {
        return 1.0;
    }
    1.0 - (levenshtein(a, b) as f64 / max as f64)
}

fn candidate_score(norm: &str, q: &str, qc: &str) -> i32 {
    if norm == q {
        return 1000;
    }
    let nc = norm.replace(' ', "");
    if nc == qc {
        return 980;
    }
    let tokens: Vec<&str> = norm.split_whitespace().collect();
    if tokens.iter().any(|t| *t == q) {
        return 900;
    }
    if qc.len() >= 2 && initials(norm) == qc {
        return 870;
    }
    if norm.starts_with(q) {
        return 830 - (norm.len().saturating_sub(q.len()) as i32).min(120);
    }
    if nc.starts_with(qc) {
        return 810 - (nc.len().saturating_sub(qc.len()) as i32).min(120);
    }
    if norm.len() >= 3 && q.starts_with(norm) {
        return 760;
    }
    if norm.contains(q) {
        return 700 - (norm.len().saturating_sub(q.len()) as i32).min(120);
    }
    if nc.contains(qc) {
        return 680 - (nc.len().saturating_sub(qc.len()) as i32).min(120);
    }
    if q.chars().count() >= 3 {
        let mut best = 0i32;
        let ratio = similarity(q, norm).max(similarity(qc, &nc));
        if ratio >= 0.72 {
            best = 400 + (ratio * 250.0) as i32;
        }
        // A typo usually happens inside one word ("chorme"), so compare
        // against tokens as well as the whole name.
        for token in &tokens {
            if token.chars().count() < 3 {
                continue;
            }
            let ratio = similarity(q, token);
            if ratio >= 0.74 {
                best = best.max(400 + (ratio * 250.0) as i32);
            }
        }
        if best > 0 {
            return best;
        }
    }
    0
}

fn score_entry(entry: &AppEntry, q: &str, qc: &str) -> i32 {
    let norm = normalize(&entry.name);
    let mut best = candidate_score(&norm, q, qc);
    for alias in &entry.aliases {
        let an = normalize(alias);
        best = best.max(candidate_score(&an, q, qc));
    }
    if best <= 0 {
        return 0;
    }
    best + source_bonus(entry)
}

/// CLI tools found on PATH are useful, but a loose prefix match ("word" ->
/// wordlist2dawg) should not auto-launch. Require an exact name or a strong
/// token match for PATH entries; Start Menu/registry entries can use the
/// normal fuzzy threshold.
fn can_auto_launch(found: &AppMatch, query: &str) -> bool {
    if found.score < LAUNCH_THRESHOLD {
        return false;
    }
    if found.entry.source == "path" {
        let q = normalize(query);
        let qc = q.replace(' ', "");
        let n = normalize(&found.entry.name);
        let nc = n.replace(' ', "");
        return n == q || nc == qc || found.score >= 900;
    }
    true
}

pub fn search(index: &AppIndex, query: &str, limit: usize) -> Vec<AppMatch> {
    let q = normalize(query);
    let qc = q.replace(' ', "");
    let limit = limit.max(1);

    if q.is_empty() {
        let mut all: Vec<AppMatch> = index
            .apps
            .iter()
            .cloned()
            .map(|entry| AppMatch { entry, score: 0 })
            .collect();
        all.sort_by(|a, b| {
            source_bonus(&b.entry)
                .cmp(&source_bonus(&a.entry))
                .then_with(|| a.entry.name.to_ascii_lowercase().cmp(&b.entry.name.to_ascii_lowercase()))
        });
        let mut seen = HashSet::new();
        all.retain(|m| seen.insert(compact(&m.entry.name)));
        all.truncate(limit);
        return all;
    }

    let mut matches: Vec<AppMatch> = index
        .apps
        .iter()
        .filter_map(|entry| {
            let score = score_entry(entry, &q, &qc);
            (score > 0).then(|| AppMatch {
                entry: entry.clone(),
                score,
            })
        })
        .collect();

    matches.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                let la = a.entry.name.len().abs_diff(q.len());
                let lb = b.entry.name.len().abs_diff(q.len());
                la.cmp(&lb)
            })
            .then_with(|| a.entry.name.to_ascii_lowercase().cmp(&b.entry.name.to_ascii_lowercase()))
    });

    // Keep the best entry per name, and hide a lower-ranked entry when its
    // name is just an alias of something already kept ("chrome" after
    // "Google Chrome", or the PATH copy of a Store app).
    let mut kept = Vec::new();
    let mut seen_names = HashSet::new();
    let mut seen_aliases = HashSet::new();
    for m in matches {
        let key = compact(&m.entry.name);
        if key.is_empty() || seen_names.contains(&key) || seen_aliases.contains(&key) {
            continue;
        }
        for alias in &m.entry.aliases {
            let a = compact(alias);
            if !a.is_empty() {
                seen_aliases.insert(a);
            }
        }
        seen_names.insert(key);
        kept.push(m);
        if kept.len() >= limit {
            break;
        }
    }
    kept
}

/// Resolves a spoken/typed app name. A miss triggers one fresh scan so a
/// just-installed app is found without restarting ALFRED.
/// Resolves a spoken/typed app name against the cached index. A miss queues a
/// background rescan (for a just-installed app) but never blocks the request,
/// so a typo cannot turn into a multi-second scan.
pub fn resolve(query: &str) -> Result<Option<AppMatch>, String> {
    let index = ensure_index()?;
    let best = search(&index, query, 8)
        .into_iter()
        .find(|m| can_auto_launch(m, query));
    if best.is_none() {
        refresh_after_miss();
    }
    Ok(best)
}

fn launch(entry: &AppEntry) -> Result<(), String> {
    if entry.kind == "uwp" {
        std::process::Command::new("explorer.exe")
            .arg(format!("shell:AppsFolder\\{}", entry.target))
            .spawn()
            .map_err(|e| format!("Could not launch '{}': {}", entry.name, e))?;
        return Ok(());
    }
    open::that(&entry.target).map_err(|e| format!("Could not launch '{}': {}", entry.name, e))
}

/// Targets with path separators, drive prefixes, a scheme, or an extension are
/// safe to hand to ShellExecute. A bare word is not: ShellExecute may fall back
/// to a slow Start Menu/app-search lookup, so unknown plain names fail fast.
fn looks_like_shell_target(target: &str) -> bool {
    target.contains('\\')
        || target.contains('/')
        || target.contains(':')
        || target.contains('.')
}

/// Opens a URL, path, or fuzzy app name. Returns a JSON description.
pub fn open_target(target: &str) -> Result<serde_json::Value, String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("Provide an app path, executable name, or URL.".into());
    }
    if target.starts_with("http://") || target.starts_with("https://") {
        open::that(target).map_err(|e| format!("Could not open '{}': {}", target, e))?;
        return Ok(json!({"opened": target, "via": "browser"}));
    }
    if Path::new(target).exists() {
        open::that(target).map_err(|e| format!("Could not open '{}': {}", target, e))?;
        return Ok(json!({"opened": target, "via": "path"}));
    }

    match resolve(target)? {
        Some(found) => {
            launch(&found.entry)?;
            Ok(json!({
                "opened": target,
                "app": found.entry.name,
                "kind": found.entry.kind,
                "via": "app-index",
                "match_score": found.score,
            }))
        }
        None => {
            let suggestions = ensure_index()
                .ok()
                .map(|idx| search(&idx, target, 3))
                .unwrap_or_default()
                .into_iter()
                .map(|m| m.entry.name)
                .collect::<Vec<_>>();
            if !looks_like_shell_target(target) {
                return Err(if suggestions.is_empty() {
                    format!("No installed app found matching '{}'.", target)
                } else {
                    format!(
                        "Could not open '{}'. Did you mean: {}?",
                        target,
                        suggestions.join(", ")
                    )
                });
            }
            // Last resort for real paths, schemes, and filenames: let the
            // shell try an association or PATH lookup.
            open::that(target).map_err(|e| {
                if suggestions.is_empty() {
                    format!("Could not open '{}': {}", target, e)
                } else {
                    format!(
                        "Could not open '{}'. Did you mean: {}?",
                        target,
                        suggestions.join(", ")
                    )
                }
            })?;
            Ok(json!({"opened": target, "via": "shell"}))
        }
    }
}

// ---------------------------------------------------------------------------
// Tools
// ---------------------------------------------------------------------------

pub fn search_apps(_ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let query = args["query"].as_str().unwrap_or("").trim();
    let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
    let force = args["refresh"].as_bool().unwrap_or(false);
    search_json(query, limit, force)
}

/// Shared by the `search_apps` tool and the GUI `/api/apps` endpoint.
pub fn search_json(query: &str, limit: usize, force: bool) -> Result<serde_json::Value, String> {
    let query = query.trim();
    let limit = limit.clamp(1, 50);
    let index = if force { refresh()? } else { ensure_index()? };
    let matches = search(&index, query, limit);
    Ok(json!({
        "query": query,
        "count": matches.len(),
        "total_indexed": index.apps.len(),
        "built_at": index.built_at,
        "apps": matches.iter().map(|m| json!({
            "name": m.entry.name,
            "target": m.entry.target,
            "kind": m.entry.kind,
            "source": m.entry.source,
            "score": m.score,
            "launchable": query.is_empty() || can_auto_launch(m, query),
        })).collect::<Vec<_>>(),
    }))
}

pub fn schema_search() -> serde_json::Value {
    json!({
        "type": "function",
        "function": {
            "name": "search_apps",
            "description": "Search the persistent per-machine app index (Start Menu, registry App Paths, AppsFolder, PATH) for installed applications. Use this to discover the exact name before launching, or when the user asks what apps are installed. The index is cached, so lookups are instant.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "App name or fragment, e.g. 'chrome', 'vs code', 'calculator'. Empty lists the top apps."},
                    "limit": {"type": "integer", "description": "Maximum results (1-50). Default 10."},
                    "refresh": {"type": "boolean", "description": "Force a full rescan before searching (rarely needed)."}
                }
            }
        }
    })
}

pub fn brief_search(args: &serde_json::Value) -> String {
    args["query"].as_str().unwrap_or("all apps").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: &str, source: &str) -> AppEntry {
        AppEntry {
            name: name.to_string(),
            target: format!("C:\\test\\{}.exe", name),
            kind: kind.to_string(),
            source: source.to_string(),
            aliases: aliases_for(name),
        }
    }

    fn index(apps: Vec<AppEntry>) -> AppIndex {
        AppIndex {
            version: INDEX_VERSION,
            built_at: now_epoch(),
            hostname: hostname(),
            apps,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn normalize_strips_case_and_punctuation() {
        assert_eq!(normalize("Visual Studio Code (x64)"), "visual studio code x64");
        assert_eq!(normalize("  &Notepad++  "), "notepad");
        assert_eq!(normalize("Microsoft Edge"), "microsoft edge");
    }

    #[test]
    fn aliases_cover_common_short_names() {
        let list = aliases_for("Visual Studio Code");
        assert!(list.iter().any(|a| a == "vs code"));
        assert!(list.iter().any(|a| a == "vscode"));
        let edge = aliases_for("Microsoft Edge");
        assert!(edge.iter().any(|a| a == "edge"));
    }

    #[test]
    fn exact_token_beats_prefix() {
        let idx = index(vec![
            entry("WordPad", "shortcut", "system-start-menu"),
            entry("Microsoft Word", "shortcut", "system-start-menu"),
        ]);
        let hits = search(&idx, "word", 5);
        assert_eq!(hits[0].entry.name, "Microsoft Word");
    }

    #[test]
    fn fuzzy_typo_still_resolves() {
        let idx = index(vec![entry(
            "Google Chrome",
            "shortcut",
            "user-start-menu",
        )]);
        let hits = search(&idx, "chorme", 3);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].entry.name, "Google Chrome");
        assert!(hits[0].score >= LAUNCH_THRESHOLD);
    }

    #[test]
    fn alias_phrase_resolves() {
        let idx = index(vec![entry(
            "Visual Studio Code",
            "shortcut",
            "user-start-menu",
        )]);
        let hits = search(&idx, "vs code", 3);
        assert_eq!(hits[0].entry.name, "Visual Studio Code");
    }

    #[test]
    fn short_query_does_not_match_everything() {
        let idx = index(vec![
            entry("Google Chrome", "shortcut", "user-start-menu"),
            entry("Calculator", "shortcut", "system-start-menu"),
        ]);
        let hits = search(&idx, "x", 5);
        assert!(hits.is_empty());
    }

    #[test]
    fn path_prefix_match_is_not_auto_launched() {
        let mut wordlist = entry("wordlist2dawg", "path", "path");
        wordlist.aliases.clear();
        let found = AppMatch {
            entry: wordlist,
            score: 821,
        };
        assert!(!can_auto_launch(&found, "word"));

        let mut notepad = entry("notepad", "path", "path");
        notepad.aliases.clear();
        let found = AppMatch {
            entry: notepad,
            score: 1010,
        };
        assert!(can_auto_launch(&found, "notepad"));
    }

    #[test]
    fn plain_words_use_index_not_shell_search() {
        assert!(!looks_like_shell_target("chrome"));
        assert!(!looks_like_shell_target("vs code"));
        assert!(looks_like_shell_target("C:\\Windows\\notepad.exe"));
        assert!(looks_like_shell_target("ms-settings:"));
        assert!(looks_like_shell_target("report.pdf"));
    }

    #[test]
    fn alias_duplicates_are_collapsed() {
        let idx = index(vec![
            entry("Google Chrome", "shortcut", "system-start-menu"),
            entry("chrome", "app_path", "apps-folder"),
        ]);
        let hits = search(&idx, "chrome", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entry.name, "Google Chrome");
    }
}
