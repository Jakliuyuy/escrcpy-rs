use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use escrcpy_adb::{AdbClient, AdbError};
use escrcpy_automation::{AutomationError, Workflow, dump_ui_hierarchy, execute_workflow};
use escrcpy_config::McpPermissionTier;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::{McpError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSchema {
    pub name: String,
    pub description: String,
    pub required_tier: McpPermissionTier,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInvocationResult {
    pub content_text: String,
    pub image_base64_png: Option<String>,
    pub is_error: bool,
}

impl ToolInvocationResult {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content_text: text.into(),
            image_base64_png: None,
            is_error: false,
        }
    }

    pub fn json_pretty<T: Serialize>(value: &T) -> Result<Self> {
        let content_text = serde_json::to_string_pretty(value)
            .map_err(|e| McpError::Execution(format!("failed to serialize tool result: {e}")))?;
        Ok(Self::text(content_text))
    }

    pub fn image_png(summary: impl Into<String>, png_bytes: &[u8]) -> Self {
        Self {
            content_text: summary.into(),
            image_base64_png: Some(BASE64_STANDARD.encode(png_bytes)),
            is_error: false,
        }
    }
}

pub type ConfirmFn = Arc<dyn Fn(String, Value) -> oneshot::Receiver<bool> + Send + Sync>;

#[derive(Clone)]
pub struct ToolContext {
    pub adb: Arc<AdbClient>,
    pub permission_tier: McpPermissionTier,
    /// `true` for `--mcp-stdio` and HTTP/SSE (always fails closed above `permission_tier`).
    pub headless: bool,
    /// Copilot in-app confirmation callback; must `tokio::select!` with `cancel`.
    pub confirm_prompt: Option<ConfirmFn>,
    pub cancel: CancellationToken,
}

pub struct ToolRegistry;

