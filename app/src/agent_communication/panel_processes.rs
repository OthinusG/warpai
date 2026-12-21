use super::*;
use crate::editor::EditorView;
use crate::terminal::TerminalView;
use warp_agent_bus::companion_ctl::GuardedProcess;
use warpui::elements::{ChildView, CrossAxisAlignment};
use warpui::WeakViewHandle;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ProcessAction {
    Open,
    Retention(String, bool),
    New,
    Cancel,
    Create,
    Back,
    Resume(String),
    Rename(String),
    SaveName,
    Stop(String),
    ConfirmStop,
    Logs(String),
}

fn process_can_resume(row: &GuardedProcess) -> bool {
    row.state == "live" && row.attached != Some(true)
}

#[derive(Clone, PartialEq)]
enum Target {
    Remote(SshProfile, SshConnection),
    Local(std::path::PathBuf, Option<String>),
}

impl Target {
    fn same_account(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local(..), Self::Local(..)) => true,
            (Self::Remote(a, first), Self::Remote(b, second)) => {
                first == second && a.target == b.target && a.config_file == b.config_file
                    && a.companion_path == b.companion_path && a.remote_shell == b.remote_shell
            }
            _ => false,
        }
    }

    async fn cli(&self, args: &[&str]) -> Option<(i32, Vec<u8>)> {
        match self {
            Self::Remote(profile, connection) => connection.guardian_cli(profile, args).await.ok(),
            Self::Local(directory, path) => {
                let mut command = local_control(args)?;
                if args.first() == Some(&"run") {
                    if let Some(path) = path {
                        command.env("PATH", path);
                    }
                }
                command
                    .current_dir(directory)
                    .kill_on_drop(true)
                    .env_remove("VIBE_MCP_SERVERS");
                warp_agent_bus::session::without_terminal_binding(&mut command);
                warp_agent_bus::ssh_files::guarded_output(command, None)
                    .await
                    .ok()
            }
        }
    }

    fn resume(&self, id: uuid::Uuid) -> Option<Vec<String>> {
        match self {
            Self::Remote(profile, connection) => connection.guardian_resume_argv(profile, id).ok(),
            Self::Local(..) => Some(vec![
                "warpai".into(),
                "resume".into(),
                "--id".into(),
                id.to_string(),
            ]),
        }
    }
}

// Share the bootstrap's ownership, permissions and manifest checks without loading profiles.
fn local_control(args: &[&str]) -> Option<tokio::process::Command> {
    #[cfg(windows)]
    let source = include_str!("../../assets/bundled/bootstrap/pwsh.ps1");
    #[cfg(not(windows))]
    let source = include_str!("../../assets/bundled/bootstrap/warpai_control.sh");
    let function = crate::terminal::verified_control(source);
    #[cfg(not(windows))]
    {
        let mut command = tokio::process::Command::new("/bin/bash");
        command
            .env_remove("BASH_ENV")
            .env_remove("ENV")
            .args(["--noprofile", "--norc", "-c"])
            .arg(format!(
                r#"__warpai_ctl_executable="$HOME/.config/warpai/bin/warpai-companion"
{function}
warpai "$@""#
            ))
            .arg("warpai")
            .args(args);
        Some(command)
    }
    #[cfg(windows)]
    {
        use base64::Engine;
        let payload =
            base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(args).ok()?);
        if payload.len() > 16384 {
            return None;
        }
        let mut command = tokio::process::Command::new(
            std::path::PathBuf::from(std::env::var_os("SystemRoot")?)
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        );
        command
            .creation_flags(0x08000000)
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!(
                "{function}\nwarpai --encoded-argv '{payload}'; exit $LASTEXITCODE"
            ));
        Some(command)
    }
}

fn active_processes(bytes: &[u8]) -> Option<Vec<GuardedProcess>> {
    let mut rows = serde_json::from_slice::<Vec<GuardedProcess>>(bytes).ok()?;
    rows.retain(|row| row.state == "live" && uuid::Uuid::parse_str(&row.id).is_ok());
    (rows.len() <= 64).then_some(rows)
}

fn launch_arguments(command: &str, name: &str) -> Option<Vec<String>> {
    let mut args = vec!["run".to_owned(), "--background".to_owned()];
    let words = shell_words::split(command).ok()?;
    if words.first().is_none_or(|word| word.starts_with('-')) || command.chars().any(char::is_control) {
        return None;
    }
    if !name.trim().is_empty() {
        args.extend(["--name".to_owned(), name.trim().to_owned()]);
    }
    args.push("--".to_owned());
    args.extend(words);
    let warp_agent_bus::companion_ctl::Command::Launch {
        background: true, ..
    } = warp_agent_bus::companion_ctl::parse(&args).ok()?
    else {
        return None;
    };
    Some(args)
}

