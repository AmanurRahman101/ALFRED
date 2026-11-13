//! MCP (Model Context Protocol) stdio server — `alfred mcp`.
//!
//! Exposes every ALFRED tool over JSON-RPC 2.0 on stdin/stdout so subscription
//! CLI brains (`claude`, `codex`, `opencode`, `agy`) can invoke ALFRED's tools
//! (presentations, spreadsheets, reports, memory, Herder delegation, GUI, etc.)
//! natively without an HTTP API key.

use anyhow::Result;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};

use crate::config::Config;
use crate::core::{Event, Sink};
use crate::memory::Memory;
use crate::tools::{self, Ctx, Jobs};

/// Silent sink for stdio MCP mode so stdout stays strictly JSON-RPC.
struct McpSink;

impl Sink for McpSink {
    fn emit(&self, _event: Event) {}
    fn approve(&self, _prompt: &str) -> bool {
        // When invoked as an MCP tool inside a CLI brain, the CLI brain itself
        // mediates tool approval according to its session settings.
        true
    }
}

pub fn run_stdio() -> Result<()> {
    let mut cfg = Config::load().unwrap_or_else(|_| Config::default_with_provider());
    cfg.confirm_dangerous = false;
    let memory = Arc::new(Mutex::new(Memory::load()));
    let ctx = Ctx {
        cfg,
        memory,
        jobs: Jobs::new(),
        sink: Arc::new(McpSink),
    };
    let registry = tools::all_tools();

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if let SomeResponse(resp) = handle_rpc(&ctx, &registry, &req) {
            let encoded = serde_json::to_string(&resp)?;
            writeln!(stdout, "{}", encoded)?;
            stdout.flush()?;
        }
    }
    Ok(())
}

pub(crate) enum RpcOutcome {
    SomeResponse(Value),
    Notification,
}
use RpcOutcome::*;

pub fn handle_rpc(ctx: &Ctx, registry: &[tools::Tool], req: &Value) -> RpcOutcome {
    let id = req.get("id").cloned();
    let method = req["method"].as_str().unwrap_or("");

    // Notifications have no id and expect no response.
    if id.is_none() || method.starts_with("notifications/") {
        return Notification;
    }
    let id = id.unwrap_or(Value::Null);

    match method {
        "initialize" => SomeResponse(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "alfred-mcp",
                    "version": "2.0.0"
                }
            }
        })),
        "ping" => SomeResponse(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        })),
        "tools/list" => {
            let mcp_tools: Vec<Value> = registry
                .iter()
                .map(|t| {
                    let func = &t.schema["function"];
                    json!({
                        "name": t.name,
                        "description": func["description"].as_str().unwrap_or(""),
                        "inputSchema": func.get("parameters").cloned().unwrap_or_else(|| json!({"type": "object", "properties": {}}))
                    })
                })
                .collect();
            SomeResponse(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": mcp_tools
                }
            }))
        }
        "tools/call" => {
            let params = &req["params"];
            let name = params["name"].as_str().unwrap_or("");
            let args_val = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let args_str = serde_json::to_string(&args_val).unwrap_or_else(|_| "{}".into());
            let output = tools::execute(ctx, registry, name, &args_str);
            let is_err = output.starts_with("{\"error\"");
            SomeResponse(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [
                        {
                            "type": "text",
                            "text": output
                        }
                    ],
                    "isError": is_err
                }
            }))
        }
        _ => SomeResponse(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {}", method)
            }
        })),
    }
}

/// Write `~/.alfred/mcp-config.json` so `claude --mcp-config` or other CLI
/// harnesses can automatically attach to `alfred mcp`.
#[allow(dead_code)]
pub fn ensure_mcp_config_file() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let path = crate::config::alfred_home().join("mcp-config.json");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = json!({
        "mcpServers": {
            "alfred": {
                "command": exe.display().to_string(),
                "args": ["mcp"]
            }
        }
    });
    let _ = std::fs::write(&path, serde_json::to_string_pretty(&body).ok()?);
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx() -> (Ctx, Vec<tools::Tool>) {
        let cfg = Config::default();
        let ctx = Ctx {
            cfg,
            memory: Arc::new(Mutex::new(Memory { facts: vec![] })),
            jobs: Jobs::new(),
            sink: Arc::new(McpSink),
        };
        let reg = tools::all_tools();
        (ctx, reg)
    }

    #[test]
    fn mcp_initialize_and_list_tools_returns_all_42_tools() {
        let (ctx, reg) = test_ctx();

        // 1. initialize
        let init_req = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}});
        if let SomeResponse(r) = handle_rpc(&ctx, &reg, &init_req) {
            assert_eq!(r["result"]["serverInfo"]["name"], "alfred-mcp");
            assert_eq!(r["result"]["serverInfo"]["version"], "2.0.0");
        } else {
            panic!("expected response");
        }

        // 2. tools/list must return exactly 42 native tools
        let list_req = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
        if let SomeResponse(r) = handle_rpc(&ctx, &reg, &list_req) {
            let tools_arr = r["result"]["tools"].as_array().expect("tools array");
            assert_eq!(tools_arr.len(), 42, "MCP tools/list must return exactly 42 tools");
        } else {
            panic!("expected response");
        }
    }

    #[test]
    fn mcp_ping_and_unknown_method_handling() {
        let (ctx, reg) = test_ctx();

        // ping
        let ping_req = json!({"jsonrpc": "2.0", "id": 10, "method": "ping"});
        if let SomeResponse(r) = handle_rpc(&ctx, &reg, &ping_req) {
            assert_eq!(r["id"], 10);
            assert!(r["result"].is_object());
        } else {
            panic!("expected response");
        }

        // unknown method
        let unk_req = json!({"jsonrpc": "2.0", "id": 11, "method": "unknown/method"});
        if let SomeResponse(r) = handle_rpc(&ctx, &reg, &unk_req) {
            assert_eq!(r["error"]["code"], -32601);
            assert!(r["error"]["message"].as_str().unwrap().contains("Method not found"));
        } else {
            panic!("expected response");
        }

        // notification (no id)
        let notif_req = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        let outcome = handle_rpc(&ctx, &reg, &notif_req);
        assert!(matches!(outcome, Notification));
    }

    #[test]
    fn mcp_tools_call_execution() {
        let (ctx, reg) = test_ctx();

        // Valid tool call (system_info)
        let call_req = json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": {
                "name": "system_info",
                "arguments": {}
            }
        });
        if let SomeResponse(r) = handle_rpc(&ctx, &reg, &call_req) {
            assert_eq!(r["id"], 20);
            assert_eq!(r["result"]["isError"], false);
            let text = r["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains("os"));
        } else {
            panic!("expected response");
        }

        // Unknown tool call
        let unk_call = json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {
                "name": "non_existent_tool_xyz",
                "arguments": {}
            }
        });
        if let SomeResponse(r) = handle_rpc(&ctx, &reg, &unk_call) {
            assert_eq!(r["result"]["isError"], true);
            let text = r["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains("Unknown tool"));
        } else {
            panic!("expected response");
        }
    }

    #[test]
    fn test_ensure_mcp_config_file() {
        let res = ensure_mcp_config_file();
        assert!(res.is_some());
        let path = res.unwrap();
        assert!(path.exists());
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("mcpServers"));
        assert!(content.contains("alfred"));
    }
}

