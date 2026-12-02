//! Memory actions use the selected project's existing native operator connection.
use super::{
    button_row, detail, heading, note, section, Action, CollaborationPanel, GAP_SECTION, GAP_TIGHT,
};
use crate::{
    appearance::Appearance,
    editor::{EditorOptions, EditorView, Event, SingleLineEditorOptions, TextOptions},
};
use uuid::Uuid;
use warp_agent_bus::{
    companion::TaskCommand,
    context::ContextContent,
    memory_library::{
        MemoryCursor, MemoryItem, MemoryPage, MemoryScope, MemoryTarget, MANAGEMENT_FEATURE,
    },
    Operation,
};
use warpui::{
    elements::{
        ChildView, ClippedScrollStateHandle, ClippedScrollable, Container, CrossAxisAlignment,
        DispatchEventResult, Element, EventHandler, Expanded, Fill, Flex, MouseStateHandle,
        Padding, ParentElement, ScrollbarWidth,
    },
    localization::{format_text, text},
    ui_components::{button::ButtonVariant, components::UiComponent},
    AppContext, SingletonEntity, ViewContext, ViewHandle,
};

#[derive(Clone, Debug)]
pub(crate) enum MemoryAction {
    Open,
    Close,
    BackToList,
    Scope(MemoryScope),
    Refresh,
    Next,
    Read(usize),
    New,
    Delete(usize),
    Cancel,
    Confirm,
}

enum Form {
    New([ViewHandle<EditorView>; 3]),
    Delete(usize),
}

pub(super) struct MemoryPanel {
    scope: MemoryScope,
    page: Option<MemoryPage>,
    form: Option<Form>,
    detail: Option<(usize, String)>,
    request: Option<Uuid>,
    error: Option<&'static str>,
    scroll: ClippedScrollStateHandle,
    detail_scroll: ClippedScrollStateHandle,
    buttons: [MouseStateHandle; 6],
    rows: Vec<[MouseStateHandle; 2]>,
}

fn scope_label(scope: MemoryScope) -> &'static str {
    match scope {
        MemoryScope::Project => "Short-term memory",
        MemoryScope::Global => "Long-term memory",
    }
}

impl MemoryPanel {
    fn new() -> Self {
        Self {
            scope: MemoryScope::Project,
            page: None,
            form: None,
            detail: None,
            request: None,
            error: None,
            scroll: Default::default(),
            detail_scroll: Default::default(),
            buttons: Default::default(),
            rows: Vec::new(),
        }
    }

    fn entry(&self, index: usize) -> Option<&MemoryItem> {
        self.page.as_ref()?.entries.get(index)
    }