#[derive(Default)]
pub(super) struct Processes {
    target: Option<Target>,
    create: Option<(ViewHandle<EditorView>, ViewHandle<EditorView>)>,
    generation: u64,
    rows: Option<Vec<GuardedProcess>>,
    pub(super) local_agents: Vec<PanelAgent>,
    resuming: HashMap<String, WeakViewHandle<TerminalView>>,
    open: bool,
    pending: bool,
    last_poll: Option<Instant>,
    rename: Option<(String, ViewHandle<EditorView>)>,
    stop: Option<String>,
    logs: Option<(String, String)>,
    retention: Option<(String, &'static str)>,
    message: Option<&'static str>,
    scroll: ClippedScrollStateHandle,
    buttons: std::cell::RefCell<HashMap<ProcessAction, MouseStateHandle>>,
}

impl Processes {
    pub(super) fn reset(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            resuming: std::mem::take(&mut self.resuming),
            ..Self::default()
        };
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    fn button(
        &self,
        appearance: &Appearance,
        label: &str,
        action: ProcessAction,
        enabled: bool,
    ) -> Box<dyn Element> {
        let style = if matches!(
            action,
            ProcessAction::Create
                | ProcessAction::New
                | ProcessAction::ConfirmStop
                | ProcessAction::SaveName
        ) {
            ButtonVariant::Accent
        } else {
            ButtonVariant::Secondary
        };
        let state = self
            .buttons
            .borrow_mut()
            .entry(action.clone())
            .or_default()
            .clone();
        let button = appearance
            .ui_builder()
            .button(style, state)
            .with_centered_text_label(warpui::localization::text(label).into());
        let button = if enabled { button } else { button.disabled() };
        button
            .build()
            .on_click(move |ctx, _, _| {
                ctx.dispatch_typed_action(Action::GuardedProcess(action.clone()))
            })
            .finish()
    }

    pub(super) fn retention_controls(&self, appearance: &Appearance, name: &str) -> Option<Box<dyn Element>> {
        if self.target.is_none() || (matches!(self.target, Some(Target::Local(..)))
            && !self.local_agents.iter().any(|a| a.agent.name == name))
        {
            return None;
        }
        let mut row = Flex::row().with_spacing(GAP_ROW);
        for (label, keep) in [("Keep", true), ("Unkeep", false)] {
            let action = ProcessAction::Retention(name.to_owned(), keep);
            row.add_child(Expanded::new(1., self.button(appearance, label, action, !self.pending)).finish());
        }
        let mut controls = Flex::column().with_spacing(GAP_TIGHT).with_child(row.finish());
        if let Some((_, message)) = self.retention.as_ref().filter(|(agent, _)| agent == name) {
            controls.add_child(note(appearance, warpui::localization::text(message)));
        }
        Some(controls.finish())
    }

    pub(super) fn entry(&self, appearance: &Appearance) -> Option<Box<dyn Element>> {
        self.rows.as_ref()?;
        Some(
            Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_spacing(GAP_ROW)
                .with_child(heading(
                    appearance,
                    warpui::localization::text("Warpai Processes"),
                ))
                .with_child(self.button(appearance, "Manage processes", ProcessAction::Open, true))
                .finish(),
        )
    }

    pub(super) fn render(&self, appearance: &Appearance) -> Box<dyn Element> {
        let mut body = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(GAP_ROW);
        if let Some(target) = &self.target {
            let account = match target {
                Target::Remote(profile, _) => profile.target.clone(),
                Target::Local(..) => warpui::localization::text("Local account").to_owned(),
            };
            body.add_child(note(appearance, account));
        }
        if let Some(message) = self.message {
            body.add_child(note(appearance, warpui::localization::text(message)));
        }
        body.add_child(self.button(appearance, "New process", ProcessAction::New, !self.pending));
        if let Some((_, logs)) = &self.logs {
            body.add_child(detail(appearance, logs.clone()));
        }
        if let Some((_, editor)) = &self.rename {
            body.add_child(ChildView::new(editor).finish());
            body.add_child(self.button(appearance, "Save", ProcessAction::SaveName, !self.pending));
        }
        if self.stop.is_some() {
            body.add_child(self.button(
                appearance,
                "Stop task",
                ProcessAction::ConfirmStop,
                !self.pending,
            ));
        }
        if let Some(rows) = &self.rows {
            if rows.is_empty() {
                body.add_child(note(
                    appearance,
                    warpui::localization::text("No guarded processes"),
                ));
            }
            for (index, row) in rows.iter().enumerate() {
                let mut item = Flex::column().with_spacing(GAP_TIGHT);
                item.add_child(heading(
                    appearance,
                    row.name.clone().unwrap_or_else(|| row.id.clone()),
                ));
                item.add_child(note(
                    appearance,
                    row.program
                        .clone()
                        .unwrap_or_else(|| warpui::localization::text("Unknown process").into()),
                ));
                let mut status = format!("{} · {}", warpui::localization::text(&row.state),
                    row.id.chars().take(8).collect::<String>());
                if let Some(project) = row.project_id.as_deref().and_then(|id| uuid::Uuid::parse_str(id).ok()) {
                    status.push_str(&format!(" · {} {}", warpui::localization::text("Project"),
                        &project.to_string()[..8]));
                }
                item.add_child(note(appearance, status));
                let resume = process_can_resume(row) && !self.resuming.contains_key(&row.id);
                for pair in [
                    [
                        ("Resume", ProcessAction::Resume(row.id.clone()), resume),
                        ("Rename", ProcessAction::Rename(row.id.clone()), true),
                    ],
                    [
                        ("Logs", ProcessAction::Logs(row.id.clone()), true),
                        ("Stop", ProcessAction::Stop(row.id.clone()), true),
                    ],
                ] {
                    let mut buttons = Flex::row().with_spacing(GAP_ROW);
                    for (caption, action, enabled) in pair {
                        let button =
                            self.button(appearance, caption, action, enabled && !self.pending);
                        buttons.add_child(Expanded::new(1., button).finish());
                    }
                    item.add_child(buttons.finish());
                }
                body.add_child(if index + 1 < rows.len() {
                    section(appearance, item.finish())
                } else {
                    item.finish()
                });
            }
        }
        let theme = appearance.theme();
        let scroll = ClippedScrollable::vertical(
            self.scroll.clone(),
            body.finish(),
            ScrollbarWidth::Auto,
            theme.nonactive_ui_detail().into(),
            theme.active_ui_detail().into(),
            Fill::None,
        )
        .with_overlayed_scrollbar()
        .finish();
        let panel = Container::new(
            Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_spacing(GAP_ROW)
                .with_child(self.button(appearance, "Back", ProcessAction::Back, true))
                .with_child(heading(
                    appearance,
                    warpui::localization::text("Warpai Processes"),
                ))
                .with_child(Expanded::new(1., scroll).finish())
                .finish(),
        )
        .with_padding(Padding::uniform(GAP_SECTION))
        .finish();
        let Some((command, name)) = &self.create else {
            return panel;
        };
        use warpui::elements::{Align, Dismiss, Stack};
        let mut dialog = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(GAP_ROW);
        dialog.add_child(heading(
            appearance,
            warpui::localization::text("New process"),
        ));
        dialog.add_child(note(
            appearance,
            warpui::localization::text("Command and arguments"),
        ));
        dialog.add_child(ChildView::new(command).finish());
        dialog.add_child(note(
            appearance,
            warpui::localization::text("Name (optional)"),
        ));
        dialog.add_child(ChildView::new(name).finish());
        if let Some(message) = self.message {
            dialog.add_child(note(appearance, warpui::localization::text(message)));
        }
        dialog.add_child(self.button(
            appearance,
            "Run in background",
            ProcessAction::Create,
            !self.pending,
        ));
        dialog.add_child(self.button(appearance, "Cancel", ProcessAction::Cancel, !self.pending));
        let modal = Container::new(dialog.finish())
            .with_background(theme.surface_1())
            .with_padding(Padding::uniform(GAP_SECTION))
            .finish();
        Stack::new()
            .with_child(panel)
            .with_child(
                Container::new(warpui::elements::Empty::new().finish())
                    .with_background_color(pathfinder_color::ColorU::new(0, 0, 0, 150))
                    .finish(),
            )
            .with_child(
                Dismiss::new(Align::new(modal).finish())
                    .on_dismiss(|ctx, _| {
                        ctx.dispatch_typed_action(Action::GuardedProcess(ProcessAction::Cancel));
                    })
                    .finish(),
            )
            .finish()
    }
}

impl CollaborationPanel {
    fn process_target(&self, ctx: &ViewContext<Self>) -> Option<Target> {
        if let Some((profile, connection)) = self.selected_ssh(ctx) {
            return Some(Target::Remote(profile, connection));
        }
        let active = crate::workspace::ActiveSession::as_ref(ctx);
        let session = active.session(self.window)?;
        if !session.is_local()
            || active.remote_pending(self.window)
            || session.ssh_arguments().is_some()
            || session.is_legacy_ssh_session()
            || !session.functions().contains("warpai")
        {
            return None;
        }
        #[cfg(windows)]
        if session.is_wsl() {
            return None;
        }
        Some(Target::Local(
            active.path_if_local(self.window)?.to_owned(),
            session.path().clone(),
        ))
    }

