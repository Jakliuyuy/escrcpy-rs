use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures::Stream;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::{RwLock, mpsc};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::{McpError, Result, ToolContext, ToolRegistry};

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

pub const JSONRPC_PARSE_ERROR: i64 = -32700;
pub const JSONRPC_INVALID_REQUEST: i64 = -32600;
pub const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
pub const JSONRPC_INVALID_PARAMS: i64 = -32602;
pub const JSONRPC_INTERNAL_ERROR: i64 = -32603;
pub const JSONRPC_PERMISSION_DENIED: i64 = -32001;
pub const JSONRPC_CANCELLED: i64 = -32002;

#[derive(Clone)]
struct HttpServerState {
    ctx: Arc<ToolContext>,
    sessions: Arc<RwLock<HashMap<String, mpsc::Sender<String>>>>,
    shutdown: CancellationToken,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessageQuery {
    session_id: Option<String>,
}

struct SessionSseStream {
    rx: mpsc::Receiver<String>,
    initial_endpoint: Option<String>,
    session_id: String,
    sessions: Arc<RwLock<HashMap<String, mpsc::Sender<String>>>>,
    shutdown: CancellationToken,
    shutdown_fut: Pin<Box<WaitForCancellationFutureOwned>>,
}

impl Stream for SessionSseStream {
    type Item = std::result::Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.shutdown.is_cancelled() || self.shutdown_fut.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }

        if let Some(endpoint) = self.initial_endpoint.take() {
            return Poll::Ready(Some(Ok(Event::default()
                .event("endpoint")
                .data(endpoint))));
        }

        match Pin::new(&mut self.rx).poll_recv(cx) {
            Poll::Ready(Some(msg)) => {
                Poll::Ready(Some(Ok(Event::default().event("message").data(msg))))
            }
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Drop for SessionSseStream {
    fn drop(&mut self) {
        let sessions = Arc::clone(&self.sessions);
        let session_id = self.session_id.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                sessions.write().await.remove(&session_id);
            });
        }
    }
}

pub struct McpServer;

impl McpServer {
    /// Runs line-delimited JSON-RPC 2.0 MCP server over `stdin`/`stdout`.
    /// Never writes log output to `stdout`.
    pub async fn run_stdio(ctx: Arc<ToolContext>) -> Result<()> {
        Self::run_stdio_with_io(ctx, tokio::io::stdin(), tokio::io::stdout()).await
    }

    /// Runs line-delimited JSON-RPC 2.0 MCP server over arbitrary async streams (testable).
    pub async fn run_stdio_with_io<R, W>(
        ctx: Arc<ToolContext>,
        reader: R,
        mut writer: W,
    ) -> Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut lines = BufReader::new(reader).lines();

        loop {
            let line_opt = tokio::select! {
                res = lines.next_line() => res.map_err(|e| McpError::Execution(format!("stdio read error: {e}")))?,
                _ = ctx.cancel.cancelled() => {
                    debug!("MCP stdio server cancelled");
                    break;
                }
            };

            let Some(line) = line_opt else {
                break;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            if let Some(resp) = Self::handle_jsonrpc_line(&ctx, trimmed).await {
                let mut encoded = serde_json::to_string(&resp)
                    .map_err(|e| McpError::Execution(format!("JSON encode error: {e}")))?;
                encoded.push('\n');
                writer
                    .write_all(encoded.as_bytes())
                    .await
                    .map_err(|e| McpError::Execution(format!("stdio write error: {e}")))?;
                writer
                    .flush()
                    .await
                    .map_err(|e| McpError::Execution(format!("stdio flush error: {e}")))?;
            }
        }

        Ok(())
    }

    /// Builds the `axum::Router` for MCP HTTP/SSE with localhost `Host`/`Origin` security guard.
    pub fn build_router(ctx: Arc<ToolContext>) -> Router {
        let shutdown = ctx.cancel.clone();
        Self::build_router_with_shutdown(ctx, shutdown)
    }

