use escrcpy_automation::WorkflowStep;
use iced::alignment::Vertical;
use iced::widget::{column, container, pick_list, row, scrollable, text, text_input};
use iced::{Element, Length, Padding};

use crate::state::{AppState, Message, StepDraftKind};
use crate::theme::{self, ApplePalette, FONT_MONO, FONT_REGULAR, FONT_SEMIBOLD};
use crate::ui;

pub fn view<'a>(state: &'a AppState, p: ApplePalette) -> Element<'a, Message> {
    let wf_names: Vec<String> = state
        .workflows
        .iter()
        .enumerate()
        .map(|(i, w)| format!("{}. {}", i + 1, w.name))
        .collect();
    let current_wf = state.workflows.get(state.active_workflow_idx);
    let current_wf_label = wf_names.get(state.active_workflow_idx).cloned();

    let is_paused = state
        .automation_control
        .as_ref()
        .is_some_and(|c| c.is_paused());

    let top_card = ui::card(
        p,
        column![
            row![
                ui::section_header(p, state.t("automation.title")),
                pick_list(wf_names, current_wf_label, move |sel| {
                    let idx = sel
                        .split('.')
                        .next()
                        .and_then(|n| n.trim().parse::<usize>().ok())
                        .unwrap_or(1)
                        .saturating_sub(1);
                    Message::SelectWorkflow(idx)
                })
                .padding(Padding::from([5, 10]))
                .text_size(12)
                .style(theme::pick_list_style(p)),
                ui::secondary_btn(p, "New", Some(Message::NewWorkflow)),
                ui::secondary_btn(
                    p,
                    "Delete",
                    if state.workflows.len() > 1 {
                        Some(Message::DeleteWorkflow(state.active_workflow_idx))
                    } else {
                        None
                    },
                ),
                iced::widget::space::horizontal(),
                if state.automation_running {
                    row![
                        ui::secondary_btn(
                            p,
                            if is_paused { "Resume" } else { "Pause" },
                            Some(Message::TogglePauseAutomation),
                        ),
                        ui::destructive_btn(
                            p,
                            state.t("automation.stop"),
                            Some(Message::AbortAutomation),
                        ),
                    ]
                    .spacing(6)
                    .into()
                } else {
                    Element::from(ui::primary_btn(
                        p,
                        state.t("automation.run"),
                        Some(Message::RunAutomationWorkflow),
                    ))
                },
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text_input(
                    "Workflow name",
                    current_wf.map(|w| w.name.as_str()).unwrap_or("")
                )
                .on_input(Message::WorkflowNameChanged)
                .padding(Padding::from([6, 10]))
                .size(12)
                .style(theme::input_style(p))
                .width(Length::FillPortion(1)),
                text_input("Workflow JSON path...", &state.workflow_json_path)
                    .on_input(Message::WorkflowJsonPathChanged)
                    .padding(Padding::from([6, 10]))
                    .font(FONT_MONO)
                    .size(11)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(2)),
                ui::secondary_btn(
                    p,
                    state.t("common.export"),
                    Some(Message::ExportWorkflowJson),
                ),
                ui::secondary_btn(
                    p,
                    state.t("common.import"),
                    Some(Message::ImportWorkflowJson),
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ]
        .spacing(10),
    );

    // Step Builder Card
    let step_kinds = vec![
        "Tap",
        "Swipe",
        "Wait",
        "Shell",
        "TextInput",
        "Keycode",
        "LaunchApp",
        "Screenshot",
    ];
    let selected_kind = match state.step_draft_kind {
        StepDraftKind::Tap => "Tap",
        StepDraftKind::Swipe => "Swipe",
        StepDraftKind::Wait => "Wait",
        StepDraftKind::Shell => "Shell",
        StepDraftKind::TextInput => "TextInput",
        StepDraftKind::Keycode => "Keycode",
        StepDraftKind::LaunchApp => "LaunchApp",
        StepDraftKind::Screenshot => "Screenshot",
    };

    let builder_inputs: Element<'a, Message> = match state.step_draft_kind {
        StepDraftKind::Tap => row![
            text_input("X (or {{matchX}})", &state.step_draft_x)
                .on_input(Message::StepDraftXChanged)
                .padding(Padding::from([6, 10]))
                .size(12)
                .style(theme::input_style(p)),
            text_input("Y (or {{matchY}})", &state.step_draft_y)
                .on_input(Message::StepDraftYChanged)
                .padding(Padding::from([6, 10]))
                .size(12)
                .style(theme::input_style(p)),
        ]
        .spacing(6)
        .into(),
        StepDraftKind::Swipe => row![
            text_input("x1", &state.step_draft_x)
                .on_input(Message::StepDraftXChanged)
                .padding(Padding::from([6, 8]))
                .size(12)
                .style(theme::input_style(p)),
            text_input("y1", &state.step_draft_y)
                .on_input(Message::StepDraftYChanged)
                .padding(Padding::from([6, 8]))
                .size(12)
                .style(theme::input_style(p)),
            text_input("x2", &state.step_draft_x2)
                .on_input(Message::StepDraftX2Changed)
                .padding(Padding::from([6, 8]))
                .size(12)
                .style(theme::input_style(p)),
            text_input("y2", &state.step_draft_y2)
                .on_input(Message::StepDraftY2Changed)
                .padding(Padding::from([6, 8]))
                .size(12)
                .style(theme::input_style(p)),
            text_input("ms", &state.step_draft_wait_ms)
                .on_input(Message::StepDraftWaitChanged)
                .padding(Padding::from([6, 8]))
                .size(12)
                .style(theme::input_style(p)),
        ]
        .spacing(6)
        .into(),
        StepDraftKind::Wait => text_input("Wait ms", &state.step_draft_wait_ms)
            .on_input(Message::StepDraftWaitChanged)
            .padding(Padding::from([6, 10]))
            .size(12)
            .style(theme::input_style(p))
            .into(),
        StepDraftKind::Shell
        | StepDraftKind::TextInput
        | StepDraftKind::Keycode
        | StepDraftKind::LaunchApp => text_input(
            "Command / Text / Keycode / Package (supports {{deviceId}}, {{date}}, {{timestamp}}, {{matchX}})",
            &state.step_draft_arg,
        )
        .on_input(Message::StepDraftArgChanged)
        .padding(Padding::from([6, 10]))
        .size(12)
        .style(theme::input_style(p))
        .into(),
        StepDraftKind::Screenshot => text("Saves PNG to default save dir")
            .font(FONT_REGULAR)
            .size(12)
            .color(p.secondary_label)
            .into(),
    };

    let mut steps_list = column![].spacing(4);
    if let Some(wf) = current_wf {
        for (idx, step) in wf.steps.iter().enumerate() {
            steps_list = steps_list.push(ui::inset_card(
                p,
                row![
                    text(format!("#{}", idx + 1))
                        .font(FONT_MONO)
                        .size(11)
                        .color(p.accent),
                    text(describe_step(step))
                        .font(FONT_MONO)
                        .size(11)
                        .color(p.label)
                        .width(Length::Fill),
                    ui::destructive_btn(
                        p,
                        "Remove",
                        Some(Message::RemoveWorkflowStep(idx)),
                    ),
                ]
                .spacing(8)
                .align_y(Vertical::Center),
            ));
        }
    }

    let builder_card = ui::card(
        p,
        column![
            ui::section_header(p, "Workflow Steps & Magic Variables ({{deviceId}}, {{date}}, {{matchX}})"),
            row![
                pick_list(step_kinds, Some(selected_kind), |s| {
                    Message::StepDraftKindChanged(match s {
                        "Swipe" => StepDraftKind::Swipe,
                        "Wait" => StepDraftKind::Wait,
                        "Shell" => StepDraftKind::Shell,
                        "TextInput" => StepDraftKind::TextInput,
                        "Keycode" => StepDraftKind::Keycode,
                        "LaunchApp" => StepDraftKind::LaunchApp,
                        "Screenshot" => StepDraftKind::Screenshot,
                        _ => StepDraftKind::Tap,
                    })
                })
                .padding(Padding::from([6, 10]))
                .text_size(12)
                .style(theme::pick_list_style(p)),
                container(builder_inputs).width(Length::Fill),
                ui::primary_btn(p, "Add Step", Some(Message::AddWorkflowStep)),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            steps_list,
        ]
        .spacing(8),
    );

    // UIAutomator Picker + Pure-Rust Template Match Card
    let mut ui_nodes_col = column![].spacing(4);
    for node in state.ui_nodes.iter().take(25) {
        let (cx, cy) = node.center();
        let label = if !node.text.is_empty() {
            node.text.clone()
        } else if !node.content_desc.is_empty() {
            node.content_desc.clone()
        } else {
            node.resource_id.clone()
        };
        ui_nodes_col = ui_nodes_col.push(
            row![
                text(format!(
                    "[{cx}, {cy}] {} ({})",
                    label, node.class_name
                ))
                .font(FONT_MONO)
                .size(11)
                .color(p.label)
                .width(Length::Fill),
                ui::secondary_btn(p, "Pick Tap", Some(Message::PickUiNode(node.clone()))),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        );
    }

    let vision_card = ui::card(
        p,
        column![
            row![
                ui::section_header(p, "UIAutomator XML Picker & Pure-Rust NCC Template Matcher"),
                iced::widget::space::horizontal(),
                ui::secondary_btn(
                    p,
                    if state.ui_dump_loading {
                        "Dumping..."
                    } else {
                        "Dump UI Hierarchy"
                    },
                    if state.ui_dump_loading {
                        None
                    } else {
                        Some(Message::DumpUiHierarchy)
                    },
                ),
            ]
            .align_y(Vertical::Center),
            if state.ui_nodes.is_empty() {
                Element::from(ui::sublabel(
                    p,
                    "Click 'Dump UI Hierarchy' to inspect live Android UI nodes and fill Tap coordinates.",
                ))
            } else {
                ui::inset_card(p, ui_nodes_col)
            },
            ui::hairline_h(p),
            row![
                text_input("Template PNG base64...", &state.template_b64_input)
                    .on_input(Message::TemplateB64Changed)
                    .padding(Padding::from([6, 10]))
                    .font(FONT_MONO)
                    .size(11)
                    .style(theme::input_style(p))
                    .width(Length::FillPortion(2)),
                text_input("Threshold (0.85)", &state.template_threshold_input)
                    .on_input(Message::TemplateThresholdChanged)
                    .padding(Padding::from([6, 8]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::Fixed(100.0)),
                text_input("ROI x,y,w,h", &state.template_roi_input)
                    .on_input(Message::TemplateRoiChanged)
                    .padding(Padding::from([6, 8]))
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::Fixed(130.0)),
                ui::secondary_btn(p, "Test Match", Some(Message::TestTemplateMatch)),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            if let Some(res) = &state.template_match_result {
                text(res).font(FONT_MONO).size(11).color(p.accent)
            } else {
                text("NCC 2x pyramid matcher ready")
                    .font(FONT_REGULAR)
                    .size(11)
                    .color(p.tertiary_label)
            },
        ]
        .spacing(8),
    );

    // Cron & Batch CSV & Execution Logs Card
    let active_jobs = state.cron_scheduler.list_registered();
    let mut jobs_col = column![].spacing(4);
    for (id, name, expr) in active_jobs {
        jobs_col = jobs_col.push(
            row![
                text(format!("{name} [{expr}]"))
                    .font(FONT_MONO)
                    .size(11)
                    .color(p.label)
                    .width(Length::Fill),
                ui::destructive_btn(p, "Unregister", Some(Message::UnregisterCronJob(id))),
            ]
            .align_y(Vertical::Center),
        );
    }

    let mut logs_col = column![].spacing(3);
    for l in state.automation_logs.iter().rev().take(40) {
        logs_col = logs_col.push(
            text(l)
                .font(FONT_MONO)
                .size(11)
                .color(p.secondary_label),
        );
    }

    let batch_cron_card = ui::card(
        p,
        column![
            ui::section_header(p, "Cron Schedule & Batch CSV Variables"),
            row![
                text_input("Cron (e.g. */5 * * * *)", &state.cron_expr_input)
                    .on_input(Message::CronExprChanged)
                    .padding(Padding::from([6, 10]))
                    .font(FONT_MONO)
                    .size(12)
                    .style(theme::input_style(p))
                    .width(Length::Fill),
                ui::secondary_btn(p, state.t("automation.cron"), Some(Message::RegisterCronJob)),
            ]
            .spacing(8),
            jobs_col,
            text_input(
                "CSV batch rows (device_serial,var1,...)",
                &state.batch_csv_text
            )
            .on_input(Message::BatchCsvChanged)
            .padding(Padding::from([6, 10]))
            .font(FONT_MONO)
            .size(11)
            .style(theme::input_style(p)),
            ui::hairline_h(p),
            text("Batch Execution Logs")
                .font(FONT_SEMIBOLD)
                .size(12)
                .color(p.label),
            ui::inset_card(p, logs_col),
        ]
        .spacing(8),
    );

    scrollable(
        column![top_card, builder_card, vision_card, batch_cron_card]
            .spacing(12)
            .padding(Padding {
                top: 0.0,
                right: 4.0,
                bottom: 24.0,
                left: 0.0,
            }),
    )
    .height(Length::Fill)
    .style(theme::scrollable_style(p))
    .into()
}

fn describe_step(step: &WorkflowStep) -> String {
    match step {
        WorkflowStep::Tap { x, y } => format!("Tap ({x}, {y})"),
        WorkflowStep::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        } => format!("Swipe ({x1},{y1}) -> ({x2},{y2}) [{duration_ms}ms]"),
        WorkflowStep::Keycode { keycode } => format!("Keycode {keycode}"),
        WorkflowStep::TextInput { text } => format!("TextInput \"{text}\""),
        WorkflowStep::Shell { command } => format!("Shell `{command}`"),
        WorkflowStep::LaunchApp {
            package,
            force_stop,
        } => format!("LaunchApp {package} (force_stop={force_stop})"),
        WorkflowStep::ForceStopApp { package } => format!("ForceStopApp {package}"),
        WorkflowStep::InstallApk { apk_path } => format!("InstallApk {}", apk_path.display()),
        WorkflowStep::Wait { ms } => format!("Wait {ms}ms"),
        WorkflowStep::Screenshot { .. } => "Screenshot".to_string(),
        WorkflowStep::Record { duration_secs, .. } => format!("Record {duration_secs}s"),
        WorkflowStep::UiAutomatorFind { .. } => "UiAutomatorFind".to_string(),
        WorkflowStep::ImageTemplateMatch { threshold, .. } => {
            format!("ImageTemplateMatch (threshold={threshold})")
        }
        WorkflowStep::Loop { count, steps } => {
            format!("Loop x{count} ({} steps)", steps.len())
        }
    }
}
