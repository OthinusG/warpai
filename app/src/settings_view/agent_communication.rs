//! Local-only setup controls for independently installed CLI agents.
use crate::agent_communication::AgentCommunication;
use crate::terminal::cli_agent_sessions::journal;
use crate::{
    appearance::Appearance,
    settings_view::{
        features_page::FeaturesPageView,
        settings_page::{
            render_body_item, render_body_item_label_with_icon, build_toggle_element,
            render_separator, render_sub_header, LocalOnlyIconState, SettingsWidget, ToggleState, HEADER_PADDING,
        },
    },
    ui_components::blended_colors,
};
use std::{cell::RefCell, collections::HashMap, path::PathBuf};
use warpui::elements::{ChildView, Container, Flex, MouseStateHandle, ParentElement, Wrap};
use warpui::localization::{format_text, text};
use warpui::platform::{FilePickerConfiguration, SaveFilePickerConfiguration};
use warpui::ui_components::{
    button::ButtonVariant,
    components::{UiComponent, UiComponentStyles},
    switch::SwitchStateHandle,
};
use warpui::{
    AppContext, Element, Entity, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle,
};

#[derive(Debug, Clone)]
pub enum Action {
    ToggleJournal,
    JournalAgent(String, bool),
    RefreshJournal,
    ToggleDiary,
    OpenJournal,
    Enable,
    SshEnable,
    SshSelect(Option<String>),
    SshAgent(String, String),
    SshRefresh(String),
    SshRemoveAll(String),
    SshGuide,
    Select(String),
    Refresh,
    UninstallAll,
    MemoryBackup(MemoryBackupAction),
    #[cfg(windows)]
    WslEnable,
    #[cfg(windows)]
    WslSelect(Option<crate::agent_communication::wsl_settings::Target>),
    #[cfg(windows)]
    WslAgent(String),
    #[cfg(windows)]
    WslRefresh,
    #[cfg(windows)]
    WslRemoveAll,
    #[cfg(windows)]
    WslCompanion,
    #[cfg(windows)]
    WslUninstallCompanion,
    #[cfg(windows)]
    WslProgress,
}

#[derive(Debug, Clone, Copy)]
pub enum MemoryBackupAction {
    Import,
    Export,
    ConfirmImport,
    Cancel,
}

pub struct CommunicationSettingsView {
    journal_busy: bool,
    journal_agents: Vec<(String, String)>,
    journal_refresh: MouseStateHandle,
    #[cfg(debug_assertions)]
    journal_fixture: bool,
    journal_switch: SwitchStateHandle,
    diary_switch: SwitchStateHandle,
    journal_folder: MouseStateHandle,
    journal_error: bool,
    switch: SwitchStateHandle,
    ssh_switch: SwitchStateHandle,
    ssh_account: ViewHandle<crate::view_components::Dropdown<Action>>,
    ssh_maintenance: [MouseStateHandle; 3],
    refresh: MouseStateHandle,
    uninstall_all: MouseStateHandle,
    memory_buttons: [MouseStateHandle; 2],
    memory_busy: bool,
    memory_import: Option<PathBuf>,
    memory_status: Option<String>,
    checkboxes: RefCell<HashMap<String, MouseStateHandle>>,
    #[cfg(windows)]
    wsl_switch: SwitchStateHandle,
    #[cfg(windows)]
    wsl_distribution: ViewHandle<crate::view_components::Dropdown<Action>>,
    #[cfg(windows)]
    wsl_maintenance: [MouseStateHandle; 3],
    #[cfg(windows)]
    wsl_companion: MouseStateHandle,
    #[cfg(windows)]
    wsl_progress: crate::modal::ModalViewState<crate::modal::Modal<InstallationProgressView>>,
    #[cfg(windows)]
    wsl_progress_button: MouseStateHandle,
}
impl CommunicationSettingsView {
    pub fn new(ctx: &mut ViewContext<Self>) -> Self {
        let ssh_account = ctx.add_typed_action_view(|ctx| {
            let mut dropdown = crate::view_components::Dropdown::new(ctx);
            dropdown.set_top_bar_max_width(260.);
            dropdown
        });
        AgentCommunication::handle(ctx).update(ctx, |model, ctx| {
            model.refresh_ssh_targets(ctx);
            if model.ssh.preferences.enabled { model.configure_ssh(warp_agent_bus::wsl_setup::Action::Rescan, ctx); }
        });
        #[cfg(windows)]
        let wsl_distribution = ctx.add_typed_action_view(|ctx| {
            let mut dropdown = crate::view_components::Dropdown::new(ctx);
            dropdown.set_top_bar_max_width(260.);
            dropdown
        });
        ctx.observe(&AgentCommunication::handle(ctx), |_view, _, ctx| {
            #[cfg(windows)]
            _view.update_wsl_dropdown(ctx);
            _view.update_ssh_dropdown(ctx);
            ctx.notify();
        });
        #[cfg(windows)]
        let wsl_progress = {
            let body = ctx.add_typed_action_view(InstallationProgressView::new);
            let modal = ctx.add_typed_action_view(|ctx| crate::modal::Modal::new(
                Some(warpui::localization::text("WSL Companion installation").into()), body, ctx));
            ctx.subscribe_to_view(&modal, |view, _, _, ctx| { view.wsl_progress.close(); ctx.emit(()); ctx.notify(); });
            crate::modal::ModalViewState::new(modal)
        };
        #[cfg(windows)]
        {
            AgentCommunication::handle(ctx).update(ctx, |model, ctx| {
                model.refresh_wsl_targets(ctx);
                if model.wsl.preferences.enabled { model.configure_wsl(None, None, ctx); }
            });
        }
        let mut view = Self {
            journal_busy: false,
            journal_agents: vec![],
            journal_refresh: Default::default(),
            #[cfg(debug_assertions)]
            journal_fixture: false,
            journal_switch: Default::default(),
            diary_switch: Default::default(),
            journal_folder: Default::default(),
            journal_error: false,
            switch: Default::default(),
            ssh_switch: Default::default(),
            ssh_account,
            ssh_maintenance: Default::default(),
            refresh: Default::default(),
            uninstall_all: Default::default(),
            memory_buttons: Default::default(),
            memory_busy: false,
            memory_import: None,
            memory_status: None,
            checkboxes: Default::default(),
            #[cfg(windows)]
            wsl_switch: Default::default(),
            #[cfg(windows)]
            wsl_distribution,
            #[cfg(windows)]
            wsl_maintenance: Default::default(),
            #[cfg(windows)]
            wsl_companion: Default::default(),
            #[cfg(windows)]
            wsl_progress,
            #[cfg(windows)]
            wsl_progress_button: Default::default(),
        };
        #[cfg(windows)]
        view.update_wsl_dropdown(ctx);
        view.update_ssh_dropdown(ctx);
        if journal::generation().is_some() {
            view.configure_journal(Action::RefreshJournal, ctx);
        }
        view
    }