impl ToolRegistry {
    /// Returns schemas for all 21 unified tools across ReadOnly, Interactive, and FullControl tiers.
    pub fn list_schemas() -> Vec<ToolSchema> {
        vec![
            // === ReadOnly (6 tools) ===
            ToolSchema {
                name: "list_devices".into(),
                description: "List all ADB-connected Android devices and their connection state."
                    .into(),
                required_tier: McpPermissionTier::ReadOnly,
                input_schema: json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "get_device_details".into(),
                description: "Fetch manufacturer, model, Android version, SDK, resolution, battery, and IP for a device.".into(),
                required_tier: McpPermissionTier::ReadOnly,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." }
                    },
                    "required": ["serial"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "screenshot".into(),
                description: "Capture the current device screen as a base64-encoded PNG image.".into(),
                required_tier: McpPermissionTier::ReadOnly,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." }
                    },
                    "required": ["serial"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "dump_ui_hierarchy".into(),
                description: "Dump the live Android UI accessibility hierarchy as XML via uiautomator.".into(),
                required_tier: McpPermissionTier::ReadOnly,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." }
                    },
                    "required": ["serial"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "list_packages".into(),
                description: "List installed Android packages on the device.".into(),
                required_tier: McpPermissionTier::ReadOnly,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "include_system": { "type": "boolean", "description": "Include system packages (default false)." }
                    },
                    "required": ["serial"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "list_files".into(),
                description: "List files and directories at a remote path on the device via ADB sync.".into(),
                required_tier: McpPermissionTier::ReadOnly,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "path": { "type": "string", "description": "Remote directory path (default '/sdcard')." }
                    },
                    "required": ["serial"],
                    "additionalProperties": false
                }),
            },
            // === Interactive (7 tools) ===
            ToolSchema {
                name: "tap".into(),
                description: "Tap at screen coordinates (x, y) on the device.".into(),
                required_tier: McpPermissionTier::Interactive,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "x": { "type": "integer", "description": "Horizontal pixel coordinate." },
                        "y": { "type": "integer", "description": "Vertical pixel coordinate." }
                    },
                    "required": ["serial", "x", "y"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "swipe".into(),
                description: "Swipe from (x1, y1) to (x2, y2) over duration_ms milliseconds.".into(),
                required_tier: McpPermissionTier::Interactive,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "x1": { "type": "integer", "description": "Start X coordinate." },
                        "y1": { "type": "integer", "description": "Start Y coordinate." },
                        "x2": { "type": "integer", "description": "End X coordinate." },
                        "y2": { "type": "integer", "description": "End Y coordinate." },
                        "duration_ms": { "type": "integer", "minimum": 1, "description": "Swipe duration in milliseconds (default 300)." }
                    },
                    "required": ["serial", "x1", "y1", "x2", "y2"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "press_key".into(),
                description: "Send an Android keyevent by numeric keycode or named key (e.g. HOME, BACK, ENTER, POWER).".into(),
                required_tier: McpPermissionTier::Interactive,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "keycode": {
                            "oneOf": [
                                { "type": "integer" },
                                { "type": "string" }
                            ],
                            "description": "Android KeyEvent code or name (e.g. 3, 'HOME', 'KEYCODE_BACK')."
                        }
                    },
                    "required": ["serial", "keycode"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "input_text".into(),
                description: "Type text into the currently focused field on the device.".into(),
                required_tier: McpPermissionTier::Interactive,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "text": { "type": "string", "description": "Text string to type." }
                    },
                    "required": ["serial", "text"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "launch_app".into(),
                description: "Launch an Android app by package name (and optional activity).".into(),
                required_tier: McpPermissionTier::Interactive,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "package": { "type": "string", "description": "Application package name (or component 'pkg/.Activity')." },
                        "activity": { "type": "string", "description": "Optional activity class name." }
                    },
                    "required": ["serial", "package"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "rotate_device".into(),
                description: "Rotate device display orientation (0..3, portrait/landscape/auto, or toggle clockwise).".into(),
                required_tier: McpPermissionTier::Interactive,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "rotation": { "type": "integer", "minimum": 0, "maximum": 3, "description": "Explicit user_rotation 0..=3." },
                        "orientation": { "type": "string", "enum": ["portrait", "landscape", "reverse_portrait", "reverse_landscape", "auto", "toggle"], "description": "Orientation mode or 'toggle'." }
                    },
                    "required": ["serial"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "set_clipboard".into(),
                description: "Set the Android device clipboard text (and optionally trigger paste).".into(),
                required_tier: McpPermissionTier::Interactive,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "text": { "type": "string", "description": "Clipboard text to set." },
                        "paste": { "type": "boolean", "description": "Also inject KEYCODE_PASTE after setting (default false)." }
                    },
                    "required": ["serial", "text"],
                    "additionalProperties": false
                }),
            },
            // === FullControl (8 tools) ===
            ToolSchema {
                name: "adb_shell".into(),
                description: "Execute an arbitrary shell command on the device via ADB.".into(),
                required_tier: McpPermissionTier::FullControl,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "command": { "type": "string", "description": "Shell command to execute." }
                    },
                    "required": ["serial", "command"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "push_file".into(),
                description: "Push a local file onto the device via ADB sync.".into(),
                required_tier: McpPermissionTier::FullControl,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "local_path": { "type": "string", "description": "Local file path." },
                        "remote_path": { "type": "string", "description": "Destination path on device." },
                        "mode": { "type": "integer", "description": "POSIX file mode (default 0o100644 / 33188)." }
                    },
                    "required": ["serial", "local_path", "remote_path"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "pull_file".into(),
                description: "Pull a remote file from the device to a local path via ADB sync.".into(),
                required_tier: McpPermissionTier::FullControl,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "remote_path": { "type": "string", "description": "Source path on device." },
                        "local_path": { "type": "string", "description": "Destination local file path." }
                    },
                    "required": ["serial", "remote_path", "local_path"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "delete_file".into(),
                description: "Delete a remote file or directory on the device.".into(),
                required_tier: McpPermissionTier::FullControl,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "remote_path": { "type": "string", "description": "Path on device to remove." },
                        "recursive": { "type": "boolean", "description": "Recursively remove directories (default false)." }
                    },
                    "required": ["serial", "remote_path"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "install_apk".into(),
                description: "Install a local APK file onto the device.".into(),
                required_tier: McpPermissionTier::FullControl,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "apk_path": { "type": "string", "description": "Local path to the APK file." }
                    },
                    "required": ["serial", "apk_path"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "uninstall_package".into(),
                description: "Uninstall an installed package from the device.".into(),
                required_tier: McpPermissionTier::FullControl,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "package": { "type": "string", "description": "Android package name." }
                    },
                    "required": ["serial", "package"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "force_stop_app".into(),
                description: "Force-stop an application package on the device.".into(),
                required_tier: McpPermissionTier::FullControl,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "package": { "type": "string", "description": "Android package name." }
                    },
                    "required": ["serial", "package"],
                    "additionalProperties": false
                }),
            },
            ToolSchema {
                name: "run_workflow".into(),
                description: "Execute an escrcpy-automation Workflow JSON definition on a device.".into(),
                required_tier: McpPermissionTier::FullControl,
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "serial": { "type": "string", "description": "Target device serial." },
                        "workflow": { "type": "object", "description": "Workflow JSON object." },
                        "workflow_json": { "type": "string", "description": "Workflow JSON string (alternative to 'workflow')." },
                        "variables": {
                            "type": "object",
                            "additionalProperties": { "type": "string" },
                            "description": "Optional per-run variable overrides."
                        }
                    },
                    "required": ["serial"],
                    "additionalProperties": false
                }),
            },
        ]
    }

    pub fn get_schema(name: &str) -> Option<ToolSchema> {
        Self::list_schemas().into_iter().find(|s| s.name == name)
    }

    /// Invokes a tool by name, enforcing the 3-tier fail-closed permission gate and cancellation.
    pub async fn invoke(
        ctx: &ToolContext,
        name: &str,
        args: Value,
    ) -> Result<ToolInvocationResult> {
        if ctx.cancel.is_cancelled() {
            return Err(McpError::Cancelled);
        }

        let schema =
            Self::get_schema(name).ok_or_else(|| McpError::UnknownTool(name.to_string()))?;

        // 3-Tier Fail-Closed Permission Gate
        if tier_rank(schema.required_tier) > tier_rank(ctx.permission_tier) {
            if ctx.headless {
                return Err(McpError::PermissionDenied(
                    name.to_string(),
                    ctx.permission_tier,
                ));
            }
            let Some(confirm) = &ctx.confirm_prompt else {
                return Err(McpError::PermissionDenied(
                    name.to_string(),
                    ctx.permission_tier,
                ));
            };
            let rx = confirm(name.to_string(), args.clone());
            tokio::select! {
                res = rx => match res {
                    Ok(true) => {}
                    Ok(false) | Err(_) => {
                        return Err(McpError::PermissionDenied(
                            name.to_string(),
                            ctx.permission_tier,
                        ));
                    }
                },
                _ = ctx.cancel.cancelled() => {
                    return Err(McpError::Cancelled);
                }
            }
        }

        let normalized_args = match args {
            Value::Null => Value::Object(serde_json::Map::new()),
            Value::Object(_) => args,
            _ => {
                return Err(McpError::InvalidParams(
                    "tool arguments must be a JSON object".into(),
                ));
            }
        };

        tokio::select! {
            res = execute_tool(ctx, name, &normalized_args) => res,
            _ = ctx.cancel.cancelled() => Err(McpError::Cancelled),
        }
    }
}