    pub(super) fn refresh_processes(&mut self, ctx: &mut ViewContext<Self>) {
        if self.prune_resuming_processes(ctx) {
            ctx.notify();
        }
        let target = self.process_target(ctx);
        if self.processes.target != target {
            let still_open = self.processes.open && self.processes.target.as_ref()
                .zip(target.as_ref()).is_some_and(|(old, new)| old.same_account(new));
            self.processes.reset();
            self.processes.open = still_open;
            self.processes.target = target;
        }
        let Some(target) = self.processes.target.clone() else {
            return;
        };
        // Discovery gates the entry button. Only the open list needs fresh remote rows.
        if !self.processes.open && matches!(target, Target::Remote(..))
            && self.processes.rows.is_some() && self.processes.last_poll.is_some()
        {
            return;
        }
        if self.processes.pending
            || self.processes.create.is_some()
            || self
                .processes
                .last_poll
                .is_some_and(|last| last.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        let generation = self.processes.generation;
        self.processes.last_poll = Some(Instant::now());
        if let Target::Local(directory, _) = &target {
            if !self.processes.open {
                self.processes.rows.get_or_insert_with(Vec::new);
                let Some(root) = directory.to_str().map(str::to_owned) else {
                    return;
                };
                ctx.spawn(
                    async move {
                        let value = tokio::time::timeout(
                            Duration::from_secs(3),
                            warp_agent_bus::companion_ctl::local_agent_panel(&root),
                        )
                        .await
                        .ok()??;
                        serde_json::from_value::<Vec<PanelAgent>>(value).ok()
                    },
                    move |panel, agents, ctx| {
                        if panel.process_target_current(generation, ctx) {
                            panel.processes.local_agents = agents
                                .unwrap_or_default()
                                .into_iter()
                                .filter(|agent| agent.online)
                                .collect();
                            ctx.notify();
                        }
                    },
                );
                return;
            }
        }
        self.processes.pending = true;
        ctx.spawn(
            async move {
                let (code, bytes) = target.cli(&["list", "--json"]).await?;
                if code != 0 {
                    // The first run starts Guardian. Probe installation without starting it.
                    let (status, version) = target.cli(&["version"]).await?;
                    return (status == 0 && version.starts_with(b"warpai-companion "))
                        .then(Vec::new);
                }
                active_processes(&bytes)
            },
            move |panel, rows, ctx| {
                if !panel.process_target_current(generation, ctx) {
                    return;
                }
                panel.processes.pending = false;
                if let Some(rows) = &rows {
                    let missing = |id: &String| !rows.iter().any(|row| &row.id == id);
                    if panel.processes.stop.as_ref().is_some_and(missing) {
                        panel.processes.stop = None;
                    }
                    if panel
                        .processes
                        .rename
                        .as_ref()
                        .is_some_and(|(id, _)| missing(id))
                    {
                        panel.processes.rename = None;
                    }
                    if panel
                        .processes
                        .logs
                        .as_ref()
                        .is_some_and(|(id, _)| missing(id))
                    {
                        panel.processes.logs = None;
                    }
                    if panel.processes.message == Some("Guarded processes unavailable") {
                        panel.processes.message = None;
                    }
                    panel
                        .processes
                        .buttons
                        .borrow_mut()
                        .retain(|action, _| match action {
                            ProcessAction::Resume(id)
                            | ProcessAction::Rename(id)
                            | ProcessAction::Stop(id)
                            | ProcessAction::Logs(id) => rows.iter().any(|row| &row.id == id),
                            _ => true,
                        });
                } else if panel.processes.open {
                    panel.processes.message = Some("Guarded processes unavailable");
                }
                panel.processes.rows = rows;
                ctx.notify();
            },
        );
    }

    fn process_target_current(&self, generation: u64, ctx: &ViewContext<Self>) -> bool {
        self.visible
            && self.processes.generation == generation
            && self.processes.target == self.process_target(ctx)
    }

    fn prune_resuming_processes(&mut self, app: &AppContext) -> bool {
        let count = self.processes.resuming.len();
        self.processes.resuming.retain(|_, terminal| {
            terminal.upgrade(app).is_some_and(|terminal| {
                let view = terminal.as_ref(app);
                view.has_pending_command_or_awaiting_completion(app)
                    || view.model.lock().has_guarded_task_attachment()
            })
        });
        self.processes.resuming.len() != count
    }

    pub(super) fn process_action(&mut self, action: &ProcessAction, ctx: &mut ViewContext<Self>) {
        let generation = self.processes.generation;
        if !self.process_target_current(generation, ctx) {
            return;
        }
        let Some(target) = self.processes.target.clone() else {
            return;
        };
        if self.processes.create.is_some()
            && !matches!(action, ProcessAction::Create | ProcessAction::Cancel)
        {
            return;
        }
        match action {
            ProcessAction::Retention(name, keep) => {
                let visible = match &target {
                    Target::Remote(..) => self.snapshot.as_ref().is_some_and(|s| s.agents.iter()
                        .any(|a| a.online && a.agent.name == *name)),
                    Target::Local(..) => self.processes.local_agents.iter().any(|a| a.agent.name == *name),
                };
                if self.processes.pending || !visible
                {
                    return;
                }
                let name = name.clone();
                let keep = *keep;
                self.processes.pending = true;
                self.processes.retention = None;
                let agent = name.clone();
                ctx.spawn(
                    async move {
                        let verb = if keep { "keep" } else { "unkeep" };
                        matches!(target.cli(&[verb, &agent]).await, Some((0, _)))
                    },
                    move |panel, confirmed, ctx| {
                        if !panel.process_target_current(generation, ctx) { return; }
                        panel.processes.pending = false;
                        let message = match (confirmed, keep) {
                            (true, true) => "Kept alive",
                            (true, false) => "Stops on disconnect",
                            (false, _) => "Retention not confirmed. Keep the original pane open.",
                        };
                        panel.processes.retention = Some((name, message));
                        panel.processes.last_poll = None;
                        panel.refresh_processes(ctx);
                        ctx.notify();
                    },
                );
                ctx.notify();
                return;
            }
            ProcessAction::Open => {
                self.processes.open = self.processes.rows.is_some();
                if self.processes.open {
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                }
                ctx.notify();
                return;
            }
            ProcessAction::Back => {
                self.processes.open = false;
                self.processes.rename = None;
                self.processes.stop = None;
                self.processes.logs = None;
                self.processes.message = None;
                ctx.notify();
                return;
            }
            _ if !self.processes.open || self.processes.pending => return,
            _ => (),
        }
        let (operation, id, extra) = match action {
            ProcessAction::New => {
                let field = |label: &'static str, ctx: &mut ViewContext<Self>| {
                    ctx.add_typed_action_view(|ctx| {
                        let mut editor = EditorView::single_line(Default::default(), ctx);
                        editor.set_placeholder_text(warpui::localization::text(label), ctx);
                        editor
                    })
                };
                let command = field("Command and arguments", ctx);
                let name = field("Name (optional)", ctx);
                ctx.focus(&command);
                self.processes.rename = None;
                self.processes.stop = None;
                self.processes.logs = None;
                self.processes.create = Some((command, name));
                self.processes.message = None;
                ctx.notify();
                return;
            }
            ProcessAction::Cancel => {
                self.processes.create = None;
                self.processes.message = None;
                ctx.notify();
                return;
            }
            ProcessAction::Create => {
                let Some((command, name)) = &self.processes.create else {
                    return;
                };
                let Some(args) = launch_arguments(
                    &command.as_ref(ctx).buffer_text(ctx),
                    &name.as_ref(ctx).buffer_text(ctx),
                ) else {
                    self.processes.message = Some("Invalid command or name");
                    ctx.notify();
                    return;
                };
                ("run", String::new(), Some(args))
            }
            ProcessAction::Resume(id) => {
                self.prune_resuming_processes(ctx);
                let can_resume = self.processes.rows.as_ref().is_some_and(|rows| {
                    rows.iter()
                        .any(|row| row.id == *id && process_can_resume(row))
                });
                if !can_resume || self.processes.resuming.contains_key(id) {
                    return;
                }
                let terminal = uuid::Uuid::parse_str(id)
                    .ok()
                    .and_then(|task| target.resume(task))
                    .and_then(|arguments| self.resume_in_new_pane(arguments, ctx));
                if let Some(terminal) = terminal {
                    self.processes.resuming.insert(id.clone(), terminal);
                } else {
                    self.processes.message = Some("Could not open guarded process");
                }
                ctx.notify();
                return;
            }
            ProcessAction::Rename(id) => {
                let Some(row) = self
                    .processes
                    .rows
                    .as_ref()
                    .and_then(|rows| rows.iter().find(|row| &row.id == id))
                else {
                    return;
                };
                let name = row.name.clone().unwrap_or_default();
                let editor = ctx.add_typed_action_view(|ctx| {
                    let mut editor = EditorView::single_line(Default::default(), ctx);
                    editor.set_placeholder_text(warpui::localization::text("New task name"), ctx);
                    editor.set_buffer_text(&name, ctx);
                    editor
                });
                ctx.focus(&editor);
                self.processes.rename = Some((id.clone(), editor));
                self.processes.stop = None;
                ctx.notify();
                return;
            }
            ProcessAction::Stop(id) => {
                self.processes.stop = Some(id.clone());
                self.processes.rename = None;
                ctx.notify();
                return;
            }
            ProcessAction::ConfirmStop => {
                let Some(id) = self.processes.stop.take() else {
                    return;
                };
                ("stop", id, None)
            }
            ProcessAction::Logs(id) => ("logs", id.clone(), None),
            ProcessAction::SaveName => {
                let Some((id, editor)) = self.processes.rename.as_ref() else {
                    return;
                };
                let name = editor.as_ref(ctx).buffer_text(ctx);
                if name.trim().is_empty() || name.len() > 128 || name.chars().any(char::is_control)
                {
                    self.processes.message = Some("Invalid task name");
                    ctx.notify();
                    return;
                }
                ("rename", id.clone(), Some(vec![name]))
            }
            _ => return,
        };
        if operation != "run" && uuid::Uuid::parse_str(&id).is_err() {
            return;
        }
        self.processes.pending = true;
        self.processes.message = None;
        self.processes.logs = None;
        ctx.spawn(
            async move {
                let mut arguments = if operation == "run" {
                    vec![]
                } else {
                    vec![operation, "--id", id.as_str()]
                };
                arguments.extend(extra.iter().flatten().map(String::as_str));
                let (code, bytes) = target.cli(&arguments).await?;
                let output = String::from_utf8_lossy(&bytes).into_owned();
                (code == 0
                    || (operation == "stop"
                        && output
                            .lines()
                            .any(|line| line.starts_with(&id) && line.ends_with(" requested"))))
                .then_some((id, output))
            },
            move |panel, output, ctx| {
                if !panel.process_target_current(generation, ctx) {
                    return;
                }
                panel.processes.pending = false;
                if !panel.processes.open {
                    return;
                }
                if let Some((id, output)) = output {
                    if operation == "logs" {
                        panel.processes.logs = Some((id, output));
                    } else {
                        panel.processes.create = None;
                        panel.processes.rename = None;
                        panel.processes.last_poll = None;
                        panel.refresh_processes(ctx);
                    }
                } else {
                    panel.processes.message = Some("Guarded process command failed");
                }
                ctx.notify();
            },
        );
        ctx.notify();
    }