    fn configure_journal(&mut self, action: Action, ctx: &mut ViewContext<Self>) {
        if self.journal_busy { return; }
        self.journal_busy = true;
        let paths = AgentCommunication::local_search_paths(ctx);
        ctx.spawn(async move {
            tokio::task::spawn_blocking(move || {
                let result = match action {
                    Action::ToggleJournal => journal::set_enabled(journal::generation().is_none()),
                    Action::JournalAgent(command, on) => journal::select_agent(&command, on),
                    Action::ToggleDiary => journal::set_diary(!journal::diary_enabled()),
                    Action::RefreshJournal => Ok(()),
                    _ => unreachable!(),
                };
                (result.is_err(), journal::installed_agents(&paths))
            }).await
        }, |view, result, ctx| {
            view.journal_busy = false;
            let (failed, agents) = result.unwrap_or((true, vec![]));
            view.journal_error = failed;
            view.journal_agents = agents;
            ctx.notify();
        });
        ctx.notify();
    }

    #[cfg(debug_assertions)]
    pub(crate) fn journal_for_capture(&mut self, enabled: bool, ctx: &mut ViewContext<Self>) {
        self.journal_fixture = enabled;
        ctx.notify();
    }

    #[cfg(debug_assertions)]
    pub(crate) fn select_memory_backup_for_capture(&mut self, path: PathBuf, ctx: &mut ViewContext<Self>) {
        self.memory_import = Some(path);
        ctx.notify();
    }

    #[cfg(debug_assertions)]
    pub(crate) fn imported_memory_for_capture(&self, count: usize) -> bool {
        !self.memory_busy && self.memory_import.is_none()
            && self.memory_status.as_deref() == Some(format_text(
                "Imported {count} memory notes.",
                &[("count", &count.to_string())],
            ).as_str())
    }

    fn handle_memory_backup(&mut self, action: MemoryBackupAction, ctx: &mut ViewContext<Self>) {
        if self.memory_busy {
            return;
        }
        self.memory_status = None;
        match action {
            MemoryBackupAction::Import => {
                self.memory_busy = true;
                let view = ctx.handle();
                ctx.open_file_picker(move |choice, ctx| {
                    let Some(view) = view.upgrade(ctx) else { return };
                    view.update(ctx, |view, ctx| {
                        view.memory_busy = false;
                        match choice {
                            Ok(paths) => view.memory_import = paths.into_iter().next().map(PathBuf::from),
                            Err(_) => view.memory_status = Some(text("Could not choose a memory backup.").into()),
                        }
                        ctx.notify();
                    });
                }, FilePickerConfiguration::new());
            }
            MemoryBackupAction::Export => {
                self.memory_busy = true;
                ctx.open_save_file_picker(|path, view, ctx| {
                    if let Some(path) = path {
                        view.run_memory_backup(path.into(), false, ctx);
                    } else {
                        view.memory_busy = false;
                        ctx.notify();
                    }
                }, SaveFilePickerConfiguration::new().with_default_filename("warpai-memory.toml".into()));
            }
            MemoryBackupAction::ConfirmImport => {
                if let Some(path) = self.memory_import.take() {
                    self.run_memory_backup(path, true, ctx);
                }
            }
            MemoryBackupAction::Cancel => self.memory_import = None,
        }
        ctx.notify();
    }

