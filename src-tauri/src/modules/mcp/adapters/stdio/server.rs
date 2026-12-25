use crate::modules::mcp::adapters::bridge::client as bridge_client;
use crate::modules::mcp::application::dispatcher::McpDispatcher;
use crate::modules::mcp::application::registry;
use crate::modules::mcp::domain::{
    negotiate_protocol_version, McpAuditLog, McpSelfCheckResult, MCP_PROTOCOL_VERSION,
};
use crate::shared::errors::AppError;
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Clone)]
pub struct StdioServerOptions {
    pub app_data_dir: PathBuf,
    pub allow_mutations: bool,
}

/// Opens EMMM2's SQLite database in read-only mode so `emmm-mcp` never creates
/// or mutates schema/tables while `emmm.exe` may be running.
pub async fn open_readonly_pool(app_data_dir: &Path) -> Result<SqlitePool, AppError> {
    let db_path = app_data_dir.join("app.db");
    if !db_path.exists() {
        return Err(AppError::NotFound(format!(
            "EMMM2 database not found at {}. Launch EMMM2 at least once before connecting MCP.",
            db_path.display()
        )));
    }
    let opts = SqliteConnectOptions::new()
        .filename(&db_path)
        .read_only(true)
        .busy_timeout(std::time::Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await?;
    Ok(pool)
}

pub async fn run_self_check(options: &StdioServerOptions) -> Result<McpSelfCheckResult, AppError> {
    let pool = open_readonly_pool(&options.app_data_dir).await?;
    let dispatcher = McpDispatcher::new(
        pool,
        options.app_data_dir.clone(),
        options.allow_mutations,
        Arc::new(McpAuditLog::with_persist_dir(options.app_data_dir.clone())),
    );
    let settings = dispatcher.load_settings().await?;
    let (ws_mut, ini_mut) = dispatcher.effective_mutation_scopes().await;
    let tools = registry::visible_tools(ws_mut, ini_mut);
    let bridge_connected = bridge_client::ping(&options.app_data_dir).await.is_ok();

    Ok(McpSelfCheckResult {
        ok: true,
        protocol_version: MCP_PROTOCOL_VERSION.to_string(),
        tool_count: tools.len() as u32,
        mutation_tools_enabled: ws_mut || ini_mut,
        games_detected: settings.games.len() as u32,
        bridge_connected,
        message: if settings.mcp.enabled {
            format!(
                "MCP ready ({} tools, {} games, bridge: {})",
                tools.len(),
                settings.games.len(),
                if bridge_connected {
                    "connected"
                } else {
                    "offline"
                }
            )
        } else {
            "MCP server binary works, but AI Assistant Bridge is turned off in Settings -> Extensions.".to_string()
        },
    })
}

/// Runs the MCP JSON-RPC 2.0 server over stdin/stdout (newline-delimited JSON).
/// Requests are dispatched concurrently so long-running tools do not block `ping`
/// or `tools/list`. All diagnostics go exclusively to stderr.
pub async fn run_stdio_server(options: StdioServerOptions) -> Result<(), AppError> {
    let pool = open_readonly_pool(&options.app_data_dir).await?;
    let dispatcher = Arc::new(McpDispatcher::new(
        pool,
        options.app_data_dir.clone(),
        options.allow_mutations,
        Arc::new(McpAuditLog::with_persist_dir(options.app_data_dir.clone())),
    ));

    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    let writer = tokio::spawn(async move {
        while let Some(mut serialized) = rx.recv().await {
            serialized.push('\n');
            if stdout.write_all(serialized.as_bytes()).await.is_err() {
                break;
            }
            if stdout.flush().await.is_err() {
                break;
            }
        }
    });

    let mut tasks = tokio::task::JoinSet::new();
    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim().to_string();
        if trimmed.is_empty() {
            continue;
        }
        let disp = Arc::clone(&dispatcher);
        let sender = tx.clone();
        tasks.spawn(async move {
            if let Some(payload) = handle_jsonrpc_line(&disp, &trimmed).await {
                if let Ok(serialized) = serde_json::to_string(&payload) {
                    let _ = sender.send(serialized);
                }
            }
        });
    }

    drop(tx);
    while tasks.join_next().await.is_some() {}
    let _ = writer.await;

    Ok(())
}

