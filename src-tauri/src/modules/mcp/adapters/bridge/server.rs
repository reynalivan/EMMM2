use super::mutations::execute_mutation;
use super::protocol::{
    constant_time_eq, discovery_file_path, BridgeDiscoveryFile, BridgeEnvelope,
    BridgeRequestPayload, BridgeResponse, BRIDGE_DISCOVERY_FILENAME,
};
use super::queries::execute_query;
use crate::modules::mcp::domain::{McpAuditLog, McpAuditStatus, ToolSafety};
use crate::modules::settings::api::config::ConfigService;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

const MAX_BRIDGE_REQUEST_BYTES: u64 = 4 * 1024 * 1024;
const BRIDGE_READ_TIMEOUT: Duration = Duration::from_secs(10);

struct RunningBridge {
    generation: u64,
    endpoint: String,
    app_data_dir: PathBuf,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
pub struct McpBridgeState {
    lifecycle_lock: Mutex<()>,
    next_generation: AtomicU64,
    pub(super) safe_mode_lock: tokio::sync::Mutex<()>,
    running: Mutex<Option<RunningBridge>>,
    pub audit_log: Arc<McpAuditLog>,
}

impl McpBridgeState {
    pub fn new() -> Self {
        Self {
            lifecycle_lock: Mutex::new(()),
            next_generation: AtomicU64::new(1),
            safe_mode_lock: tokio::sync::Mutex::new(()),
            running: Mutex::new(None),
            audit_log: Arc::new(McpAuditLog::new()),
        }
    }

    pub fn status(&self) -> (bool, Option<String>) {
        let guard = self
            .running
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        match guard.as_ref() {
            Some(active) => (true, Some(active.endpoint.clone())),
            None => (false, None),
        }
    }