pub(crate) fn tier_rank(tier: McpPermissionTier) -> u8 {
    match tier {
        McpPermissionTier::ReadOnly => 0,
        McpPermissionTier::Interactive => 1,
        McpPermissionTier::FullControl => 2,
    }
}

async fn execute_tool(
    ctx: &ToolContext,
    name: &str,
    args: &Value,
) -> Result<ToolInvocationResult> {
    let adb = &ctx.adb;
    match name {
        "list_devices" => {
            let devices = adb.devices().await.map_err(map_adb_err)?;
            ToolInvocationResult::json_pretty(&devices)
        }
        "get_device_details" => {
            let serial = req_non_empty_str(args, "serial")?;
            let details = adb.device_details(&serial).await.map_err(map_adb_err)?;
            ToolInvocationResult::json_pretty(&details)
        }
        "screenshot" => {
            let serial = req_non_empty_str(args, "serial")?;
            let png = adb.screencap_png(&serial).await.map_err(map_adb_err)?;
            Ok(ToolInvocationResult::image_png(
                format!("Captured screenshot for {serial} ({} bytes PNG)", png.len()),
                &png,
            ))
        }
        "dump_ui_hierarchy" => {
            let serial = req_non_empty_str(args, "serial")?;
            let xml = dump_ui_hierarchy(adb, &serial)
                .await
                .map_err(map_auto_err)?;
            Ok(ToolInvocationResult::text(xml))
        }
        "list_packages" => {
            let serial = req_non_empty_str(args, "serial")?;
            let include_system = opt_bool(args, "include_system")?.unwrap_or(false);
            let apps = adb
                .list_packages(&serial, include_system)
                .await
                .map_err(map_adb_err)?;
            ToolInvocationResult::json_pretty(&apps)
        }
        "list_files" => {
            let serial = req_non_empty_str(args, "serial")?;
            let path = opt_str(args, "path")?
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "/sdcard".to_string());
            let entries = adb.sync_list(&serial, &path).await.map_err(map_adb_err)?;
            ToolInvocationResult::json_pretty(&entries)
        }
        "tap" => {
            let serial = req_non_empty_str(args, "serial")?;
            let x = req_i64(args, "x")?;
            let y = req_i64(args, "y")?;
            let out = adb
                .shell_exec(&serial, &format!("input tap {x} {y}"))
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(if out.trim().is_empty() {
                format!("Tapped ({x}, {y}) on {serial}")
            } else {
                out
            }))
        }
        "swipe" => {
            let serial = req_non_empty_str(args, "serial")?;
            let x1 = req_i64(args, "x1")?;
            let y1 = req_i64(args, "y1")?;
            let x2 = req_i64(args, "x2")?;
            let y2 = req_i64(args, "y2")?;
            let duration_ms = opt_u64(args, "duration_ms")?.unwrap_or(300).max(1);
            let out = adb
                .shell_exec(
                    &serial,
                    &format!("input swipe {x1} {y1} {x2} {y2} {duration_ms}"),
                )
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(if out.trim().is_empty() {
                format!("Swiped ({x1}, {y1}) -> ({x2}, {y2}) in {duration_ms}ms on {serial}")
            } else {
                out
            }))
        }
        "press_key" => {
            let serial = req_non_empty_str(args, "serial")?;
            let keycode = parse_keycode_arg(args)?;
            let out = adb
                .shell_exec(&serial, &format!("input keyevent {keycode}"))
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(if out.trim().is_empty() {
                format!("Sent keyevent {keycode} on {serial}")
            } else {
                out
            }))
        }
        "input_text" => {
            let serial = req_non_empty_str(args, "serial")?;
            let text = req_str(args, "text")?;
            if text.is_empty() {
                return Ok(ToolInvocationResult::text("Empty text; nothing sent."));
            }
            let encoded = shell_quote(&text.replace(' ', "%s"));
            let out = adb
                .shell_exec(&serial, &format!("input text {encoded}"))
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(if out.trim().is_empty() {
                format!("Input text ({} chars) on {serial}", text.len())
            } else {
                out
            }))
        }
        "launch_app" => {
            let serial = req_non_empty_str(args, "serial")?;
            let package = req_non_empty_str(args, "package")?;
            let activity = opt_str(args, "activity")?.filter(|s| !s.trim().is_empty());
            let cmd = if let Some(act) = activity {
                let comp = if package.contains('/') {
                    package.clone()
                } else {
                    format!("{package}/{act}")
                };
                format!("am start -n {}", shell_quote(&comp))
            } else if package.contains('/') {
                format!("am start -n {}", shell_quote(&package))
            } else {
                format!(
                    "monkey -p {} -c android.intent.category.LAUNCHER 1",
                    shell_quote(&package)
                )
            };
            let out = adb.shell_exec(&serial, &cmd).await.map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(if out.trim().is_empty() {
                format!("Launched {package} on {serial}")
            } else {
                out
            }))
        }
        "rotate_device" => {
            let serial = req_non_empty_str(args, "serial")?;
            let explicit_rot = opt_u64(args, "rotation")?;
            let orientation = opt_str(args, "orientation")?;

            if let Some(r) = explicit_rot {
                if r > 3 {
                    return Err(McpError::InvalidParams(
                        "rotation must be between 0 and 3".into(),
                    ));
                }
                let cmd = format!(
                    "settings put system accelerometer_rotation 0 && settings put system user_rotation {r}"
                );
                adb.shell_exec(&serial, &cmd).await.map_err(map_adb_err)?;
                return Ok(ToolInvocationResult::text(format!(
                    "Set device rotation to {r} on {serial}"
                )));
            }

            if let Some(orient) = orientation {
                match orient.to_ascii_lowercase().as_str() {
                    "auto" => {
                        adb.shell_exec(&serial, "settings put system accelerometer_rotation 1")
                            .await
                            .map_err(map_adb_err)?;
                        return Ok(ToolInvocationResult::text(format!(
                            "Enabled auto-rotation on {serial}"
                        )));
                    }
                    "portrait" => {
                        adb.shell_exec(
                            &serial,
                            "settings put system accelerometer_rotation 0 && settings put system user_rotation 0",
                        )
                        .await
                        .map_err(map_adb_err)?;
                        return Ok(ToolInvocationResult::text(format!(
                            "Set orientation to portrait (0) on {serial}"
                        )));
                    }
                    "landscape" => {
                        adb.shell_exec(
                            &serial,
                            "settings put system accelerometer_rotation 0 && settings put system user_rotation 1",
                        )
                        .await
                        .map_err(map_adb_err)?;
                        return Ok(ToolInvocationResult::text(format!(
                            "Set orientation to landscape (1) on {serial}"
                        )));
                    }
                    "reverse_portrait" => {
                        adb.shell_exec(
                            &serial,
                            "settings put system accelerometer_rotation 0 && settings put system user_rotation 2",
                        )
                        .await
                        .map_err(map_adb_err)?;
                        return Ok(ToolInvocationResult::text(format!(
                            "Set orientation to reverse_portrait (2) on {serial}"
                        )));
                    }
                    "reverse_landscape" => {
                        adb.shell_exec(
                            &serial,
                            "settings put system accelerometer_rotation 0 && settings put system user_rotation 3",
                        )
                        .await
                        .map_err(map_adb_err)?;
                        return Ok(ToolInvocationResult::text(format!(
                            "Set orientation to reverse_landscape (3) on {serial}"
                        )));
                    }
                    "toggle" => {}
                    other => {
                        return Err(McpError::InvalidParams(format!(
                            "invalid orientation '{other}'"
                        )));
                    }
                }
            }

            let cur_raw = adb
                .shell_exec(&serial, "settings get system user_rotation")
                .await
                .map_err(map_adb_err)?;
            let cur = cur_raw.trim().parse::<u64>().unwrap_or(0);
            let next = (cur + 1) % 4;
            let cmd = format!(
                "settings put system accelerometer_rotation 0 && settings put system user_rotation {next}"
            );
            adb.shell_exec(&serial, &cmd).await.map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(format!(
                "Rotated device to {next} on {serial}"
            )))
        }
        "set_clipboard" => {
            let serial = req_non_empty_str(args, "serial")?;
            let text = req_str(args, "text")?;
            let paste = opt_bool(args, "paste")?.unwrap_or(false);
            let quoted = shell_quote(&text);
            let mut cmd = format!(
                "cmd clipboard set text {quoted} 2>/dev/null || service call clipboard 2 i32 1 s16 com.android.shell s16 {quoted}"
            );
            if paste {
                cmd.push_str(" && input keyevent 279");
            }
            let out = adb.shell_exec(&serial, &cmd).await.map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(if out.trim().is_empty() {
                format!("Clipboard updated on {serial} (paste={paste})")
            } else {
                out
            }))
        }
        "adb_shell" => {
            let serial = req_non_empty_str(args, "serial")?;
            let command = req_non_empty_str(args, "command")?;
            let out = adb
                .shell_exec(&serial, &command)
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(out))
        }
        "push_file" => {
            let serial = req_non_empty_str(args, "serial")?;
            let local_path = req_non_empty_str(args, "local_path")?;
            let remote_path = req_non_empty_str(args, "remote_path")?;
            let mode = opt_u64(args, "mode")?.unwrap_or(0o100644) as u32;
            let bytes = adb
                .sync_push(
                    &serial,
                    Path::new(&local_path),
                    &remote_path,
                    mode,
                    None,
                    ctx.cancel.clone(),
                )
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(format!(
                "Pushed {bytes} bytes from {local_path} to {serial}:{remote_path}"
            )))
        }
        "pull_file" => {
            let serial = req_non_empty_str(args, "serial")?;
            let remote_path = req_non_empty_str(args, "remote_path")?;
            let local_path = req_non_empty_str(args, "local_path")?;
            let bytes = adb
                .sync_pull(
                    &serial,
                    &remote_path,
                    Path::new(&local_path),
                    None,
                    ctx.cancel.clone(),
                )
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(format!(
                "Pulled {bytes} bytes from {serial}:{remote_path} to {local_path}"
            )))
        }
        "delete_file" => {
            let serial = req_non_empty_str(args, "serial")?;
            let remote_path = req_non_empty_str(args, "remote_path")?;
            let recursive = opt_bool(args, "recursive")?.unwrap_or(false);
            adb.sync_remove(&serial, &remote_path, recursive)
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(format!(
                "Deleted {remote_path} on {serial} (recursive={recursive})"
            )))
        }
        "install_apk" => {
            let serial = req_non_empty_str(args, "serial")?;
            let apk_path = req_non_empty_str(args, "apk_path")?;
            adb.install_apk(&serial, Path::new(&apk_path))
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(format!(
                "Installed APK {apk_path} on {serial}"
            )))
        }
        "uninstall_package" => {
            let serial = req_non_empty_str(args, "serial")?;
            let package = req_non_empty_str(args, "package")?;
            adb.uninstall_package(&serial, &package)
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(format!(
                "Uninstalled {package} from {serial}"
            )))
        }
        "force_stop_app" => {
            let serial = req_non_empty_str(args, "serial")?;
            let package = req_non_empty_str(args, "package")?;
            adb.force_stop_package(&serial, &package)
                .await
                .map_err(map_adb_err)?;
            Ok(ToolInvocationResult::text(format!(
                "Force-stopped {package} on {serial}"
            )))
        }
        "run_workflow" => {
            let serial = req_non_empty_str(args, "serial")?;
            let workflow: Workflow = if let Some(wf_val) = args.get("workflow") {
                serde_json::from_value(wf_val.clone())
                    .map_err(|e| McpError::InvalidParams(format!("invalid workflow object: {e}")))?
            } else if let Some(wf_str) = opt_str(args, "workflow_json")? {
                Workflow::from_json_str(&wf_str)
                    .map_err(|e| McpError::InvalidParams(format!("invalid workflow_json: {e}")))?
            } else {
                return Err(McpError::InvalidParams(
                    "run_workflow requires 'workflow' object or 'workflow_json' string".into(),
                ));
            };

            let mut vars = HashMap::new();
            if let Some(vars_val) = args.get("variables") {
                let obj = vars_val.as_object().ok_or_else(|| {
                    McpError::InvalidParams("'variables' must be a JSON object".into())
                })?;
                for (k, v) in obj {
                    let s = v.as_str().ok_or_else(|| {
                        McpError::InvalidParams(format!(
                            "variable '{k}' must be a string value"
                        ))
                    })?;
                    vars.insert(k.clone(), s.to_string());
                }
            }

            let wf_id = workflow.id.clone();
            let step_count = workflow.steps.len();
            execute_workflow(adb, &serial, &workflow, vars, ctx.cancel.clone(), None)
                .await
                .map_err(map_auto_err)?;
            Ok(ToolInvocationResult::text(format!(
                "Completed workflow '{wf_id}' ({step_count} steps) on {serial}"
            )))
        }
        _ => Err(McpError::UnknownTool(name.to_string())),
    }
}

