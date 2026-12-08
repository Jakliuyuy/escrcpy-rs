use std::sync::Arc;
use std::time::Duration;

use escrcpy_config::{CopilotProviderConfig, CopilotProviderKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tracing::{debug, warn};

use crate::{McpError, Result, ToolContext, ToolInvocationResult, ToolRegistry};

pub const MAX_COPILOT_TURNS: usize = 12;
const DEFAULT_ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopilotMessage {
    /// `"system" | "user" | "assistant" | "tool"`
    pub role: String,
    pub content: String,
    pub tool_call_id: Option<String>,
}

impl CopilotMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: content.into(),
            tool_call_id: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: content.into(),
            tool_call_id: None,
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
            tool_call_id: None,
        }
    }

    pub fn tool(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: "tool".to_string(),
            content: content.into(),
            tool_call_id: Some(tool_call_id.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CopilotStreamEvent {
    DeltaText(String),
    ToolCalling { name: String, args: Value },
    ToolFinished { name: String, ok: bool, summary: String },
    Done,
    Error(String),
}

#[derive(Debug, Clone)]
struct ParsedToolCall {
    id: String,
    name: String,
    args: Value,
}

#[derive(Debug, Clone)]
pub struct CopilotClient {
    http: reqwest::Client,
}

impl Default for CopilotClient {
    fn default() -> Self {
        Self::new()
    }
}

impl CopilotClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { http }
    }

    /// Executes a multi-turn Copilot conversation loop (capped at 12 turns), invoking tools
    /// through `ToolRegistry::invoke` and streaming [`CopilotStreamEvent`]s.
    pub async fn run_turn(
        &self,
        provider: &CopilotProviderConfig,
        mut history: Vec<CopilotMessage>,
        ctx: Arc<ToolContext>,
        events: mpsc::UnboundedSender<CopilotStreamEvent>,
    ) -> Result<Vec<CopilotMessage>> {
        if provider.model.trim().is_empty() {
            let msg = "Copilot provider model cannot be empty".to_string();
            let _ = events.send(CopilotStreamEvent::Error(msg.clone()));
            return Err(McpError::InvalidParams(msg));
        }

        let schemas = ToolRegistry::list_schemas();
        let mut native = NativeConversation::from_history(provider.kind, &history);

        for turn in 0..MAX_COPILOT_TURNS {
            if ctx.cancel.is_cancelled() {
                let _ = events.send(CopilotStreamEvent::Error("Cancelled".to_string()));
                return Err(McpError::Cancelled);
            }

            debug!(
                "Copilot turn {}/{} via {:?} ({})",
                turn + 1,
                MAX_COPILOT_TURNS,
                provider.kind,
                provider.model
            );

            let response_json = match self.send_llm_request(provider, &native, &schemas, &ctx).await
            {
                Ok(v) => v,
                Err(err) => {
                    let _ = events.send(CopilotStreamEvent::Error(err.to_string()));
                    return Err(err);
                }
            };

            let (assistant_text, tool_calls, raw_assistant_msg) =
                match parse_provider_response(provider.kind, &response_json) {
                    Ok(parsed) => parsed,
                    Err(err) => {
                        let _ = events.send(CopilotStreamEvent::Error(err.to_string()));
                        return Err(err);
                    }
                };

            if let Some(ref text) = assistant_text
                && !text.is_empty()
            {
                let _ = events.send(CopilotStreamEvent::DeltaText(text.clone()));
            }

            if tool_calls.is_empty() {
                history.push(CopilotMessage::assistant(
                    assistant_text.unwrap_or_default(),
                ));
                let _ = events.send(CopilotStreamEvent::Done);
                return Ok(history);
            }

            history.push(CopilotMessage::assistant(
                assistant_text.unwrap_or_default(),
            ));
            native.push_assistant_turn(raw_assistant_msg);

            let mut anthropic_tool_results = Vec::new();
            for call in tool_calls {
                if ctx.cancel.is_cancelled() {
                    let _ = events.send(CopilotStreamEvent::Error("Cancelled".to_string()));
                    return Err(McpError::Cancelled);
                }

                let _ = events.send(CopilotStreamEvent::ToolCalling {
                    name: call.name.clone(),
                    args: call.args.clone(),
                });

                let (ok, summary, llm_content) =
                    match ToolRegistry::invoke(&ctx, &call.name, call.args.clone()).await {
                        Ok(res) => {
                            let ok = !res.is_error;
                            let summary = summarize_tool_result(&res);
                            let llm_content = format_tool_result_for_llm(&res);
                            (ok, summary, llm_content)
                        }
                        Err(McpError::Cancelled) => {
                            let _ = events.send(CopilotStreamEvent::Error("Cancelled".to_string()));
                            return Err(McpError::Cancelled);
                        }
                        Err(err) => {
                            let err_text = err.to_string();
                            warn!("Copilot tool '{}' failed: {err_text}", call.name);
                            (false, err_text.clone(), format!("Tool error: {err_text}"))
                        }
                    };

                let _ = events.send(CopilotStreamEvent::ToolFinished {
                    name: call.name.clone(),
                    ok,
                    summary,
                });

                history.push(CopilotMessage::tool(call.id.clone(), llm_content.clone()));

                match provider.kind {
                    CopilotProviderKind::OpenAi => {
                        native.push_openai_tool_result(&call.id, &llm_content);
                    }
                    CopilotProviderKind::Ollama => {
                        native.push_ollama_tool_result(&call.name, &llm_content);
                    }
                    CopilotProviderKind::Anthropic => {
                        anthropic_tool_results.push(json!({
                            "type": "tool_result",
                            "tool_use_id": call.id,
                            "content": llm_content,
                            "is_error": !ok
                        }));
                    }
                }
            }

            if matches!(provider.kind, CopilotProviderKind::Anthropic) {
                native.push_anthropic_tool_results(anthropic_tool_results);
            }
        }

        let err_msg = format!("Copilot exceeded maximum {MAX_COPILOT_TURNS} tool-call turns");
        let _ = events.send(CopilotStreamEvent::Error(err_msg.clone()));
        Err(McpError::Execution(err_msg))
    }

    async fn send_llm_request(
        &self,
        provider: &CopilotProviderConfig,
        native: &NativeConversation,
        schemas: &[crate::ToolSchema],
        ctx: &ToolContext,
    ) -> Result<Value> {
        let url = endpoint_url(provider.kind, &provider.base_url);
        let body = build_request_body(provider, native, schemas);

        let mut req = self.http.post(&url).json(&body);
        match provider.kind {
            CopilotProviderKind::OpenAi => {
                if !provider.api_key.trim().is_empty() {
                    req = req.bearer_auth(provider.api_key.trim());
                }
            }
            CopilotProviderKind::Anthropic => {
                if !provider.api_key.trim().is_empty() {
                    req = req.header("x-api-key", provider.api_key.trim());
                }
                req = req.header("anthropic-version", DEFAULT_ANTHROPIC_VERSION);
            }
            CopilotProviderKind::Ollama => {
                if !provider.api_key.trim().is_empty() {
                    req = req.bearer_auth(provider.api_key.trim());
                }
            }
        }

        let response = tokio::select! {
            res = req.send() => res.map_err(|e| McpError::Http(format!("LLM request failed: {e}")))?,
            _ = ctx.cancel.cancelled() => return Err(McpError::Cancelled),
        };

        let status = response.status();
        let bytes = tokio::select! {
            res = response.bytes() => res.map_err(|e| McpError::Http(format!("LLM body read failed: {e}")))?,
            _ = ctx.cancel.cancelled() => return Err(McpError::Cancelled),
        };

        if !status.is_success() {
            let err_body = String::from_utf8_lossy(&bytes);
            return Err(McpError::Http(format!(
                "LLM provider returned HTTP {}: {}",
                status.as_u16(),
                err_body.trim()
            )));
        }

        serde_json::from_slice(&bytes)
            .map_err(|e| McpError::Http(format!("invalid LLM JSON response: {e}")))
    }
}