    /// Builds the `axum::Router` for MCP HTTP/SSE bound to an explicit shutdown token.
    pub fn build_router_with_shutdown(ctx: Arc<ToolContext>, shutdown: CancellationToken) -> Router {
        let state = HttpServerState {
            ctx,
            sessions: Arc::new(RwLock::new(HashMap::new())),
            shutdown,
        };

        Router::new()
            .route("/sse", get(handle_sse))
            .route("/message", post(handle_sse_message))
            .route("/mcp", post(handle_direct_mcp))
            .layer(middleware::from_fn(host_origin_guard))
            .with_state(state)
    }

    /// Starts the local HTTP/SSE MCP server bound exclusively to `127.0.0.1:<port>`.
    pub async fn serve_http(
        ctx: Arc<ToolContext>,
        port: u16,
        shutdown: CancellationToken,
    ) -> Result<()> {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| McpError::Http(format!("failed to bind {addr}: {e}")))?;
        Self::serve_http_with_listener(ctx, listener, shutdown).await
    }

    /// Starts the local HTTP/SSE MCP server on an already-bound loopback `TcpListener`.
    pub async fn serve_http_with_listener(
        ctx: Arc<ToolContext>,
        listener: TcpListener,
        shutdown: CancellationToken,
    ) -> Result<()> {
        let local_addr = listener
            .local_addr()
            .map_err(|e| McpError::Http(format!("local_addr error: {e}")))?;
        if !local_addr.ip().is_loopback() {
            return Err(McpError::Http(format!(
                "MCP HTTP server must bind to loopback only, got {}",
                local_addr.ip()
            )));
        }

        info!("MCP HTTP/SSE server listening on http://{local_addr}");
        let server_shutdown = CancellationToken::new();
        let combined_shutdown = server_shutdown.clone();
        let cancel_ctx = ctx.cancel.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = shutdown.cancelled() => {}
                _ = cancel_ctx.cancelled() => {}
            }
            combined_shutdown.cancel();
        });

        let router = Self::build_router_with_shutdown(Arc::clone(&ctx), server_shutdown.clone());

        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                server_shutdown.cancelled().await;
            })
            .await
            .map_err(|e| McpError::Http(format!("axum serve error: {e}")))?;

        Ok(())
    }

    /// Processes a single JSON-RPC 2.0 request/notification line.
    /// Returns `None` for valid notifications (requests without an `"id"` field).
    pub async fn handle_jsonrpc_line(ctx: &ToolContext, raw: &str) -> Option<Value> {
        let parsed: Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(err) => {
                return Some(jsonrpc_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    format!("Parse error: {err}"),
                ));
            }
        };

        let Some(obj) = parsed.as_object() else {
            return Some(jsonrpc_error(
                Value::Null,
                JSONRPC_INVALID_REQUEST,
                "Invalid Request: expected JSON object",
            ));
        };

        let has_id = obj.contains_key("id");
        let id = obj.get("id").cloned().unwrap_or(Value::Null);

        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Some(jsonrpc_error(
                id,
                JSONRPC_INVALID_REQUEST,
                "Invalid Request: 'jsonrpc' must be '2.0'",
            ));
        }

        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return Some(jsonrpc_error(
                id,
                JSONRPC_INVALID_REQUEST,
                "Invalid Request: missing string 'method'",
            ));
        };

        let params = obj.get("params").cloned().unwrap_or(Value::Null);

        // Notifications have no "id" member and must NOT receive a JSON-RPC response.
        if !has_id {
            match method {
                "notifications/initialized" | "initialized" => {
                    debug!("MCP client initialized notification received");
                }
                "notifications/cancelled" => {
                    debug!("MCP client cancelled notification received");
                }
                other => {
                    debug!("Ignoring unknown MCP notification '{other}'");
                }
            }
            return None;
        }

        let response = match method {
            "initialize" => jsonrpc_ok(
                id,
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": {
                            "listChanged": false
                        }
                    },
                    "serverInfo": {
                        "name": "escrcpy-rs",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            ),
            "ping" => jsonrpc_ok(id, json!({})),
            "tools/list" => {
                let tools: Vec<Value> = ToolRegistry::list_schemas()
                    .into_iter()
                    .map(|schema| {
                        json!({
                            "name": schema.name,
                            "description": schema.description,
                            "inputSchema": schema.input_schema
                        })
                    })
                    .collect();
                jsonrpc_ok(id, json!({ "tools": tools }))
            }
            "tools/call" => handle_tools_call(ctx, id, params).await,
            other => jsonrpc_error(
                id,
                JSONRPC_METHOD_NOT_FOUND,
                format!("Method not found: {other}"),
            ),
        };

        Some(response)
    }
}