    fn run_memory_backup(&mut self, path: PathBuf, import: bool, ctx: &mut ViewContext<Self>) {
        use warp_agent_bus::memory_library;
        self.memory_busy = true;
        let directory =
            warp_core::paths::secure_state_dir().unwrap_or_else(warp_core::paths::state_dir);
        ctx.spawn(async move {
            tokio::task::spawn_blocking(move || {
                if import {
                    memory_library::import(&directory, &path)
                } else {
                    memory_library::export(&directory, &path)
                }
            }).await?
        }, move |view, result, ctx| {
            view.memory_busy = false;
            view.memory_status = Some(match result {
                Ok(count) => format_text(
                    if import { "Imported {count} memory notes." } else { "Exported {count} memory notes." },
                    &[("count", &count.to_string())],
                ),
                Err(error) if error.downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::AlreadyExists) =>
                    text("Choose a new file for the memory backup.").into(),
                Err(_) if import => text("Could not import the memory backup. Existing memory was kept.").into(),
                Err(_) => text("Could not export the memory backup.").into(),
            });
            ctx.notify();
        });
        ctx.notify();
    }

    fn render_memory_backup(&self, appearance: &Appearance) -> Box<dyn Element> {
        let mut body = Flex::column().with_spacing(8.);
        body.add_child(render_sub_header(appearance, text("Memory backup"), None));
        body.add_child(secondary_text(appearance, text("Back up local project and global notes, including fixed startup notes.").into(), None));
        let actions = if let Some(path) = &self.memory_import {
            let file = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            body.add_child(secondary_text(appearance, format_text(
                "Replace all local project and global notes with {file}?",
                &[("file", &file)],
            ), None));
            [
                ("Replace memory", MemoryBackupAction::ConfirmImport, ButtonVariant::Error),
                ("Cancel", MemoryBackupAction::Cancel, ButtonVariant::Secondary),
            ]
        } else {
            [
                ("Import memory", MemoryBackupAction::Import, ButtonVariant::Secondary),
                ("Export memory", MemoryBackupAction::Export, ButtonVariant::Secondary),
            ]
        };
        let mut buttons = Wrap::row().with_spacing(8.).with_run_spacing(8.);
        let builder = appearance.ui_builder();
        for ((label, action, variant), handle) in actions.into_iter().zip(&self.memory_buttons) {
            let button = builder.button(variant, handle.clone()).with_text_label(text(label).into());
            let button = if self.memory_busy { button.disabled() } else { button };
            buttons.add_child(button.build().on_click(move |ctx, _, _| {
                ctx.dispatch_typed_action(Action::MemoryBackup(action));
            }).finish());
        }
        body.add_child(buttons.finish());
        if self.memory_busy {
            body.add_child(secondary_text(appearance, text("Working…").into(), None));
        } else if let Some(status) = &self.memory_status {
            body.add_child(secondary_text(appearance, status.clone(), None));
        }
        body.finish()
    }

    fn update_ssh_dropdown(&self, ctx: &mut ViewContext<Self>) {
        use crate::view_components::DropdownItem;
        let settings = &AgentCommunication::as_ref(ctx).ssh;
        let mut items = vec![DropdownItem::new(warpui::localization::text("Select logged-in SSH account"), Action::SshSelect(None))];
        let mut index = 0;
        for target in &settings.targets {
            if Some(&target.key) == settings.preferences.selected.as_ref() { index = items.len(); }
            items.push(DropdownItem::new(target.label.clone(), Action::SshSelect(Some(target.key.clone()))));
        }
        let busy = settings.busy;
        self.ssh_account.update(ctx, |dropdown, ctx| {
            dropdown.set_items(items, ctx);
            dropdown.set_selected_by_index(index, ctx);
            if busy { dropdown.set_disabled(ctx); } else { dropdown.set_enabled(ctx); }
        });
    }

    #[cfg(windows)]
    pub(crate) fn get_modal_content(&self) -> Option<Box<dyn Element>> {
        self.wsl_progress.is_open().then(|| self.wsl_progress.render())
    }

    #[cfg(windows)]
    fn update_wsl_dropdown(&self, ctx: &mut ViewContext<Self>) {
        use crate::view_components::DropdownItem;
        let settings = &AgentCommunication::as_ref(ctx).wsl;
        let selected = settings.selected_target();
        let mut items = vec![DropdownItem::new(warpui::localization::text("Select logged-in WSL account"), Action::WslSelect(None))];
        let busy = settings.busy;
        let mut index = 0;
        for target in &settings.targets {
            if selected == Some(target) { index = items.len(); }
            items.push(DropdownItem::new(target.label(), Action::WslSelect(Some(target.clone()))));
        }
        self.wsl_distribution.update(ctx, |dropdown, ctx| {
            dropdown.set_items(items, ctx);
            dropdown.set_selected_by_index(index, ctx);
            if busy { dropdown.set_disabled(ctx); } else { dropdown.set_enabled(ctx); }
        });
    }
}
impl Entity for CommunicationSettingsView {
    type Event = ();
}
impl TypedActionView for CommunicationSettingsView {
    type Action = Action;
    fn handle_action(&mut self, action: &Action, ctx: &mut ViewContext<Self>) {
        if matches!(action, Action::ToggleJournal | Action::JournalAgent(..) | Action::RefreshJournal | Action::ToggleDiary) {
            self.configure_journal(action.clone(), ctx);
            return;
        }
        if matches!(action, Action::OpenJournal) {
            self.journal_error = if let Some(url) = journal::library().ok().and_then(|path| url::Url::from_directory_path(path).ok()) {
                ctx.open_url(url.as_str());
                false
            } else {
                true
            };
            ctx.notify();
            return;
        }
        if let Action::MemoryBackup(action) = action {
            self.handle_memory_backup(*action, ctx);
            return;
        }
        AgentCommunication::handle(ctx).update(ctx, |model, ctx| match action {
            Action::ToggleJournal | Action::JournalAgent(..) | Action::RefreshJournal | Action::ToggleDiary | Action::OpenJournal | Action::MemoryBackup(_) => unreachable!(),
            Action::SshEnable => model.configure_ssh(warp_agent_bus::wsl_setup::Action::Enable(!model.ssh.preferences.enabled), ctx),
            Action::SshSelect(key) => model.select_ssh_target(key.clone(), ctx),
            Action::SshAgent(key, command) if model.ssh.preferences.selected.as_ref() == Some(key) =>
                model.configure_ssh(warp_agent_bus::wsl_setup::Action::Select(command.clone()), ctx),
            Action::SshRefresh(key) if model.ssh.preferences.selected.as_ref() == Some(key) =>
                model.configure_ssh(warp_agent_bus::wsl_setup::Action::Rescan, ctx),
            Action::SshRemoveAll(key) if model.ssh.preferences.selected.as_ref() == Some(key) =>
                model.configure_ssh(warp_agent_bus::wsl_setup::Action::RemoveAll, ctx),
            Action::SshAgent(..) | Action::SshRefresh(_) | Action::SshRemoveAll(_) => (),
            Action::SshGuide => ctx.open_url("https://github.com/OthinusG/warpai/blob/main/docs/REMOTE-INSTALLATION.md"),
            Action::Enable => model.configure(Some(!model.preferences.enabled), None, ctx),
            Action::Select(command) => model.configure(None, Some(command.clone()), ctx),
            Action::Refresh => model.configure(None, None, ctx),
            Action::UninstallAll => model.uninstall_all(ctx),
            #[cfg(windows)]
            Action::WslEnable => model.configure_wsl(Some(!model.wsl.preferences.enabled), None, ctx),
            #[cfg(windows)]
            Action::WslSelect(target) => {
                if let Some(target) = target { model.configure_wsl(None, Some(target.clone()), ctx); }
            }
            #[cfg(windows)]
            Action::WslAgent(command) => model.select_wsl_agent(command.clone(), ctx),
            #[cfg(windows)]
            Action::WslRefresh => model.maintain_wsl(false, ctx),
            #[cfg(windows)]
            Action::WslRemoveAll => model.maintain_wsl(true, ctx),
            #[cfg(windows)]
            Action::WslCompanion => model.install_wsl_companion(ctx),
            #[cfg(windows)]
            Action::WslUninstallCompanion => model.change_wsl_companion(false, ctx),
            #[cfg(windows)]
            Action::WslProgress => {},
        });
        #[cfg(windows)]
        if matches!(action, Action::WslCompanion | Action::WslUninstallCompanion | Action::WslProgress)
            && AgentCommunication::as_ref(ctx).wsl.installation.is_some() {
            self.wsl_progress.open();
            ctx.focus(&self.wsl_progress.view);
            ctx.emit(());
            ctx.notify();
        }
    }
}
impl View for CommunicationSettingsView {
    fn ui_name() -> &'static str {
        "AgentCommunicationSettings"
    }
    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let builder = appearance.ui_builder();
        let model = AgentCommunication::as_ref(app);
        let switch = builder
            .switch(self.switch.clone())
            .check(model.preferences.enabled);
        let switch = if model.busy { switch.disable() } else { switch };
        let separator = || {
            Container::new(render_separator(appearance))
                .with_margin_top(HEADER_PADDING)
                .finish()
        };
        let mut body = Flex::column();
        let agent_row = |command: String, program: &str, checked: bool, disabled: bool, action: Action, status: String| {
            let key = if matches!(action, Action::JournalAgent(..)) { format!("journal:{program}") } else { command.clone() };
            let state = self.checkboxes.borrow_mut().entry(key).or_default().clone();
            let checkbox = builder.checkbox(state, None).check(checked);
            let checkbox = if disabled { checkbox.disabled() } else { checkbox };
            build_toggle_element(
                render_body_item_label_with_icon::<Action>(
                    command, crate::agent_usage::agent_icon(program), None, None, LocalOnlyIconState::Hidden,
                    if disabled { ToggleState::Disabled } else { ToggleState::Enabled }, appearance,
                ),
                checkbox.build().on_click(move |ctx, _, _| ctx.dispatch_typed_action(action.clone())).finish(),
                appearance, Some(status),
            )
        };
        #[cfg(debug_assertions)]
        let fixture = self.journal_fixture;
        #[cfg(not(debug_assertions))]
        let fixture = false;
        let journal_enabled = fixture || journal::generation().is_some();
        let selected = if fixture {
            std::collections::BTreeMap::from([("claude".to_owned(), true)])
        } else { journal::selections() };
        let busy = self.journal_busy;
        let toggle = builder.switch(self.journal_switch.clone()).check(journal_enabled);
        let toggle = if busy { toggle.disable() } else { toggle };
        body.add_child(render_sub_header(appearance, text("Agent Journal"), None));
        body.add_child(render_body_item::<Action>(
            text("Record local conversations").into(), None, LocalOnlyIconState::Hidden,
            if busy { ToggleState::Disabled } else { ToggleState::Enabled }, appearance,
            toggle.build().on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::ToggleJournal)).finish(),
            Some(text("Select agents to configure recording. Visible conversations are saved locally as plaintext. Restart selected agents to begin.").into()),
        ));
        if journal_enabled || !selected.is_empty() {
            body.add_child(render_sub_header(appearance, text("Agents"), None));
            let mut rows = if fixture {
                vec![("claude".to_owned(), "claude".to_owned()), ("codex".to_owned(), "codex".to_owned())]
            } else if journal_enabled { self.journal_agents.clone() } else { vec![] };
            for name in selected.keys() {
                if !rows.iter().any(|(program, _)| program == name) {
                    rows.push((name.clone(), name.clone()));
                }
            }
            if rows.is_empty() && !busy {
                body.add_child(builder.paragraph(text("No installed managed CLI agents were found.").to_owned()).build().finish());
            }
            for (program, command) in rows {
                let checked = selected.get(&program) == Some(&true);
                let status = if selected.get(&program) == Some(&false) {
                    text("Disabled — select to retry configuration cleanup")
                } else if program == "codex" {
                    text("Manage Codex hooks. Approve them in /hooks before recording.")
                } else if matches!(program.as_str(), "claude" | "pi" | "omp" | "auggie" | "copilot" | "dsh" | "qoder" | "qoder-cn") {
                    text("Load recording only for launches in Warpai.")
                } else {
                    text("Manage a recording hook or plugin in the default user profile.")
                };
                body.add_child(agent_row(command.clone(), &program, checked, busy,
                    Action::JournalAgent(command, !selected.contains_key(&program)), status.to_owned()));
            }
        }
        if journal_enabled {
            let refresh = builder.button(ButtonVariant::Secondary, self.journal_refresh.clone())
                .with_text_label(text("Rescan agents").to_owned());
            let refresh = if busy { refresh.disabled() } else { refresh };
            body.add_child(Container::new(refresh.build().on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::RefreshJournal)).finish())
                .with_margin_top(12.).finish());
            let diary = builder.switch(self.diary_switch.clone()).check(!fixture && journal::diary_enabled());
            let diary = if busy { diary.disable() } else { diary };
            body.add_child(render_body_item::<Action>(
                text("Write Diary with Claude Code").into(), None,
                LocalOnlyIconState::Hidden, if busy { ToggleState::Disabled } else { ToggleState::Enabled }, appearance,
                diary.build().on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::ToggleDiary)).finish(),
                Some(text("Send redacted excerpts from previous days across local projects to your Claude provider. Requires Claude Code with bare mode authentication. Usage charges may apply.").into()),
            ));
        }
        body.add_child(builder.button(ButtonVariant::Secondary, self.journal_folder.clone())
            .with_text_label(text("Open Journal").to_owned()).build()
            .on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::OpenJournal)).finish());
        if self.journal_error {
            body.add_child(secondary_text(appearance, text("Could not update Journal. Check the agent configuration, file permissions and Claude Code installation.").to_owned(), Some(appearance.theme().ui_warning_color())));
        }
        body.add_child(separator());
        body.add_child(render_sub_header(appearance, text("Agent communication"), None));
        body.add_child(render_body_item::<Action>(
            text("Enable agent communication").into(),
            None,
            LocalOnlyIconState::Hidden,
            if model.busy {
                ToggleState::Disabled
            } else {
                ToggleState::Enabled
            },
            appearance,
            switch
                .build()
                .on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::Enable))
                .finish(),
            Some(warpui::localization::text("Configure local MCP access for selected CLI agents. Communication stays within each project.").into()),
        ));
        if model.preferences.enabled || !model.preferences.selected.is_empty() {
            body.add_child(render_sub_header(appearance, warpui::localization::text("Agents"), None));
            let mut rows = model.available.clone();
            // Keep removed executables visible so owned configuration can still be cleaned up.
            for (command, installed) in &model.preferences.selected {
                if !rows.iter().any(|row| &row.command == command) {
                    rows.push(crate::agent_communication::setup::Available {
                        command: command.clone(),
                        program: installed.program.clone(),
                        installed: Some(installed.clone()),
                        status: "Disabled — select to retry configuration cleanup".into(),
                    });
                }
            }
            if rows.is_empty() && !model.busy {
                body.add_child(
                    builder
                        .paragraph(warpui::localization::text("No installed managed CLI agents were found.").to_owned())
                        .build()
                        .finish(),
                );
            }
            for row in rows {
                let checked = model.preferences.selected.get(&row.command).is_some_and(|entry| entry.active);
                body.add_child(agent_row(row.command.clone(), &row.program, checked, model.busy || row.installed.is_none(),
                    Action::Select(row.command), text(&row.status).to_owned()));
            }
        }
        body.add_child(secondary_text(appearance, warpui::localization::text(&model.status).to_owned(), None));
        if model.preferences.legacy_cleanup_pending() {
            // Cleanup needs user action, so it uses the theme warning color instead of plain text.
            body.add_child(secondary_text(
                appearance,
                "Legacy device access is disabled. Unlock secure storage and restart Warpai to retry credential cleanup.".to_owned(),
                Some(appearance.theme().ui_warning_color()),
            ));
        }
        if model.preferences.enabled {
            let refresh = builder
                .button(ButtonVariant::Secondary, self.refresh.clone())
                .with_text_label(warpui::localization::text("Rescan agents").to_owned());
            let refresh = if model.busy {
                refresh.disabled()
            } else {
                refresh
            };
            body.add_child(
                Container::new(
                    refresh
                        .build()
                        .on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::Refresh))
                        .finish(),
                )
                .with_margin_top(12.)
                .finish(),
            );
            let uninstall_all = builder
                .button(ButtonVariant::Secondary, self.uninstall_all.clone())
                .with_text_label(warpui::localization::text("Remove Warpai MCP from all agents").to_owned());
            let uninstall_all = if model.busy {
                uninstall_all.disabled()
            } else {
                uninstall_all
            };
            body.add_child(
                Container::new(
                    uninstall_all
                        .build()
                        .on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::UninstallAll))
                        .finish(),
                )
                .with_margin_top(8.)
                .finish(),
            );
        }
        body.add_child(separator());
        body.add_child(self.render_memory_backup(appearance));
        body.add_child(separator());
        body.add_child(render_sub_header(appearance, text("SSH Remote"), None));
        let ssh = &model.ssh;
        let switch = builder.switch(self.ssh_switch.clone()).check(ssh.preferences.enabled);
        let switch = if ssh.busy { switch.disable() } else { switch };
        body.add_child(render_body_item::<Action>(
            text("Enable SSH Remote").into(), None, LocalOnlyIconState::Hidden,
            if ssh.busy { ToggleState::Disabled } else { ToggleState::Enabled }, appearance,
            switch.build().on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::SshEnable)).finish(),
            Some(warpui::localization::text("Enable remote files, Review and Agent communication for logged-in SSH accounts.").into()),
        ));
        if ssh.preferences.enabled {
            body.add_child(render_body_item::<Action>(
                warpui::localization::text("SSH account").into(), None, LocalOnlyIconState::Hidden,
                ToggleState::Enabled, appearance, ChildView::new(&self.ssh_account).finish(), None,
            ));
            if ssh.targets.is_empty() {
                body.add_child(secondary_text(appearance, warpui::localization::text("No logged-in SSH accounts. Connect in a Warpai terminal first.").into(), None));
            }
            if let Some(target) = ssh.selected_target() {
                let key = target.key.clone();
                if ssh.account_id.is_some() && ssh.available.is_empty() && !ssh.busy {
                    body.add_child(secondary_text(appearance, warpui::localization::text("No installed managed CLI agents were found.").into(), None));
                }
                for row in &ssh.available {
                    let state = self.checkboxes.borrow_mut().entry(format!("ssh:{}:{}", key, row.command)).or_default().clone();
                    let checkbox = builder.checkbox(state, None).check(ssh.remote_preferences.selected.get(&row.command).is_some_and(|entry| entry.active));
                    let disabled = ssh.busy || row.installed.is_none();
                    let checkbox = if disabled { checkbox.disabled() } else { checkbox };
                    let action = Action::SshAgent(key.clone(), row.command.clone());
                    body.add_child(build_toggle_element(
                        render_body_item_label_with_icon::<Action>(row.command.clone(), crate::agent_usage::agent_icon(&row.program), None, None,
                            LocalOnlyIconState::Hidden, if disabled { ToggleState::Disabled } else { ToggleState::Enabled }, appearance),
                        checkbox.build().on_click(move |ctx, _, _| ctx.dispatch_typed_action(action.clone())).finish(),
                        appearance, Some(warpui::localization::text(&row.status).into()),
                    ));
                }
                for (index, label, action) in [
                    (0, "Rescan agents", Action::SshRefresh(key.clone())),
                    (1, "Remove Warpai MCP from all agents", Action::SshRemoveAll(key)),
                    (2, "SSH Companion setup", Action::SshGuide),
                ] {
                    let button = builder.button(ButtonVariant::Secondary, self.ssh_maintenance[index].clone())
                        .with_text_label(warpui::localization::text(label).into());
                    let button = if ssh.busy { button.disabled() } else { button };
                    body.add_child(Container::new(button.build().on_click(move |ctx, _, _| ctx.dispatch_typed_action(action.clone())).finish())
                        .with_margin_top(8.).finish());
                }
                body.add_child(secondary_text(appearance, warpui::localization::text("MCP changes apply only to the selected SSH account. Start the selected agents in a new remote terminal session.").into(), None));
            }
        }
        if !ssh.status.is_empty() {
            body.add_child(secondary_text(appearance, warpui::localization::text(&ssh.status).into(), None));
        }
        #[cfg(windows)]
        {
            body.add_child(separator());
            body.add_child(render_sub_header(appearance, text("WSL communication"), None));
            let wsl_switch = builder.switch(self.wsl_switch.clone()).check(model.wsl.preferences.enabled);
            let wsl_switch = if model.wsl.busy { wsl_switch.disable() } else { wsl_switch };
            body.add_child(render_body_item::<Action>(
                text("Enable WSL communication").into(), None, LocalOnlyIconState::Hidden, ToggleState::Enabled, appearance,
                wsl_switch.build().on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::WslEnable)).finish(),
                Some(warpui::localization::text("Log into WSL in a Warpai terminal before configuring communication.").into()),
            ));
            if model.wsl.preferences.enabled {
                body.add_child(render_body_item::<Action>(
                    warpui::localization::text("WSL account").into(), None, LocalOnlyIconState::Hidden, ToggleState::Enabled, appearance,
                    ChildView::new(&self.wsl_distribution).finish(), None,
                ));
                if model.wsl.targets.is_empty() {
                    body.add_child(secondary_text(appearance, "No logged-in WSL 2 accounts. Open a WSL terminal in Warpai first.".into(), None));
                }
                if model.wsl.selected_target().is_some() {
                    let checkbox = builder.checkbox(self.wsl_companion.clone(), None)
                        .check(model.wsl.companion_installed == Some(true));
                    let checkbox = if model.wsl.busy { checkbox.disabled() } else { checkbox };
                    body.add_child(build_toggle_element(
                        render_body_item_label_with_icon::<Action>(warpui::localization::text("Install WSL Companion").into(), crate::agent_usage::agent_icon("custom"), None, None,
                            LocalOnlyIconState::Hidden, if model.wsl.busy { ToggleState::Disabled } else { ToggleState::Enabled }, appearance),
                        checkbox.build().on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::WslCompanion)).finish(),
                        appearance, Some(warpui::localization::text("Bundled with Windows Warpai. Applies only to the selected WSL account; unchecking removes its installation.").into()),
                    ));
                }
                for (command, _) in &model.wsl.agents {
                    body.add_child(render_body_item_label_with_icon::<Action>(
                        command.clone(), crate::agent_usage::agent_icon(command), None, None,
                        LocalOnlyIconState::Hidden, ToggleState::Enabled, appearance,
                    ));
                }
                for row in &model.wsl.available {
                    let state = self.checkboxes.borrow_mut().entry(format!("wsl:{}", row.command)).or_default().clone();
                    let checkbox = builder.checkbox(state, None)
                        .check(model.wsl.guest_preferences.selected.get(&row.command).is_some_and(|entry| entry.active));
                    let checkbox = if model.wsl.busy || row.installed.is_none() { checkbox.disabled() } else { checkbox };
                    let command = row.command.clone();
                    body.add_child(build_toggle_element(
                        render_body_item_label_with_icon::<Action>(row.command.clone(), crate::agent_usage::agent_icon(&row.program), None, None,
                            LocalOnlyIconState::Hidden, if model.wsl.busy || row.installed.is_none() { ToggleState::Disabled } else { ToggleState::Enabled }, appearance),
                        checkbox.build().on_click(move |ctx, _, _| ctx.dispatch_typed_action(Action::WslAgent(command.clone()))).finish(),
                        appearance, Some(warpui::localization::text(&row.status).to_owned()),
                    ));
                }
                if !model.wsl.status.is_empty() {
                    body.add_child(secondary_text(appearance, warpui::localization::text(&model.wsl.status).to_owned(), None));
                }
                if model.wsl.installation.is_some() {
                    body.add_child(builder.button(ButtonVariant::Secondary, self.wsl_progress_button.clone())
                        .with_text_label(warpui::localization::text("View installation progress").into()).build()
                        .on_click(|ctx, _, _| ctx.dispatch_typed_action(Action::WslProgress)).finish());
                }
                if model.wsl.selected_target().is_some() {
                    for (index, label, action) in [(0, "Rescan agents", Action::WslRefresh), (1, "Remove Warpai MCP from all agents", Action::WslRemoveAll), (2, "Uninstall WSL Companion", Action::WslUninstallCompanion)] {
                        let button = builder.button(ButtonVariant::Secondary, self.wsl_maintenance[index].clone())
                            .with_text_label(warpui::localization::text(label).into());
                        let button = if model.wsl.busy { button.disabled() } else { button };
                        body.add_child(Container::new(button.build().on_click(move |ctx, _, _| ctx.dispatch_typed_action(action.clone())).finish())
                            .with_margin_top(8.).finish());
                    }
                    body.add_child(secondary_text(appearance, warpui::localization::text("Applies only to this WSL account.").into(), None));
                }
            }
        }
        Container::new(body.finish())
            .with_margin_bottom(HEADER_PADDING)
            .finish()
    }
}

