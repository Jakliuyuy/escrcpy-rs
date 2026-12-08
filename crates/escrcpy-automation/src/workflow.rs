use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Result, UiSelector};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkflowStep {
    Tap {
        x: String,
        y: String,
    },
    Swipe {
        x1: String,
        y1: String,
        x2: String,
        y2: String,
        duration_ms: u64,
    },
    Keycode {
        keycode: i32,
    },
    TextInput {
        text: String,
    },
    Shell {
        command: String,
    },
    LaunchApp {
        package: String,
        #[serde(default)]
        force_stop: bool,
    },
    ForceStopApp {
        package: String,
    },
    InstallApk {
        apk_path: PathBuf,
    },
    Wait {
        ms: u64,
    },
    Screenshot {
        #[serde(default)]
        save_dir: Option<PathBuf>,
    },
    Record {
        duration_secs: u64,
        #[serde(default)]
        save_dir: Option<PathBuf>,
    },
    UiAutomatorFind {
        selector: UiSelector,
        timeout_ms: u64,
        #[serde(default)]
        on_found: Vec<WorkflowStep>,
        #[serde(default)]
        on_missing: Vec<WorkflowStep>,
    },
    ImageTemplateMatch {
        template_png_base64: String,
        #[serde(default)]
        roi: Option<(u32, u32, u32, u32)>,
        threshold: f32,
        #[serde(default)]
        follow_match_point: bool,
        #[serde(default)]
        on_found: Vec<WorkflowStep>,
        #[serde(default)]
        on_missing: Vec<WorkflowStep>,
    },
    Loop {
        count: u32,
        #[serde(default)]
        steps: Vec<WorkflowStep>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Workflow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub steps: Vec<WorkflowStep>,
    pub variables: HashMap<String, String>,
    pub cron: Option<String>,
}

impl Workflow {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            steps: Vec::new(),
            variables: HashMap::new(),
            cron: None,
        }
    }

    pub fn to_json_pretty(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json_str(raw: &str) -> Result<Self> {
        Ok(serde_json::from_str(raw)?)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let json = self.to_json_pretty()?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json.as_bytes())?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn load_from_file(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        Self::from_json_str(&raw)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowEvent {
    Started {
        serial: String,
        workflow_id: String,
    },
    StepProgress {
        serial: String,
        step_index: usize,
        message: String,
    },
    Finished {
        serial: String,
        workflow_id: String,
        ok: bool,
        error: Option<String>,
    },
}