struct NativeConversation {
    system_prompt: Option<String>,
    messages: Vec<Value>,
}

impl NativeConversation {
    fn from_history(kind: CopilotProviderKind, history: &[CopilotMessage]) -> Self {
        match kind {
            CopilotProviderKind::OpenAi | CopilotProviderKind::Ollama => {
                let messages = history
                    .iter()
                    .map(|m| {
                        let mut obj = json!({
                            "role": m.role,
                            "content": m.content
                        });
                        if let Some(ref tc_id) = m.tool_call_id
                            && m.role == "tool"
                            && matches!(kind, CopilotProviderKind::OpenAi)
                        {
                            obj["tool_call_id"] = Value::String(tc_id.clone());
                        }
                        obj
                    })
                    .collect();
                Self {
                    system_prompt: None,
                    messages,
                }
            }
            CopilotProviderKind::Anthropic => {
                let mut system_parts = Vec::new();
                let mut messages: Vec<Value> = Vec::new();

                for m in history {
                    if m.role == "system" {
                        if !m.content.trim().is_empty() {
                            system_parts.push(m.content.clone());
                        }
                        continue;
                    }
                    if m.role == "tool"
                        && let Some(ref tc_id) = m.tool_call_id
                    {
                        let block = json!({
                            "type": "tool_result",
                            "tool_use_id": tc_id,
                            "content": m.content
                        });
                        if let Some(last) = messages.last_mut()
                            && last.get("role").and_then(Value::as_str) == Some("user")
                            && let Some(arr) = last.get_mut("content").and_then(Value::as_array_mut)
                        {
                            arr.push(block);
                            continue;
                        }
                        messages.push(json!({
                            "role": "user",
                            "content": [block]
                        }));
                        continue;
                    }

                    let role = if m.role == "assistant" {
                        "assistant"
                    } else {
                        "user"
                    };
                    messages.push(json!({
                        "role": role,
                        "content": [{ "type": "text", "text": m.content }]
                    }));
                }

                let system_prompt = if system_parts.is_empty() {
                    None
                } else {
                    Some(system_parts.join("\n\n"))
                };
                Self {
                    system_prompt,
                    messages,
                }
            }
        }
    }