    fn list(&self, cursor: Option<MemoryCursor>) -> Operation {
        Operation::MemoryList {
            scope: self.scope,
            cursor,
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn matches_capture(
        &self,
        scope: MemoryScope,
        keys: &[&str],
        selected_body: Option<&str>,
    ) -> bool {
        self.scope == scope
            && self.request.is_none()
            && self.error.is_none()
            && self.page.as_ref().is_some_and(|page| {
                page.entries
                    .iter()
                    .map(|item| item.key.as_str())
                    .eq(keys.iter().copied())
            })
            && self.detail.as_ref().map(|(_, body)| body.as_str()) == selected_body
    }
}

impl CollaborationPanel {
    pub(super) fn handle_memory(&mut self, action: &MemoryAction, ctx: &mut ViewContext<Self>) {
        match action {
            MemoryAction::Close => {
                self.memory = None;
            }
            MemoryAction::BackToList => {
                if let Some(memory) = &mut self.memory {
                    memory.detail = None;
                }
            }
            _ => {}
        }
        if matches!(action, MemoryAction::Close | MemoryAction::BackToList) {
            ctx.focus_self();
            ctx.notify();
            return;
        }
        if self.preview
            || !self.connected
            || !self.visible
            || !self.communication_enabled(ctx)
            || self.current_context(ctx) != self.context
            || self.snapshot.as_ref().is_none_or(|snapshot| {
                matches!(
                    snapshot.admission.as_str(),
                    "revoked" | "directory_mismatch"
                )
            })
        {
            return;
        }
        if matches!(action, MemoryAction::Open) {
            if self.form.is_some() || self.memory.is_some() {
                return;
            }
            self.memory = Some(MemoryPanel::new());
            ctx.focus_self();
        }
        let Some(memory) = self
            .memory
            .as_mut()
            .filter(|memory| memory.request.is_none())
        else {
            return;
        };
        memory.error = None;
        let operation = match action {
            MemoryAction::Open | MemoryAction::Refresh => {
                memory.detail = None;
                memory.list(None)
            }
            MemoryAction::Scope(scope) => {
                memory.scope = *scope;
                memory.page = None;
                memory.form = None;
                memory.detail = None;
                memory.list(None)
            }
            MemoryAction::Next => {
                let Some(cursor) = memory.page.as_ref().and_then(|page| page.cursor.clone()) else {
                    return;
                };
                memory.list(Some(cursor))
            }
            MemoryAction::Read(index) => {
                let Some(item) = memory.entry(*index) else {
                    return;
                };
                match &item.target {
                    MemoryTarget::Finding { .. } => {
                        let Some(reference) = item.reference.clone() else {
                            return;
                        };
                        Operation::ContextGet {
                            reference,
                            handoff_part: None,
                        }
                    }
                    MemoryTarget::Curated { digest } => Operation::MemoryGet {
                        scope: memory.scope,
                        key: item.key.clone(),
                        digest: digest.clone(),
                    },
                }
            }
            MemoryAction::New => {
                let fields = ["Memory key", "Memory title", "Memory body"].map(|label| {
                    ctx.add_typed_action_view(|ctx| {
                        let options = TextOptions {
                            font_family_override: Some(Appearance::as_ref(ctx).ui_font_family()),
                            ..Default::default()
                        };
                        let mut editor = if label == "Memory body" {
                            EditorView::new(
                                EditorOptions {
                                    text: options,
                                    soft_wrap: true,
                                    max_buffer_len: Some(8 * 1024),
                                    ..Default::default()
                                },
                                ctx,
                            )
                        } else {
                            EditorView::single_line(
                                SingleLineEditorOptions {
                                    text: options,
                                    ..Default::default()
                                },
                                ctx,
                            )
                        };
                        editor.set_placeholder_text(text(label), ctx);
                        editor
                    })
                });
                ctx.focus(&fields[0]);
                for (index, field) in fields.iter().enumerate() {
                    ctx.subscribe_to_view(field, move |panel, _, event, ctx| {
                        use warp_editor::editor::NavigationKey;
                        match event {
                            Event::Escape => panel.handle_memory(&MemoryAction::Cancel, ctx),
                            Event::Navigate(
                                key @ (NavigationKey::Tab | NavigationKey::ShiftTab),
                            ) => {
                                if let Some(Form::New(fields)) = panel
                                    .memory
                                    .as_ref()
                                    .and_then(|memory| memory.form.as_ref())
                                {
                                    let offset = if matches!(key, NavigationKey::Tab) {
                                        1
                                    } else {
                                        2
                                    };
                                    ctx.focus(&fields[(index + offset) % fields.len()]);
                                }
                            }
                            _ => {}
                        }
                    });
                }
                memory.form = Some(Form::New(fields));
                ctx.notify();
                return;
            }
            MemoryAction::Delete(index) => {
                if memory.entry(*index).is_some() {
                    memory.form = Some(Form::Delete(*index));
                    ctx.notify();
                }
                return;
            }
            MemoryAction::Cancel => {
                memory.form = None;
                ctx.focus_self();
                ctx.notify();
                return;
            }
            MemoryAction::Confirm => match &memory.form {
                Some(Form::New(fields)) => {
                    let [key, title, body] = fields
                        .each_ref()
                        .map(|field| field.as_ref(ctx).buffer_text(ctx));
                    Operation::MemoryAdd {
                        scope: memory.scope,
                        key: key.trim().into(),
                        title: title.trim().into(),
                        body,
                    }
                }
                Some(Form::Delete(index)) => {
                    let Some(item) = memory.entry(*index) else {
                        return;
                    };
                    Operation::MemoryDelete {
                        scope: memory.scope,
                        key: item.key.clone(),
                        target: item.target.clone(),
                    }
                }
                None => return,
            },
            MemoryAction::Close | MemoryAction::BackToList => unreachable!(),
        };
        let read = match action {
            MemoryAction::Read(index) => Some(*index),
            _ => None,
        };
        let mutation = matches!(action, MemoryAction::Confirm);
        let request = Uuid::new_v4();
        memory.request = Some(request);
        let project = self.snapshot.as_ref().unwrap().project.clone();
        let context = self.context.clone();
        let generation = self.generation;
        let remote = self.remote.is_some();
        let client = self.remote_client.clone();
        ctx.spawn(async move {
            if remote {
                let mut client = client.lock().await;
                let client = client.as_mut().ok_or_else(|| anyhow::anyhow!("ssh_connection_lost"))?;
                if !client.capabilities().iter().any(|capability| capability == MANAGEMENT_FEATURE) {
                    anyhow::bail!(warp_agent_bus::ssh_remote::ConnectionError::FeatureUnavailable);
                }
                let command = TaskCommand::Scoped {
                    scope: project,
                    command: Box::new(TaskCommand::Operator(operation)),
                };
                Self::remote_command(client, &command, generation).await
            } else {
                tokio::task::spawn_blocking(move || {
                    crate::agent_communication::BROKER.get().ok_or_else(|| anyhow::anyhow!("Broker unavailable"))?
                        .operator(&project, &operation)
                }).await?
            }
        }, move |panel, result, ctx| {
            if panel.context != context || panel.current_context(ctx) != context
                || !panel.communication_enabled(ctx) || !panel.visible
            {
                return;
            }
            let Some(memory) = panel.memory.as_mut().filter(|memory| memory.request == Some(request)) else {
                return;
            };
            memory.request = None;
            match (result, read) {
                (Ok(_), _) if mutation => {
                    memory.page = None;
                    memory.form = None;
                    memory.detail = None;
                    ctx.focus_self();
                    panel.handle_memory(&MemoryAction::Refresh, ctx);
                }
                (Ok(value), Some(index)) => {
                    let body = value["body"].as_str().map(str::to_owned).or_else(|| {
                        serde_json::from_value::<ContextContent>(value["content"].clone()).ok().map(|content| {
                            match content {
                                ContextContent::Analysis { summary, findings } => {
                                    if findings.is_empty() { summary } else { format!("{summary}\n\n{}", findings.join("\n")) }
                                }
                                ContextContent::DesignDecision { decision, rationale, alternatives } => {
                                    if alternatives.is_empty() { format!("{decision}\n\n{rationale}") }
                                    else { format!("{decision}\n\n{rationale}\n\n{}", alternatives.join("\n")) }
                                }
                                ContextContent::CodeSnippet { code, .. } => code,
                                other => serde_json::to_string_pretty(&other).unwrap_or_default(),
                            }
                        })
                    });
                    if let Some(body) = body {
                        memory.detail = Some((index, body));
                        memory.detail_scroll = Default::default();
                        ctx.focus_self();
                    } else {
                        memory.error = Some("Could not open memory. Refresh the list and retry.");
                    }
                }
                (Ok(value), None) => match serde_json::from_value::<MemoryPage>(value) {
                    Ok(page) => {
                        memory.rows = vec![Default::default(); page.entries.len()];
                        memory.page = Some(page);
                        memory.detail = None;
                        memory.scroll = Default::default();
                    }
                    Err(_) => memory.error = Some("Could not list memories."),
                },
                (Err(error), _) => {
                    let code = error.downcast_ref::<warp_agent_bus::DomainError>()
                        .map(|error| error.code.as_str());
                    memory.error = Some(match code {
                        Some("memory_exists") => "This key already exists in the selected scope.",
                        Some("invalid_input") if mutation => "Use a key of up to 80 letters, digits, dots, hyphens or underscores, a title, and a body up to 8 KiB.",
                        Some("memory_delete_refused" | "version_conflict" | "not_found") => "Memory changed or is unavailable. Refresh the list and retry.",
                        Some("invalid_state") => "A pending finding must be reviewed before deletion.",
                        Some("capacity_exceeded") => "The memory library has reached its storage limit.",
                        _ if matches!(error.downcast_ref::<warp_agent_bus::ssh_remote::ConnectionError>(),
                            Some(warp_agent_bus::ssh_remote::ConnectionError::FeatureUnavailable)) =>
                            "Update Warpai Companion to manage memory on this SSH or WSL host.",
                        _ if matches!(memory.form, Some(Form::New(_))) => "The save could not be confirmed. Your draft is still here.",
                        _ if mutation => "The memory change could not be confirmed. Refresh the list before retrying.",
                        _ => "Could not list or open memories. Check the connection and refresh.",
                    });
                    if let Some(Form::New(fields)) = &memory.form {
                        ctx.focus(&fields[0]);
                    } else if mutation && (code.is_none() || matches!(code, Some("memory_delete_refused" | "version_conflict" | "not_found"))) {
                        memory.form = None;
                        memory.page = None;
                        memory.detail = None;
                        ctx.focus_self();
                    }
                }
            }
            ctx.notify();
        });
        ctx.notify();
    }

    pub(super) fn render_memory(&self, memory: &MemoryPanel, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let builder = appearance.ui_builder();
        let theme = appearance.theme();
        let busy = memory.request.is_some();
        let available = self.connected && !busy;
        let scope = text(scope_label(memory.scope));
        let selected = memory
            .detail
            .as_ref()
            .and_then(|(index, body)| memory.entry(*index).map(|item| (item, body)));
        let back = if selected.is_some() {
            MemoryAction::BackToList
        } else {
            MemoryAction::Close
        };
        let button = |label: &str,
                      handle: &MouseStateHandle,
                      variant,
                      enabled: bool,
                      action: MemoryAction| {
            let button = builder
                .button(variant, handle.clone())
                .with_centered_text_label(text(label).into());
            let button = if enabled { button } else { button.disabled() };
            button
                .build()
                .on_click(move |ctx, _, _| {
                    ctx.dispatch_typed_action(Action::Memory(action.clone()))
                })
                .finish()
        };
        let mut header = Flex::column().with_spacing(GAP_SECTION);
        header.add_child(
            Flex::row()
                .with_child(button(
                    "Back",
                    &memory.buttons[0],
                    ButtonVariant::Secondary,
                    true,
                    back.clone(),
                ))
                .finish(),
        );
        if selected.is_none() {
            header.add_child(heading(appearance, text("Memory")));
            let mut tabs = Flex::row().with_spacing(GAP_TIGHT);
            for (index, scope) in [MemoryScope::Project, MemoryScope::Global]
                .into_iter()
                .enumerate()
            {
                let tab = button(
                    scope_label(scope),
                    &memory.buttons[index + 1],
                    if scope == memory.scope {
                        ButtonVariant::Accent
                    } else {
                        ButtonVariant::Secondary
                    },
                    available && memory.form.is_none(),
                    MemoryAction::Scope(scope),
                );
                tabs.add_child(Expanded::new(1., tab).finish());
            }
            header.add_child(tabs.finish());
        }
        let mut body = Flex::column()
            .with_spacing(GAP_SECTION)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        if selected.is_none() {
            let description = match memory.scope {
                MemoryScope::Project => "Visible in the selected project.",
                MemoryScope::Global => "Shared across projects in this account on this host.",
            };
            body.add_child(note(appearance, text(description)));
        }
        if busy {
            body.add_child(note(appearance, text("Loading…")));
        } else if let Some(error) = memory.error {
            body.add_child(note(appearance, text(error)));
        } else if !self.connected {
            body.add_child(note(appearance, text(&self.status).to_owned()));
        }
        if let Some((item, content)) = selected {
            body.add_child(heading(appearance, item.title.clone()));
            body.add_child(note(appearance, format!("{} · {}", item.key, scope)));
            if let Some(task) = &item.source_task {
                body.add_child(note(
                    appearance,
                    format_text("Source task: {task}", &[("task", task)]),
                ));
            }
            body.add_child(detail(appearance, content.clone()));
        } else if let Some(form) = &memory.form {
            let label = match form {
                Form::New(fields) => {
                    body.add_child(heading(
                        appearance,
                        format_text("New memory · {scope}", &[("scope", scope)]),
                    ));
                    for (field, label) in
                        fields
                            .iter()
                            .zip(["Memory key", "Memory title", "Memory body"])
                    {
                        body.add_child(note(appearance, text(label)));
                        let editor = if busy {
                            detail(appearance, field.as_ref(app).buffer_text(app))
                        } else {
                            ChildView::new(field).finish()
                        };
                        let mut bounds = warpui::elements::ConstrainedBox::new(editor);
                        if label == "Memory body" {
                            bounds = bounds.with_height(96.);
                        }
                        body.add_child(bounds.finish());
                    }
                    "Save"
                }
                Form::Delete(index) => {
                    if let Some(item) = memory.entry(*index) {
                        body.add_child(heading(
                            appearance,
                            format_text("Delete memory · {scope}", &[("scope", scope)]),
                        ));
                        body.add_child(detail(
                            appearance,
                            format!("{} · {}", item.title, item.key),
                        ));
                        body.add_child(note(
                            appearance,
                            text("This removes the entry from memory."),
                        ));
                    }
                    "Delete"
                }
            };
            let variant = if matches!(form, Form::Delete(_)) {
                ButtonVariant::Error
            } else {
                ButtonVariant::Accent
            };
            body.add_child(
                button_row(vec![
                    button(
                        label,
                        &memory.buttons[3],
                        variant,
                        available,
                        MemoryAction::Confirm,
                    ),
                    button(
                        "Cancel",
                        &memory.buttons[4],
                        ButtonVariant::Secondary,
                        !busy,
                        MemoryAction::Cancel,
                    ),
                ])
                .unwrap(),
            );
        } else {
            body.add_child(
                button_row(vec![
                    button(
                        "New memory",
                        &memory.buttons[3],
                        ButtonVariant::Accent,
                        available && memory.page.is_some(),
                        MemoryAction::New,
                    ),
                    button(
                        "Refresh",
                        &memory.buttons[4],
                        ButtonVariant::Secondary,
                        available,
                        MemoryAction::Refresh,
                    ),
                ])
                .unwrap(),
            );
            if let Some(page) = &memory.page {
                if page.entries.is_empty() {
                    body.add_child(note(appearance, text("No memories in this scope.")));
                }
                for (index, (item, handles)) in page.entries.iter().zip(&memory.rows).enumerate() {
                    let mut row = Flex::column().with_spacing(GAP_TIGHT);
                    row.add_child(heading(appearance, item.title.clone()));
                    let source = match item.target {
                        MemoryTarget::Finding { .. } => text("Project finding"),
                        MemoryTarget::Curated { .. } if item.pinned => text("Fixed startup note"),
                        MemoryTarget::Curated { .. } => text("Published note"),
                    };
                    row.add_child(note(appearance, format!("{} · {}", item.key, source)));
                    row.add_child(
                        button_row(vec![
                            button(
                                "Details",
                                &handles[0],
                                ButtonVariant::Secondary,
                                available,
                                MemoryAction::Read(index),
                            ),
                            button(
                                "Delete",
                                &handles[1],
                                ButtonVariant::Secondary,
                                available,
                                MemoryAction::Delete(index),
                            ),
                        ])
                        .unwrap(),
                    );
                    body.add_child(section(appearance, row.finish()));
                }
                if page.cursor.is_some() {
                    body.add_child(
                        button_row(vec![button(
                            "Next page",
                            &memory.buttons[5],
                            ButtonVariant::Secondary,
                            available,
                            MemoryAction::Next,
                        )])
                        .unwrap(),
                    );
                }
            }
        }
        let scroll = ClippedScrollable::vertical(
            if selected.is_some() {
                memory.detail_scroll.clone()
            } else {
                memory.scroll.clone()
            },
            body.finish(),
            ScrollbarWidth::Auto,
            theme.nonactive_ui_detail().into(),
            theme.active_ui_detail().into(),
            Fill::None,
        )
        .with_overlayed_scrollbar()
        .finish();
        EventHandler::new(
            Container::new(
                Flex::column()
                    .with_spacing(GAP_SECTION)
                    .with_child(header.finish())
                    .with_child(Expanded::new(1., scroll).finish())
                    .finish(),
            )
            .with_padding(Padding::uniform(GAP_SECTION))
            .finish(),
        )
        .on_keydown(move |ctx, _, key| {
            if key.key != "escape" {
                return DispatchEventResult::PropagateToParent;
            }
            ctx.dispatch_typed_action(Action::Memory(back.clone()));
            DispatchEventResult::StopPropagation
        })
        .finish()
    }
}
