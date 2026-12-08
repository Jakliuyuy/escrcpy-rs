use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Local;
use escrcpy_adb::AdbClient;
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::{
    AutomationError, BatchVariableRow, Result, UiSelector, VariableContext, Workflow,
    WorkflowEvent, WorkflowStep, find_ui_node, match_template_base64,
};

/// Pause / resume / cancel controller for workflow execution.
#[derive(Debug, Clone)]
pub struct ExecutionControl {
    pub cancel: CancellationToken,
    pause_tx: Arc<watch::Sender<bool>>,
    pause_rx: watch::Receiver<bool>,
}

impl ExecutionControl {
    pub fn new(cancel: CancellationToken) -> Self {
        let (pause_tx, pause_rx) = watch::channel(false);
        Self {
            cancel,
            pause_tx: Arc::new(pause_tx),
            pause_rx,
        }
    }

    pub fn pause(&self) {
        let _ = self.pause_tx.send(true);
    }

    pub fn resume(&self) {
        let _ = self.pause_tx.send(false);
    }

    pub fn is_paused(&self) -> bool {
        *self.pause_rx.borrow()
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Default for ExecutionControl {
    fn default() -> Self {
        Self::new(CancellationToken::new())
    }
}

/// Concurrent multi-device batch workflow executor.
pub struct BatchRunner;

impl BatchRunner {
    /// Executes `workflow` across `targets`, bounding concurrent devices with
    /// `tokio::sync::Semaphore(concurrency_limit.max(1))` and streaming [`WorkflowEvent`]s.
    pub async fn run(
        adb: Arc<AdbClient>,
        workflow: Workflow,
        targets: Vec<BatchVariableRow>,
        concurrency_limit: usize,
        cancel: CancellationToken,
        events: mpsc::UnboundedSender<WorkflowEvent>,
    ) {
        let control = ExecutionControl::new(cancel);
        Self::run_with_control(adb, workflow, targets, concurrency_limit, control, events).await;
    }

    /// Executes `workflow` across `targets` with pause/resume and cancellation support.
    pub async fn run_with_control(
        adb: Arc<AdbClient>,
        workflow: Workflow,
        targets: Vec<BatchVariableRow>,
        concurrency_limit: usize,
        control: ExecutionControl,
        events: mpsc::UnboundedSender<WorkflowEvent>,
    ) {
        let limit = concurrency_limit.max(1);
        let semaphore = Arc::new(Semaphore::new(limit));
        let workflow = Arc::new(workflow);
        let mut join_set = JoinSet::new();

        for row in targets {
            let sem = Arc::clone(&semaphore);
            let adb = Arc::clone(&adb);
            let wf = Arc::clone(&workflow);
            let ctrl = control.clone();
            let tx = events.clone();

            join_set.spawn(async move {
                let permit = tokio::select! {
                    p = sem.acquire_owned() => match p {
                        Ok(permit) => permit,
                        Err(_) => return,
                    },
                    _ = ctrl.cancel.cancelled() => {
                        let _ = tx.send(WorkflowEvent::Started {
                            serial: row.device_serial.clone(),
                            workflow_id: wf.id.clone(),
                        });
                        let _ = tx.send(WorkflowEvent::Finished {
                            serial: row.device_serial,
                            workflow_id: wf.id.clone(),
                            ok: false,
                            error: Some(AutomationError::Cancelled.to_string()),
                        });
                        return;
                    }
                };

                let _permit = permit;
                let _ = execute_workflow_with_control(
                    &adb,
                    &row.device_serial,
                    &wf,
                    row.vars,
                    ctrl,
                    Some(&tx),
                )
                .await;
            });
        }

        while join_set.join_next().await.is_some() {}
    }
}

/// Executes a workflow on a single device with `CancellationToken` support.
pub async fn execute_workflow(
    adb: &AdbClient,
    serial: &str,
    workflow: &Workflow,
    device_vars: HashMap<String, String>,
    cancel: CancellationToken,
    events: Option<&mpsc::UnboundedSender<WorkflowEvent>>,
) -> Result<()> {
    execute_workflow_with_control(
        adb,
        serial,
        workflow,
        device_vars,
        ExecutionControl::new(cancel),
        events,
    )
    .await
}

/// Executes a workflow on a single device with pause/resume + cancellation support.
pub async fn execute_workflow_with_control(
    adb: &AdbClient,
    serial: &str,
    workflow: &Workflow,
    device_vars: HashMap<String, String>,
    control: ExecutionControl,
    events: Option<&mpsc::UnboundedSender<WorkflowEvent>>,
) -> Result<()> {
    if let Some(tx) = events {
        let _ = tx.send(WorkflowEvent::Started {
            serial: serial.to_string(),
            workflow_id: workflow.id.clone(),
        });
    }

    let mut state = RunState {
        adb,
        serial,
        ctx: VariableContext::new(serial, workflow.variables.clone(), device_vars),
        step_counter: 0,
        cancel: &control.cancel,
        pause_rx: control.pause_rx.clone(),
        events,
    };

    let res = execute_steps(&mut state, &workflow.steps).await;

    if let Some(tx) = events {
        let _ = tx.send(WorkflowEvent::Finished {
            serial: serial.to_string(),
            workflow_id: workflow.id.clone(),
            ok: res.is_ok(),
            error: res.as_ref().err().map(|e| e.to_string()),
        });
    }

    res
}

struct RunState<'a> {
    adb: &'a AdbClient,
    serial: &'a str,
    ctx: VariableContext,
    step_counter: usize,
    cancel: &'a CancellationToken,
    pause_rx: watch::Receiver<bool>,
    events: Option<&'a mpsc::UnboundedSender<WorkflowEvent>>,
}

fn execute_steps<'a, 'r>(
    state: &'a mut RunState<'r>,
    steps: &'a [WorkflowStep],
) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        for step in steps {
            wait_if_paused_or_cancelled(state.cancel, &mut state.pause_rx).await?;
            let current_idx = state.step_counter;
            state.step_counter += 1;
            state.ctx.step_index = current_idx;

            let adb = state.adb;
            let serial = state.serial;
            let events = state.events;

            match step {
                WorkflowStep::Tap { x, y } => {
                    let xi = parse_coord(&state.ctx.interpolate(x))?;
                    let yi = parse_coord(&state.ctx.interpolate(y))?;
                    emit_progress(events, serial, current_idx, format!("tap ({xi}, {yi})"));
                    adb.shell_exec(serial, &format!("input tap {xi} {yi}"))
                        .await?;
                }
                WorkflowStep::Swipe {
                    x1,
                    y1,
                    x2,
                    y2,
                    duration_ms,
                } => {
                    let x1i = parse_coord(&state.ctx.interpolate(x1))?;
                    let y1i = parse_coord(&state.ctx.interpolate(y1))?;
                    let x2i = parse_coord(&state.ctx.interpolate(x2))?;
                    let y2i = parse_coord(&state.ctx.interpolate(y2))?;
                    emit_progress(
                        events,
                        serial,
                        current_idx,
                        format!("swipe ({x1i},{y1i}) -> ({x2i},{y2i}) in {duration_ms}ms"),
                    );
                    adb.shell_exec(
                        serial,
                        &format!("input swipe {x1i} {y1i} {x2i} {y2i} {duration_ms}"),
                    )
                    .await?;
                }
                WorkflowStep::Keycode { keycode } => {
                    emit_progress(events, serial, current_idx, format!("keyevent {keycode}"));
                    adb.shell_exec(serial, &format!("input keyevent {keycode}"))
                        .await?;
                }
                WorkflowStep::TextInput { text } => {
                    let resolved = state.ctx.interpolate(text);
                    emit_progress(
                        events,
                        serial,
                        current_idx,
                        format!("text input ({} chars)", resolved.len()),
                    );
                    let encoded = encode_adb_input_text(&resolved);
                    adb.shell_exec(serial, &format!("input text {encoded}"))
                        .await?;
                }
                WorkflowStep::Shell { command } => {
                    let resolved = state.ctx.interpolate(command);
                    emit_progress(events, serial, current_idx, format!("shell: {resolved}"));
                    adb.shell_exec(serial, &resolved).await?;
                }
                WorkflowStep::LaunchApp {
                    package,
                    force_stop,
                } => {
                    let pkg = state.ctx.interpolate(package);
                    if *force_stop {
                        adb.force_stop_package(serial, &pkg).await?;
                    }
                    emit_progress(events, serial, current_idx, format!("launch {pkg}"));
                    if pkg.contains('/') {
                        adb.shell_exec(serial, &format!("am start -n {}", shell_quote(&pkg)))
                            .await?;
                    } else {
                        adb.shell_exec(
                            serial,
                            &format!(
                                "monkey -p {} -c android.intent.category.LAUNCHER 1",
                                shell_quote(&pkg)
                            ),
                        )
                        .await?;
                    }
                }
                WorkflowStep::ForceStopApp { package } => {
                    let pkg = state.ctx.interpolate(package);
                    emit_progress(events, serial, current_idx, format!("force-stop {pkg}"));
                    adb.force_stop_package(serial, &pkg).await?;
                }
                WorkflowStep::InstallApk { apk_path } => {
                    let resolved = state.ctx.interpolate(&apk_path.to_string_lossy());
                    emit_progress(events, serial, current_idx, format!("install APK {resolved}"));
                    adb.install_apk(serial, Path::new(&resolved)).await?;
                }
                WorkflowStep::Wait { ms } => {
                    emit_progress(events, serial, current_idx, format!("wait {ms}ms"));
                    sleep_cancellable(Duration::from_millis(*ms), state.cancel).await?;
                }
                WorkflowStep::Screenshot { save_dir } => {
                    let dir = resolve_save_dir(save_dir.as_deref(), &state.ctx);
                    tokio::fs::create_dir_all(&dir).await?;
                    let png = adb.screencap_png(serial).await?;
                    let filename = format!(
                        "screenshot_{}_{}.png",
                        sanitize_filename(serial),
                        Local::now().format("%Y%m%d_%H%M%S_%3f")
                    );
                    let dest = dir.join(filename);
                    tokio::fs::write(&dest, &png).await?;
                    emit_progress(
                        events,
                        serial,
                        current_idx,
                        format!("screenshot saved to {}", dest.display()),
                    );
                }
                WorkflowStep::Record {
                    duration_secs,
                    save_dir,
                } => {
                    let dir = resolve_save_dir(save_dir.as_deref(), &state.ctx);
                    tokio::fs::create_dir_all(&dir).await?;
                    let ts = Local::now().format("%Y%m%d_%H%M%S_%3f").to_string();
                    let remote_mp4 = format!(
                        "/data/local/tmp/.escrcpy_rec_{}_{}.mp4",
                        sanitize_filename(serial),
                        ts
                    );
                    let secs = (*duration_secs).clamp(1, 180);
                    emit_progress(
                        events,
                        serial,
                        current_idx,
                        format!("recording screen for {secs}s"),
                    );

                    let rec_cmd = format!(
                        "screenrecord --time-limit {secs} {}",
                        shell_quote(&remote_mp4)
                    );
                    let rec_res = tokio::select! {
                        r = adb.shell_exec(serial, &rec_cmd) => r,
                        _ = state.cancel.cancelled() => {
                            let _ = adb.shell_exec(serial, "pkill -INT screenrecord").await;
                            let _ = adb.sync_remove(serial, &remote_mp4, false).await;
                            return Err(AutomationError::Cancelled);
                        }
                    };
                    if let Err(err) = rec_res {
                        let _ = adb.sync_remove(serial, &remote_mp4, false).await;
                        return Err(err.into());
                    }

                    let local_mp4 =
                        dir.join(format!("record_{}_{}.mp4", sanitize_filename(serial), ts));
                    let pull_res = adb
                        .sync_pull(
                            serial,
                            &remote_mp4,
                            &local_mp4,
                            None,
                            state.cancel.clone(),
                        )
                        .await;
                    let _ = adb.sync_remove(serial, &remote_mp4, false).await;
                    pull_res?;

                    emit_progress(
                        events,
                        serial,
                        current_idx,
                        format!("recording saved to {}", local_mp4.display()),
                    );
                }
                WorkflowStep::UiAutomatorFind {
                    selector,
                    timeout_ms,
                    on_found,
                    on_missing,
                } => {
                    let resolved_selector = UiSelector {
                        text: selector.text.as_deref().map(|s| state.ctx.interpolate(s)),
                        text_contains: selector
                            .text_contains
                            .as_deref()
                            .map(|s| state.ctx.interpolate(s)),
                        resource_id: selector
                            .resource_id
                            .as_deref()
                            .map(|s| state.ctx.interpolate(s)),
                        class_name: selector
                            .class_name
                            .as_deref()
                            .map(|s| state.ctx.interpolate(s)),
                        content_desc: selector
                            .content_desc
                            .as_deref()
                            .map(|s| state.ctx.interpolate(s)),
                        index: selector.index,
                    };
                    let deadline = Instant::now() + Duration::from_millis(*timeout_ms);
                    let mut matched_node = None;

                    loop {
                        wait_if_paused_or_cancelled(state.cancel, &mut state.pause_rx).await?;
                        if let Some(node) = find_ui_node(adb, serial, &resolved_selector).await? {
                            matched_node = Some(node);
                            break;
                        }
                        if Instant::now() >= deadline {
                            break;
                        }
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        sleep_cancellable(remaining.min(Duration::from_millis(250)), state.cancel)
                            .await?;
                    }

                    if let Some(node) = matched_node {
                        let (cx, cy) = node.center();
                        state.ctx.set_match_point(cx, cy);
                        emit_progress(
                            events,
                            serial,
                            current_idx,
                            format!("uiautomator matched at ({cx}, {cy})"),
                        );
                        execute_steps(state, on_found).await?;
                    } else {
                        emit_progress(
                            events,
                            serial,
                            current_idx,
                            "uiautomator selector not found (running on_missing)".to_string(),
                        );
                        execute_steps(state, on_missing).await?;
                    }
                }
                WorkflowStep::ImageTemplateMatch {
                    template_png_base64,
                    roi,
                    threshold,
                    follow_match_point,
                    on_found,
                    on_missing,
                } => {
                    let png = adb.screencap_png(serial).await?;
                    let matched =
                        match_template_base64(&png, template_png_base64, *roi, *threshold)?;
                    if let Some(res) = matched {
                        let cx = (res.x + res.width / 2) as i32;
                        let cy = (res.y + res.height / 2) as i32;
                        state.ctx.set_match_point(cx, cy);
                        emit_progress(
                            events,
                            serial,
                            current_idx,
                            format!("template matched at ({cx}, {cy}) score={:.4}", res.score),
                        );
                        if *follow_match_point && on_found.is_empty() {
                            adb.shell_exec(serial, &format!("input tap {cx} {cy}"))
                                .await?;
                        } else {
                            execute_steps(state, on_found).await?;
                        }
                    } else {
                        emit_progress(
                            events,
                            serial,
                            current_idx,
                            "template not matched (running on_missing)".to_string(),
                        );
                        execute_steps(state, on_missing).await?;
                    }
                }
                WorkflowStep::Loop { count, steps: body } => {
                    emit_progress(events, serial, current_idx, format!("loop x{count}"));
                    for _ in 0..*count {
                        wait_if_paused_or_cancelled(state.cancel, &mut state.pause_rx).await?;
                        execute_steps(state, body).await?;
                    }
                }
            }
        }
        Ok(())
    })
}