    fn push_assistant_turn(&mut self, raw_assistant_msg: Value) {
        self.messages.push(raw_assistant_msg);
    }

    fn push_openai_tool_result(&mut self, tool_call_id: &str, content: &str) {
        self.messages.push(json!({
            "role": "tool",
            "tool_call_id": tool_call_id,
            "content": content
        }));
    }

    fn push_ollama_tool_result(&mut self, tool_name: &str, content: &str) {
        self.messages.push(json!({
            "role": "tool",
            "tool_name": tool_name,
            "content": content
        }));
    }

    fn push_anthropic_tool_results(&mut self, blocks: Vec<Value>) {
        self.messages.push(json!({
            "role": "user",
            "content": blocks
        }));
    }
}

pub(crate) fn endpoint_url(kind: CopilotProviderKind, base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    match kind {
        CopilotProviderKind::OpenAi => {
            if base.is_empty() {
                "https://api.openai.com/v1/chat/completions".to_string()
            } else if base.ends_with("/chat/completions") {
                base.to_string()
            } else if base.ends_with("/v1") {
                format!("{base}/chat/completions")
            } else {
                format!("{base}/v1/chat/completions")
            }
        }
        CopilotProviderKind::Anthropic => {
            if base.is_empty() {
                "https://api.anthropic.com/v1/messages".to_string()
            } else if base.ends_with("/messages") {
                base.to_string()
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            }
        }
        CopilotProviderKind::Ollama => {
            if base.is_empty() {
                "http://127.0.0.1:11434/api/chat".to_string()
            } else if base.ends_with("/api/chat") {
                base.to_string()
            } else {
                format!("{base}/api/chat")
            }
        }
    }
}

fn build_request_body(
    provider: &CopilotProviderConfig,
    native: &NativeConversation,
    schemas: &[crate::ToolSchema],
) -> Value {
    match provider.kind {
        CopilotProviderKind::OpenAi => {
            let tools: Vec<Value> = schemas
                .iter()
                .map(|s| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": s.name,
                            "description": s.description,
                            "parameters": s.input_schema
                        }
                    })
                })
                .collect();
            json!({
                "model": provider.model,
                "messages": native.messages,
                "tools": tools,
                "stream": false
            })
        }
        CopilotProviderKind::Anthropic => {
            let tools: Vec<Value> = schemas
                .iter()
                .map(|s| {
                    json!({
                        "name": s.name,
                        "description": s.description,
                        "input_schema": s.input_schema
                    })
                })
                .collect();
            let mut body = json!({
                "model": provider.model,
                "max_tokens": 4096,
                "messages": native.messages,
                "tools": tools
            });
            if let Some(ref sys) = native.system_prompt {
                body["system"] = Value::String(sys.clone());
            }
            body
        }
        CopilotProviderKind::Ollama => {
            let tools: Vec<Value> = schemas
                .iter()
                .map(|s| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": s.name,
                            "description": s.description,
                            "parameters": s.input_schema
                        }
                    })
                })
                .collect();
            json!({
                "model": provider.model,
                "messages": native.messages,
                "tools": tools,
                "stream": false
            })
        }
    }
}

fn parse_provider_response(
    kind: CopilotProviderKind,
    resp: &Value,
) -> Result<(Option<String>, Vec<ParsedToolCall>, Value)> {
    match kind {
        CopilotProviderKind::OpenAi => parse_openai_response(resp),
        CopilotProviderKind::Anthropic => parse_anthropic_response(resp),
        CopilotProviderKind::Ollama => parse_ollama_response(resp),
    }
}

