//! Native remote delivery; Companion owns run identity and MCP, desktop owns UI guards.
use super::*;
use crate::agent_communication::AgentCommunication;
use crate::terminal::cli_agent_sessions::{CLIAgentInputState, CLIAgentSession,
    CLIAgentSessionContext, CLIAgentSessionStatus};
use warp_agent_bus::{
    companion::TaskCommand,
    readiness::{Activity, Draft},
    ssh_remote::{HostClient, SshProfile},
    transport::Wake,
    wsl_setup::{NativeAction, NativeRequest, NativeState},
};

type Client = Arc<tokio::sync::Mutex<HostClient>>;

#[derive(Clone, PartialEq, Eq)]
enum Target {
    #[cfg(windows)]
    Wsl(crate::agent_communication::wsl_settings::Target),
    Ssh(crate::agent_communication::ssh_settings::Target),
}

impl Target {
    fn enabled(&self, settings: &AgentCommunication) -> bool {
        match self {
            #[cfg(windows)]
            Self::Wsl(target) => settings.wsl.preferences.enabled && settings.wsl.targets.contains(target),
            Self::Ssh(target) => settings.ssh.preferences.enabled
                && settings.ssh.targets.iter().any(|live| live.key == target.key),
        }
    }
    fn generation(&self, settings: &AgentCommunication) -> u64 {
        match self {
            #[cfg(windows)]
            Self::Wsl(_) => settings.wsl.generation,
            Self::Ssh(_) => settings.ssh.generation,
        }
    }
    fn label(&self) -> String {
        match self {
            #[cfg(windows)]
            Self::Wsl(target) => format!("wsl:{}@{}", target.user, target.distribution),
            Self::Ssh(target) => target.label.clone(),
        }
    }
    fn owns_session_status(&self) -> bool {
        match self {
            #[cfg(windows)]
            Self::Wsl(_) => true,
            // SSH already has native tab evidence; never replace it with a stale service projection.
            Self::Ssh(_) => false,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Context {
    session: SessionId,
    target: Target,
    shell_pid: u32,
    root: String,
}

#[derive(Default)]
pub(super) struct State {
    context: Option<Context>,
    client: Option<Client>,
    busy: bool,
    attempted: Option<std::time::Instant>,
    output: Option<std::time::Instant>,
    input: Option<std::time::Instant>,
    draft: Draft,
    epoch: u64,
    submitted: bool,
    cancelled: bool,
    observed_run: Option<String>,
    unavailable: bool,
    configuration_generation: u64,
    sampled_screen: Option<(String, Option<std::time::Instant>, Option<std::time::Instant>)>,
}

impl State {
    fn select(&mut self, context: Option<Context>) {
        if context == self.context {
            return;
        }
        self.context = context;
        self.output = Some(std::time::Instant::now());
        self.input = self.output;
        self.client = None;
        self.busy = false;
        self.attempted = None;
        self.draft.clear();
        self.epoch = self.epoch.wrapping_add(1);
        self.submitted = false;
        self.cancelled = false;
        self.unavailable = false;
        self.sampled_screen = None;
    }
    fn select_configuration(&mut self, generation: u64) {
        if self.configuration_generation == generation { return; }
        self.configuration_generation = generation;
        self.client = None;
        self.busy = false;
        self.attempted = None;
        self.unavailable = false;
        self.sampled_screen = None;
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub(super) fn user_input(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.input = Some(std::time::Instant::now());
        match self.draft.input(bytes) {
            Some(Activity::Working) => {
                self.submitted = true;
                self.cancelled = false;
            }
            Some(Activity::Cancelled) => {
                self.submitted = false;
                self.cancelled = true;
            }
            _ => {
                self.submitted = false;
            }
        }
    }
}

async fn request(
    client: &Client,
    shell_pid: u32,
    mut action: NativeAction,
) -> anyhow::Result<Option<NativeState>> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut client = client.lock().await;
        if !client.capabilities().iter().any(|cap| cap == "native_screen_activity") {
            if let NativeAction::Observe { screen_run, screen_activity, .. } = &mut action {
                *screen_run = None;
                *screen_activity = None;
            }
        }
        let value = client.project_tasks(
                &TaskCommand::GuestNative(NativeRequest { shell_pid, action }),
                0,
            )
            .await
            .map_err(|_| anyhow::anyhow!("WSL native delivery unavailable"))?;
        let value = value
            .get("value")
            .ok_or_else(|| anyhow::anyhow!("Invalid WSL native response"))?;
        Ok(serde_json::from_value(value.clone())?)
    })
    .await?
}

impl TerminalView {
    #[cfg(windows)]
    pub(super) fn schedule_wsl_integration(&mut self, command: &str, ctx: &mut ViewContext<Self>) -> bool {
        let record = |view: &mut Self, code: &'static str| {
            if view.pending_guarded_resume.as_ref().is_some_and(|pending| {
                pending.stage == GuardedResumeStage::WaitRemote
            }) {
                view.guarded_resume_remote_observation = Some(code);
            }
        };
        if !crate::terminal::warpify::settings::WarpifySettings::is_interactive_wsl_command(command) {
            record(self, "WslNotInteractive");
            return false;
        }
        let Some(session) = self.active_block_session_id().and_then(|id| self.sessions_model().as_ref(ctx).get(id)) else {
            record(self, "WslNoSession");
            return false;
        };
        if session.is_wsl() || session.ssh_arguments().is_some() || session.is_legacy_ssh_session()
            || matches!(session.session_type(), crate::terminal::model::session::SessionType::WarpifiedRemote { .. }) {
            record(self, "WslInvalidHostSession");
            return false;
        }
        let program = command.split_whitespace().next().unwrap();
        if session.alias_value(program).is_some() || session.abbreviation_value(program).is_some()
            || session.function_names().any(|name| name.eq_ignore_ascii_case(program)) {
            record(self, "WslProgramShadowed");
            return false;
        }
        self.wsl_peer.select_configuration(crate::agent_communication::AgentCommunication::as_ref(ctx).wsl.generation);
        let epoch = self.wsl_peer.epoch;
        let block = self.model.lock().block_list().active_block_id().clone();
        let future = ctx.spawn_abortable(Timer::after(Duration::from_millis(AUTO_WARPIFY_DELAY)), move |view, _, ctx| {
            // User input, cancellation or a replaced block invalidates delayed bootstrap.
            if view.wsl_peer.epoch != epoch || view.model.lock().block_list().active_block_id() != &block { return; }
            if view.active_block_session_id().and_then(|id| view.sessions_model().as_ref(ctx).get(id)).is_some_and(|session| session.is_wsl()) { return; }
            if view.pending_guarded_resume.as_ref().is_some_and(|pending| {
                pending.stage == GuardedResumeStage::WaitRemote
            }) {
                view.guarded_resume_remote_observation = Some("WslTimerTriggered");
            }
            view.trigger_subshell_bootstrap(None, false, ctx);
        }, |_, _| ());
        self.warpify_state.add_auto_warpify_abort_handle(future);
        record(self, "WslScheduleAccepted");
        true
    }