async fn wait_if_paused_or_cancelled(
    cancel: &CancellationToken,
    pause_rx: &mut watch::Receiver<bool>,
) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(AutomationError::Cancelled);
    }
    while *pause_rx.borrow() {
        tokio::select! {
            res = pause_rx.changed() => {
                if res.is_err() {
                    break;
                }
            }
            _ = cancel.cancelled() => {
                return Err(AutomationError::Cancelled);
            }
        }
    }
    if cancel.is_cancelled() {
        return Err(AutomationError::Cancelled);
    }
    Ok(())
}

async fn sleep_cancellable(duration: Duration, cancel: &CancellationToken) -> Result<()> {
    if duration.is_zero() {
        return if cancel.is_cancelled() {
            Err(AutomationError::Cancelled)
        } else {
            Ok(())
        };
    }
    tokio::select! {
        _ = tokio::time::sleep(duration) => Ok(()),
        _ = cancel.cancelled() => Err(AutomationError::Cancelled),
    }
}

fn emit_progress(
    events: Option<&mpsc::UnboundedSender<WorkflowEvent>>,
    serial: &str,
    step_index: usize,
    message: String,
) {
    if let Some(tx) = events {
        let _ = tx.send(WorkflowEvent::StepProgress {
            serial: serial.to_string(),
            step_index,
            message,
        });
    }
}

fn parse_coord(raw: &str) -> Result<i32> {
    let trimmed = raw.trim();
    if let Ok(v) = trimmed.parse::<i32>() {
        return Ok(v);
    }
    if let Ok(f) = trimmed.parse::<f64>()
        && f.is_finite()
    {
        return Ok(f.round() as i32);
    }
    Err(AutomationError::Workflow(format!(
        "invalid coordinate value '{trimmed}'"
    )))
}

fn resolve_save_dir(save_dir: Option<&Path>, ctx: &VariableContext) -> PathBuf {
    match save_dir {
        Some(p) => {
            let resolved = ctx.interpolate(&p.to_string_lossy());
            let trimmed = resolved.trim();
            if trimmed.is_empty() {
                std::env::temp_dir()
            } else {
                PathBuf::from(trimmed)
            }
        }
        None => std::env::temp_dir(),
    }
}

fn sanitize_filename(raw: &str) -> String {
    raw.chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => c,
            _ => '_',
        })
        .collect()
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

fn encode_adb_input_text(text: &str) -> String {
    let replaced = text.replace(' ', "%s");
    shell_quote(&replaced)
}