fn parse_openai_response(resp: &Value) -> Result<(Option<String>, Vec<ParsedToolCall>, Value)> {
    let msg = resp
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("message"))
        .ok_or_else(|| McpError::Http("OpenAI response missing choices[0].message".into()))?;

    let text = msg
        .get("content")
        .and_then(Value::as_str)
        .map(str::to_string);

    let mut calls = Vec::new();
    if let Some(tc_arr) = msg.get("tool_calls").and_then(Value::as_array) {
        for (idx, tc) in tc_arr.iter().enumerate() {
            let id = tc
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("call_{idx}"));
            let func = tc.get("function").ok_or_else(|| {
                McpError::Http("OpenAI tool_call missing 'function' object".into())
            })?;
            let name = func
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| McpError::Http("OpenAI tool_call missing 'function.name'".into()))?
                .to_string();
            let args = parse_tool_arguments(func.get("arguments"))?;
            calls.push(ParsedToolCall { id, name, args });
        }
    }

    Ok((text, calls, msg.clone()))
}

fn parse_anthropic_response(resp: &Value) -> Result<(Option<String>, Vec<ParsedToolCall>, Value)> {
    let blocks = resp
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| McpError::Http("Anthropic response missing 'content' array".into()))?;

    let mut text_parts = Vec::new();
    let mut calls = Vec::new();

    for (idx, block) in blocks.iter().enumerate() {
        let block_type = block.get("type").and_then(Value::as_str).unwrap_or("");
        match block_type {
            "text" => {
                if let Some(t) = block.get("text").and_then(Value::as_str)
                    && !t.is_empty()
                {
                    text_parts.push(t.to_string());
                }
            }
            "tool_use" => {
                let id = block
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("toolu_{idx}"));
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| McpError::Http("Anthropic tool_use missing 'name'".into()))?
                    .to_string();
                let args = parse_tool_arguments(block.get("input"))?;
                calls.push(ParsedToolCall { id, name, args });
            }
            _ => {}
        }
    }

    let text = if text_parts.is_empty() {
        None
    } else {
        Some(text_parts.join("\n"))
    };

    let raw_assistant = json!({
        "role": "assistant",
        "content": blocks
    });

    Ok((text, calls, raw_assistant))
}

fn parse_ollama_response(resp: &Value) -> Result<(Option<String>, Vec<ParsedToolCall>, Value)> {
    let msg = resp
        .get("message")
        .ok_or_else(|| McpError::Http("Ollama response missing 'message' object".into()))?;

    let text = msg
        .get("content")
        .and_then(Value::as_str)
        .map(str::to_string);

    let mut calls = Vec::new();
    if let Some(tc_arr) = msg.get("tool_calls").and_then(Value::as_array) {
        for (idx, tc) in tc_arr.iter().enumerate() {
            let id = tc
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("ollama_call_{idx}"));
            let func = tc.get("function").ok_or_else(|| {
                McpError::Http("Ollama tool_call missing 'function' object".into())
            })?;
            let name = func
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| McpError::Http("Ollama tool_call missing 'function.name'".into()))?
                .to_string();
            let args = parse_tool_arguments(func.get("arguments"))?;
            calls.push(ParsedToolCall { id, name, args });
        }
    }

    Ok((text, calls, msg.clone()))
}

fn parse_tool_arguments(raw: Option<&Value>) -> Result<Value> {
    match raw {
        None | Some(Value::Null) => Ok(Value::Object(serde_json::Map::new())),
        Some(Value::Object(map)) => Ok(Value::Object(map.clone())),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(Value::Object(serde_json::Map::new()));
            }
            serde_json::from_str(trimmed)
                .map_err(|e| McpError::Http(format!("invalid tool arguments JSON string: {e}")))
        }
        Some(other) => Err(McpError::Http(format!(
            "unexpected tool arguments JSON type: {other}"
        ))),
    }
}

fn summarize_tool_result(res: &ToolInvocationResult) -> String {
    if let Some(ref b64) = res.image_base64_png {
        format!("{} (image/png {} chars)", res.content_text, b64.len())
    } else if res.content_text.len() > 200 {
        let mut end = 200;
        while !res.content_text.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...", &res.content_text[..end])
    } else {
        res.content_text.clone()
    }
}

fn format_tool_result_for_llm(res: &ToolInvocationResult) -> String {
    if let Some(ref b64) = res.image_base64_png {
        format!(
            "{}\n[PNG screenshot captured: {} base64 chars]",
            res.content_text,
            b64.len()
        )
    } else {
        res.content_text.clone()
    }
}