    fn resume_in_new_pane(
        &self,
        arguments: Vec<String>,
        ctx: &mut ViewContext<Self>,
    ) -> Option<WeakViewHandle<TerminalView>> {
        use crate::{
            pane_group::Direction, root_view::RootView, terminal::available_shells::AvailableShell,
        };
        let root = ctx.root_view::<RootView>(self.window)?;
        let workspace = root.as_ref(ctx).workspace_view().cloned()?;
        let group = workspace.as_ref(ctx).active_tab_pane_group().clone();
        group.update(ctx, |group, ctx| {
            let pane = group.add_terminal_pane_ignoring_default_session_mode(
                Direction::Right,
                Some(AvailableShell::default()),
                ctx,
            );
            let terminal = group.terminal_view_from_pane_id(pane, ctx)?;
            terminal.update(ctx, |view, ctx| view.queue_guardian_resume(arguments, ctx));
            Some(terminal.downgrade())
        })
    }
}

#[cfg(debug_assertions)]
pub(super) fn guarded_resume_steps(wsl: bool) -> Vec<warpui::integration::TestStep> {
    use crate::{
        root_view::RootView,
        workspace::{
            view::left_panel::{LeftPanelAction, LeftPanelView},
            ActiveSession, WorkspaceAction,
        },
    };
    use warpui::integration::{AssertionOutcome, TestStep};

    let scope = if wsl { "WSL" } else { "SSH" };
    let label = format!("ui-guardian-{}", uuid::Uuid::new_v4().simple());
    let original = Arc::new(std::sync::Mutex::new(None));
    let expected = Arc::new(std::sync::Mutex::new(None::<(String, String)>));

    let seed = {
        let label = label.clone();
        let original = original.clone();
        let expected = expected.clone();
        TestStep::new(&format!("Start a real guarded {scope} process"))
            .set_timeout(Duration::from_secs(75))
            .with_action(move |app, window, _| {
                #[cfg(windows)]
                if wsl {
                    super::wsl_capture_phase("start-guarded-process");
                }
                let source = app.read(|ctx| {
                    let terminal = ActiveSession::as_ref(ctx).terminal_view_id(window).unwrap();
                    let (profile, connection) = crate::remote_server::selected_session::selected_ssh(ctx, window).unwrap();
                    assert_eq!(connection.is_wsl(), wsl);
                    (terminal, profile, connection)
                });
                let root = app.root_view::<RootView>(window).unwrap();
                let workspace = root.read(app, |view, _| view.workspace_view().unwrap().clone());
                let group = workspace.read(app, |view, _| view.active_tab_pane_group().clone());
                let (pane, count, left_panel_open) = group.read(app, |group, ctx| (
                    group.terminal_pane_ids().find(|&pane| {
                        group.terminal_view_from_pane_id(pane, ctx).is_some_and(|view| view.id() == source.0)
                    }).unwrap(),
                    group.visible_pane_ids().len(),
                    group.left_panel_open,
                ));
                *original.lock().unwrap() = Some((pane, count, source.0, left_panel_open));

                let left = app.views_of_type::<LeftPanelView>(window).unwrap()[0].clone();
                left.update(app, |left, ctx| left.handle_action_with_force_open(&LeftPanelAction::Collaboration, false, ctx));
                if !left_panel_open {
                    workspace.update(app, |workspace, ctx| {
                        workspace.handle_action(&WorkspaceAction::ToggleLeftPanel, ctx);
                    });
                }
                let panel = app.views_of_type::<CollaborationPanel>(window).unwrap()[0].clone();
                let (profile, connection) = (source.1, source.2);
                let label = label.clone();
                let expected = expected.clone();
                panel.update(app, |panel, ctx| {
                    panel.remote = None;
                    panel.refresh_processes(ctx);
                    ctx.spawn(async move {
                        let powershell;
                        let mut command = if profile.remote_shell == warp_agent_bus::ssh_remote::RemoteShell::PowerShell {
                            powershell = format!(r"{}\System32\WindowsPowerShell\v1.0\powershell.exe",
                                std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
                            vec!["run", &powershell, "-NoProfile", "-Command",
                                r#"Write-Output "WARPAI_GUI_PID=$PID"; while (($line = [Console]::ReadLine()) -ne $null) { if ($line -ceq 'warpai-fixture-finish') { Write-Output 'WARPAI_GUI_FINISHED'; break } }"#]
                        } else {
                            vec!["run", "/bin/sh", "-c", "printf 'WARPAI_GUI_PID=%s\n' \"$$\"; while IFS= read -r line; do if [ \"$line\" = warpai-fixture-finish ]; then printf '%s\n' WARPAI_GUI_FINISHED; break; fi; done"]
                        };
                        command.extend(["--name", &label, "--background"]);
                        let (code, reply) = connection.guardian_cli(&profile, &command).await.unwrap();
                        assert_eq!(code, 0, "Owned guardian launch failed");
                        let reply = String::from_utf8(reply).unwrap();
                        let id = reply.trim().strip_prefix("Started task ").unwrap().to_owned();
                        let deadline = Instant::now() + Duration::from_secs(15);
                        loop {
                            let (code, output) = connection.guardian_cli(&profile, &["logs", "--id", &id]).await.unwrap();
                            assert_eq!(code, 0);
                            if let Some(marker) = String::from_utf8_lossy(&output).lines()
                                .find(|line| line.starts_with("WARPAI_GUI_PID="))
                            {
                                break (id, marker.to_owned());
                            }
                            assert!(Instant::now() < deadline, "No PID from the original task");
                            Timer::after(Duration::from_millis(100)).await;
                        }
                    }, move |panel, launched, ctx| {
                        *expected.lock().unwrap() = Some(launched);
                        panel.processes.last_poll = None;
                        panel.refresh_processes(ctx);
                    });
                });
            })
    };

    let open = || {
        let expected = expected.clone();
        let label = label.clone();
        TestStep::new(&format!("Open Warpai Processes for {scope}"))
            .set_timeout(Duration::from_secs(75))
            .add_named_assertion(
                "confirmed guardian exposes the named process",
                move |app, window| {
                    let panel = app.views_of_type::<CollaborationPanel>(window).unwrap()[0].clone();
                    let expected = expected.lock().unwrap();
                    warpui::async_assert!(expected.as_ref().is_some_and(|(id, _)| panel.read(
                        app,
                        |panel, ctx| {
                            panel.visible
                                && !panel.processes.pending
                                && panel.processes.entry(Appearance::as_ref(ctx)).is_some()
                                && panel.processes.rows.as_ref().is_some_and(|rows| {
                                    rows.iter().any(|row| {
                                        row.id == *id
                                            && row.name.as_deref() == Some(label.as_str())
                                            && row.program.is_some()
                                            && row.state == "live"
                                            && row.attached == Some(false)
                                    })
                                })
                        }
                    )))
                },
            )
    };

    // Opening the panel starts an asynchronous catalog refresh. Resume is
    // disabled until that refresh confirms the selected writer is free.
    let navigate = || {
        let expected = expected.clone();
        TestStep::new(&format!("Reopen the {scope} process list"))
            .set_timeout(Duration::from_secs(75))
            .with_action(|app, window, _| {
                let panel = app.views_of_type::<CollaborationPanel>(window).unwrap()[0].clone();
                panel.update(app, |panel, ctx| {
                    panel.handle_action(&Action::GuardedProcess(ProcessAction::Open), ctx);
                    assert!(panel.processes.is_open(), "Process panel must open");
                    panel.handle_action(&Action::GuardedProcess(ProcessAction::Back), ctx);
                    assert!(
                        !panel.processes.is_open(),
                        "Back must return to collaboration"
                    );
                    panel.handle_action(&Action::GuardedProcess(ProcessAction::Open), ctx);
                });
            })
            .add_named_assertion("the refreshed process row is resumable", move |app, window| {
                let panel = app.views_of_type::<CollaborationPanel>(window).unwrap()[0].clone();
                let expected = expected.lock().unwrap();
                warpui::async_assert!(panel.read(app, |panel, _| {
                    let processes = &panel.processes;
                    processes.is_open() && !processes.pending
                        && expected.as_ref().is_some_and(|(id, _)| {
                            !processes.resuming.contains_key(id)
                                && processes.rows.as_ref().is_some_and(|rows| rows.iter()
                                    .any(|row| row.id == *id && process_can_resume(row)))
                        })
                }))
            })
    };

    let resume = |attempt| {
        let expected = expected.clone();
        let original = original.clone();
        let diagnostic = Arc::new(std::sync::Mutex::new(String::new()));
        TestStep::new(&format!("Resume the {scope} task from the process panel"))
            .set_timeout(Duration::from_secs(75))
            .with_action({
                let expected = expected.clone();
                move |app, window, _| {
                    #[cfg(windows)]
                    if wsl {
                        super::wsl_capture_phase("resume-guarded-process");
                    }
                    let panel = app.views_of_type::<CollaborationPanel>(window).unwrap()[0].clone();
                    let id = expected.lock().unwrap().as_ref().unwrap().0.clone();
                    panel.update(app, |panel, ctx| {
                        let action = Action::GuardedProcess(ProcessAction::Resume(id.clone()));
                        panel.handle_action(&action, ctx);
                        assert!(panel.processes.resuming.contains_key(&id));
                        panel.handle_action(&action, ctx);
                    });
                }
            })
            .add_named_assertion(
                "the same PID is attached only in a new split",
                {
                let diagnostic = diagnostic.clone();
                move |app, window| {
                    let original = original.lock().unwrap();
                    let (pane, count, terminal, _) = original.as_ref().unwrap();
                    let expected = expected.lock().unwrap();
                    let marker = &expected.as_ref().unwrap().1;
                    let root = app.root_view::<RootView>(window).unwrap();
                    let workspace =
                        root.read(app, |view, _| view.workspace_view().unwrap().clone());
                    let group = workspace.read(app, |view, _| view.active_tab_pane_group().clone());
                    let correct = group.read(app, |group, ctx| {
                        let focused = group.focused_pane_id(ctx);
                        let split = group.visible_pane_ids().len() == count + 1;
                        let new_focus = focused != *pane;
                        let source = group.terminal_view_from_pane_id(*pane, ctx)
                            .is_some_and(|view| {
                                    view.id() == *terminal
                                        && !view
                                            .as_ref(ctx)
                                            .model
                                            .lock()
                                            .has_guarded_task_attachment()
                            });
                        let mut outcome = String::new();
                        let (pending, attached, pid, writer_busy) = group.terminal_view_from_pane_id(focused, ctx)
                            .map_or((false, false, false, false), |view| {
                                let view = view.as_ref(ctx);
                                let pending = view.has_pending_command_or_awaiting_completion(ctx);
                                let model = view.model.lock();
                                let blocks = model.block_list();
                                let output = blocks.active_block().output_to_string();
                                // Never persist shell output, paths or command arguments.
                                if let Some(block) = blocks.blocks().iter().rev().find(|block| block.is_done()) {
                                    let text = block.output_to_string().to_ascii_lowercase();
                                    let category = [
                                        ("permission denied", "permission"), ("connection", "connection"),
                                        ("guardian", "guardian"), ("session", "session"),
                                        ("terminal", "terminal"), ("ssh", "ssh"), ("", "other"),
                                    ].into_iter().find(|(needle, _)| text.contains(*needle)).unwrap().1;
                                    outcome = format!("\nNative resume exit: code={}, category={category}", block.exit_code().value());
                                }
                                let writer_busy = output.contains("Session is owned by another writer")
                                    || blocks.blocks().last().is_some_and(|block| {
                                        block.output_to_string().contains("Session is owned by another writer")
                                    });
                                (pending, model.has_guarded_task_attachment(), output.contains(marker), writer_busy)
                            });
                        *diagnostic.lock().unwrap() = format!(
                            "Native guardian resume: scope={scope}, attempt={attempt}, split={split}, focus={new_focus}, source={source}, pending={pending}, attached={attached}, pid={pid}, writer_busy={writer_busy}{outcome}"
                        );
                        split && new_focus && source && attached && pid
                    });
                    warpui::async_assert!(correct)
                }
                },
            )
            .set_on_failure_handler("record native guardian resume state", move |_, _| {
                if let Some(directory) = std::env::var_os(warpui::integration::ARTIFACTS_DIR_ENV_VAR) {
                    let _ = std::fs::write(
                        std::path::PathBuf::from(directory).join("checkpoint-guardian-resume.txt"),
                        diagnostic.lock().unwrap().as_bytes(),
                    );
                }
                AssertionOutcome::failure("The resumed pane did not show the original process.".into())
            })
    };

    let release = |finish| {
        TestStep::new(if finish {
            "Finish the owned task through the resumed pane"
        } else {
            "Detach the guarded process pane"
        })
        .set_timeout(Duration::from_secs(30))
        .with_action(move |app, window, _| {
            let view = app
                .read(|ctx| ActiveSession::as_ref(ctx).terminal_view_id(window))
                .unwrap();
            let terminal = app
                .views_of_type::<TerminalView>(window)
                .unwrap()
                .into_iter()
                .find(|terminal| terminal.id() == view)
                .unwrap();
            terminal.update(app, |terminal, ctx| {
                if finish {
                    terminal.write_to_pty(&b"warpai-fixture-finish\r"[..], ctx);
                } else {
                    terminal.handle_action(
                        &crate::terminal::view::TerminalAction::DetachGuardedTask,
                        ctx,
                    );
                }
            });
        })
        .add_named_assertion(
            "guarded process view returns to its shell",
            move |app, window| {
                let view = app.read(|ctx| ActiveSession::as_ref(ctx).terminal_view_id(window));
                let detached = app
                    .views_of_type::<TerminalView>(window)
                    .unwrap()
                    .into_iter()
                    .find(|terminal| Some(terminal.id()) == view)
                    .is_some_and(|terminal| {
                        terminal.read(app, |terminal, ctx| {
                            let model = terminal.model.lock();
                            !terminal.has_pending_command_or_awaiting_completion(ctx)
                                && !model.has_guarded_task_attachment()
                                && (!finish
                                    || model.block_list().blocks().iter().any(|block| {
                                        block.is_done()
                                            && block.exit_code().value() == 0
                                            && block
                                                .output_to_string()
                                                .contains("WARPAI_GUI_FINISHED")
                                    }))
                        })
                    });
                warpui::async_assert!(detached)
            },
        )
    };
    let restore = {
        let original = original.clone();
        TestStep::new(&format!("Return to the {scope} source pane")).with_action(
            move |app, window, _| {
                let original = original.lock().unwrap();
                let (pane, _, _, _) = original.as_ref().unwrap();
                let root = app.root_view::<RootView>(window).unwrap();
                let workspace = root.read(app, |view, _| view.workspace_view().unwrap().clone());
                let group = workspace.read(app, |view, _| view.active_tab_pane_group().clone());
                group.update(app, |group, ctx| {
                    let detached = group.focused_pane_id(ctx);
                    assert_ne!(detached, *pane);
                    group.close_pane_and_focus(detached, *pane, ctx);
                });
            },
        )
    };
    let mut steps = vec![
        seed,
        open(),
        navigate(),
        resume(1),
        release(false),
        restore,
        open(),
        navigate(),
        resume(2),
        release(true),
    ];

    let cleanup = TestStep::new(&format!(
        "Close the {scope} split and restore the source pane"
    ))
    .set_timeout(Duration::from_secs(30))
    .with_action({
        let original = original.clone();
        move |app, window, _| {
            let (pane, _, _, left_panel_open) = *original.lock().unwrap().as_ref().unwrap();
            let root = app.root_view::<RootView>(window).unwrap();
            let workspace = root.read(app, |view, _| view.workspace_view().unwrap().clone());
            workspace.update(app, |workspace, ctx| {
                if !left_panel_open && workspace.is_left_panel_open(ctx) {
                    workspace.handle_action(&WorkspaceAction::ToggleLeftPanel, ctx);
                }
            });
            let group = workspace.read(app, |view, _| view.active_tab_pane_group().clone());
            group.update(app, |group, ctx| {
                let focused = group.focused_pane_id(ctx);
                assert_ne!(focused, pane);
                group.close_pane_and_focus(focused, pane, ctx);
            });
        }
    })
    .add_named_assertion(
        "source terminal focus and visible panes are restored",
        move |app, window| {
            let source = original.lock().unwrap();
            let (pane, count, terminal, _) = source.as_ref().unwrap();
            let root = app.root_view::<RootView>(window).unwrap();
            let workspace = root.read(app, |view, _| view.workspace_view().unwrap().clone());
            let group = workspace.read(app, |view, _| view.active_tab_pane_group().clone());
            warpui::async_assert!(group.read(app, |group, ctx| {
                group.focused_pane_id(ctx) == *pane
                    && group.visible_pane_ids().len() == *count
                    && group
                        .terminal_view_from_pane_id(*pane, ctx)
                        .is_some_and(|view| view.id() == *terminal)
            }))
        },
    );

    steps.push(cleanup);
    steps
}

#[cfg(test)]
mod process_tests {
    use super::*;

    #[test]
    fn changing_directories_keeps_the_process_account() {
        let local = Target::Local("/one".into(), None);
        assert!(local.same_account(&Target::Local("/two".into(), Some("/bin".into()))));
    }

    #[test]
    fn creation_preserves_literal_arguments_and_requires_a_program() {
        assert_eq!(
            launch_arguments(r#"python "two words" '$HOME'"#, "").unwrap(),
            ["run", "--background", "--", "python", "two words", "$HOME"]
        );
        assert_eq!(
            launch_arguments("sleep 60", " task ").unwrap(),
            ["run", "--background", "--name", "task", "--", "sleep", "60"]
        );
        assert_eq!(launch_arguments("codex --yolo --name child", "").unwrap(),
            ["run", "--background", "--", "codex", "--yolo", "--name", "child"]);
        for invalid in ["", "  ", "unterminated '", "--", "a\nb"] {
            assert!(launch_arguments(invalid, "").is_none());
        }
        assert!(local_control(&["list", "--json"]).is_some());
    }

    #[test]
    fn history_and_invalid_ids_do_not_appear_in_active_processes() {
        let rows = active_processes(
            br#"[
            {"id":"12345678-0000-4000-8000-000000000001","state":"ended"},
            {"id":"bad","state":"live"},
            {"id":"12345678-0000-4000-8000-000000000002","state":"live"}
        ]"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].id.ends_with('2'));
        assert!(active_processes(b"invalid").is_none());
    }
}