async fn handle_tools_call(ctx: &ToolContext, id: Value, params: Value) -> Value {
    let Some(obj) = params.as_object() else {
        return jsonrpc_error(
            id,
            JSONRPC_INVALID_PARAMS,
            "Invalid params: expected object with 'name'",
        );
    };

    let Some(name) = obj.get("name").and_then(Value::as_str) else {
        return jsonrpc_error(
            id,
            JSONRPC_INVALID_PARAMS,
            "Invalid params: missing string 'name'",
        );
    };

    let arguments = match obj.get("arguments") {
        None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => {
            return jsonrpc_error(
                id,
                JSONRPC_INVALID_PARAMS,
                "Invalid params: 'arguments' must be a JSON object",
            );
        }
    };

    match ToolRegistry::invoke(ctx, name, arguments).await {
        Ok(res) => {
            let mut content = Vec::new();
            if let Some(b64) = res.image_base64_png {
                content.push(json!({
                    "type": "image",
                    "data": b64,
                    "mimeType": "image/png"
                }));
            }
            if !res.content_text.is_empty() || content.is_empty() {
                content.push(json!({
                    "type": "text",
                    "text": res.content_text
                }));
            }
            jsonrpc_ok(
                id,
                json!({
                    "content": content,
                    "isError": res.is_error
                }),
            )
        }
        Err(McpError::UnknownTool(tool)) => {
            jsonrpc_error(id, JSONRPC_INVALID_PARAMS, format!("Unknown tool: {tool}"))
        }
        Err(McpError::InvalidParams(msg)) => jsonrpc_error(
            id,
            JSONRPC_INVALID_PARAMS,
            format!("Invalid params: {msg}"),
        ),
        Err(McpError::PermissionDenied(tool, tier)) => jsonrpc_error(
            id,
            JSONRPC_PERMISSION_DENIED,
            format!("Permission denied for tool '{tool}' under tier {tier:?}"),
        ),
        Err(McpError::Cancelled) => jsonrpc_error(id, JSONRPC_CANCELLED, "Cancelled"),
        Err(McpError::Execution(msg)) | Err(McpError::Http(msg)) => jsonrpc_ok(
            id,
            json!({
                "content": [{
                    "type": "text",
                    "text": msg
                }],
                "isError": true
            }),
        ),
    }
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into()
        }
    })
}

async fn handle_sse(
    State(state): State<HttpServerState>,
) -> Sse<impl Stream<Item = std::result::Result<Event, Infallible>>> {
    let session_id = Uuid::new_v4().to_string();
    let (tx, rx) = mpsc::channel(64);
    state.sessions.write().await.insert(session_id.clone(), tx);

    let endpoint = format!("/message?sessionId={session_id}");
    debug!("MCP SSE session connected: {session_id}");

    let shutdown = state.shutdown.clone();
    let shutdown_fut = Box::pin(shutdown.clone().cancelled_owned());

    let stream = SessionSseStream {
        rx,
        initial_endpoint: Some(endpoint),
        session_id,
        sessions: Arc::clone(&state.sessions),
        shutdown,
        shutdown_fut,
    };

    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}

