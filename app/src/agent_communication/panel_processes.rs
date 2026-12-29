use super::*;
use crate::editor::EditorView;
use crate::terminal::available_shells::AvailableShell;
use crate::terminal::guardian_resume::{self, GuardedResumePlan, ResumeRoute};
use crate::terminal::TerminalView;
use warp_agent_bus::companion_ctl::GuardedProcess;
use warpui::elements::{ChildView, CrossAxisAlignment};
use warpui::TypedActionView;
use warpui::WeakViewHandle;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ProcessAction {
    Open,
    Keep(String),
    Unkeep(String),
    New,
    Cancel,
    Create,
    Back,
    Resume(String),
    Detach(String),
    Rename(String),
    SaveName,
    Stop(String),
    ConfirmStop,
    Logs(String),
}

use warp_agent_bus::ssh_files::{ControlFailure, ControlOutput};
use warp_agent_bus::ssh_remote::ConnectionError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowProof {
    AttachedUnkept,
    AttachedKept,
    DetachedKept,
    Legacy,
    Unknown,
}

fn row_proof(row: &GuardedProcess) -> RowProof {
    if row.state != "live" {
        return RowProof::Unknown;
    }
    match (row.attached, row.retained) {
        (Some(true), Some(false)) => RowProof::AttachedUnkept,
        (Some(true), Some(true)) => RowProof::AttachedKept,
        (Some(false), Some(true)) => RowProof::DetachedKept,
        (Some(_), None) if row.logs_available.is_none() => RowProof::Legacy,
        _ => RowProof::Unknown,
    }
}

fn process_can_resume(row: &GuardedProcess) -> bool {
    matches!(row_proof(row), RowProof::DetachedKept)
}

fn process_logs_available(row: &GuardedProcess, proof: RowProof) -> bool {
    match proof {
        RowProof::AttachedUnkept | RowProof::AttachedKept | RowProof::DetachedKept => {
            row.logs_available == Some(true)
        }
        RowProof::Legacy => row.logs_available.is_none() && row.program.is_some(),
        RowProof::Unknown => false,
    }
}

fn connection_failure(error: ConnectionError) -> ControlFailure {
    match error {
        ConnectionError::ConnectionLost | ConnectionError::DeliveryUnknown => {
            ControlFailure::LostReply
        }
        ConnectionError::CompanionUnavailable
        | ConnectionError::SshUnavailable
        | ConnectionError::SshAuthenticationUnavailable => ControlFailure::MissingGuardian,
        ConnectionError::IncompatibleVersion | ConnectionError::FeatureUnavailable => {
            ControlFailure::UnsupportedPeer
        }
        ConnectionError::NotFound => ControlFailure::NoManagedOwner,
        ConnectionError::Conflict => ControlFailure::Conflict,
        ConnectionError::StaleAttachment => ControlFailure::StaleTarget,
        ConnectionError::InvalidInput | ConnectionError::InvalidProfile => {
            ControlFailure::InvalidTarget
        }
        ConnectionError::PermissionDenied => ControlFailure::PermissionDenied,
        ConnectionError::CapacityExceeded => ControlFailure::CapacityExceeded,
    }
}

fn failure_message(failure: ControlFailure) -> &'static str {
    match failure {
        ControlFailure::MissingGuardian => "Guardian is unavailable on this host.",
        ControlFailure::NoManagedOwner => "This process is outside a managed terminal.",
        ControlFailure::NameCollision => "More than one process matches.",
        ControlFailure::StaleTarget => "The process or connection changed.",
        ControlFailure::UnsupportedPeer => "Update Companion to manage this process.",
        ControlFailure::LostReply => "Retention status is unknown. Keep the pane open.",
        ControlFailure::InvalidTarget => "The selected process is no longer valid.",
        ControlFailure::PermissionDenied => "Permission denied.",
        ControlFailure::CapacityExceeded => "The host has reached its managed process limit.",
        ControlFailure::Conflict => "The process changed before the request completed.",
        ControlFailure::Unavailable => "The process request could not be completed.",
    }
}

fn row_title(row: &GuardedProcess) -> String {
    // Older Companions also populate name with the program when no label was set.
    let label = row.name.as_deref().filter(|name| Some(*name) != row.program.as_deref());
    [label, row.agent_alias.as_deref(), row.program.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| row.id.chars().take(8).collect())
}

fn row_subtitle(row: &GuardedProcess, title: &str) -> Option<String> {
    if let Some(alias) = row.agent_alias.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return (alias != title).then(|| warpui::localization::format_text(
            "Agent alias: {}",
            &[("0", alias)],
        ));
    }
    row.program.as_deref().filter(|p| !p.is_empty() && *p != title).map(str::to_owned)
}

#[derive(Clone, PartialEq)]
struct RemoteRouteDetails {
    ssh_arguments: Option<Vec<String>>,
    hostname: String,
    user: String,
}

#[derive(Clone, PartialEq)]
enum Target {
    Remote(SshProfile, SshConnection, RemoteRouteDetails),
    Local(std::path::PathBuf, Option<String>),
}

#[derive(serde::Deserialize)]
struct ResolvedProject {
    root: String,
}

impl Target {
    fn same_account(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local(..), Self::Local(..)) => true,
            (Self::Remote(a, first, _), Self::Remote(b, second, _)) => {
                first == second && a.target == b.target && a.config_file == b.config_file
                    && a.companion_path == b.companion_path && a.remote_shell == b.remote_shell
            }
            _ => false,
        }
    }

    /// Send every panel command with the structured result marker first.
    /// Only bounded status and stdout cross this boundary; raw stderr never does.
    async fn control(&self, arguments: &[&str]) -> Result<ControlOutput, ConnectionError> {
        let mut args = Vec::with_capacity(arguments.len() + 1);
        args.push("--control-result");
        args.extend_from_slice(arguments);
        match self {
            Self::Remote(profile, connection, _) => {
                connection.guardian_control(profile, &args).await
            }
            Self::Local(directory, path) => {
                let mut command = local_control(&args).ok_or(ConnectionError::SshUnavailable)?;
                if args.get(1) == Some(&"run") {
                    if let Some(path) = path {
                        command.env("PATH", path);
                    }
                }
                command
                    .current_dir(directory)
                    .kill_on_drop(true)
                    .env_remove("VIBE_MCP_SERVERS");
                warp_agent_bus::session::without_terminal_binding(&mut command);
                warp_agent_bus::ssh_files::guarded_control(command, None).await
            }
        }
    }

    fn resume_route(&self) -> Result<ResumeRoute, &'static str> {
        match self {
            Self::Local(..) => Ok(ResumeRoute::Local),
            Self::Remote(_, connection, details) => match connection {
                #[cfg(windows)]
                SshConnection::Wsl { distribution, user } => Ok(ResumeRoute::Wsl {
                    distribution: distribution.clone(),
                    user: user.clone(),
                }),
                SshConnection::Native { arguments, .. } => {
                    let arguments = if arguments.is_empty() {
                        details.ssh_arguments.clone().unwrap_or_default()
                    } else {
                        arguments.clone()
                    };
                    ssh_route(arguments, details)
                }
                SshConnection::Multiplexed { .. } => {
                    let Some(arguments) = details.ssh_arguments.clone() else {
                        return Err(
                            "Reconnect the original SSH terminal before restoring this process.",
                        );
                    };
                    ssh_route(arguments, details)
                }
            },
        }
    }

    async fn resolve_project(&self, id: uuid::Uuid) -> Result<String, ControlFailure> {
        let id = id.to_string();
        let output = self
            .control(&["__resolve-project", "--id", &id])
            .await
            .map_err(connection_failure)?;
        if output.status != 0 {
            let failure = output.failure.unwrap_or(if output.status == 2 {
                ControlFailure::UnsupportedPeer
            } else {
                ControlFailure::Unavailable
            });
            return Err(match failure {
                ControlFailure::InvalidTarget => ControlFailure::UnsupportedPeer,
                failure => failure,
            });
        }
        let resolved: ResolvedProject =
            serde_json::from_slice(&output.stdout).map_err(|_| ControlFailure::Unavailable)?;
        if !guardian_resume::valid_root(&resolved.root) {
            return Err(ControlFailure::Unavailable);
        }
        Ok(resolved.root)
    }
}