pub async fn handle_jsonrpc_line(dispatcher: &McpDispatcher, raw: &str) -> Option<Value> {
    let request: Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(error) => {
            return Some(jsonrpc_error(
                Value::Null,
                -32700,
                &format!("Parse error: {error}"),
            ));
        }
    };

    let id = request.get("id").cloned();
    let method = match request.get("method").and_then(Value::as_str) {
        Some(m) => m,
        None => {
            return id
                .map(|req_id| jsonrpc_error(req_id, -32600, "Invalid Request: missing method"));
        }
    };
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));

    // Notifications (no id) do not receive a JSON-RPC response.
    let req_id = id?;

    let result = match method {
        "initialize" => {
            let negotiated =
                negotiate_protocol_version(params.get("protocolVersion").and_then(Value::as_str));
            Ok(json!({
                "protocolVersion": negotiated,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": false, "listChanged": false },
                    "prompts": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "emmm-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => {
            let (ws_mut, ini_mut) = dispatcher.effective_mutation_scopes().await;
            let tools: Vec<Value> = registry::visible_tools(ws_mut, ini_mut)
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "inputSchema": t.input_schema,
                        "annotations": t.annotations.to_json()
                    })
                })
                .collect();
            Ok(json!({ "tools": tools }))
        }
        "tools/call" => {
            let tool_name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            match dispatcher.call_tool(tool_name, arguments).await {
                Ok(data) => Ok(json!({
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string_pretty(&data).unwrap_or_else(|_| data.to_string())
                    }],
                    "structuredContent": data,
                    "isError": false
                })),
                Err(error) => Ok(json!({
                    "content": [{
                        "type": "text",
                        "text": error.to_string()
                    }],
                    "isError": true
                })),
            }
        }
        "resources/list" => {
            let resources: Vec<Value> = registry::static_resources()
                .into_iter()
                .map(|r| {
                    json!({
                        "uri": r.uri,
                        "name": r.name,
                        "description": r.description,
                        "mimeType": r.mime_type
                    })
                })
                .collect();
            Ok(json!({ "resources": resources }))
        }
        "resources/templates/list" => {
            let templates: Vec<Value> = registry::resource_templates()
                .into_iter()
                .map(|r| {
                    json!({
                        "uriTemplate": r.uri,
                        "name": r.name,
                        "description": r.description,
                        "mimeType": r.mime_type
                    })
                })
                .collect();
            Ok(json!({ "resourceTemplates": templates }))
        }
        "resources/read" => {
            let uri = params
                .get("uri")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match dispatcher.read_resource(uri).await {
                Ok(data) => Ok(json!({
                    "contents": [{
                        "uri": uri,
                        "mimeType": "application/json",
                        "text": serde_json::to_string_pretty(&data).unwrap_or_else(|_| data.to_string())
                    }]
                })),
                Err(error) => Err((-32602, error.to_string())),
            }
        }
        "prompts/list" => {
            let prompts: Vec<Value> = registry::prompts()
                .into_iter()
                .map(|p| {
                    let args: Vec<Value> = p
                        .arguments
                        .into_iter()
                        .map(|a| {
                            json!({
                                "name": a.name,
                                "description": a.description,
                                "required": a.required
                            })
                        })
                        .collect();
                    json!({
                        "name": p.name,
                        "description": p.description,
                        "arguments": args
                    })
                })
                .collect();
            Ok(json!({ "prompts": prompts }))
        }
        "prompts/get" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            dispatcher
                .get_prompt(name, &arguments)
                .map_err(|e| (-32602, e.to_string()))
        }
        _ => Err((-32601, format!("Method not found: {method}"))),
    };

    Some(match result {
        Ok(value) => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": value
        }),
        Err((code, message)) => jsonrpc_error(req_id, code, &message),
    })
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}
