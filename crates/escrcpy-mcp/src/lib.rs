//! Unified ToolRegistry, MCP stdio/HTTP-SSE server & Copilot multi-provider client (Milestone M3b).

pub mod copilot;
pub mod server;
pub mod tools;

use escrcpy_config::McpPermissionTier;

pub use copilot::{CopilotClient, CopilotMessage, CopilotStreamEvent, MAX_COPILOT_TURNS};
pub use server::{
    JSONRPC_CANCELLED, JSONRPC_INTERNAL_ERROR, JSONRPC_INVALID_PARAMS, JSONRPC_INVALID_REQUEST,
    JSONRPC_METHOD_NOT_FOUND, JSONRPC_PARSE_ERROR, JSONRPC_PERMISSION_DENIED, MCP_PROTOCOL_VERSION,
    McpServer,
};
pub use tools::{ConfirmFn, ToolContext, ToolInvocationResult, ToolRegistry, ToolSchema};

pub fn crate_name() -> &'static str {
    "escrcpy-mcp"
}

pub type Result<T> = std::result::Result<T, McpError>;

#[derive(Debug, thiserror::Error)]
pub enum McpError {
    #[error("Permission denied for tool '{0}' under tier {1:?}")]
    PermissionDenied(String, McpPermissionTier),
    #[error("Unknown tool: {0}")]
    UnknownTool(String),
    #[error("Invalid parameters: {0}")]
    InvalidParams(String),
    #[error("Execution error: {0}")]
    Execution(String),
    #[error("HTTP/LLM error: {0}")]
    Http(String),
    #[error("Cancelled")]
    Cancelled,
}