fn ssh_route(
    arguments: Vec<String>,
    details: &RemoteRouteDetails,
) -> Result<ResumeRoute, &'static str> {
    if arguments.is_empty() || details.hostname.is_empty() || details.user.is_empty() {
        return Err("Reconnect the original SSH terminal before restoring this process.");
    }
    Ok(ResumeRoute::Ssh {
        ssh_arguments: arguments,
        hostname: details.hostname.clone(),
        user: details.user.clone(),
    })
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
    rows.retain(|row| {
        matches!(row.state.as_str(), "live" | "unknown")
            && uuid::Uuid::parse_str(&row.id).is_ok()
    });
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

const STOP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProcessOperation {
    Run,
    Keep,
    Unkeep,
    Stop,
    Rename,
    Logs,
}

struct ProcessReply {
    operation: ProcessOperation,
    id: String,
    result: Result<ControlOutput, ControlFailure>,
}

enum RefreshResult {
    Rows(Vec<GuardedProcess>),
    Failed(&'static str),
}

enum ResumingProcess {
    Resolving { generation: u64, started: Instant },
    Pane(WeakViewHandle<TerminalView>),
}

#[derive(Default)]
pub(super) struct Processes {
    target: Option<Target>,
    create: Option<(ViewHandle<EditorView>, ViewHandle<EditorView>)>,
    generation: u64,
    rows: Option<Vec<GuardedProcess>>,
    pub(super) local_agents: Vec<PanelAgent>,
    resuming: HashMap<String, ResumingProcess>,
    resume_prune_scheduled: bool,
    open: bool,
    pending: bool,
    pending_id: Option<String>,
    last_poll: Option<Instant>,
    rename: Option<(String, ViewHandle<EditorView>)>,
    stop: Option<String>,
    logs: Option<(String, String)>,
    feedback: Option<(String, &'static str)>,
    reconcile: Option<(String, Option<bool>)>,
    stopping: Option<(String, Instant)>,
    load_error: Option<&'static str>,
    message: Option<&'static str>,
    scroll: ClippedScrollStateHandle,
    buttons: std::cell::RefCell<HashMap<ProcessAction, MouseStateHandle>>,
}

fn stop_receipt(stdout: &[u8], id: &str) -> Option<bool> {
    let text = String::from_utf8_lossy(stdout);
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if words.next() != Some(id) {
            continue;
        }
        let words: Vec<_> = words.collect();
        if words.contains(&"observed") {
            return Some(false);
        }
        if words.contains(&"requested") {
            return Some(true);
        }
    }
    None
}

impl Processes {
    pub(super) fn reset(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            resuming: std::mem::take(&mut self.resuming),
            resume_prune_scheduled: self.resume_prune_scheduled,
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

    pub(super) fn entry(&self, appearance: &Appearance) -> Option<Box<dyn Element>> {
        if self.rows.is_none() && self.load_error.is_none() {
            return None;
        }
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
                Target::Remote(profile, _, _) => profile.target.clone(),
                Target::Local(..) => warpui::localization::text("Local account").to_owned(),
            };
            body.add_child(note(appearance, account));
        }
        if let Some(message) = self.load_error {
            body.add_child(note(appearance, warpui::localization::text(message)));
        }
        if let Some(message) = self.message {
            body.add_child(note(appearance, warpui::localization::text(message)));
        }
        body.add_child(self.button(appearance, "New process", ProcessAction::New, !self.pending));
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
        if self.rows.is_none() && self.load_error.is_none() {
            body.add_child(note(
                appearance,
                warpui::localization::text("Loading processes…"),
            ));
        }
        if let Some(rows) = &self.rows {
            if rows.is_empty() && self.load_error.is_none() {
                body.add_child(note(
                    appearance,
                    warpui::localization::text("No guarded processes"),
                ));
            }
            for (index, row) in rows.iter().enumerate() {
                let proof = row_proof(row);
                let title = row_title(row);
                let mut item = Flex::column().with_spacing(GAP_TIGHT);
                item.add_child(heading(appearance, title.clone()));
                if let Some(subtitle) = row_subtitle(row, &title) {
                    item.add_child(note(appearance, subtitle));
                }
                let state = match proof {
                    RowProof::AttachedUnkept => format!(
                        "{} · {}",
                        warpui::localization::text("Attached"),
                        warpui::localization::text("Not kept")
                    ),
                    RowProof::AttachedKept => format!(
                        "{} · {}",
                        warpui::localization::text("Attached"),
                        warpui::localization::text("Kept")
                    ),
                    RowProof::DetachedKept => format!(
                        "{} · {}",
                        warpui::localization::text("Detached"),
                        warpui::localization::text("Kept")
                    ),
                    RowProof::Legacy => {
                        warpui::localization::text("Update Companion to manage this process.")
                            .to_owned()
                    }
                    RowProof::Unknown if row.state == "unknown" => {
                        warpui::localization::text("Process state is unavailable.").to_owned()
                    }
                    RowProof::Unknown => {
                        warpui::localization::text("Refreshing process state…").to_owned()
                    }
                };
                let mut status = format!(
                    "{} · {}",
                    state,
                    row.id.chars().take(8).collect::<String>()
                );
                if let Some(project) = row.project_id.as_deref().and_then(|id| uuid::Uuid::parse_str(id).ok()) {
                    status.push_str(&format!(" · {} {}", warpui::localization::text("Project"),
                        &project.to_string()[..8]));
                }
                item.add_child(note(appearance, status));
                if self.pending && self.pending_id.as_deref() == Some(row.id.as_str()) {
                    item.add_child(note(
                        appearance,
                        warpui::localization::text("Updating process…"),
                    ));
                }
                if self.resuming.contains_key(&row.id) {
                    item.add_child(note(
                        appearance,
                        warpui::localization::text("Resuming process…"),
                    ));
                }
                let stopping = self
                    .stopping
                    .as_ref()
                    .filter(|(id, _)| id == &row.id)
                    .map(|(_, started)| *started);
                let stop_timed_out = stopping
                    .is_some_and(|started| started.elapsed() >= STOP_TIMEOUT);
                if let Some(started) = stopping {
                    let key = if started.elapsed() >= STOP_TIMEOUT {
                        "Stop was requested, but the process is still running."
                    } else {
                        "Stopping…"
                    };
                    item.add_child(note(appearance, warpui::localization::text(key)));
                }
                if let Some((_, key)) = self.feedback.as_ref().filter(|(id, _)| id == &row.id) {
                    item.add_child(note(appearance, warpui::localization::text(key)));
                }
                let unavailable = self.load_error.is_some();
                let blocked = self.pending || stopping.is_some_and(|_| !stop_timed_out);
                let other_enabled = !blocked && !unavailable;
                let mut actions: Vec<(&'static str, ProcessAction, bool)> = Vec::new();
                match proof {
                    RowProof::AttachedUnkept => actions.push((
                        "Keep",
                        ProcessAction::Keep(row.id.clone()),
                        !blocked && !unavailable,
                    )),
                    RowProof::AttachedKept => actions.push((
                        "Unkeep",
                        ProcessAction::Unkeep(row.id.clone()),
                        !blocked && !unavailable,
                    )),
                    RowProof::DetachedKept => actions.push((
                        "Resume",
                        ProcessAction::Resume(row.id.clone()),
                        !blocked && !unavailable && !self.resuming.contains_key(&row.id),
                    )),
                    RowProof::Legacy | RowProof::Unknown => {}
                }
                match proof {
                    RowProof::AttachedUnkept | RowProof::AttachedKept => {
                        actions.push((
                            "Detach",
                            ProcessAction::Detach(row.id.clone()),
                            !blocked && !unavailable,
                        ));
                    }
                    _ => {}
                }
                match proof {
                    RowProof::AttachedUnkept | RowProof::AttachedKept | RowProof::DetachedKept => {
                        actions.push(("Rename", ProcessAction::Rename(row.id.clone()), other_enabled));
                        if process_logs_available(row, proof) {
                            actions.push(("Logs", ProcessAction::Logs(row.id.clone()), other_enabled));
                        }
                        actions.push(("Stop", ProcessAction::Stop(row.id.clone()), other_enabled));
                    }
                    RowProof::Legacy => {
                        if row.program.is_some() {
                            actions.push(("Rename", ProcessAction::Rename(row.id.clone()), other_enabled));
                            if process_logs_available(row, proof) {
                                actions.push(("Logs", ProcessAction::Logs(row.id.clone()), other_enabled));
                            }
                            actions.push(("Stop", ProcessAction::Stop(row.id.clone()), other_enabled));
                        }
                    }
                    RowProof::Unknown => {
                        actions.push(("Rename", ProcessAction::Rename(row.id.clone()), false));
                        if row.logs_available != Some(false) {
                            actions.push(("Logs", ProcessAction::Logs(row.id.clone()), false));
                        }
                        actions.push(("Stop", ProcessAction::Stop(row.id.clone()), false));
                    }
                }
                for pair in actions.chunks(2) {
                    let mut buttons = Flex::row().with_spacing(GAP_ROW);
                    for (caption, action, enabled) in pair {
                        let button = self.button(
                            appearance,
                            caption,
                            action.clone(),
                            *enabled && !self.pending,
                        );
                        buttons.add_child(Expanded::new(1., button).finish());
                    }
                    item.add_child(buttons.finish());
                }
                if let Some((_, logs)) = self.logs.as_ref().filter(|(id, _)| id == &row.id) {
                    item.add_child(detail(appearance, logs.clone()));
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
    fn process_target(&self, ctx: &AppContext) -> Option<Target> {
        let active = crate::workspace::ActiveSession::as_ref(ctx);
        if let Some((profile, connection)) = crate::remote_server::selected_session::selected_ssh(ctx, self.window) {
            let session = active.session(self.window)?;
            let details = RemoteRouteDetails {
                ssh_arguments: session.ssh_arguments().map(|arguments| arguments.to_vec()),
                hostname: session.hostname().to_owned(),
                user: session.user().to_owned(),
            };
            return Some(Target::Remote(profile, connection, details));
        }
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
        self.processes.pending_id = None;
        ctx.spawn(
            async move {
                match target.control(&["list", "--json"]).await {
                    Ok(ControlOutput { status: 0, stdout, .. }) => active_processes(&stdout)
                        .map(RefreshResult::Rows)
                        .unwrap_or(RefreshResult::Failed(failure_message(
                            ControlFailure::Unavailable,
                        ))),
                    Ok(ControlOutput { status, failure, .. }) => {
                        let failure = failure.unwrap_or(if status == 2 {
                            ControlFailure::UnsupportedPeer
                        } else {
                            ControlFailure::Unavailable
                        });
                        RefreshResult::Failed(failure_message(failure))
                    }
                    Err(error) => RefreshResult::Failed(failure_message(connection_failure(error))),
                }
            },
            move |panel, outcome, ctx| {
                if !panel.process_target_current(generation, ctx) {
                    return;
                }
                panel.processes.pending = false;
                panel.processes.pending_id = None;
                match outcome {
                    RefreshResult::Rows(rows) => {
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
                        if panel
                            .processes
                            .feedback
                            .as_ref()
                            .is_some_and(|(id, _)| missing(id))
                        {
                            panel.processes.feedback = None;
                        }
                        if panel
                            .processes
                            .stopping
                            .as_ref()
                            .is_some_and(|(id, _)| missing(id))
                        {
                            panel.processes.stopping = None;
                            panel.processes.stop = None;
                        }
                        if let Some((id, desired)) = panel.processes.reconcile.clone() {
                            if let Some(row) = rows.iter().find(|row| row.id == id) {
                                if desired.is_some_and(|want| {
                                    row.state == "live" && row.retained == Some(want)
                                }) {
                                    panel.processes.reconcile = None;
                                    panel.processes.feedback = Some((
                                        id,
                                        if desired == Some(true) {
                                            "Kept alive"
                                        } else {
                                            "Stops on disconnect"
                                        },
                                    ));
                                }
                            } else {
                                panel.processes.reconcile = None;
                                if panel
                                    .processes
                                    .feedback
                                    .as_ref()
                                    .is_some_and(|(feedback_id, _)| feedback_id == &id)
                                {
                                    panel.processes.feedback = None;
                                }
                            }
                        }
                        panel
                            .processes
                            .buttons
                            .borrow_mut()
                            .retain(|action, _| match action {
                                ProcessAction::Resume(id)
                                | ProcessAction::Detach(id)
                                | ProcessAction::Rename(id)
                                | ProcessAction::Stop(id)
                                | ProcessAction::Logs(id)
                                | ProcessAction::Keep(id)
                                | ProcessAction::Unkeep(id) => rows.iter().any(|row| &row.id == id),
                                _ => true,
                            });
                        panel.processes.load_error = None;
                        panel.processes.rows = Some(rows);
                    }
                    RefreshResult::Failed(message) => {
                        // Keep the last known rows visibly stale; never turn a failed
                        // discovery into an empty successful list.
                        panel.processes.load_error = Some(message);
                    }
                }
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
        let generation = self.processes.generation;
        self.processes.resuming.retain(|_, entry| match entry {
            ResumingProcess::Resolving {
                generation: expected,
                started,
            } => *expected == generation && started.elapsed() < Duration::from_secs(60),
            ResumingProcess::Pane(terminal) => terminal.upgrade(app).is_some_and(|terminal| {
                let view = terminal.as_ref(app);
                view.has_pending_command_or_awaiting_completion(app)
                    || view.model.lock().has_guarded_task_attachment()
            }),
        });
        self.processes.resuming.len() != count
    }

    fn apply_control_failure(
        &mut self,
        id: Option<String>,
        failure: ControlFailure,
        reconcile_retention: Option<bool>,
        ctx: &mut ViewContext<Self>,
    ) {
        if let Some(id) = id {
            if let Some(desired) = reconcile_retention.filter(|_| failure == ControlFailure::LostReply) {
                self.processes.reconcile = Some((id.clone(), Some(desired)));
            }
            self.processes.feedback = Some((id, failure_message(failure)));
        }
        self.processes.last_poll = None;
        self.refresh_processes(ctx);
    }

    fn apply_process_reply(
        &mut self,
        operation: ProcessOperation,
        id: String,
        result: Result<ControlOutput, ControlFailure>,
        ctx: &mut ViewContext<Self>,
    ) {
        match operation {
            ProcessOperation::Run => match result {
                Ok(output) if output.status == 0 => {
                    self.processes.create = None;
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                }
                Ok(output) => {
                    let failure = output.failure.unwrap_or(if output.status == 2 {
                        ControlFailure::UnsupportedPeer
                    } else {
                        ControlFailure::Unavailable
                    });
                    self.processes.message = Some(failure_message(failure));
                }
                Err(failure) => self.processes.message = Some(failure_message(failure)),
            },
            ProcessOperation::Keep | ProcessOperation::Unkeep => {
                let desired = operation == ProcessOperation::Keep;
                match result {
                    Ok(output) if output.status == 0 => {
                        self.processes.feedback = Some((
                            id,
                            if desired { "Kept alive" } else { "Stops on disconnect" },
                        ));
                        self.processes.last_poll = None;
                        self.refresh_processes(ctx);
                    }
                    Ok(output) => {
                        let failure = output.failure.unwrap_or(if output.status == 2 {
                            ControlFailure::UnsupportedPeer
                        } else {
                            ControlFailure::Unavailable
                        });
                        self.apply_control_failure(Some(id), failure, Some(desired), ctx);
                    }
                    Err(failure) => {
                        self.apply_control_failure(Some(id), failure, Some(desired), ctx);
                    }
                }
            }
            ProcessOperation::Stop => match result {
                Ok(output) => {
                    if let Some(requested) = stop_receipt(&output.stdout, &id) {
                        if requested {
                            self.processes.stopping = Some((id.clone(), Instant::now()));
                        } else if self
                            .processes
                            .stopping
                            .as_ref()
                            .is_some_and(|(stopping_id, _)| stopping_id == &id)
                        {
                            self.processes.stopping = None;
                        }
                        self.processes.feedback = None;
                        self.processes.last_poll = None;
                        self.refresh_processes(ctx);
                    } else if output.status == 0 {
                        self.processes.feedback = None;
                        self.processes.last_poll = None;
                        self.refresh_processes(ctx);
                    } else {
                        let failure = output.failure.unwrap_or(if output.status == 2 {
                            ControlFailure::UnsupportedPeer
                        } else {
                            ControlFailure::Unavailable
                        });
                        let message = if failure == ControlFailure::LostReply {
                            "Stop status is unknown. Check the process list before retrying."
                        } else {
                            failure_message(failure)
                        };
                        self.processes.feedback = Some((id, message));
                        self.processes.last_poll = None;
                        self.refresh_processes(ctx);
                    }
                }
                Err(failure) => {
                    let message = if failure == ControlFailure::LostReply {
                        "Stop status is unknown. Check the process list before retrying."
                    } else {
                        failure_message(failure)
                    };
                    self.processes.feedback = Some((id, message));
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                }
            },
            ProcessOperation::Rename => match result {
                Ok(output) if output.status == 0 => {
                    if self
                        .processes
                        .rename
                        .as_ref()
                        .is_some_and(|(rename_id, _)| rename_id == &id)
                    {
                        self.processes.rename = None;
                    }
                    self.processes.feedback = None;
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                }
                Ok(output) => {
                    let failure = output.failure.unwrap_or(if output.status == 2 {
                        ControlFailure::UnsupportedPeer
                    } else {
                        ControlFailure::Unavailable
                    });
                    self.apply_control_failure(Some(id), failure, None, ctx);
                }
                Err(failure) => self.apply_control_failure(Some(id), failure, None, ctx),
            },
            ProcessOperation::Logs => match result {
                Ok(output) if output.status == 0 => {
                    self.processes.logs = Some((
                        id,
                        String::from_utf8_lossy(&output.stdout).into_owned(),
                    ));
                    self.processes.feedback = None;
                }
                Ok(output) => {
                    let failure = output.failure.unwrap_or(if output.status == 2 {
                        ControlFailure::UnsupportedPeer
                    } else {
                        ControlFailure::Unavailable
                    });
                    self.apply_control_failure(Some(id), failure, None, ctx);
                }
                Err(failure) => self.apply_control_failure(Some(id), failure, None, ctx),
            },
        }
        ctx.notify();
    }

    pub(super) fn process_action(&mut self, action: &ProcessAction, ctx: &mut ViewContext<Self>) {
        if !self.visible {
            return;
        }
        if self.processes.create.is_some()
            && !matches!(action, ProcessAction::Create | ProcessAction::Cancel)
        {
            return;
        }
        match action {
            ProcessAction::Open => {
                // Navigation can race a focus change. Discard stale rows before
                // opening, while keeping all row actions fenced to their route.
                let target = self.process_target(ctx);
                if self.processes.target != target {
                    self.processes.reset();
                    self.processes.target = target;
                }
                self.processes.last_poll = None;
                self.processes.open = true;
                self.refresh_processes(ctx);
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
        let generation = self.processes.generation;
        if !self.process_target_current(generation, ctx) {
            return;
        }
        let Some(target) = self.processes.target.clone() else {
            return;
        };
        let row_for = |processes: &Processes, id: &str| {
            processes
                .rows
                .as_ref()
                .and_then(|rows| rows.iter().find(|row| row.id == id))
                .cloned()
        };
        let mut operation = ProcessOperation::Run;
        let mut id = String::new();
        let mut arguments: Vec<String> = Vec::new();
        match action {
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
                self.processes.feedback = None;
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
                operation = ProcessOperation::Run;
                arguments = args;
            }
            ProcessAction::Keep(selected) | ProcessAction::Unkeep(selected) => {
                let keep = matches!(action, ProcessAction::Keep(_));
                let Some(row) = row_for(&self.processes, selected) else {
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                    ctx.notify();
                    return;
                };
                let valid = uuid::Uuid::parse_str(&row.id).is_ok()
                    && matches!(
                        (row_proof(&row), keep),
                        (RowProof::AttachedUnkept, true) | (RowProof::AttachedKept, false)
                    );
                if !valid || self.processes.load_error.is_some() {
                    self.processes.feedback = Some((
                        row.id.clone(),
                        failure_message(ControlFailure::StaleTarget),
                    ));
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                    ctx.notify();
                    return;
                }
                operation = if keep {
                    ProcessOperation::Keep
                } else {
                    ProcessOperation::Unkeep
                };
                id = row.id.clone();
                arguments = vec![
                    if keep { "keep" } else { "unkeep" }.to_owned(),
                    "--id".to_owned(),
                    row.id,
                ];
            }
            ProcessAction::Resume(selected) => {
                self.prune_resuming_processes(ctx);
                let Some(row) = row_for(&self.processes, selected) else {
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                    ctx.notify();
                    return;
                };
                if !process_can_resume(&row)
                    || self.processes.load_error.is_some()
                    || self.processes.resuming.contains_key(&row.id)
                {
                    if !process_can_resume(&row) {
                        self.processes.feedback = Some((
                            row.id.clone(),
                            failure_message(ControlFailure::StaleTarget),
                        ));
                        self.processes.last_poll = None;
                        self.refresh_processes(ctx);
                        ctx.notify();
                    }
                    return;
                }
                let Some(task) = uuid::Uuid::parse_str(&row.id).ok() else {
                    self.processes.feedback = Some((
                        row.id.clone(),
                        failure_message(ControlFailure::StaleTarget),
                    ));
                    ctx.notify();
                    return;
                };
                self.processes.feedback = None;
                let route = match target.resume_route() {
                    Ok(route) => route,
                    Err(message) => {
                        self.processes.feedback = Some((row.id.clone(), message));
                        ctx.notify();
                        return;
                    }
                };
                let Some(host) = self.capture_resume_host(&route, ctx) else {
                    self.processes.feedback = Some((
                        row.id.clone(),
                        failure_message(ControlFailure::Unavailable),
                    ));
                    ctx.notify();
                    return;
                };
                let row_id = row.id.clone();
                self.processes.resuming.insert(
                    row_id.clone(),
                    ResumingProcess::Resolving {
                        generation,
                        started: Instant::now(),
                    },
                );
                self.schedule_resuming_prune(ctx);
                ctx.spawn(
                    async move {
                        let result = target.resolve_project(task).await;
                        (row_id, route, host, task, result)
                    },
                    move |panel, (row_id, route, host, task, result), ctx| {
                        if !panel.process_target_current(generation, ctx) {
                            panel.remove_resolving_process(&row_id, generation);
                            ctx.notify();
                            return;
                        }
                        match result {
                            Ok(root) => {
                                let plan = GuardedResumePlan {
                                    workload_id: task,
                                    root,
                                    route,
                                };
                                match panel.create_guarded_resume_pane(plan, host, ctx) {
                                    Some(terminal) => {
                                        panel.processes.resuming.insert(
                                            row_id,
                                            ResumingProcess::Pane(terminal),
                                        );
                                        panel.schedule_resuming_prune(ctx);
                                    }
                                    None => {
                                        panel.remove_resolving_process(&row_id, generation);
                                        panel.processes.feedback = Some((
                                            row_id,
                                            failure_message(ControlFailure::Unavailable),
                                        ));
                                        panel.processes.last_poll = None;
                                        panel.refresh_processes(ctx);
                                    }
                                }
                            }
                            Err(failure) => {
                                panel.remove_resolving_process(&row_id, generation);
                                panel.processes.feedback =
                                    Some((row_id, failure_message(failure)));
                                panel.processes.last_poll = None;
                                panel.refresh_processes(ctx);
                            }
                        }
                        ctx.notify();
                    },
                );
                ctx.notify();
                return;
            }
            ProcessAction::Detach(selected) => {
                let Some(row) = row_for(&self.processes, selected) else {
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                    ctx.notify();
                    return;
                };
                let attached = row.state == "live"
                    && row.attached == Some(true)
                    && uuid::Uuid::parse_str(&row.id).is_ok();
                if !attached || self.processes.load_error.is_some() {
                    self.processes.feedback = Some((
                        row.id.clone(),
                        failure_message(ControlFailure::StaleTarget),
                    ));
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                    ctx.notify();
                    return;
                }
                let Some(terminal) = self.active_guarded_terminal(ctx) else {
                    self.processes.feedback = Some((
                        row.id,
                        "Focus the attached terminal to detach this process.",
                    ));
                    ctx.notify();
                    return;
                };
                let attached_id = terminal.read(ctx, |view, _| {
                    view.model
                        .lock()
                        .guarded_workload_id()
                        .map(str::to_owned)
                });
                if attached_id.as_deref() != Some(row.id.as_str()) {
                    self.processes.feedback = Some((
                        row.id,
                        "Focus the attached terminal for this guarded process.",
                    ));
                    ctx.notify();
                    return;
                }
                terminal.update(ctx, |terminal, ctx| {
                    terminal.handle_action(
                        &crate::terminal::view::TerminalAction::DetachGuardedTask,
                        ctx,
                    );
                });
                self.processes.feedback = None;
                ctx.notify();
                return;
            }
            ProcessAction::Rename(selected) => {
                let Some(row) = row_for(&self.processes, selected) else {
                    return;
                };
                let allowed = matches!(
                    row_proof(&row),
                    RowProof::AttachedUnkept | RowProof::AttachedKept | RowProof::DetachedKept
                ) || (row_proof(&row) == RowProof::Legacy && row.program.is_some());
                if !allowed || self.processes.load_error.is_some() {
                    self.processes.feedback = Some((
                        row.id.clone(),
                        failure_message(ControlFailure::StaleTarget),
                    ));
                    ctx.notify();
                    return;
                }
                let name = row.name.clone().unwrap_or_default();
                let editor = ctx.add_typed_action_view(|ctx| {
                    let mut editor = EditorView::single_line(Default::default(), ctx);
                    editor.set_placeholder_text(warpui::localization::text("New task name"), ctx);
                    editor.set_buffer_text(&name, ctx);
                    editor
                });
                ctx.focus(&editor);
                self.processes.rename = Some((row.id, editor));
                self.processes.stop = None;
                self.processes.feedback = None;
                ctx.notify();
                return;
            }
            ProcessAction::Stop(selected) => {
                let Some(row) = row_for(&self.processes, selected) else {
                    return;
                };
                let allowed = matches!(
                    row_proof(&row),
                    RowProof::AttachedUnkept | RowProof::AttachedKept | RowProof::DetachedKept
                ) || (row_proof(&row) == RowProof::Legacy && row.program.is_some());
                if !allowed || self.processes.load_error.is_some() {
                    self.processes.feedback = Some((
                        row.id.clone(),
                        failure_message(ControlFailure::StaleTarget),
                    ));
                    ctx.notify();
                    return;
                }
                self.processes.stop = Some(row.id);
                self.processes.rename = None;
                self.processes.feedback = None;
                ctx.notify();
                return;
            }
            ProcessAction::ConfirmStop => {
                let Some(selected) = self.processes.stop.take() else {
                    return;
                };
                let Some(row) = row_for(&self.processes, &selected) else {
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                    ctx.notify();
                    return;
                };
                let allowed = uuid::Uuid::parse_str(&row.id).is_ok()
                    && (matches!(
                        row_proof(&row),
                        RowProof::AttachedUnkept | RowProof::AttachedKept | RowProof::DetachedKept
                    ) || (row_proof(&row) == RowProof::Legacy && row.program.is_some()));
                if !allowed || self.processes.load_error.is_some() {
                    self.processes.feedback = Some((
                        row.id.clone(),
                        failure_message(ControlFailure::StaleTarget),
                    ));
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                    ctx.notify();
                    return;
                }
                operation = ProcessOperation::Stop;
                id = row.id.clone();
                arguments = vec!["stop".to_owned(), "--id".to_owned(), row.id];
            }
            ProcessAction::Logs(selected) => {
                let Some(row) = row_for(&self.processes, selected) else {
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                    ctx.notify();
                    return;
                };
                let proof = row_proof(&row);
                let available = uuid::Uuid::parse_str(&row.id).is_ok()
                    && process_logs_available(&row, proof)
                    && self.processes.load_error.is_none();
                if !available {
                    self.processes.feedback = Some((
                        row.id,
                        "Logs are unavailable for this process.",
                    ));
                    ctx.notify();
                    return;
                }
                operation = ProcessOperation::Logs;
                id = row.id.clone();
                arguments = vec!["logs".to_owned(), "--id".to_owned(), row.id];
            }
            ProcessAction::SaveName => {
                let Some((selected, editor)) = self.processes.rename.as_ref() else {
                    return;
                };
                let name = editor.as_ref(ctx).buffer_text(ctx);
                if name.trim().is_empty() || name.len() > 128 || name.chars().any(char::is_control)
                {
                    self.processes.message = Some("Invalid task name");
                    ctx.notify();
                    return;
                }
                let selected = selected.clone();
                let Some(row) = row_for(&self.processes, &selected) else {
                    self.processes.rename = None;
                    self.processes.last_poll = None;
                    self.refresh_processes(ctx);
                    ctx.notify();
                    return;
                };
                let allowed = uuid::Uuid::parse_str(&row.id).is_ok()
                    && (matches!(
                        row_proof(&row),
                        RowProof::AttachedUnkept | RowProof::AttachedKept | RowProof::DetachedKept
                    ) || (row_proof(&row) == RowProof::Legacy && row.program.is_some()));
                if !allowed || self.processes.load_error.is_some() {
                    self.processes.feedback = Some((
                        row.id,
                        failure_message(ControlFailure::StaleTarget),
                    ));
                    ctx.notify();
                    return;
                }
                operation = ProcessOperation::Rename;
                id = row.id.clone();
                arguments = vec!["rename".to_owned(), "--id".to_owned(), row.id, name];
            }
            _ => return,
        }
        if operation != ProcessOperation::Run && uuid::Uuid::parse_str(&id).is_err() {
            return;
        }
        self.processes.pending = true;
        self.processes.pending_id = (operation != ProcessOperation::Run).then(|| id.clone());
        self.processes.reconcile = None;
        self.processes.feedback = None;
        self.processes.message = None;
        if operation == ProcessOperation::Stop {
            self.processes.stopping = None;
        }
        if operation != ProcessOperation::Logs
            && self
                .processes
                .logs
                .as_ref()
                .is_some_and(|(logs_id, _)| logs_id == &id)
        {
            self.processes.logs = None;
        }
        let reply_id = id;
        ctx.spawn(
            async move {
                let refs: Vec<&str> = arguments.iter().map(String::as_str).collect();
                let result = target.control(&refs).await.map_err(connection_failure);
                ProcessReply {
                    operation,
                    id: reply_id,
                    result,
                }
            },
            move |panel, reply, ctx| {
                if !panel.process_target_current(generation, ctx) {
                    return;
                }
                panel.processes.pending = false;
                let pending_id = panel.processes.pending_id.take();
                if reply.operation != ProcessOperation::Run
                    && pending_id.as_deref() != Some(reply.id.as_str())
                {
                    return;
                }
                if !panel.processes.open {
                    return;
                }
                panel.apply_process_reply(reply.operation, reply.id, reply.result, ctx);
            },
        );
        ctx.notify();
    }

    fn remove_resolving_process(&mut self, id: &str, generation: u64) {
        if matches!(
            self.processes.resuming.get(id),
            Some(ResumingProcess::Resolving {
                generation: expected,
                ..
            }) if *expected == generation
        ) {
            self.processes.resuming.remove(id);
        }
    }

    fn schedule_resuming_prune(&mut self, ctx: &mut ViewContext<Self>) {
        if self.processes.resuming.is_empty() || self.processes.resume_prune_scheduled {
            return;
        }
        self.processes.resume_prune_scheduled = true;
        ctx.spawn(
            async move {
                warpui::r#async::Timer::after(Duration::from_secs(2)).await;
            },
            |panel, _, ctx| {
                panel.processes.resume_prune_scheduled = false;
                if panel.prune_resuming_processes(ctx) {
                    ctx.notify();
                }
                panel.schedule_resuming_prune(ctx);
            },
        );
    }

    fn capture_resume_host(&self, route: &ResumeRoute, ctx: &ViewContext<Self>) -> Option<ResumeHost> {
        use crate::root_view::RootView;
        let root = ctx.root_view::<RootView>(self.window)?;
        let workspace = root.as_ref(ctx).workspace_view().cloned()?;
        let group = workspace.as_ref(ctx).active_tab_pane_group().clone();
        let source_terminal =
            crate::workspace::ActiveSession::as_ref(ctx).terminal_view_id(self.window);
        let (base_pane, chosen_shell) = group.read(ctx, |group, ctx| {
            let base_pane = source_terminal
                .and_then(|terminal| {
                    group.terminal_pane_ids().find(|&pane| {
                        group
                            .terminal_view_from_pane_id(pane, ctx)
                            .is_some_and(|view| view.id() == terminal)
                    })
                })
                .and_then(|pane| pane.as_terminal_pane_id())
                .or_else(|| group.focused_pane_id(ctx).as_terminal_pane_id())?;
            let view = group.terminal_view_from_pane_id(base_pane, ctx)?;
            let view = view.as_ref(ctx);
            let source_id = view.active_block_session_id()?;
            let sessions = view.sessions_model().as_ref(ctx);
            let source = sessions.get(source_id)?;
            #[cfg(windows)]
            if let ResumeRoute::Wsl { distribution, user } = route {
                let shell = AvailableShell::wsl_for_resume(distribution, user)?;
                return Some((base_pane, Some(shell)));
            }
            let shell_session = match route {
                ResumeRoute::Local => Some(source),
                _ => source.spawning_session_id().and_then(|id| sessions.get(id)),
            };
            Some((base_pane, resume_shell(shell_session.as_deref())))
        })?;
        let mut env_vars = HashMap::new();
        if matches!(route, ResumeRoute::Ssh { .. }) {
            env_vars.insert(
                std::ffi::OsString::from("WARP_USE_SSH_WRAPPER"),
                std::ffi::OsString::from("1"),
            );
        }
        Some(ResumeHost {
            base_pane,
            chosen_shell,
            env_vars,
        })
    }

    fn active_guarded_terminal(&self, ctx: &ViewContext<Self>) -> Option<ViewHandle<TerminalView>> {
        use crate::root_view::RootView;
        let root = ctx.root_view::<RootView>(self.window)?;
        let workspace = root.as_ref(ctx).workspace_view().cloned()?;
        let group = workspace.as_ref(ctx).active_tab_pane_group().clone();
        group.read(ctx, |group, ctx| {
            group.focused_session_view(ctx).filter(|view| {
                view.as_ref(ctx)
                    .model
                    .lock()
                    .has_guarded_task_attachment()
            })
        })
    }

    fn create_guarded_resume_pane(
        &self,
        plan: GuardedResumePlan,
        host: ResumeHost,
        ctx: &mut ViewContext<Self>,
    ) -> Option<WeakViewHandle<TerminalView>> {
        use crate::{pane_group::Direction, root_view::RootView};
        let root = ctx.root_view::<RootView>(self.window)?;
        let workspace = root.as_ref(ctx).workspace_view().cloned()?;
        let group = workspace.as_ref(ctx).active_tab_pane_group().clone();
        #[cfg(not(windows))]
        let env_vars = host.env_vars;
        #[cfg(windows)]
        let mut env_vars = host.env_vars;
        #[cfg(windows)]
        if matches!(plan.route, ResumeRoute::Wsl { .. }) {
            env_vars.insert("WARP_INITIAL_WORKING_DIR".into(), plan.root.clone().into());
        }
        let startup_directory = matches!(plan.route, ResumeRoute::Local)
            .then(|| std::path::PathBuf::from(&plan.root));
        group.update(ctx, |group, ctx| {
            if group
                .terminal_view_from_pane_id(host.base_pane, ctx)
                .is_none()
            {
                return None;
            }
            let view = group.add_guarded_resume_pane(
                Direction::Right,
                Some(host.base_pane.into()),
                host.chosen_shell,
                startup_directory,
                env_vars,
                ctx,
            )?;
            view.update(ctx, |terminal, ctx| {
                terminal.queue_guarded_resume(plan, ctx);
            });
            Some(view.downgrade())
        })
    }
}

struct ResumeHost {
    base_pane: crate::pane_group::TerminalPaneId,
    chosen_shell: Option<AvailableShell>,
    env_vars: HashMap<std::ffi::OsString, std::ffi::OsString>,
}

fn resume_shell(
    session: Option<&crate::terminal::model::session::Session>,
) -> Option<AvailableShell> {
    #[cfg(feature = "local_tty")]
    {
        let session = session?;
        #[cfg(windows)]
        if session.is_wsl() {
            if let Some(distro) = session.wsl_distro_name() {
                return Some(AvailableShell::new_wsl(distro.to_owned()));
            }
        }
        if let Some(launch) = session.launch_data() {
            match launch {
                crate::terminal::ShellLaunchData::Executable {
                    executable_path,
                    shell_type,
                } => {
                    if let Ok(shell) =
                        AvailableShell::try_from(executable_path.to_string_lossy().as_ref())
                    {
                        return Some(shell);
                    }
                    if let Some(command) =
                        executable_path.file_name().and_then(|name| name.to_str())
                    {
                        return Some(AvailableShell::new_custom_shell(
                            command.to_owned(),
                            executable_path.clone(),
                            *shell_type,
                        ));
                    }
                }
                crate::terminal::ShellLaunchData::MSYS2 {
                    executable_path,
                    shell_type,
                } => {
                    if let Some(command) =
                        executable_path.file_name().and_then(|name| name.to_str())
                    {
                        return Some(AvailableShell::new_msys2(
                            command.to_owned(),
                            executable_path.clone(),
                            *shell_type,
                        ));
                    }
                }
                crate::terminal::ShellLaunchData::WSL { distro } => {
                    return Some(AvailableShell::new_wsl(distro.clone()));
                }
                crate::terminal::ShellLaunchData::DockerSandbox {
                    sbx_path,
                    base_image,
                } => {
                    return Some(AvailableShell::new_docker_sandbox_shell(
                        sbx_path.clone(),
                        base_image.clone(),
                    ));
                }
            }
        }
        session
            .shell()
            .shell_path()
            .as_deref()
            .and_then(|path| AvailableShell::try_from(path).ok())
    }
    #[cfg(not(feature = "local_tty"))]
    {
        let _ = session;
        None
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
                                && panel.processes.target == panel.process_target(ctx)
                                && !panel.processes.pending
                                && panel.processes.entry(Appearance::as_ref(ctx)).is_some()
                                && panel.processes.rows.as_ref().is_some_and(|rows| {
                                    rows.iter().any(|row| {
                                        row.id == *id
                                            && row.name.as_deref() == Some(label.as_str())
                                            && row.program.is_some()
                                            && row.state == "live"
                                            && row.attached == Some(false)
                                            && row.retained == Some(true)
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
                        assert!(
                            panel.processes.resuming.contains_key(&id),
                            "resume was not reserved: feedback={:?} target={}",
                            panel.processes.feedback,
                            panel.processes.target.is_some()
                        );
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
                        let (pending, attached, pid, writer_busy, stage, failure, submitted, observation) = group
                            .terminal_view_from_pane_id(focused, ctx)
                            .map_or((false, false, false, false, "none", "none", false, "none"), |view| {
                                let view = view.as_ref(ctx);
                                let (stage, failure, submitted, observation) =
                                    view.guarded_resume_diagnostics();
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
                                (pending, model.has_guarded_task_attachment(), output.contains(marker), writer_busy, stage.unwrap_or("none"), failure.unwrap_or("none"), submitted, observation.unwrap_or("none"))
                            });
                        *diagnostic.lock().unwrap() = format!(
                            "Native guardian resume: scope={scope}, attempt={attempt}, split={split}, focus={new_focus}, source={source}, pending={pending}, attached={attached}, pid={pid}, writer_busy={writer_busy}{outcome}\nNative guardian resume detail: stage={stage} failure={failure} submitted={submitted} observation={observation}"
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
    fn resume_shell_preserves_inherited_shell_launch_data() {
        use crate::terminal::model::session::Session;
        use crate::terminal::local_tty::shell::supported_shell_path_and_type;
        use crate::terminal::ShellLaunchData;
        let shell = if cfg!(windows) { "powershell.exe" } else { "/bin/bash" };
        let (executable_path, shell_type) = supported_shell_path_and_type(shell).expect("native shell");
        let launch = ShellLaunchData::Executable { executable_path, shell_type };
        let session = Session::test().with_shell_launch_data(launch.clone());
        let inherited = resume_shell(Some(&session)).expect("inherited shell");
        assert_eq!(inherited.get_valid_shell_path_and_type(), Some(launch));
    }

    #[test]
    fn resume_route_requires_original_ssh_details() {
        let profile = SshProfile {
            target: "fixture".into(),
            config_file: None,
            remote_root: "/project".into(),
            companion_path: "/home/user/.config/warpai/bin/warpai-companion".into(),
            remote_shell: warp_agent_bus::ssh_remote::RemoteShell::Posix,
        };
        let connection = SshConnection::Multiplexed {
            socket: "/tmp/ssh-fixture".into(),
            wsl: None,
        };
        let details = RemoteRouteDetails {
            ssh_arguments: None,
            hostname: "fixture".into(),
            user: "user".into(),
        };
        assert!(Target::Remote(profile.clone(), connection.clone(), details).resume_route().is_err());
        let details = RemoteRouteDetails {
            ssh_arguments: Some(vec!["user@fixture".into()]),
            hostname: "fixture".into(),
            user: "user".into(),
        };
        assert!(matches!(
            Target::Remote(profile, connection, details).resume_route(),
            Ok(ResumeRoute::Ssh { ssh_arguments, hostname, user })
                if ssh_arguments == vec!["user@fixture"] && hostname == "fixture" && user == "user"
        ));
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

    fn guarded(
        id: &str,
        attached: Option<bool>,
        retained: Option<bool>,
    ) -> GuardedProcess {
        GuardedProcess {
            id: id.into(),
            name: Some("sleep".into()),
            program: Some("sleep".into()),
            state: "live".into(),
            attached,
            retained,
            project_id: None,
            agent_alias: None,
            logs_available: None,
        }
    }

    #[test]
    fn history_and_invalid_ids_do_not_appear_in_active_processes() {
        let rows = active_processes(
            br#"[
            {"id":"12345678-0000-4000-8000-000000000001","state":"ended"},
            {"id":"bad","state":"live"},
            {"id":"12345678-0000-4000-8000-000000000002","state":"live"},
            {"id":"12345678-0000-4000-8000-000000000003","state":"unknown"}
        ]"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].id.ends_with('2'));
        assert!(rows[1].id.ends_with('3'));
        assert!(active_processes(b"invalid").is_none());
    }

    #[test]
    fn row_actions_require_confirmed_attachment_and_retention_proof() {
        let id = "12345678-0000-4000-8000-000000000001";
        assert_eq!(row_proof(&guarded(id, Some(true), Some(false))), RowProof::AttachedUnkept);
        assert_eq!(row_proof(&guarded(id, Some(true), Some(true))), RowProof::AttachedKept);
        assert_eq!(row_proof(&guarded(id, Some(false), Some(true))), RowProof::DetachedKept);
        assert!(process_can_resume(&guarded(id, Some(false), Some(true))));
        for invalid in [
            guarded(id, None, Some(true)),
            guarded(id, Some(false), None),
            guarded(id, Some(false), Some(false)),
            guarded(id, Some(true), Some(false)),
            guarded(id, Some(true), Some(true)),
        ] {
            assert!(!process_can_resume(&invalid));
        }
        let legacy = guarded(id, Some(false), None);
        assert_eq!(row_proof(&legacy), RowProof::Legacy);
        assert!(!process_can_resume(&legacy));
        let mut unknown_state = guarded(id, Some(false), Some(true));
        unknown_state.state = "unknown".into();
        assert_eq!(row_proof(&unknown_state), RowProof::Unknown);
        let mut degraded = guarded(id, Some(true), None);
        degraded.logs_available = Some(false);
        assert_eq!(row_proof(&degraded), RowProof::Unknown);
        assert_eq!(row_proof(&guarded(id, None, None)), RowProof::Unknown);
        let mut legacy_logs = guarded(id, Some(false), None);
        legacy_logs.logs_available = Some(false);
        assert_eq!(row_proof(&legacy_logs), RowProof::Unknown);
        for (attached, retained) in [(true, false), (true, true), (false, true)] {
            let mut row = guarded(id, Some(attached), Some(retained));
            let proof = row_proof(&row);
            assert!(!process_logs_available(&row, proof));
            row.logs_available = Some(false);
            assert!(!process_logs_available(&row, proof));
            row.logs_available = Some(true);
            assert!(process_logs_available(&row, proof));
        }
        assert!(process_logs_available(&legacy, RowProof::Legacy));
        assert!(!process_logs_available(&degraded, RowProof::Unknown));
    }

    #[test]
    fn row_title_prefers_label_and_hides_equal_secondary_values() {
        let mut row = guarded("12345678-0000-4000-8000-000000000001", Some(true), Some(true));
        assert_eq!(row_title(&row), "sleep");
        assert_eq!(row_subtitle(&row, "sleep"), None);
        row.name = Some("renamed".into());
        assert_eq!(row_title(&row), "renamed");
        assert_eq!(row_subtitle(&row, "renamed"), Some("sleep".into()));
        row.agent_alias = Some("renamed".into());
        assert_eq!(row_subtitle(&row, "renamed"), None);
        row.agent_alias = Some("qoder-cn-5d530360".into());
        assert!(row_subtitle(&row, "renamed")
            .unwrap()
            .contains("qoder-cn-5d530360"));
        row.name = Some("node".into());
        row.program = Some("node".into());
        assert_eq!(row_title(&row), "qoder-cn-5d530360");
        assert_eq!(row_subtitle(&row, &row_title(&row)), None);
        row.program = Some("renamed".into());
        row.agent_alias = None;
        assert_eq!(row_subtitle(&row, "renamed"), None);
    }

    #[test]
    fn distinct_control_failures_map_to_distinct_safe_messages() {
        let failures = [
            ControlFailure::MissingGuardian,
            ControlFailure::NoManagedOwner,
            ControlFailure::NameCollision,
            ControlFailure::StaleTarget,
            ControlFailure::UnsupportedPeer,
            ControlFailure::LostReply,
            ControlFailure::InvalidTarget,
            ControlFailure::PermissionDenied,
            ControlFailure::CapacityExceeded,
            ControlFailure::Conflict,
            ControlFailure::Unavailable,
        ];
        let mut messages = std::collections::HashSet::new();
        for failure in failures {
            let message = failure_message(failure);
            assert!(messages.insert(message), "duplicate message for {failure:?}");
            assert_eq!(warpui::localization::text_in(
                warpui::localization::Language::SimplifiedChinese,
                message,
            ).is_empty(), false);
        }
        assert_eq!(
            connection_failure(ConnectionError::ConnectionLost),
            ControlFailure::LostReply
        );
        assert_eq!(
            connection_failure(ConnectionError::CompanionUnavailable),
            ControlFailure::MissingGuardian
        );
        assert_eq!(
            connection_failure(ConnectionError::IncompatibleVersion),
            ControlFailure::UnsupportedPeer
        );
    }

    #[test]
    fn stop_receipts_require_the_exact_target_and_never_widen() {
        let id = "12345678-0000-4000-8000-000000000001";
        let other = "12345678-0000-4000-8000-000000000002";
        assert_eq!(stop_receipt(format!("{id} run=r requested").as_bytes(), id), Some(true));
        assert_eq!(stop_receipt(format!("{id} run=r requested exit=1").as_bytes(), id), Some(true));
        assert_eq!(stop_receipt(format!("{id} run=r observed exit=0").as_bytes(), id), Some(false));
        assert_eq!(stop_receipt(format!("{other} run=r requested").as_bytes(), id), None);
        assert_eq!(stop_receipt(b"", id), None);
        assert_eq!(stop_receipt(format!("{id} run=r unknown").as_bytes(), id), None);
    }
}
