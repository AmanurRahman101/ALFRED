//! Live system telemetry and resource sampling.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Instant;
use sysinfo::System;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemTelemetry {
    pub cpu_usage: f32,
    pub cpu_usage_pct: f32,
    pub memory_used_mb: u64,
    pub memory_total_mb: u64,
    pub os: String,
    pub hostname: String,
    pub uptime_sec: u64,
    pub uptime_seconds: u64,
    pub active_jobs: usize,
    pub active_jobs_count: usize,
    pub blocked_jobs_count: usize,
    pub alfred_version: String,
}

pub struct TelemetryCollector {
    sys: Mutex<System>,
    start_time: Instant,
}

impl TelemetryCollector {
    pub fn new() -> Self {
        let mut sys = System::new_all();
        sys.refresh_cpu_all();
        sys.refresh_memory();
        Self {
            sys: Mutex::new(sys),
            start_time: Instant::now(),
        }
    }

    pub fn sample(&self, active_jobs: usize, blocked_jobs: usize) -> SystemTelemetry {
        let (cpu, mem_used, mem_total, os_str, host) = if let Ok(mut sys) = self.sys.lock() {
            sys.refresh_cpu_all();
            sys.refresh_memory();

            let cpu = sys.global_cpu_usage();
            let mem_used = sys.used_memory() / (1024 * 1024);
            let mem_total = sys.total_memory() / (1024 * 1024);
            let name = System::name().unwrap_or_else(|| "Windows".into());
            let ver = System::os_version().unwrap_or_default();
            let os_str = format!("{} {}", name, ver).trim().to_string();
            let host = System::host_name().unwrap_or_else(|| "localhost".into());

            (cpu, mem_used, mem_total, os_str, host)
        } else {
            (0.0, 0, 0, "Windows 11".into(), "localhost".into())
        };

        let sys_uptime = System::uptime();
        let app_uptime = self.start_time.elapsed().as_secs();
        let effective_uptime = if sys_uptime > 0 { sys_uptime } else { app_uptime };

        SystemTelemetry {
            cpu_usage: cpu,
            cpu_usage_pct: cpu,
            memory_used_mb: mem_used,
            memory_total_mb: mem_total,
            os: os_str,
            hostname: host,
            uptime_sec: effective_uptime,
            uptime_seconds: effective_uptime,
            active_jobs,
            active_jobs_count: active_jobs,
            blocked_jobs_count: blocked_jobs,
            alfred_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

impl Default for TelemetryCollector {
    fn default() -> Self {
        Self::new()
    }
}
