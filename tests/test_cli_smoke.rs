mod common;

use common::{AlfredCli, McpClient};

#[test]
fn test_cli_version_flag() {
    let (code, stdout, _stderr) = AlfredCli::run(&["--version"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("ALFRED v2.0.0"), "unexpected version output: {}", stdout);
}

#[test]
fn test_mcp_initialize_and_ping() {
    let mut client = McpClient::spawn();
    let init_res = client.initialize();
    assert_eq!(init_res["result"]["serverInfo"]["name"], "alfred-mcp");
    assert_eq!(init_res["result"]["serverInfo"]["version"], "2.0.0");

    let ping_res = client.ping();
    assert!(ping_res["result"].is_object());
}
