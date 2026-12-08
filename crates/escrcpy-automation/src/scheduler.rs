use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Local};
use cron::Schedule;
use escrcpy_adb::AdbClient;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::{AutomationError, BatchRunner, BatchVariableRow, Result, Workflow, WorkflowEvent};

struct ScheduledJob {
    workflow_name: String,
    cron_expr: String,
    cancel: CancellationToken,
}

/// Cron-based workflow scheduler backed by `cron::Schedule` and a `tokio` timer loop.
#[derive(Clone, Default)]
pub struct CronScheduler {
    jobs: Arc<Mutex<HashMap<String, ScheduledJob>>>,
    root_cancel: CancellationToken,
}

impl CronScheduler {
    pub fn new() -> Self {
        Self {
            jobs: Arc::new(Mutex::new(HashMap::new())),
            root_cancel: CancellationToken::new(),
        }
    }

    /// Parses a cron expression (supporting both 5-field Unix cron and 6/7-field `cron` expressions).
    pub fn parse_schedule(expr: &str) -> Result<Schedule> {
        let normalized = normalize_cron_expr(expr)?;
        Schedule::from_str(&normalized)
            .map_err(|e| AutomationError::Cron(format!("invalid cron '{expr}': {e}")))
    }

    /// Computes the next local trigger timestamp strictly after `after`.
    pub fn next_trigger_after(
        expr: &str,
        after: DateTime<Local>,
    ) -> Result<Option<DateTime<Local>>> {
        let schedule = Self::parse_schedule(expr)?;
        Ok(schedule.after(&after).next())
    }

    /// Registers (or replaces) a scheduled workflow job on the background `tokio` loop.
    pub fn register(
        &self,
        workflow: Workflow,
        targets: Vec<BatchVariableRow>,
        adb: Arc<AdbClient>,
        concurrency_limit: usize,
        events: mpsc::UnboundedSender<WorkflowEvent>,
    ) -> Result<()> {
        let cron_expr = workflow
            .cron
            .clone()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                AutomationError::Cron(format!(
                    "workflow '{}' has no cron expression configured",
                    workflow.id
                ))
            })?;

        let schedule = Self::parse_schedule(&cron_expr)?;
        let job_cancel = self.root_cancel.child_token();

        {
            let mut guard = self
                .jobs
                .lock()
                .map_err(|_| AutomationError::Cron("scheduler mutex poisoned".to_string()))?;
            if let Some(prev) = guard.remove(&workflow.id) {
                prev.cancel.cancel();
            }
            guard.insert(
                workflow.id.clone(),
                ScheduledJob {
                    workflow_name: workflow.name.clone(),
                    cron_expr: cron_expr.clone(),
                    cancel: job_cancel.clone(),
                },
            );
        }

        let wf_id = workflow.id.clone();
        let jobs = Arc::clone(&self.jobs);

        tokio::spawn(async move {
            loop {
                let now = Local::now();
                let Some(next_at) = schedule.after(&now).next() else {
                    debug!(workflow_id = %wf_id, "cron schedule has no upcoming triggers");
                    break;
                };

                let delay = (next_at - now)
                    .to_std()
                    .unwrap_or_else(|_| std::time::Duration::from_millis(0));
                debug!(
                    workflow_id = %wf_id,
                    next_at = %next_at,
                    "cron job armed"
                );

                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = job_cancel.cancelled() => {
                        debug!(workflow_id = %wf_id, "cron job cancelled before trigger");
                        break;
                    }
                }

                if job_cancel.is_cancelled() {
                    break;
                }

                BatchRunner::run(
                    Arc::clone(&adb),
                    workflow.clone(),
                    targets.clone(),
                    concurrency_limit,
                    job_cancel.clone(),
                    events.clone(),
                )
                .await;
            }

            if let Ok(mut guard) = jobs.lock()
                && let Some(entry) = guard.get(&wf_id)
                && entry.cancel.is_cancelled()
            {
                guard.remove(&wf_id);
            }
        });

        Ok(())
    }

    /// Unregisters and cancels a scheduled workflow by `workflow_id`.
    pub fn unregister(&self, workflow_id: &str) -> bool {
        match self.jobs.lock() {
            Ok(mut guard) => {
                if let Some(job) = guard.remove(workflow_id) {
                    job.cancel.cancel();
                    true
                } else {
                    false
                }
            }
            Err(e) => {
                warn!("scheduler mutex poisoned during unregister: {e}");
                false
            }
        }
    }

    /// Returns `(workflow_id, workflow_name, cron_expr)` for all active scheduled jobs.
    pub fn list_registered(&self) -> Vec<(String, String, String)> {
        match self.jobs.lock() {
            Ok(guard) => guard
                .iter()
                .map(|(id, job)| (id.clone(), job.workflow_name.clone(), job.cron_expr.clone()))
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Cancels and clears all scheduled jobs.
    pub fn shutdown(&self) {
        self.root_cancel.cancel();
        if let Ok(mut guard) = self.jobs.lock() {
            for (_, job) in guard.drain() {
                job.cancel.cancel();
            }
        }
    }
}

impl Drop for CronScheduler {
    fn drop(&mut self) {
        // Only cancel if this is the final strong reference to the job map.
        if Arc::strong_count(&self.jobs) == 1 {
            self.shutdown();
        }
    }
}

fn normalize_cron_expr(expr: &str) -> Result<String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    match fields.len() {
        // Standard 5-field Unix cron: `min hour dom month dow` -> `0 min hour dom month dow *`
        5 => Ok(format!("0 {} *", fields.join(" "))),
        6 | 7 => Ok(fields.join(" ")),
        other => Err(AutomationError::Cron(format!(
            "expected 5, 6, or 7 cron fields, got {other} in '{expr}'"
        ))),
    }
}