fn req_str(args: &Value, key: &str) -> Result<String> {
    let val = args
        .get(key)
        .ok_or_else(|| McpError::InvalidParams(format!("missing required parameter '{key}'")))?;
    val.as_str()
        .map(str::to_string)
        .ok_or_else(|| McpError::InvalidParams(format!("parameter '{key}' must be a string")))
}

fn req_non_empty_str(args: &Value, key: &str) -> Result<String> {
    let s = req_str(args, key)?;
    if s.trim().is_empty() {
        return Err(McpError::InvalidParams(format!(
            "parameter '{key}' cannot be empty"
        )));
    }
    Ok(s)
}

fn opt_str(args: &Value, key: &str) -> Result<Option<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_string()))
            .ok_or_else(|| McpError::InvalidParams(format!("parameter '{key}' must be a string"))),
    }
}

fn req_i64(args: &Value, key: &str) -> Result<i64> {
    let val = args
        .get(key)
        .ok_or_else(|| McpError::InvalidParams(format!("missing required parameter '{key}'")))?;
    val.as_i64()
        .ok_or_else(|| McpError::InvalidParams(format!("parameter '{key}' must be an integer")))
}

fn opt_u64(args: &Value, key: &str) -> Result<Option<u64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| {
            McpError::InvalidParams(format!("parameter '{key}' must be a non-negative integer"))
        }),
    }
}