    fn clear_if_generation(&self, generation: u64) -> Option<PathBuf> {
        let mut guard = self
            .running
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if guard.as_ref().is_some_and(|r| r.generation == generation) {
            guard.take().map(|r| r.app_data_dir)
        } else {
            None
        }
    }
}

/// Starts or stops the live MCP bridge to match `settings.mcp.enabled`.
pub fn start_or_sync_bridge(app: &AppHandle, enabled: bool) {
    if !enabled {
        stop_bridge(app);
        return;
    }

    let Some(state) = app.try_state::<McpBridgeState>() else {
        return;
    };
    let _lifecycle = state
        .lifecycle_lock
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    {
        let guard = state
            .running
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if guard.is_some() {
            return;
        }
    }

    let Ok(app_data_dir) = app.path().app_data_dir() else {
        log::warn!("MCP bridge skipped: app_data_dir unavailable");
        return;
    };
    state.audit_log.set_persist_dir(app_data_dir.clone());
    if let Err(error) = std::fs::create_dir_all(&app_data_dir) {
        log::warn!("MCP bridge skipped: could not create app_data_dir: {error}");
        return;
    }

    let generation = state.next_generation.fetch_add(1, Ordering::Relaxed);
    let token = generate_session_token();
    let pid = std::process::id();
    let endpoint = bridge_endpoint_for_pid(pid, generation);

    let discovery = BridgeDiscoveryFile {
        endpoint: endpoint.clone(),
        token: token.clone(),
        pid,
        started_at_utc: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = write_discovery_file(&app_data_dir, &discovery) {
        log::warn!("MCP bridge could not write discovery file: {error}");
        return;
    }

    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    {
        let mut guard = state
            .running
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *guard = Some(RunningBridge {
            generation,
            endpoint: endpoint.clone(),
            app_data_dir: app_data_dir.clone(),
            shutdown_tx: Some(shutdown_tx),
        });
    }

    let app_handle = app.clone();
    let audit_log = Arc::clone(&state.audit_log);
    let task_endpoint = endpoint.clone();
    tauri::async_runtime::spawn(async move {
        run_bridge_loop(
            app_handle.clone(),
            audit_log,
            task_endpoint,
            token,
            shutdown_rx,
        )
        .await;
        if let Some(state) = app_handle.try_state::<McpBridgeState>() {
            if let Some(dir) = state.clear_if_generation(generation) {
                let _ = std::fs::remove_file(discovery_file_path(&dir));
            }
        }
    });

    log::info!("MCP live bridge listening at {endpoint}");
}

pub fn stop_bridge(app: &AppHandle) {
    let Some(state) = app.try_state::<McpBridgeState>() else {
        return;
    };
    let _lifecycle = state
        .lifecycle_lock
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let previous = {
        let mut guard = state
            .running
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        guard.take()
    };
    if let Some(mut active) = previous {
        if let Some(tx) = active.shutdown_tx.take() {
            let _ = tx.send(());
        }
        let _ = std::fs::remove_file(discovery_file_path(&active.app_data_dir));
        log::info!("MCP live bridge stopped ({})", active.endpoint);
    }
}

fn generate_session_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn bridge_endpoint_for_pid(pid: u32, generation: u64) -> String {
    #[cfg(target_os = "windows")]
    {
        format!(r"\\.\pipe\emmm-mcp-bridge-{pid}-{generation}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = generation;
        let port = 45000 + (pid % 10000) as u16;
        format!("127.0.0.1:{port}")
    }
}

fn write_discovery_file(app_data_dir: &Path, file: &BridgeDiscoveryFile) -> std::io::Result<()> {
    let target = discovery_file_path(app_data_dir);
    let tmp_name = format!(
        "{BRIDGE_DISCOVERY_FILENAME}.{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let tmp = app_data_dir.join(tmp_name);
    let content = serde_json::to_string_pretty(file)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(&tmp, content)?;
    #[cfg(target_os = "windows")]
    if let Err(err) = super::win_security::restrict_file_to_current_user(&tmp) {
        log::warn!("Could not restrict MCP discovery temp file ACL: {err}");
    }
    if let Err(err) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
async fn run_bridge_loop(
    app: AppHandle,
    audit_log: Arc<McpAuditLog>,
    endpoint: String,
    expected_token: String,
    mut shutdown_rx: oneshot::Receiver<()>,
) {
    let mut server = match super::win_security::create_user_only_named_pipe(&endpoint, true) {
        Ok(pipe) => pipe,
        Err(error) => {
            log::error!("Failed to create MCP named pipe {endpoint}: {error}");
            return;
        }
    };

    loop {
        tokio::select! {
            _ = &mut shutdown_rx => {
                break;
            }
            connect_res = server.connect() => {
                if let Err(error) = connect_res {
                    log::warn!("MCP named pipe accept error: {error}");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    server = match super::win_security::create_user_only_named_pipe(&endpoint, false) {
                        Ok(next_pipe) => next_pipe,
                        Err(recreate_err) => {
                            log::error!("Failed to recreate MCP named pipe {endpoint}: {recreate_err}");
                            break;
                        }
                    };
                    continue;
                }
                let connected_pipe = server;
                server = match super::win_security::create_user_only_named_pipe(&endpoint, false) {
                    Ok(next_pipe) => next_pipe,
                    Err(error) => {
                        log::error!("Failed to recreate MCP named pipe {endpoint}: {error}");
                        break;
                    }
                };

                let app_clone = app.clone();
                let audit_clone = Arc::clone(&audit_log);
                let token_clone = expected_token.clone();
                tauri::async_runtime::spawn(async move {
                    handle_connection(connected_pipe, app_clone, audit_clone, token_clone).await;
                });
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
async fn run_bridge_loop(
    app: AppHandle,
    audit_log: Arc<McpAuditLog>,
    endpoint: String,
    expected_token: String,
    mut shutdown_rx: oneshot::Receiver<()>,
) {
    use tokio::net::TcpListener;

    let listener = match TcpListener::bind(&endpoint).await {
        Ok(l) => l,
        Err(error) => {
            log::error!("Failed to bind MCP bridge at {endpoint}: {error}");
            return;
        }
    };

    loop {
        tokio::select! {
            _ = &mut shutdown_rx => {
                break;
            }
            accepted = listener.accept() => {
                let Ok((stream, _addr)) = accepted else {
                    continue;
                };
                let app_clone = app.clone();
                let audit_clone = Arc::clone(&audit_log);
                let token_clone = expected_token.clone();
                tauri::async_runtime::spawn(async move {
                    handle_connection(stream, app_clone, audit_clone, token_clone).await;
                });
            }
        }
    }
}

async fn handle_connection<S>(
    stream: S,
    app: AppHandle,
    audit_log: Arc<McpAuditLog>,
    expected_token: String,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (reader_half, mut writer_half) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader_half.take(MAX_BRIDGE_REQUEST_BYTES + 1));
    let mut line = String::new();

    let read_result = tokio::time::timeout(BRIDGE_READ_TIMEOUT, reader.read_line(&mut line)).await;
    let bytes_read = match read_result {
        Ok(Ok(n)) => n,
        _ => return,
    };
    if bytes_read == 0 || line.trim().is_empty() {
        return;
    }

    let response = if bytes_read as u64 > MAX_BRIDGE_REQUEST_BYTES {
        BridgeResponse::failure("MCP bridge request exceeded maximum allowed size")
    } else {
        match serde_json::from_str::<BridgeEnvelope>(line.trim()) {
            Ok(envelope) => {
                if !constant_time_eq(&envelope.token, &expected_token) {
                    BridgeResponse::failure("Unauthorized MCP bridge token")
                } else {
                    process_bridge_request(&app, &audit_log, envelope.payload).await
                }
            }
            Err(error) => BridgeResponse::failure(format!("Malformed bridge request: {error}")),
        }
    };

    if let Ok(mut encoded) = serde_json::to_string(&response) {
        encoded.push('\n');
        let _ = writer_half.write_all(encoded.as_bytes()).await;
        let _ = writer_half.flush().await;
    }
}

async fn process_bridge_request(
    app: &AppHandle,
    audit_log: &McpAuditLog,
    payload: BridgeRequestPayload,
) -> BridgeResponse {
    match payload {
        BridgeRequestPayload::Ping => BridgeResponse::success(json!({ "pong": true })),
        BridgeRequestPayload::Query(req) => {
            let started = Instant::now();
            let config = app.state::<ConfigService>();
            let mcp_enabled = config.with_settings(|s| s.mcp.enabled);
            if !mcp_enabled {
                let msg = "EMMM AI Assistant Bridge is disabled in Settings -> Extensions.";
                audit_log.record(
                    &req.tool_name,
                    ToolSafety::ReadOnly,
                    Some(req.game_id.clone()),
                    McpAuditStatus::Denied,
                    msg,
                    started.elapsed().as_millis() as u64,
                );
                return BridgeResponse::failure(msg);
            }
            // Successful/errored read-only queries are recorded once by `McpDispatcher::call_tool`
            // to prevent duplicate entries in `mcp-audit.jsonl`.
            match execute_query(app, &req).await {
                Ok(data) => BridgeResponse::success(data),
                Err(error) => BridgeResponse::failure(error.to_string()),
            }
        }
        BridgeRequestPayload::Mutation(req) => {
            let started = Instant::now();
            let config = app.state::<ConfigService>();
            let (mcp_enabled, allow_mutations, allow_ini_mutations) = config.with_settings(|s| {
                (
                    s.mcp.enabled,
                    s.mcp.allow_mutations,
                    s.mcp.allow_ini_mutations,
                )
            });
            let is_ini_scope = matches!(
                req.tool_name.as_str(),
                "prune_noop_switches"
                    | "write_mod_ini"
                    | "apply_safe_ini_repair"
                    | "apply_multi_ini_merge"
                    | "rekey_cycle_var"
                    | "apply_keybind_scope"
                    | "restore_safe_ini_repair"
            );
            let permitted = mcp_enabled
                && if is_ini_scope {
                    allow_ini_mutations
                } else {
                    allow_mutations
                };
            if !permitted {
                let msg = if is_ini_scope {
                    "INI cleanup mutations are disabled in EMMM2 Settings -> Extensions."
                } else {
                    "Workspace mutations are disabled in EMMM2 Settings -> Extensions."
                };
                audit_log.record(
                    &req.tool_name,
                    ToolSafety::Mutating,
                    Some(req.game_id.clone()),
                    McpAuditStatus::Denied,
                    msg,
                    started.elapsed().as_millis() as u64,
                );
                return BridgeResponse::failure(msg);
            }

            let target = req
                .arguments
                .get("folder_path")
                .or_else(|| req.arguments.get("collection_id"))
                .or_else(|| req.arguments.get("theme_id"))
                .or_else(|| req.arguments.get("label"))
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .or_else(|| Some(req.game_id.clone()));

            let outcome = execute_mutation(app, &req).await;
            let elapsed = started.elapsed().as_millis() as u64;
            match outcome {
                Ok(data) => {
                    audit_log.record(
                        &req.tool_name,
                        ToolSafety::Mutating,
                        target.clone(),
                        McpAuditStatus::Ok,
                        "Executed via MutationCoordinator",
                        elapsed,
                    );
                    if !req.game_id.is_empty() {
                        if let Some(pool) = app.try_state::<sqlx::SqlitePool>() {
                            let _ = crate::modules::history::api::record_best_effort(
                                pool.inner(),
                                crate::modules::history::api::NewHistoryRecord::info_only(
                                    req.game_id.clone(),
                                    crate::modules::history::api::HistoryCategory::Tooling,
                                    format!("mcp:{}", req.tool_name),
                                    format!(
                                        "MCP executed '{}'{}",
                                        req.tool_name,
                                        target
                                            .as_deref()
                                            .map(|t| format!(" on {t}"))
                                            .unwrap_or_default()
                                    ),
                                )
                                .with_params(
                                    json!({ "source": "mcp", "tool": req.tool_name }).to_string(),
                                ),
                            )
                            .await;
                        }
                    }
                    BridgeResponse::success(data)
                }
                Err(error) => {
                    audit_log.record(
                        &req.tool_name,
                        ToolSafety::Mutating,
                        target,
                        McpAuditStatus::Error,
                        error.to_string(),
                        elapsed,
                    );
                    BridgeResponse::failure(error.to_string())
                }
            }
        }
    }
}