#[cfg(windows)]
struct InstallationProgressView {
    timer: Option<warpui::r#async::SpawnedFutureHandle>,
}
#[cfg(windows)]
impl InstallationProgressView {
    fn new(ctx: &mut ViewContext<Self>) -> Self {
        ctx.observe(&AgentCommunication::handle(ctx), |view, _, ctx| {
            view.tick(ctx);
            ctx.notify();
        });
        Self { timer: None }
    }
    fn tick(&mut self, ctx: &mut ViewContext<Self>) {
        if self.timer.is_some() || !AgentCommunication::as_ref(ctx).wsl.busy { return; }
        self.timer = Some(ctx.spawn(async {
            warpui::r#async::Timer::after(std::time::Duration::from_secs(1)).await;
        }, |view, _, ctx| {
            view.timer = None;
            ctx.notify();
            view.tick(ctx);
        }));
    }
}
#[cfg(windows)]
impl Entity for InstallationProgressView { type Event = (); }
#[cfg(windows)]
impl TypedActionView for InstallationProgressView {
    type Action = ();
    fn handle_action(&mut self, _: &(), _: &mut ViewContext<Self>) {}
}
#[cfg(windows)]
impl View for InstallationProgressView {
    fn ui_name() -> &'static str { "WslCompanionInstallationProgress" }
    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        let appearance = Appearance::as_ref(app);
        let mut body = Flex::column();
        if let Some(progress) = &AgentCommunication::as_ref(app).wsl.installation {
            let progress = progress.lock().unwrap();
            body.add_child(secondary_text(appearance, progress.account.clone(), None));
            let seconds = progress.elapsed.unwrap_or_else(|| progress.started.elapsed()).as_secs().to_string();
            body.add_child(secondary_text(appearance, warpui::localization::format_text("Elapsed: {seconds}s", &[("seconds", &seconds)]), None));
            for phase in &progress.phases {
                body.add_child(Container::new(secondary_text(appearance, warpui::localization::text(phase).into(), None)).with_margin_top(8.).finish());
            }
            if progress.total > 0 {
                body.add_child(secondary_text(appearance, warpui::localization::format_text("Archive transferred: {bytes} / {total} bytes", &[
                    ("bytes", &progress.transferred.to_string()), ("total", &progress.total.to_string())]), None));
            }
            if let Some(result) = &progress.result {
                body.add_child(Container::new(secondary_text(appearance, warpui::localization::text(result).into(), None)).with_margin_top(12.).finish());
            } else {
                body.add_child(Container::new(secondary_text(appearance, warpui::localization::text("Closing this window keeps installation running. Reopen progress from Settings.").into(), None)).with_margin_top(12.).finish());
            }
        }
        body.finish()
    }
}
pub struct CommunicationWidget(pub ViewHandle<CommunicationSettingsView>);
impl SettingsWidget for CommunicationWidget {
    type View = FeaturesPageView;
    fn search_terms(&self) -> &str {
        if cfg!(windows) { "agent communication collaboration mcp bridge ssh remote wsl distribution memory backup import export" }
        else { "agent communication collaboration mcp bridge ssh remote memory backup import export" }
    }
    fn render(&self, _: &FeaturesPageView, _: &Appearance, _: &AppContext) -> Box<dyn Element> {
        ChildView::new(&self.0).finish()
    }
}

/// 12px secondary text matching `render_body_item` descriptions; `color` overrides for warnings.
fn secondary_text(
    appearance: &Appearance,
    text: String,
    color: Option<pathfinder_color::ColorU>,
) -> Box<dyn Element> {
    let theme = appearance.theme();
    appearance
        .ui_builder()
        .span(text)
        .with_style(UiComponentStyles {
            font_size: Some(12.),
            font_color: Some(
                color.unwrap_or_else(|| blended_colors::text_sub(theme, theme.surface_1())),
            ),
            ..Default::default()
        })
        .with_soft_wrap()
        .build()
        .finish()
}