    fn clear_observed_wsl_agent(&mut self, ctx: &mut ViewContext<Self>) {
        let Some(run) = self.wsl_peer.observed_run.take() else { return; };
        let id = self.view_id;
        CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| {
            if model.session(id).is_some_and(|session| session.listener.is_none()
                && session.session_context.session_id.as_deref() == Some(run.as_str())) {
                model.remove_session(id, ctx);
            }
        });
    }

    fn observe_wsl_agent(&mut self, context: &Context, state: Option<&NativeState>, ctx: &mut ViewContext<Self>) {
        let Some(state) = state else { self.clear_observed_wsl_agent(ctx); return; };
        if self.wsl_peer.observed_run.as_ref().is_some_and(|run| run != &state.run) {
            self.clear_observed_wsl_agent(ctx);
        }
        // Guest process identity proves participation even before any queued wake exists.
        if CLIAgentSessionsModel::as_ref(ctx).session(self.view_id).is_none() {
            let agent = enum_iterator::all::<CLIAgent>()
                .find(|agent| agent.command_prefixes().contains(&state.program.as_str())).unwrap_or(CLIAgent::Unknown);
            let id = self.view_id;
            CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| model.set_session(id, CLIAgentSession {
                agent, status: CLIAgentSessionStatus::Starting,
                session_context: CLIAgentSessionContext { cwd:Some(context.root.clone()),
                    session_id:Some(state.run.clone()), ..Default::default() },
                input_state:CLIAgentInputState::Closed, should_auto_toggle_input:false,
                listener:None, plugin_version:None, remote_host:Some(context.target.label()), draft_text:None,
                custom_command_prefix:(agent == CLIAgent::Unknown).then(|| state.program.clone()),
            }, ctx));
            ctx.notify();
        }
        self.wsl_peer.observed_run = Some(state.run.clone());
        if let Some(pending) = state.pending_work {
            let id = self.view_id;
            CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| model.observe_pending_peer_work(id, pending, ctx));
        }
        if let Some(activity) = state.activity.filter(|_| context.target.owns_session_status()) {
            let id = self.view_id;
            CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| {
                model.observe_activity(id, activity, true, ctx);
            });
        }
    }

    pub(super) fn record_wsl_peer_output(&mut self) {
        self.wsl_peer.output = Some(std::time::Instant::now());
    }

    pub(super) fn record_wsl_peer_input(&mut self, bytes: &[u8], ctx: &AppContext) {
        let context = self.wsl_peer_context(ctx);
        self.wsl_peer.select(context);
        self.wsl_peer.user_input(bytes);
    }
    fn wsl_peer_context(&self, ctx: &AppContext) -> Option<Context> {
        if !self.is_long_running_and_user_controlled() {
            return None;
        }
        let session_id = self.active_block_session_id()?;
        let session = self.sessions_model().as_ref(ctx).get(session_id)?;
        let root = self
            .model
            .lock()
            .active_block_metadata()
            .current_working_directory()?
            .to_owned();
        #[cfg(windows)]
        if let Some(target) = crate::agent_communication::wsl_settings::Target::from_session(&session) {
            return Some(Context { session: session_id, target: Target::Wsl(target),
                shell_pid: session.wsl_shell_pid()?, root });
        }
        let target = Target::Ssh(crate::agent_communication::ssh_settings::Target::from_session(&session, &root, ctx)?);
        let shell_pid = session.remote_shell_pid()?;
        Some(Context {
            session: session_id,
            target,
            shell_pid,
            root,
        })
    }

    fn ssh_peer_input_is_empty(&self, ctx: &AppContext) -> bool {
        let (draft, blocked) = self.peer_input_guard(ctx);
        !draft && !blocked && self.wsl_peer.draft.is_empty()
            && CLIAgentSessionsModel::as_ref(ctx).session(self.view_id).is_some_and(|session|
                matches!(session.status, CLIAgentSessionStatus::Idle | CLIAgentSessionStatus::Success))
            && !self.model.lock().shared_session_status().is_sharer_or_viewer()
    }

    fn wsl_peer_valid(&self, context: &Context, epoch: u64, ctx: &AppContext) -> bool {
        let settings = crate::agent_communication::AgentCommunication::as_ref(ctx);
        let input_allowed = match &context.target {
            #[cfg(windows)]
            Target::Wsl(_) => self.peer_input_is_empty(ctx),
            Target::Ssh(_) => self.ssh_peer_input_is_empty(ctx),
        };
        context.target.enabled(settings)
            && self.wsl_peer.epoch == epoch
            && !self.wsl_peer.cancelled
            && self.wsl_peer_context(ctx).as_ref() == Some(context)
            && input_allowed
    }

    pub(crate) fn poll_remote_peer_work(
        &mut self,
        settings: &AgentCommunication,
        ctx: &mut ViewContext<Self>,
    ) {
        let context = self.wsl_peer_context(ctx);
        self.wsl_peer.select(context.clone());
        // Leave the configuration generation untouched without remote work: the WSL auto-warpify
        // timer captures the epoch after selecting the WSL generation, and syncing to the unrelated
        // SSH generation here would bump the epoch and abort the delayed bootstrap.
        let Some(context) = context else {
            self.clear_observed_wsl_agent(ctx);
            return;
        };
        // The scheduler owns the communication model's update; do not re-read its singleton.
        let configuration_generation = context.target.generation(settings);
        self.wsl_peer.select_configuration(configuration_generation);
        if !context.target.enabled(settings) {
            self.wsl_peer.client = None;
            return;
        }
        let setup_busy = match &context.target {
            #[cfg(windows)]
            Target::Wsl(_) => settings.wsl.busy,
            Target::Ssh(_) => settings.ssh.busy,
        };
        if setup_busy { self.wsl_peer.client = None; return; }
        if self.wsl_peer.unavailable || self.wsl_peer.busy
            || self
                .wsl_peer
                .attempted
                .is_some_and(|time| time.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        let (draft, blocked) = self.peer_input_guard(ctx);
        let native_ready = CLIAgentSessionsModel::as_ref(ctx)
            .session(self.view_id)
            .filter(|session| session.listener.is_some() && session.plugin_version.is_some()
                && crate::terminal::cli_agent_sessions::listener::agent_supports_rich_status(&session.agent))
            .and_then(|session| match session.status {
                crate::terminal::cli_agent_sessions::CLIAgentSessionStatus::Success
                    | crate::terminal::cli_agent_sessions::CLIAgentSessionStatus::Idle => Some(true),
                crate::terminal::cli_agent_sessions::CLIAgentSessionStatus::Starting => None,
                _ => Some(false),
            });
        let epoch = self.wsl_peer.epoch;
        let screen_key = self.wsl_peer.observed_run.as_ref().map(|run|
            (run.clone(), self.wsl_peer.input, self.wsl_peer.output));
        let screen = screen_key.as_ref().filter(|key| Some(*key) != self.wsl_peer.sampled_screen.as_ref())
            .and_then(|_| CLIAgentSessionsModel::as_ref(ctx).session(self.view_id))
            .map(|session| (session.agent.command_prefix().to_owned(), self.model.clone(), self.terminal_title.clone()));
        let output_evidence = self.wsl_peer.output;
        let quiet = self.wsl_peer.output.zip(self.wsl_peer.input)
            .map(|(output, input)| output.elapsed().min(input.elapsed())).unwrap_or_default();
        let mut action = NativeAction::Observe {
            // The host owns clearing; older guest services still block when this flag is true.
            draft: matches!(&context.target, Target::Ssh(_)) && (draft || !self.wsl_peer.draft.is_empty()),
            blocked,
            input_epoch: epoch,
            submitted: self.wsl_peer.submitted,
            cancelled: self.wsl_peer.cancelled,
            native_ready,
            screen_run: self.wsl_peer.observed_run.clone(),
            screen_activity: None,
        };
        self.wsl_peer.busy = true;
        self.wsl_peer.attempted = Some(std::time::Instant::now());
        let cached = self.wsl_peer.client.clone();
        let selected = context.clone();
        ctx.spawn(async move {
            let client = match cached {
                Some(client) => client,
                None => {
                    match &selected.target {
                    Target::Ssh(target) => Arc::new(tokio::sync::Mutex::new(target.connection.connect(&target.profile).await
                        .map_err(|_| anyhow::anyhow!("SSH service unavailable"))?)),
                    #[cfg(windows)]
                    Target::Wsl(target) => {
                    let profile = SshProfile {
                        target: "wsl".into(), config_file: None, remote_root: selected.root.clone(),
                        companion_path: warp_agent_bus::installation::wsl_companion_path(&target.home)
                            .map_err(|_| anyhow::anyhow!("Invalid Linux home"))?,
                        remote_shell: warp_agent_bus::ssh_remote::RemoteShell::Posix,
                    };
                    Arc::new(tokio::sync::Mutex::new(HostClient::connect_wsl(&profile,
                        &target.distribution, &target.user).await
                        .map_err(|_| anyhow::anyhow!("WSL service unavailable"))?))
                    }
                    }
                }
            };
            let sampled = if let Some((program, terminal, title)) = screen {
                let capture = tokio::task::spawn_blocking(move || {
                    let terminal = terminal.try_lock()?;
                    let (screen, cursor) = terminal.agent_screen();
                    Some(warp_agent_bus::screen_detection::activity_with_progress(&program,
                        &screen, &title, terminal.agent_progress(), quiet, cursor))
                }).await?;
                let activity = capture.flatten();
                if let NativeAction::Observe { screen_activity, .. } = &mut action { *screen_activity = activity; }
                capture.is_some() && (activity.is_some() || quiet >= Duration::from_millis(700))
            } else { false };
            let state = request(&client, selected.shell_pid, action).await?;
            let state = match state {
                Some(state) if state.wake.is_some() => request(&client, selected.shell_pid,
                    NativeAction::Claim { wake: state.wake.unwrap() }).await?,
                state => state,
            };
            Ok::<_, anyhow::Error>((client, state, sampled))
        }, move |view, result, ctx| {
            if view.wsl_peer.context.as_ref() != Some(&context) || view.wsl_peer.configuration_generation != configuration_generation { return; }
            let (client, mut state, sampled) = match result {
                Ok(value) => value,
                Err(_) => { view.wsl_peer.client = None; view.wsl_peer.busy = false; view.wsl_peer.unavailable = true; return; }
            };
            view.wsl_peer.client = Some(client.clone());
            let fresh_output = view.wsl_peer.output == output_evidence;
            if sampled && fresh_output && view.wsl_peer.epoch == epoch {
                view.wsl_peer.sampled_screen = screen_key;
            }
            if view.wsl_peer.epoch == epoch {
                view.wsl_peer.submitted = false;
                view.wsl_peer.cancelled = false;
            }
            if (!fresh_output || view.wsl_peer.epoch != epoch) && state.is_some() {
                state.as_mut().unwrap().activity = None;
            }
            view.observe_wsl_agent(&context, state.as_ref(), ctx);
            let Some(state) = state else { view.wsl_peer.busy = false; return; };
            let Some(wake) = state.wake.filter(|_| state.valid) else { view.wsl_peer.busy = false; return; };
            if !fresh_output {
                view.finish_wsl_wake(client, context, wake, false, ctx);
                return;
            }
            let agent = CLIAgentSessionsModel::as_ref(ctx).session(view.view_id).map(|session| session.agent)
                .filter(|agent| agent.command_prefixes().contains(&state.program.as_str()) || *agent == CLIAgent::Unknown);
            if uuid::Uuid::parse_str(&wake.message_id).is_err() || agent.is_none()
                || !view.wsl_peer_valid(&context, epoch, ctx) {
                view.finish_wsl_wake(client, context, wake, false, ctx);
                return;
            }
            let discard = !view.wsl_peer.draft.is_empty();
            view.wsl_peer.draft.clear();
            view.clear_native_input_then(discard, move |view, ctx| {
                if !view.wsl_peer_valid(&context, epoch, ctx) {
                    view.finish_wsl_wake(client, context, wake, false, ctx);
                    return;
                }
                let text = format!("Warpai peer work is waiting (message {}). Call warp_agent_inbox, process this message or task, and acknowledge it through MCP. Before ending your turn, call warp_agent_ready.", wake.message_id);
                let delay = view.stage_wsl_peer_text(agent.unwrap(), text, ctx);
                let connection = client.clone();
                let claimed = wake.clone();
                let shell_pid = context.shell_pid;
                ctx.spawn(async move {
                    Timer::after(delay).await;
                    request(&connection, shell_pid, NativeAction::Validate { wake: claimed }).await
                }, move |view, result, ctx| {
                    let valid = result.ok().flatten().is_some_and(|state| state.valid && state.run == wake.run);
                    let submitted = valid && view.wsl_peer_valid(&context, epoch, ctx);
                    if submitted { view.write_to_pty(b"\r".to_vec(), ctx); }
                    view.finish_wsl_wake(client, context, wake, submitted, ctx);
                });
            }, ctx);
        });
    }

    fn finish_wsl_wake(
        &mut self,
        client: Client,
        context: Context,
        wake: Wake,
        submitted: bool,
        ctx: &mut ViewContext<Self>,
    ) {
        let shell_pid = context.shell_pid;
        let configuration_generation = self.wsl_peer.configuration_generation;
        let selected_client = client.clone();
        ctx.spawn(async move { request(&client, shell_pid, NativeAction::Finish { wake, submitted }).await },
            move |view, result, _| {
                if view.wsl_peer.context.as_ref() == Some(&context)
                    && view.wsl_peer.configuration_generation == configuration_generation
                    && view.wsl_peer.client.as_ref().is_some_and(|client| Arc::ptr_eq(client, &selected_client)) {
                    view.wsl_peer.busy = false;
                    if result.is_err() { view.wsl_peer.client = None; view.wsl_peer.unavailable = true; }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ssh_observation_keeps_native_tab_status_and_uses_its_own_master() {
        use crate::test_util::{add_window_with_terminal, terminal::initialize_app_for_terminal_view};
        warpui::App::test((), |mut app| async move {
            initialize_app_for_terminal_view(&mut app);
            let terminal = add_window_with_terminal(&mut app, None);
            let target = crate::agent_communication::ssh_settings::Target {
                key: "ssh-fixture".into(), label: "fixture · user".into(),
                profile: SshProfile { target: "fixture".into(), config_file: None,
                    remote_root: "/project".into(), companion_path: "/companion".into(),
                    remote_shell: warp_agent_bus::ssh_remote::RemoteShell::Posix },
                connection: warp_agent_bus::ssh_files::SshConnection::Native {
                    arguments: vec!["fixture".into()], session: "fixture".into() }, search_paths: vec![],
            };
            let context = Context { session: 1_u64.into(), target: Target::Ssh(target.clone()),
                shell_pid: 123, root: "/project".into() };
            let state = NativeState { run: "native-run".into(), program: "codex".into(),
                wake: None, valid: false, activity: Some(Activity::Starting), pending_work: None };
            terminal.update(&mut app, |view, ctx| {
                view.observe_wsl_agent(&context, Some(&state), ctx);
                CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| {
                    model.observe_activity(terminal.id(), Activity::Idle, true, ctx);
                });
                view.observe_wsl_agent(&context, Some(&state), ctx);
                assert_eq!(CLIAgentSessionsModel::as_ref(ctx).session(terminal.id()).unwrap().status,
                    CLIAgentSessionStatus::Idle);
                assert!(view.ssh_peer_input_is_empty(ctx));
                view.wsl_peer.user_input(b"unsent native draft");
                assert!(!view.ssh_peer_input_is_empty(ctx));
                view.wsl_peer.draft.clear();
                CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| {
                    model.observe_activity(terminal.id(), Activity::Working, true, ctx);
                });
                assert!(!view.ssh_peer_input_is_empty(ctx));
                CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| {
                    model.observe_activity(terminal.id(), Activity::WaitingApproval, true, ctx);
                });
                assert!(!view.ssh_peer_input_is_empty(ctx));
            });
            AgentCommunication::handle(&mut app).update(&mut app, |settings, _| {
                settings.ssh.targets = vec![target];
                settings.ssh.preferences.enabled = false;
                assert!(!context.target.enabled(settings));
                settings.ssh.preferences.enabled = true;
                assert!(context.target.enabled(settings));
                #[cfg(windows)]
                { settings.wsl.preferences.enabled = false; assert!(context.target.enabled(settings)); }
            });
        });
    }
    #[test]
    fn polling_without_remote_work_preserves_pending_configuration() {
        use crate::test_util::{add_window_with_terminal, terminal::initialize_app_for_terminal_view};
        use crate::agent_communication::AgentCommunication;
        warpui::App::test((), |mut app| async move {
            initialize_app_for_terminal_view(&mut app);
            let terminal = add_window_with_terminal(&mut app, None);
            AgentCommunication::handle(&mut app).update(&mut app, |model, ctx| {
                model.ssh.generation = 7;
                terminal.update(ctx, |view, ctx| {
                    // A pending WSL auto-warpify captures this generation and epoch; a poll with no
                    // remote context must not invalidate it.
                    view.wsl_peer.select_configuration(11);
                    let epoch = view.wsl_peer.epoch;
                    view.poll_remote_peer_work(model, ctx);
                    assert_eq!(view.wsl_peer.configuration_generation, 11);
                    assert_eq!(view.wsl_peer.epoch, epoch);
                    assert!(view.wsl_peer.context.is_none());
                    assert!(!view.wsl_peer.busy);
                });
            });
        });
    }
    #[test]
    fn unavailable_service_requires_configuration_retry_without_losing_drafts() {
        let mut state = State::default();
        state.user_input(b"unsent draft");
        let epoch = state.epoch;
        state.unavailable = true;
        state.select_configuration(0);
        assert!(state.unavailable);
        assert_eq!(state.epoch, epoch);
        state.select_configuration(1);
        assert!(!state.unavailable);
        assert!(!state.draft.is_empty());
        assert_ne!(state.epoch, epoch);
    }
    #[test]
    #[cfg(windows)]
    fn guest_observations_detect_agents_without_wakes_and_keep_terminals_independent() {
        use crate::test_util::{add_window_with_terminal, terminal::initialize_app_for_terminal_view};
        warpui::App::test((), |mut app| async move {
            initialize_app_for_terminal_view(&mut app);
            let first = add_window_with_terminal(&mut app, None);
            let second = add_window_with_terminal(&mut app, None);
            let context = Context { session:1_u64.into(), target:Target::Wsl(crate::agent_communication::wsl_settings::Target {
                distribution:"Ubuntu Test".into(), user:"guest".into(), home:"/home/guest".into()
            }), shell_pid:123, root:"/home/guest/project".into() };
            let state = NativeState { run:"first-run".into(), program:"codex".into(), wake:None, valid:false, activity:None, pending_work:None };
            first.update(&mut app, |view, ctx| view.observe_wsl_agent(&context, Some(&state), ctx));
            let other = NativeState { run:"second-run".into(), program:"claude".into(), wake:None, valid:false, activity:None, pending_work:None };
            second.update(&mut app, |view, ctx| view.observe_wsl_agent(&context, Some(&other), ctx));
            app.update(|ctx| {
                assert_eq!(CLIAgentSessionsModel::as_ref(ctx).session(first.id()).unwrap().agent, CLIAgent::Codex);
                assert_eq!(CLIAgentSessionsModel::as_ref(ctx).session(second.id()).unwrap().agent, CLIAgent::Claude);
            });
            first.update(&mut app, |view, ctx| {
                let mut saved = CLIAgentSessionsModel::as_ref(ctx).session(view.view_id).unwrap().clone();
                assert_eq!(saved.remote_host.as_deref(), Some("wsl:guest@Ubuntu Test"));
                assert_eq!(saved.session_context.cwd.as_deref(), Some(context.root.as_str()));
                saved.draft_text = Some("unsent prompt".into());
                CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| model.set_session(view.view_id, saved, ctx));
                view.observe_wsl_agent(&context, Some(&state), ctx);
                assert_eq!(CLIAgentSessionsModel::as_ref(ctx).session(view.view_id).unwrap().draft_text.as_deref(), Some("unsent prompt"));
                let idle = NativeState { activity:Some(Activity::Idle), ..state };
                view.observe_wsl_agent(&context, Some(&idle), ctx);
                let session = CLIAgentSessionsModel::as_ref(ctx).session(view.view_id).unwrap();
                assert_eq!(session.status, CLIAgentSessionStatus::Idle);
                assert_eq!(session.draft_text.as_deref(), Some("unsent prompt"));
                view.observe_wsl_agent(&context, None, ctx);
            });
            app.update(|ctx| {
                assert!(CLIAgentSessionsModel::as_ref(ctx).session(first.id()).is_none());
                assert_eq!(CLIAgentSessionsModel::as_ref(ctx).session(second.id()).unwrap().session_context.session_id.as_deref(), Some("second-run"));
            });
        });
    }

    #[test]
    fn manual_input_and_cancel_fence_native_delivery() {
        let mut state = State::default();
        state.user_input("几个字".as_bytes());
        assert!(!state.draft.is_empty());
        assert_eq!(state.epoch, 1);
        state.user_input(b"\x7f\x7f\x7f");
        assert!(state.draft.is_empty());
        state.user_input(b"\x03");
        assert!(state.cancelled);
        assert!(!state.draft.is_empty());
        state.user_input(b"continue\r");
        assert!(state.submitted && !state.cancelled && state.draft.is_empty());
        assert_eq!(state.epoch, 4);
    }
}
