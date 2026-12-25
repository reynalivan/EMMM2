use super::protocol::{
    read_live_discovery_file, BridgeEnvelope, BridgeMutationRequest, BridgeRequestPayload,
    BridgeResponse,
};
use crate::shared::errors::AppError;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

const DEFAULT_PING_TIMEOUT_SEC: u32 = 5;
const MAX_BRIDGE_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;

pub async fn ping(app_data_dir: &Path) -> Result<(), AppError> {
    let response = send_envelope(
        app_data_dir,
        BridgeRequestPayload::Ping,
        DEFAULT_PING_TIMEOUT_SEC,
    )
    .await?;
    if response.ok {
        Ok(())
    } else {
        Err(AppError::Io(
            response
                .error
                .unwrap_or_else(|| "MCP bridge ping failed".to_string()),
        ))
    }
}

pub async fn send_query(
    app_data_dir: &Path,
    request: BridgeMutationRequest,
    timeout_sec: u32,
) -> Result<Value, AppError> {
    let response = send_envelope(
        app_data_dir,
        BridgeRequestPayload::Query(request),
        timeout_sec.clamp(5, 600),
    )
    .await?;
    if response.ok {
        Ok(response.data.unwrap_or(Value::Null))
    } else {
        Err(AppError::Validation(response.error.unwrap_or_else(|| {
            "Query failed in EMMM2 bridge".to_string()
        })))
    }
}

pub async fn send_mutation(
    app_data_dir: &Path,
    request: BridgeMutationRequest,
    timeout_sec: u32,
) -> Result<Value, AppError> {
    let response = send_envelope(
        app_data_dir,
        BridgeRequestPayload::Mutation(request),
        timeout_sec.clamp(5, 600),
    )
    .await?;
    if response.ok {
        Ok(response.data.unwrap_or(Value::Null))
    } else {
        Err(AppError::Validation(response.error.unwrap_or_else(|| {
            "Mutation failed in EMMM2 bridge".to_string()
        })))
    }
}

async fn send_envelope(
    app_data_dir: &Path,
    payload: BridgeRequestPayload,
    timeout_sec: u32,
) -> Result<BridgeResponse, AppError> {
    let discovery = read_live_discovery_file(app_data_dir).ok_or_else(|| {
        AppError::Io(
            "EMMM2 desktop app is not running or AI Assistant Bridge is disabled. Launch EMMM2 and enable the bridge in Settings -> Extensions to run mutations.".to_string(),
        )
    })?;

    let envelope = BridgeEnvelope {
        token: discovery.token,
        payload,
    };
    let mut serialized = serde_json::to_string(&envelope)?;
    serialized.push('\n');

    tokio::time::timeout(
        Duration::from_secs(u64::from(timeout_sec)),
        send_raw(&discovery.endpoint, &serialized),
    )
    .await
    .map_err(|_| {
        AppError::Io(format!(
            "Timed out after {timeout_sec}s waiting for EMMM2 MCP bridge response"
        ))
    })?
}

async fn roundtrip_stream<S>(mut stream: S, line: &str) -> Result<BridgeResponse, AppError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    stream.write_all(line.as_bytes()).await?;
    stream.flush().await?;

    let mut reader = BufReader::new(stream.take(MAX_BRIDGE_RESPONSE_BYTES + 1));
    let mut response_line = String::new();
    let bytes_read = reader.read_line(&mut response_line).await?;
    if bytes_read as u64 > MAX_BRIDGE_RESPONSE_BYTES {
        return Err(AppError::Io(
            "EMMM2 MCP bridge response exceeded maximum allowed size".to_string(),
        ));
    }
    if response_line.trim().is_empty() {
        return Err(AppError::Io(
            "EMMM2 MCP bridge closed the connection without a response".to_string(),
        ));
    }
    let parsed: BridgeResponse = serde_json::from_str(response_line.trim())?;
    Ok(parsed)
}

#[cfg(target_os = "windows")]
pub(crate) async fn send_raw(endpoint: &str, line: &str) -> Result<BridgeResponse, AppError> {
    use tokio::net::windows::named_pipe::ClientOptions;

    let client = ClientOptions::new().open(endpoint).map_err(|error| {
        AppError::Io(format!(
            "Could not connect to EMMM2 MCP bridge ({endpoint}): {error}. Ensure EMMM2 is running."
        ))
    })?;
    roundtrip_stream(client, line).await
}

#[cfg(not(target_os = "windows"))]
pub(crate) async fn send_raw(endpoint: &str, line: &str) -> Result<BridgeResponse, AppError> {
    use tokio::net::TcpStream;

    let stream = TcpStream::connect(endpoint).await.map_err(|error| {
        AppError::Io(format!(
            "Could not connect to EMMM2 MCP bridge ({endpoint}): {error}. Ensure EMMM2 is running."
        ))
    })?;
    roundtrip_stream(stream, line).await
}