async fn handle_sse_message(
    State(state): State<HttpServerState>,
    Query(query): Query<MessageQuery>,
    body: Bytes,
) -> Response {
    let Some(session_id) = query.session_id.filter(|s| !s.trim().is_empty()) else {
        return (StatusCode::BAD_REQUEST, "Missing sessionId query parameter").into_response();
    };

    let tx_opt = state.sessions.read().await.get(&session_id).cloned();
    let Some(tx) = tx_opt else {
        return (StatusCode::NOT_FOUND, "Unknown or expired sessionId").into_response();
    };

    let raw = match std::str::from_utf8(&body) {
        Ok(s) => s,
        Err(_) => {
            let err_val = jsonrpc_error(
                Value::Null,
                JSONRPC_PARSE_ERROR,
                "Parse error: invalid UTF-8 body",
            );
            let encoded = serde_json::to_string(&err_val).unwrap_or_default();
            let _ = tx.send(encoded).await;
            return (StatusCode::ACCEPTED, axum::Json(err_val)).into_response();
        }
    };

    if let Some(resp_val) = McpServer::handle_jsonrpc_line(&state.ctx, raw).await {
        let encoded = serde_json::to_string(&resp_val).unwrap_or_default();
        if tx.send(encoded).await.is_err() {
            warn!("MCP SSE session {session_id} receiver dropped");
            state.sessions.write().await.remove(&session_id);
            return (StatusCode::GONE, "SSE session closed").into_response();
        }
        return (StatusCode::ACCEPTED, axum::Json(resp_val)).into_response();
    }

    (StatusCode::ACCEPTED, "Accepted").into_response()
}

async fn handle_direct_mcp(State(state): State<HttpServerState>, body: Bytes) -> Response {
    let raw = match std::str::from_utf8(&body) {
        Ok(s) => s,
        Err(_) => {
            return (
                StatusCode::OK,
                axum::Json(jsonrpc_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    "Parse error: invalid UTF-8 body",
                )),
            )
                .into_response();
        }
    };

    match McpServer::handle_jsonrpc_line(&state.ctx, raw).await {
        Some(resp) => (StatusCode::OK, axum::Json(resp)).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// DNS-rebinding & CSRF protection middleware:
/// - `Host` MUST be `127.0.0.1`, `localhost`, or `[::1]` (with optional `:port`).
/// - `Origin`, if present, MUST have host `127.0.0.1`, `localhost`, or `[::1]`.
async fn host_origin_guard(req: Request, next: Next) -> Response {
    let headers = req.headers();
    if !is_valid_localhost_host(headers) || !is_valid_localhost_origin(headers) {
        return (
            StatusCode::FORBIDDEN,
            "Forbidden: non-localhost Host or Origin header",
        )
            .into_response();
    }
    next.run(req).await
}

fn is_valid_localhost_host(headers: &HeaderMap) -> bool {
    let Some(host_val) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    is_localhost_authority(host_val)
}

fn is_valid_localhost_origin(headers: &HeaderMap) -> bool {
    let Some(origin_raw) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(origin) = origin_raw.to_str() else {
        return false;
    };
    let trimmed = origin.trim();
    let rest = if let Some(r) = trimmed.strip_prefix("http://") {
        r
    } else if let Some(r) = trimmed.strip_prefix("https://") {
        r
    } else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    is_localhost_authority(authority)
}

fn is_localhost_authority(authority: &str) -> bool {
    let trimmed = authority.trim();
    if trimmed.is_empty() {
        return false;
    }

    let host = if trimmed.starts_with('[') {
        match trimmed.split_once(']') {
            Some((bracketed, rest)) => {
                if !rest.is_empty() && !is_valid_port_suffix(rest) {
                    return false;
                }
                format!("{bracketed}]")
            }
            None => return false,
        }
    } else if let Some((h, port_part)) = trimmed.rsplit_once(':') {
        if !is_valid_port_suffix(&format!(":{port_part}")) {
            return false;
        }
        h.to_string()
    } else {
        trimmed.to_string()
    };

    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]"
}

fn is_valid_port_suffix(suffix: &str) -> bool {
    let Some(port_str) = suffix.strip_prefix(':') else {
        return false;
    };
    !port_str.is_empty() && port_str.parse::<u16>().is_ok()
}
