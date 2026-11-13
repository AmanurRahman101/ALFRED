//! Windows 11 Desktop Window Integration for ALFRED Command Center.
//! Launches Microsoft Edge in standalone app-mode (`--app=<url>`) for a native-like
//! desktop experience, with automatic fallback to the system default browser.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Attempts to locate Microsoft Edge executable on Windows.
fn find_msedge_binary() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        // 1. Check standard 64-bit / 32-bit Program Files paths
        let candidates = [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        ];

        for path in &candidates {
            let p = Path::new(path);
            if p.exists() {
                return Some(p.to_path_buf());
            }
        }

        // 2. Check environment variable paths
        if let Ok(prog_files) = std::env::var("ProgramFiles(x86)") {
            let p = PathBuf::from(prog_files)
                .join("Microsoft")
                .join("Edge")
                .join("Application")
                .join("msedge.exe");
            if p.exists() {
                return Some(p);
            }
        }

        if let Ok(prog_files) = std::env::var("ProgramFiles") {
            let p = PathBuf::from(prog_files)
                .join("Microsoft")
                .join("Edge")
                .join("Application")
                .join("msedge.exe");
            if p.exists() {
                return Some(p);
            }
        }

        // 3. Check system PATH via `which`
        if let Ok(p) = which::which("msedge") {
            return Some(p);
        }
    }

    None
}

/// Launches the ALFRED Command Center in a dedicated desktop window.
/// On Windows 11, launches Microsoft Edge in standalone app-window mode.
/// If Edge is not found or fails, falls back seamlessly to the system browser.
pub fn launch_desktop_window(url: &str) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        if let Some(edge_path) = find_msedge_binary() {
            let profile_dir = dirs::home_dir()
                .map(|h| h.join(".alfred").join("edge_profile"))
                .unwrap_or_else(|| std::env::temp_dir().join("alfred_edge_profile"));
            let _ = std::fs::create_dir_all(&profile_dir);

            let spawn_res = Command::new(edge_path)
                .arg(format!("--app={}", url))
                .arg("--window-size=1280,820")
                .arg(format!("--user-data-dir={}", profile_dir.display()))
                .arg("--no-first-run")
                .arg("--no-default-browser-check")
                .spawn();

            if spawn_res.is_ok() {
                return Ok(());
            }
        }
    }

    // Browser fallback
    open_browser_fallback(url)
}

/// Fallback launcher opening the system default web browser.
pub fn open_browser_fallback(url: &str) -> anyhow::Result<()> {
    open::that(url)?;
    Ok(())
}
