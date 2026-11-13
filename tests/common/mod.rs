#![allow(dead_code, unused_imports)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};


static COUNTER: AtomicU64 = AtomicU64::new(1);

/// Isolated temporary sandbox directory that cleans up on drop.
pub struct TestSandbox {
    pub root: PathBuf,
}

impl TestSandbox {
    pub fn new(prefix: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let dir = std::env::temp_dir().join(format!("alfred_{}_{}_{}", prefix, timestamp, n));
        fs::create_dir_all(&dir).expect("failed to create sandbox dir");
        Self { root: dir }
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    pub fn create_dir(&self, rel_path: &str) -> PathBuf {
        let p = self.root.join(rel_path);
        fs::create_dir_all(&p).expect("failed to create dir in sandbox");
        p
    }

    pub fn write_file(&self, rel_path: &str, content: &str) -> PathBuf {
        let p = self.root.join(rel_path);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("failed to create parent dir");
        }
        fs::write(&p, content).expect("failed to write file in sandbox");
        p
    }

    pub fn read_file(&self, rel_path: &str) -> String {
        let p = self.root.join(rel_path);
        fs::read_to_string(&p).expect("failed to read file in sandbox")
    }
}

impl Drop for TestSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Helper to execute the compiled `alfred` binary.
pub struct AlfredCli;

impl AlfredCli {
    pub fn bin_path() -> PathBuf {
        PathBuf::from(env!("CARGO_BIN_EXE_alfred"))
    }

    pub fn run(args: &[&str]) -> (i32, String, String) {
        let output = Command::new(Self::bin_path())
            .args(args)
            .output()
            .expect("failed to execute alfred binary");

        let code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        (code, stdout, stderr)
    }

    pub fn run_in_dir(args: &[&str], dir: &Path) -> (i32, String, String) {
        let output = Command::new(Self::bin_path())
            .args(args)
            .current_dir(dir)
            .output()
            .expect("failed to execute alfred binary in dir");

        let code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        (code, stdout, stderr)
    }
}

/// JSON-RPC client connected to `alfred mcp` via stdio pipes.
pub struct McpClient {
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<ChildStdout>,
    req_id: i64,
}

impl McpClient {
    pub fn spawn() -> Self {
        let mut child = Command::new(AlfredCli::bin_path())
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("failed to spawn alfred mcp");

        let stdin = child.stdin.take().expect("failed to open child stdin");
        let stdout = child.stdout.take().expect("failed to open child stdout");
        let reader = BufReader::new(stdout);

        Self {
            child,
            stdin,
            reader,
            req_id: 1,
        }
    }

    pub fn send_request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let id = self.req_id;
        self.req_id += 1;

        let req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });

        let mut raw = serde_json::to_string(&req).expect("serialize req");
        raw.push('\n');
        self.stdin.write_all(raw.as_bytes()).expect("write to mcp stdin");
        self.stdin.flush().expect("flush mcp stdin");

        let mut line = String::new();
        self.reader.read_line(&mut line).expect("read from mcp stdout");
        serde_json::from_str(line.trim()).expect("deserialize mcp response")
    }

    pub fn initialize(&mut self) -> serde_json::Value {
        self.send_request("initialize", serde_json::json!({}))
    }

    pub fn ping(&mut self) -> serde_json::Value {
        self.send_request("ping", serde_json::json!({}))
    }

    pub fn list_tools(&mut self) -> Vec<serde_json::Value> {
        let res = self.send_request("tools/list", serde_json::json!({}));
        res["result"]["tools"].as_array().cloned().unwrap_or_default()
    }

    pub fn call_tool(&mut self, name: &str, arguments: serde_json::Value) -> (serde_json::Value, bool) {
        let res = self.send_request(
            "tools/call",
            serde_json::json!({
                "name": name,
                "arguments": arguments,
            }),
        );

        let content = &res["result"]["content"];
        let is_error = res["result"]["isError"].as_bool().unwrap_or(false);
        let text = content[0]["text"].as_str().unwrap_or("");
        let parsed: serde_json::Value = serde_json::from_str(text).unwrap_or_else(|_| serde_json::json!({ "raw": text }));
        (parsed, is_error)
    }

    pub fn call_tool_raw(&mut self, name: &str, arguments: serde_json::Value) -> (String, bool) {
        let res = self.send_request(
            "tools/call",
            serde_json::json!({
                "name": name,
                "arguments": arguments,
            }),
        );
        let content = &res["result"]["content"];
        let is_error = res["result"]["isError"].as_bool().unwrap_or(false);
        let text = content[0]["text"].as_str().unwrap_or("").to_string();
        (text, is_error)
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
