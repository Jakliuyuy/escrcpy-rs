use std::collections::{BTreeSet, HashMap};

use chrono::Local;
use serde::{Deserialize, Serialize};

use crate::{AutomationError, Result};

/// Per-device variable overrides for batch workflow execution.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct BatchVariableRow {
    pub device_serial: String,
    #[serde(default)]
    pub vars: HashMap<String, String>,
}

/// Runtime variable resolution context supporting magic variables,
/// workflow-level defaults, and per-device batch overrides.
#[derive(Debug, Clone, Default)]
pub struct VariableContext {
    pub device_id: String,
    pub step_index: usize,
    pub match_x: Option<i32>,
    pub match_y: Option<i32>,
    pub workflow_vars: HashMap<String, String>,
    pub device_vars: HashMap<String, String>,
}

impl VariableContext {
    pub fn new(
        device_id: impl Into<String>,
        workflow_vars: HashMap<String, String>,
        device_vars: HashMap<String, String>,
    ) -> Self {
        Self {
            device_id: device_id.into(),
            step_index: 0,
            match_x: None,
            match_y: None,
            workflow_vars,
            device_vars,
        }
    }

    pub fn set_match_point(&mut self, x: i32, y: i32) {
        self.match_x = Some(x);
        self.match_y = Some(y);
    }

    /// Resolves a variable key in priority order:
    /// magic variables -> per-device batch variables -> workflow variables.
    pub fn resolve(&self, key: &str) -> Option<String> {
        match key {
            "deviceId" => Some(self.device_id.clone()),
            "date" => Some(Local::now().format("%Y-%m-%d").to_string()),
            "timestamp" => Some(Local::now().timestamp().to_string()),
            "stepIndex" => Some(self.step_index.to_string()),
            "matchX" => self.match_x.map(|v| v.to_string()),
            "matchY" => self.match_y.map(|v| v.to_string()),
            other => self
                .device_vars
                .get(other)
                .or_else(|| self.workflow_vars.get(other))
                .cloned(),
        }
    }

    /// Interpolates `{{varName}}` placeholders inside `input` in a single pass.
    /// Unknown or unset placeholders (e.g. `{{unknown}}`) are preserved verbatim.
    pub fn interpolate(&self, input: &str) -> String {
        interpolate_with(input, |key| self.resolve(key))
    }
}

/// Single-pass `{{key}}` template interpolator.
pub fn interpolate_with<F>(input: &str, mut lookup: F) -> String
where
    F: FnMut(&str) -> Option<String>,
{
    if !input.contains("{{") {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find("}}") {
            let raw_key = &after_open[..end];
            let key = raw_key.trim();
            if !key.is_empty()
                && let Some(val) = lookup(key)
            {
                out.push_str(&val);
            } else {
                out.push_str("{{");
                out.push_str(raw_key);
                out.push_str("}}");
            }
            rest = &after_open[end + 2..];
        } else {
            out.push_str("{{");
            rest = after_open;
        }
    }
    out.push_str(rest);
    out
}

/// Parses CSV table text into [`BatchVariableRow`] entries.
///
/// The first row must be a header containing `device_serial` (or `serial` / `deviceId`)
/// plus zero or more variable columns.
pub fn parse_batch_csv(csv: &str) -> Result<Vec<BatchVariableRow>> {
    let records = parse_csv_records(csv)?;
    let mut iter = records.into_iter().filter(|r| !r.iter().all(|c| c.trim().is_empty()));
    let Some(header) = iter.next() else {
        return Ok(Vec::new());
    };

    let headers: Vec<String> = header.into_iter().map(|h| h.trim().to_string()).collect();
    let serial_idx = headers
        .iter()
        .position(|h| matches!(h.as_str(), "device_serial" | "serial" | "deviceId"))
        .ok_or_else(|| {
            AutomationError::Workflow(
                "CSV header must include a 'device_serial' (or 'serial' / 'deviceId') column"
                    .to_string(),
            )
        })?;

    let mut rows = Vec::new();
    for (row_num, record) in iter.enumerate() {
        let serial = record
            .get(serial_idx)
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        if serial.is_empty() {
            return Err(AutomationError::Workflow(format!(
                "CSV row {} has empty device serial",
                row_num + 2
            )));
        }
        let mut vars = HashMap::new();
        for (idx, col_name) in headers.iter().enumerate() {
            if idx == serial_idx || col_name.is_empty() {
                continue;
            }
            let val = record.get(idx).cloned().unwrap_or_default();
            vars.insert(col_name.clone(), val);
        }
        rows.push(BatchVariableRow {
            device_serial: serial,
            vars,
        });
    }

    Ok(rows)
}

/// Exports [`BatchVariableRow`] entries as a deterministic RFC-4180 CSV table.
pub fn export_batch_csv(rows: &[BatchVariableRow]) -> String {
    let mut keys = BTreeSet::new();
    for row in rows {
        for k in row.vars.keys() {
            keys.insert(k.as_str());
        }
    }

    let mut out = String::new();
    out.push_str("device_serial");
    for k in &keys {
        out.push(',');
        out.push_str(&csv_escape(k));
    }
    out.push('\n');

    for row in rows {
        out.push_str(&csv_escape(&row.device_serial));
        for k in &keys {
            out.push(',');
            if let Some(val) = row.vars.get(*k) {
                out.push_str(&csv_escape(val));
            }
        }
        out.push('\n');
    }

    out
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        let escaped = field.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        field.to_string()
    }
}

fn parse_csv_records(input: &str) -> Result<Vec<Vec<String>>> {
    let mut records = Vec::new();
    let mut current_row = Vec::new();
    let mut current_field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current_field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current_field.push(c);
            }
        } else {
            match c {
                '"' if current_field.is_empty() => {
                    in_quotes = true;
                }
                ',' => {
                    current_row.push(std::mem::take(&mut current_field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    current_row.push(std::mem::take(&mut current_field));
                    records.push(std::mem::take(&mut current_row));
                }
                '\n' => {
                    current_row.push(std::mem::take(&mut current_field));
                    records.push(std::mem::take(&mut current_row));
                }
                other => current_field.push(other),
            }
        }
    }

    if in_quotes {
        return Err(AutomationError::Workflow(
            "unterminated quoted field in CSV".to_string(),
        ));
    }

    if !current_field.is_empty() || !current_row.is_empty() {
        current_row.push(current_field);
        records.push(current_row);
    }

    Ok(records)
}
