//! Pure-Rust automation engine, uiautomator XML selector, NCC template matcher & Cron (Milestone M3a).

pub mod runner;
pub mod scheduler;
pub mod template_match;
pub mod uiautomator;
pub mod variables;
pub mod workflow;

pub use runner::{
    BatchRunner, ExecutionControl, execute_workflow, execute_workflow_with_control,
};
pub use scheduler::CronScheduler;
pub use template_match::{
    TemplateMatchResult, find_best_template_match, match_template, match_template_base64,
    match_template_bytes,
};
pub use uiautomator::{
    UIAUTOMATOR_SDCARD_FALLBACK_PATH, UIAUTOMATOR_TMP_PATH, UiNode, UiSelector, dump_ui_hierarchy,
    find_matching_nodes, find_ui_node, parse_bounds, parse_ui_hierarchy, select_node,
};
pub use variables::{
    BatchVariableRow, VariableContext, export_batch_csv, interpolate_with, parse_batch_csv,
};
pub use workflow::{Workflow, WorkflowEvent, WorkflowStep};

pub fn crate_name() -> &'static str {
    "escrcpy-automation"
}

pub type Result<T> = std::result::Result<T, AutomationError>;

#[derive(Debug, thiserror::Error)]
pub enum AutomationError {
    #[error("ADB error: {0}")]
    Adb(#[from] escrcpy_adb::AdbError),
    #[error("Scrcpy error: {0}")]
    Scrcpy(#[from] escrcpy_scrcpy::ScrcpyError),
    #[error("XML parse error: {0}")]
    Xml(String),
    #[error("Image decode/match error: {0}")]
    Image(String),
    #[error("Cron parse error: {0}")]
    Cron(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Workflow error: {0}")]
    Workflow(String),
    #[error("Cancelled")]
    Cancelled,
}
