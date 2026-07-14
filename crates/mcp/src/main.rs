//! dao-distill-mcp stdio 入口 — 薄包装层。
//!
//! 核心逻辑在 `lib.rs`（`tool_definitions`, `execute_tool`, `McpContext`），
//! 本文件仅负责 JSON-RPC 2.0 over stdio 的传输层。
//! Tauri 内嵌时使用 HTTP 传输（见 src-tauri），不走本入口。

use std::io::{self, BufRead, Write};

use dao_distill_mcp::{execute_tool, McpContext, tool_definitions};

/// JSON-RPC 2.0 请求。
#[derive(serde::Deserialize)]
struct JsonRpcRequest {
    #[serde(default)]
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<serde_json::Value>,
    #[serde(default)]
    method: String,
    #[serde(default)]
    params: Option<serde_json::Value>,
}

fn main() {
    let ctx = McpContext::load();

    eprintln!("[dao-distill-mcp] 已就绪，等待 MCP 请求（JSON-RPC 2.0 over stdio）...");

    let stdin = io::stdin();
    let reader = stdin.lock();

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[dao-distill-mcp] 读取 stdin 错误：{e}");
                break;
            }
        };

        if line.trim().is_empty() {
            continue;
        }

        let request: JsonRpcRequest = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[dao-distill-mcp] 解析 JSON 失败：{e}");
                let err = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                let out = serde_json::to_string(&err).unwrap_or_default();
                let mut stdout = io::stdout().lock();
                let _ = writeln!(stdout, "{out}");
                let _ = stdout.flush();
                continue;
            }
        };

        let id = request.id.clone().unwrap_or(serde_json::Value::Null);
        let method = &request.method;

        // 通知（无 id）
        if request.id.is_none() {
            if method == "notifications/initialized" {
                eprintln!("[dao-distill-mcp] 客户端初始化完成");
            }
            continue;
        }

        // 请求处理
        let response: serde_json::Value = match method.as_str() {
            "initialize" => {
                let protocol_version = request
                    .params
                    .as_ref()
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("0.1.0");
                serde_json::json!({
                    "jsonrpc": "2.0", "id": id,
                    "result": {
                        "protocolVersion": protocol_version,
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "dao-distill-mcp", "version": "0.1.0" }
                    }
                })
            }
            "tools/list" => {
                let tools = tool_definitions();
                serde_json::json!({
                    "jsonrpc": "2.0", "id": id,
                    "result": { "tools": tools }
                })
            }
            "tools/call" => {
                let params = request.params.unwrap_or(serde_json::Value::Null);
                let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let arguments = params.get("arguments").cloned().unwrap_or(serde_json::Value::Null);

                match execute_tool(&ctx, tool_name, &arguments) {
                    Ok(text) => serde_json::json!({
                        "jsonrpc": "2.0", "id": id,
                        "result": { "content": [{"type": "text", "text": text}] }
                    }),
                    Err(err_msg) => serde_json::json!({
                        "jsonrpc": "2.0", "id": id,
                        "error": { "code": -32000, "message": err_msg }
                    }),
                }
            }
            _ => serde_json::json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };

        let out = serde_json::to_string(&response).unwrap_or_default();
        let mut stdout = io::stdout().lock();
        let _ = writeln!(stdout, "{out}");
        let _ = stdout.flush();
    }
}