fn opt_bool(args: &Value, key: &str) -> Result<Option<bool>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| McpError::InvalidParams(format!("parameter '{key}' must be a boolean"))),
    }
}

fn parse_keycode_arg(args: &Value) -> Result<String> {
    let val = args
        .get("keycode")
        .ok_or_else(|| McpError::InvalidParams("missing required parameter 'keycode'".into()))?;
    if let Some(code) = val.as_i64() {
        return Ok(code.to_string());
    }
    if let Some(raw) = val.as_str() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(McpError::InvalidParams("keycode cannot be empty".into()));
        }
        if let Ok(code) = trimmed.parse::<i64>() {
            return Ok(code.to_string());
        }
        let upper = trimmed.to_ascii_uppercase();
        if let Some(code) = named_keycode(&upper) {
            return Ok(code.to_string());
        }
        if upper.starts_with("KEYCODE_")
            && upper
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Ok(upper);
        }
        return Err(McpError::InvalidParams(format!(
            "unrecognized keycode '{trimmed}'"
        )));
    }
    Err(McpError::InvalidParams(
        "parameter 'keycode' must be an integer or string".into(),
    ))
}

fn named_keycode(upper: &str) -> Option<i32> {
    let key = upper.strip_prefix("KEYCODE_").unwrap_or(upper);
    match key {
        "HOME" => Some(3),
        "BACK" => Some(4),
        "CALL" => Some(5),
        "ENDCALL" => Some(6),
        "DPAD_UP" => Some(19),
        "DPAD_DOWN" => Some(20),
        "DPAD_LEFT" => Some(21),
        "DPAD_RIGHT" => Some(22),
        "DPAD_CENTER" => Some(23),
        "VOLUME_UP" => Some(24),
        "VOLUME_DOWN" => Some(25),
        "POWER" => Some(26),
        "CAMERA" => Some(27),
        "TAB" => Some(61),
        "SPACE" => Some(62),
        "ENTER" => Some(66),
        "DEL" | "BACKSPACE" => Some(67),
        "MENU" => Some(82),
        "SEARCH" => Some(84),
        "MEDIA_PLAY_PAUSE" => Some(85),
        "ESCAPE" | "ESC" => Some(111),
        "VOLUME_MUTE" | "MUTE" => Some(164),
        "APP_SWITCH" | "RECENTS" => Some(187),
        "WAKEUP" => Some(224),
        "SLEEP" => Some(223),
        "PASTE" => Some(279),
        _ => None,
    }
}

fn shell_quote(arg: &str) -> String {
    let mut quoted = String::with_capacity(arg.len() + 2);
    quoted.push('\'');
    for ch in arg.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

fn map_adb_err(err: AdbError) -> McpError {
    match err {
        AdbError::Cancelled => McpError::Cancelled,
        other => McpError::Execution(other.to_string()),
    }
}

fn map_auto_err(err: AutomationError) -> McpError {
    match err {
        AutomationError::Cancelled => McpError::Cancelled,
        other => McpError::Execution(other.to_string()),
    }
}
