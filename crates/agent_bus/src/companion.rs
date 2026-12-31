//! Private project communication and Agent IO, independent of desktop/UI and enrollment.
use std::{
    fs::File,
    path::{Path, PathBuf},
};

use remote_protocol::{
    managed::PROTOCOL_MAJOR,
    proto::*,
    protocol::{
        read_message_with_limit, write_message_with_limit, ProtocolError, MAX_MANAGED_MESSAGE_SIZE,
    },
};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use uuid::Uuid;
#[cfg(test)]
#[path = "companion_files_tests.rs"]
mod file_tests;
#[path = "companion_files.rs"]
pub(crate) mod files;
#[path = "companion_identity.rs"]
pub(crate) mod identity;
#[path = "companion_service.rs"]
mod service;
#[path = "companion_catalog.rs"]
pub(crate) mod catalog;
#[path = "companion_tasks.rs"]
mod tasks;
#[path = "companion_terminals.rs"]
mod terminals;
#[path = "companion_guests.rs"]
pub(crate) mod guests;
#[cfg(unix)]
#[path = "companion_guardian.rs"]
pub mod guardian;
#[cfg(windows)]
#[path = "companion_guardian_windows.rs"]
pub mod guardian;
#[path = "companion_guardian_ipc.rs"]
mod guardian_ipc;
#[path = "companion_guardian_catalog.rs"]
pub(crate) mod guardian_catalog;
pub(crate) use tasks::{decode_result as decode_task_result, MAX_RESULT as MAX_TASK_RESULT};
pub use tasks::Command as TaskCommand;

pub(crate) type CatalogHandle =
    std::sync::Arc<std::sync::Mutex<guardian_catalog::Catalog>>;

/// Admitted transport route for an account-global guardian connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Ssh,
    Wsl,
}

pub(crate) fn is_foreground(kind: Option<i32>) -> bool {
    matches!(kind.and_then(|value| TerminalSessionKind::try_from(value).ok()),
        Some(TerminalSessionKind::ForegroundAgent | TerminalSessionKind::ForegroundShell))
}

fn valid_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| !id.is_nil())
}

fn catalog_filter_key(filter: &AccountCatalogFilter) -> String {
    use sha2::{Digest, Sha256};

    let mut digest = Sha256::new();
    digest.update((filter.scope_id.len() as u64).to_be_bytes());
    digest.update(filter.scope_id.as_bytes());
    digest.update(filter.project_id.as_bytes());
    format!("{:x}", digest.finalize())
}

fn catalog_filter_matches(filter: &AccountCatalogFilter, row: &guardian_catalog::Record) -> bool {
    (filter.scope_id.is_empty() || filter.scope_id == row.scope_id)
        && (filter.project_id.is_empty() || filter.project_id == row.project_id)
}

/// Sanitized catalog projection; never argv, environment, paths or screen bytes.
fn catalog_row(record: &guardian_catalog::Record) -> AccountCatalogRow {
    AccountCatalogRow {
        session_id: record.session_id.clone(),
        run_id: record.run_id.clone(),
        project_id: record.project_id.clone(),
        kind: record.kind.clone(),
        policy: record.policy.clone(),
        label: record.label.clone(),
        state: match record.state {
            guardian_catalog::State::Live => "live",
            guardian_catalog::State::Ended => "ended",
            guardian_catalog::State::Unknown => "unknown",
        }
        .into(),
        created_seq: record.created_seq,
        mru_seq: record.mru_seq,
        observed_ms: record.observed_ms,
        exit_status: record.exit_status,
        attachment_generation: record.attachment_generation,
        writer_attached: None,
        program: record.program.clone(),
        workload_id: None,
        workload_generation: 0,
        retained: None,
        agent_alias: None,
        logs_available: None,
    }
}

fn combined_revision(catalog: u64, workload: u64) -> u64 {
    if workload == 0 {
        catalog
    } else {
        catalog ^ workload.rotate_left(32)
    }
}

struct Project {
    root: PathBuf,
    handle: File,
}

/// One fenced attachment to account-owned project and terminal state.
pub struct Companion {
    identity: identity::Identity,
    fence: ManagedFence,
    initialized: bool,
    project: Option<Project>,
    terminals: std::sync::Arc<terminals::Terminals>,
    tasks: std::sync::Arc<tasks::Projects>,
    files: files::Files,
    peer_pid: Option<u32>,
    route: Option<Route>,
    catalog: Option<CatalogHandle>,
    account_guardian: Option<Uuid>,
    account_operator: bool,
}

impl Companion {
    pub fn new(data_directory: &Path) -> std::io::Result<Self> {
        let identity = identity::Identity::open(data_directory)?;
        Ok(Self {
            fence: ManagedFence {
                service_id: identity.service_id.clone(),
                service_boot_id: Uuid::new_v4().to_string(),
                connection_id: Uuid::new_v4().to_string(),
                project_id: String::new(),
            },
            initialized: false,
            project: None,
            terminals: std::sync::Arc::new(terminals::Terminals::default()),
            tasks: std::sync::Arc::new(tasks::Projects::new(data_directory)),
            files: files::Files::new(data_directory),
            peer_pid: None,
            route: None,
            catalog: None,
            account_guardian: None,
            account_operator: false,
            identity,
        })
    }

    /// True only for an admitted WSL route; legacy builds keep their compile-time behavior.
    fn wsl_route(&self) -> bool {
        cfg!(feature = "wsl_companion")
            && self
                .route
                .map_or(true, |route| route == Route::Wsl)
    }

    fn capabilities(&self) -> Vec<String> {
        let mut capabilities = vec!["project_open".into(), "managed_agent".into(), "journal_v1".into()];
        // Only the account guardian admits retained runs and the account catalog.
        if self.account_guardian.is_some() {
            capabilities.push("account_catalog".into());
            if self.account_operator || cfg!(test) {
                capabilities.push("guarded_remote_sessions_v1".into());
                capabilities.push("agent_retention_v1".into());
                capabilities.push("workload_retention_v1".into());
            }
        }
        if self.wsl_route() {
            capabilities.push("managed_launch_cwd".into());
        }
        capabilities.extend(
            [
                "project_tasks",
                "context_resources",
                "structured_task_messages",
                "execution_threads",
                "project_memory",
                crate::memory_library::FEATURE,
                crate::memory_library::SCOPED_FEATURE,
                crate::memory_library::MANAGEMENT_FEATURE,
                "project_supervision",
                "handoff_briefs_v1",
                "followup_reconcile",
                "project_mcp",
            ]
            .map(str::to_owned),
        );
        if self.tasks.supports_ssh_setup() {
            capabilities.push("native_mcp_setup".into());
        }
        capabilities.push("project_files".into());
        if self.wsl_route() {
            capabilities.push("project_file_chunks".into());
        }
        capabilities.extend(
            [
                "native_screen_activity",
                "project_git_review",
                "worktree_collaboration",
                "worktree_orchestration",
            ]
            .map(str::to_owned),
        );
        capabilities
    }

    /// Logical route namespace; never a filesystem path.
    fn scope_id(&self) -> Option<&'static str> {
        self.route.map(|route| match route {
            Route::Ssh => "ssh",
            Route::Wsl => "wsl",
        })
    }

    fn record_catalog_launch(
        &self,
        request: &TerminalLaunch,
        run_id: &str,
        state: Option<&TerminalState>,
        reserve: bool,
    ) -> Result<(), ManagedErrorCode> {
        if !request.guarded {
            return Ok(());
        }
        let Some(catalog) = &self.catalog else {
            return Ok(());
        };
        let scope_id = self
            .scope_id()
            .ok_or(ManagedErrorCode::ManagedFeatureUnavailable)?;
        let kind = TerminalSessionKind::try_from(request.session_kind.unwrap_or_default())
            .map_err(|_| ManagedErrorCode::ManagedInvalidInput)?;
        let kind = match kind {
            TerminalSessionKind::Agent | TerminalSessionKind::ForegroundAgent => "agent",
            TerminalSessionKind::Shell | TerminalSessionKind::ForegroundShell => "shell",
            TerminalSessionKind::Command => "command",
            TerminalSessionKind::Unspecified => return Err(ManagedErrorCode::ManagedInvalidInput),
        };
        let now = unix_millis();
        let mut catalog = catalog
            .lock()
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        let existing = catalog
            .find(&request.session_id, run_id)
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        if state.is_none() && !reserve {
            if existing.is_some_and(|row| row.state == guardian_catalog::State::Unknown) {
                catalog.remove(&request.session_id)
                    .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
            }
            return Ok(());
        }
        if state.is_some() && existing.as_ref().is_some_and(|row| {
            row.state != guardian_catalog::State::Unknown
        }) {
            return Ok(());
        }
        let seq = catalog
            .allocate_seq()
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        let record = guardian_catalog::Record {
            session_id: request.session_id.clone(),
            run_id: run_id.into(),
            boot_id: self.fence.service_boot_id.clone(),
            service_id: self.fence.service_id.clone(),
            scope_id: scope_id.into(),
            project_id: self.fence.project_id.clone(),
            policy: "guarded".into(),
            kind: kind.into(),
            label: request.label.clone(),
            program: Path::new(&request.executable).file_name().and_then(|name| name.to_str())
                .filter(|name| name.len() <= 256 && !name.chars().any(char::is_control))
                .map(str::to_owned),
            created_seq: existing.map_or(seq, |row| row.created_seq),
            mru_seq: state.map_or(0, |_| seq),
            state: state.map_or(guardian_catalog::State::Unknown, |_| guardian_catalog::State::Live),
            observed_ms: now,
            exit_status: None,
            attachment_generation: state.map_or(0, |state| state.attachment_generation),
        };
        catalog
            .upsert(&record)
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)
    }

    fn record_catalog_control(&self, action: TerminalAction, state: &TerminalState) {
        if state.guarded != Some(true) || action != TerminalAction::TerminalAttach {
            return;
        }
        if let Some(catalog) = &self.catalog {
            guardian_catalog::sync_attachment(&self.terminals, catalog, &terminals::PendingAttachment {
                session_id: state.session_id.clone(),
                run_id: state.run_id.clone(),
                boot_id: self.fence.service_boot_id.clone(),
                service_id: self.fence.service_id.clone(),
                generation: state.attachment_generation,
            });
        }
    }

}

fn unix_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

impl Companion {
    /// Only the managed oneof reaches this handler; legacy commands never execute.
    pub fn handle(&mut self, request: ClientMessage) -> ServerMessage {
        let request_id = Uuid::parse_str(&request.request_id).ok().filter(|id| !id.is_nil());
        let result = match (request_id, request.message) {
            (Some(id), Some(client_message::Message::Managed(request))) => {
                self.dispatch(request, id)
            }
            (None, _) => Err(ManagedErrorCode::ManagedInvalidInput),
            _ => Err(ManagedErrorCode::ManagedFeatureUnavailable),
        };
        ServerMessage {
            // Never echo unvalidated peer strings, including oversized request identifiers.
            request_id: if request_id.is_some() {
                request.request_id
            } else {
                String::new()
            },
            message: Some(server_message::Message::Managed(Box::new(
                ManagedResponse {
                    result: Some(result.unwrap_or_else(|code| {
                        managed_response::Result::Error(ManagedError { code: code.into() })
                    })),
                },
            ))),
        }
    }

    fn dispatch(
        &mut self,
        request: ManagedRequest,
        request_id: Uuid,
    ) -> Result<managed_response::Result, ManagedErrorCode> {
        match request.operation {
            Some(managed_request::Operation::Initialize(request)) => {
                if self.initialized {
                    return Err(ManagedErrorCode::ManagedInvalidInput);
                }
                if request.protocol_major != PROTOCOL_MAJOR {
                    return Err(ManagedErrorCode::ManagedIncompatibleVersion);
                }
                self.initialized = true;
                let current_guarded_session = if self.account_operator {
                    self.peer_pid.and_then(|pid| self.terminals.current_guarded_session(pid))
                } else {
                    None
                };
                Ok(managed_response::Result::Initialized(ManagedInitialized {
                    protocol_major: PROTOCOL_MAJOR,
                    fence: Some(self.fence.clone()),
                    os: std::env::consts::OS.into(),
                    architecture: std::env::consts::ARCH.into(),
                    capabilities: self.capabilities(),
                    account_id: self.identity.account_id.clone(),
                    // Legacy per-scope services never advertise account custody.
                    account_fence: self.account_guardian.map(|guardian| AccountFence {
                        guardian_id: guardian.to_string(),
                        boot_id: self.fence.service_boot_id.clone(),
                        connection_id: self.fence.connection_id.clone(),
                    }),
                    current_guarded_session,
                }))
            }
            Some(managed_request::Operation::ProjectOpen(request)) => {
                self.check_fence(request.fence.as_ref(), false)?;
                if request.root.is_empty()
                    || request.root.len() > 4096
                    || request.root.chars().any(char::is_control)
                    || !Path::new(&request.root).is_absolute()
                {
                    return Err(ManagedErrorCode::ManagedInvalidInput);
                }
                self.open_project(Path::new(&request.root), None)
            }
            Some(managed_request::Operation::GuardedProjectOpen(request)) => {
                self.open_guarded_project(request)
            }
            Some(managed_request::Operation::TerminalLaunch(request)) => {
                self.check_project(request.fence.as_ref())?;
                if request.guarded && self.account_guardian.is_none() {
                    return Err(ManagedErrorCode::ManagedFeatureUnavailable);
                }
                let recorded = request.clone();
                let state = self.terminals.launch(
                    request,
                    &self.fence,
                    &self.project.as_ref().unwrap().root,
                    &self.tasks,
                    self.wsl_route() || (self.account_operator && is_foreground(recorded.session_kind)),
                    self.catalog.is_some(),
                    |run_id, reserve| self.record_catalog_launch(&recorded, run_id, None, reserve),
                )?;
                if let Some(scope) = self.scope_id() {
                    self.terminals.set_session_scope(&state.session_id, scope);
                }
                if recorded.guarded && self.catalog.is_some()
                    && self.record_catalog_launch(&recorded, &state.run_id, Some(&state), false).is_ok()
                {
                    self.terminals.mark_attachment_reported(
                        &state.session_id, &state.run_id, state.attachment_generation,
                    );
                }
                Ok(managed_response::Result::TerminalState(state))
            }
            Some(managed_request::Operation::AgentRetention(request)) => {
                if self.project.is_some() || request.explicit_run.is_some() {
                    self.check_project(request.fence.as_ref())?;
                } else {
                    self.check_fence(request.fence.as_ref(), false)?;
                }
                let canonical = request.workload_id.is_some() || request.workload_generation != 0;
                match (request.workload_id.as_deref(), request.workload_generation) {
                    (Some(id), generation)
                        if generation > 0 && valid_uuid(id) => {}
                    (None, 0) => {}
                    _ => return Err(ManagedErrorCode::ManagedInvalidInput),
                }
                if canonical && (!self.account_operator || self.account_guardian.is_none()) {
                    return Err(ManagedErrorCode::ManagedIncompatibleVersion);
                }
                if let Some(run) = &request.explicit_run {
                    match (run.workload_id.as_deref(), run.workload_generation) {
                        (Some(id), generation)
                            if request.workload_id.as_deref() == Some(id)
                                && request.workload_generation == generation => {}
                        (None, 0) => {}
                        _ => return Err(ManagedErrorCode::ManagedInvalidInput),
                    }
                }
                #[cfg(unix)]
                let project = self.project.as_ref().map(|project| project.root.as_path());
                #[cfg(unix)]
                if self.account_guardian.is_none() && !canonical && request.keep.is_none()
                    && request.guest_owner.is_none() && request.explicit_run.is_none()
                    && request.writer_generation == 0 && !request.name.is_empty() && request.name.len() <= 64
                {
                    return self.tasks.guests.foreground_owner(project, &request.name)
                        .map(managed_response::Result::GuestOwner);
                }
                if !self.account_operator || self.account_guardian.is_none() {
                    return Err(ManagedErrorCode::ManagedPermissionDenied);
                }
                if canonical {
                    let Some(run) = request.explicit_run.as_ref() else {
                        return Err(ManagedErrorCode::ManagedInvalidInput);
                    };
                    if request.guest_owner.is_some() || !request.name.is_empty()
                        || !valid_uuid(&run.session_id) || !valid_uuid(&run.run_id)
                    {
                        return Err(ManagedErrorCode::ManagedInvalidInput);
                    }
                    let target = terminals::WorkloadTarget {
                        session_id: run.session_id.clone(),
                        run_id: run.run_id.clone(),
                        workload_id: Some(
                            request.workload_id.clone().expect("canonical workload ID"),
                        ),
                        workload_generation: request.workload_generation,
                    };
                    target.validate()?;
                    return self
                        .terminals
                        .set_workload_retention(
                            &self.fence,
                            &target,
                            request.keep,
                            request.writer_generation,
                            None,
                        )
                        .map(managed_response::Result::ResolvedAgent);
                }
                if let Some(owner) = request.guest_owner {
                    if !request.name.is_empty() || request.explicit_run.is_some()
                        || request.writer_generation != 0
                    {
                        return Err(ManagedErrorCode::ManagedInvalidInput);
                    }
                    #[cfg(unix)]
                    return self.terminals.shell_retention(&self.fence, project, owner, request.keep)
                        .map(managed_response::Result::ResolvedAgent);
                    #[cfg(not(unix))]
                    return Err(ManagedErrorCode::ManagedFeatureUnavailable);
                }
                if let Some(run) = request.explicit_run {
                    if !request.name.is_empty() || request.keep != Some(false) {
                        return Err(ManagedErrorCode::ManagedInvalidInput);
                    }
                    self.terminals.unkeep_run(&self.fence, &run, request.writer_generation)?;
                    return Ok(managed_response::Result::ResolvedAgent(run));
                }
                if request.writer_generation != 0 {
                    return Err(ManagedErrorCode::ManagedInvalidInput);
                }
                self.terminals.agent_retention(&self.fence, &request.name, request.keep)
                    .map(managed_response::Result::ResolvedAgent)
            }
            Some(managed_request::Operation::TerminalControl(request)) => {
                self.check_project(request.fence.as_ref())?;
                let action = TerminalAction::try_from(request.action).ok();
                let state = self.terminals.control(request, &self.fence, self.account_guardian.is_some())?;
                if let Some(action) = action {
                    self.record_catalog_control(action, &state);
                }
                Ok(managed_response::Result::TerminalState(state))
            }
            Some(managed_request::Operation::ProjectTasks(request)) => {
                self.check_project(request.fence.as_ref())?;
                self.tasks
                    .execute(request, &self.fence, &self.project.as_ref().unwrap().root)
                    .map(managed_response::Result::ProjectTasks)
            }
            Some(managed_request::Operation::ProjectFiles(request)) => {
                self.check_project(request.fence.as_ref())?;
                if self.route == Some(Route::Ssh)
                    && matches!(
                        ProjectFileAction::try_from(request.action),
                        Ok(ProjectFileAction::ProjectFileReadChunk)
                            | Ok(ProjectFileAction::ProjectFileWriteChunk)
                    )
                {
                    return Err(ManagedErrorCode::ManagedFeatureUnavailable);
                }
                self.files
                    .execute(request, self.project.as_ref().unwrap())
                    .map(|result| managed_response::Result::ProjectFiles(Box::new(result)))
            }
            Some(managed_request::Operation::GuestMcpBind(request)) => {
                self.check_project(request.fence.as_ref())?;
                if self.route == Some(Route::Ssh) && self.account_guardian.is_some() {
                    return Err(ManagedErrorCode::ManagedFeatureUnavailable);
                }
                {
                    self.tasks.guests.bind(&self.tasks, &self.fence, &self.project.as_ref().unwrap().root,
                        self.peer_pid, request.agent_pid, &request.program)
                        .map(managed_response::Result::GuestMcpBound)
                }
            }
            Some(managed_request::Operation::AccountCatalogList(request)) => {
                self.dispatch_catalog_list(request)
            }
            Some(managed_request::Operation::AccountCatalogInspect(request)) => {
                self.dispatch_catalog_inspect(request)
            }
            Some(managed_request::Operation::AccountTaskRename(request)) => {
                self.dispatch_task_rename(request)
            }
            Some(managed_request::Operation::AccountTaskOutput(request)) => {
                self.dispatch_task_output(request)
            }
            Some(managed_request::Operation::AccountStop(request)) => {
                self.dispatch_account_stop(request_id, request)
            }
            None => Err(ManagedErrorCode::ManagedInvalidInput),
        }
    }

    fn check_account_fence(&self, fence: Option<&AccountFence>) -> Result<(), ManagedErrorCode> {
        let Some(guardian) = self.account_guardian else {
            return Err(ManagedErrorCode::ManagedFeatureUnavailable);
        };
        if !self.initialized {
            return Err(ManagedErrorCode::ManagedStaleAttachment);
        }
        let Some(fence) = fence else {
            return Err(ManagedErrorCode::ManagedStaleAttachment);
        };
        if fence.guardian_id != guardian.to_string()
            || fence.boot_id != self.fence.service_boot_id
            || fence.connection_id != self.fence.connection_id
        {
            return Err(ManagedErrorCode::ManagedStaleAttachment);
        }
        Ok(())
    }

    fn catalog_row_with_writer(&self, record: &guardian_catalog::Record) -> AccountCatalogRow {
        let mut row = catalog_row(record);
        if record.state == guardian_catalog::State::Live {
            if let Some((attached, name)) = self.terminals.live_attachment(record) {
                row.writer_attached = Some(attached);
                if name.is_some() {
                    row.agent_alias = name;
                }
            }
        }
        row
    }

    fn merge_live_row(&self, mut live: AccountCatalogRow) -> AccountCatalogRow {
        if let Some(catalog) = &self.catalog {
            if let Ok(mut catalog) = catalog.lock() {
                if let Ok(Some(record)) = catalog.find(&live.session_id, &live.run_id) {
                    live.created_seq = record.created_seq;
                    live.mru_seq = live.mru_seq.max(record.mru_seq);
                }
            }
        }
        live
    }

    fn validate_workload_selector(
        workload_id: Option<&str>,
        workload_generation: u64,
    ) -> Result<(), ManagedErrorCode> {
        match (workload_id, workload_generation) {
            (Some(id), generation) if generation > 0 && valid_uuid(id) => Ok(()),
            (None, 0) => Ok(()),
            _ => Err(ManagedErrorCode::ManagedInvalidInput),
        }
    }

    fn find_catalog_record(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<Option<guardian_catalog::Record>, ManagedErrorCode> {
        let mut catalog = self
            .catalog
            .as_ref()
            .ok_or(ManagedErrorCode::ManagedFeatureUnavailable)?
            .lock()
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        catalog
            .find(session_id, run_id)
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)
    }

    fn live_projection(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<(Option<AccountCatalogRow>, bool), ManagedErrorCode> {
        let scope = self.scope_id().unwrap_or("");
        let projections = self.terminals.projections(scope, "");
        let mut busy = false;
        for projection in projections {
            match projection {
                terminals::WorkloadProjection::Live(row)
                    if row.session_id == session_id && row.run_id == run_id =>
                {
                    return Ok((Some(row), false));
                }
                terminals::WorkloadProjection::Busy {
                    session_id: busy_id,
                    ..
                } if busy_id == session_id => busy = true,
                terminals::WorkloadProjection::Hidden {
                    session_id: hidden_id,
                    run_id: hidden_run,
                } if hidden_id == session_id && hidden_run == run_id => {}
                _ => {}
            }
        }
        Ok((None, busy))
    }

    fn dispatch_catalog_list(
        &mut self,
        request: AccountCatalogList,
    ) -> Result<managed_response::Result, ManagedErrorCode> {
        self.check_account_fence(request.fence.as_ref())?;
        let limit = match request.limit {
            0 => 16,
            limit @ 1..=32 => usize::try_from(limit).unwrap_or(16),
            _ => return Err(ManagedErrorCode::ManagedInvalidInput),
        };
        let filter = request.filter.unwrap_or_default();
        let filter_key = catalog_filter_key(&filter);
        let projections = self.terminals.projections(&filter.scope_id, &filter.project_id);
        let mut live_rows = std::collections::BTreeMap::new();
        let mut hidden = std::collections::BTreeSet::new();
        let mut busy = std::collections::BTreeMap::new();
        for projection in projections {
            match projection {
                terminals::WorkloadProjection::Live(row) => {
                    live_rows.insert((row.session_id.clone(), row.run_id.clone()), row);
                }
                terminals::WorkloadProjection::Hidden { session_id, run_id } => {
                    hidden.insert((session_id, run_id));
                }
                terminals::WorkloadProjection::Busy { session_id, row } => {
                    busy.insert(session_id, row);
                }
            }
        }
        let (catalog_rows, catalog_revision) = {
            let mut catalog = self
                .catalog
                .as_ref()
                .ok_or(ManagedErrorCode::ManagedFeatureUnavailable)?
                .lock()
                .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
            (
                catalog.list().map_err(|_| ManagedErrorCode::ManagedUnavailable)?,
                catalog.revision(),
            )
        };
        let revision = combined_revision(catalog_revision, self.terminals.workload_revision());
        let mut rows = Vec::new();
        for record in catalog_rows {
            if !catalog_filter_matches(&filter, &record) {
                continue;
            }
            let key = (record.session_id.clone(), record.run_id.clone());
            if hidden.contains(&key) {
                continue;
            }
            if let Some(live) = live_rows.remove(&key) {
                let live = self.merge_live_row(live);
                rows.push(live);
                continue;
            }
            if record.state != guardian_catalog::State::Live {
                // Internal reservations, receipts and ended rows are not live
                // workload projections and stay private.
                continue;
            }
            if let Some(Some(row)) = busy.get(&record.session_id) {
                rows.push(self.merge_live_row(row.clone()));
            }
            // A live receipt whose guardian session exposes no verified snapshot
            // is private and must not remain selectable.
        }
        for live in live_rows.into_values() {
            rows.push(self.merge_live_row(live));
        }
        rows.sort_by(|left, right| {
            right
                .mru_seq
                .cmp(&left.mru_seq)
                .then_with(|| right.created_seq.cmp(&left.created_seq))
                .then_with(|| left.session_id.cmp(&right.session_id))
        });
        let total = rows.len();
        let after = if request.cursor.is_empty() {
            0
        } else {
            let Some((boot, rest)) = request.cursor.split_once(':') else {
                return Err(ManagedErrorCode::ManagedConflict);
            };
            let Some((page_revision, rest)) = rest.split_once(':') else {
                return Err(ManagedErrorCode::ManagedConflict);
            };
            let Some((cursor_filter, session)) = rest.split_once(':') else {
                return Err(ManagedErrorCode::ManagedConflict);
            };
            if boot != self.fence.service_boot_id
                || cursor_filter != filter_key
                || page_revision.parse::<u64>().ok() != Some(revision)
            {
                return Err(ManagedErrorCode::ManagedConflict);
            }
            rows.iter()
                .position(|row| row.session_id == session)
                .map(|index| index + 1)
                .ok_or(ManagedErrorCode::ManagedConflict)?
        };
        let page = rows.into_iter().skip(after).take(limit).collect::<Vec<_>>();
        let next = (after + page.len() < total).then(|| {
            format!(
                "{}:{}:{}:{}",
                self.fence.service_boot_id,
                revision,
                filter_key,
                page.last().expect("non-empty page").session_id
            )
        });
        Ok(managed_response::Result::AccountCatalogPage(
            AccountCatalogPage {
                rows: page,
                total: u32::try_from(total).unwrap_or(u32::MAX),
                revision,
                next,
            },
        ))
    }

    fn dispatch_catalog_inspect(
        &mut self,
        request: AccountCatalogInspect,
    ) -> Result<managed_response::Result, ManagedErrorCode> {
        self.check_account_fence(request.fence.as_ref())?;
        if !valid_uuid(&request.session_id) || !valid_uuid(&request.run_id) {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        Self::validate_workload_selector(
            request.workload_id.as_deref(),
            request.workload_generation,
        )?;
        let selected = request.workload_id.is_some();
        let (live, busy) = self.live_projection(&request.session_id, &request.run_id)?;
        if let Some(row) = live {
            if selected {
                if row.workload_id.as_deref() != request.workload_id.as_deref()
                    || row.workload_generation != request.workload_generation
                {
                    return Err(ManagedErrorCode::ManagedStaleAttachment);
                }
            }
            return Ok(managed_response::Result::AccountCatalogRow(
                self.merge_live_row(row),
            ));
        }
        if selected {
            return Err(if busy {
                ManagedErrorCode::ManagedConflict
            } else {
                ManagedErrorCode::ManagedStaleAttachment
            });
        }
        let record = self
            .find_catalog_record(&request.session_id, &request.run_id)?
            .ok_or(ManagedErrorCode::ManagedNotFound)?;
        let mut row = self.catalog_row_with_writer(&record);
        // Verified labels, program names and workload identity exist only while
        // the live projection proves the same generation exists.
        row.label = None;
        row.program = None;
        row.agent_alias = None;
        row.workload_id = None;
        row.workload_generation = 0;
        row.writer_attached = None;
        row.retained = None;
        row.logs_available = None;
        if record.state == guardian_catalog::State::Live {
            row.state = "unknown".into();
        }
        Ok(managed_response::Result::AccountCatalogRow(row))
    }

    fn catalog_record(&self, request: &AccountCatalogInspect) -> Result<guardian_catalog::Record, ManagedErrorCode> {
        self.check_account_fence(request.fence.as_ref())?;
        if !valid_uuid(&request.session_id) || !valid_uuid(&request.run_id) {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        Self::validate_workload_selector(
            request.workload_id.as_deref(),
            request.workload_generation,
        )?;
        self.find_catalog_record(&request.session_id, &request.run_id)?
            .ok_or(ManagedErrorCode::ManagedNotFound)
    }

    fn dispatch_task_rename(&mut self, request: AccountTaskRename) -> Result<managed_response::Result, ManagedErrorCode> {
        if !self.account_operator {
            return Err(ManagedErrorCode::ManagedPermissionDenied);
        }
        let target = request.target.ok_or(ManagedErrorCode::ManagedInvalidInput)?;
        self.check_account_fence(target.fence.as_ref())?;
        if !valid_uuid(&target.session_id) || !valid_uuid(&target.run_id) {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        Self::validate_workload_selector(
            target.workload_id.as_deref(),
            target.workload_generation,
        )?;
        if request.label.trim().is_empty()
            || request.label.len() > 128
            || request.label.chars().any(char::is_control)
        {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        let workload_target = terminals::WorkloadTarget {
            session_id: target.session_id,
            run_id: target.run_id,
            workload_id: target.workload_id,
            workload_generation: target.workload_generation,
        };
        workload_target.validate()?;
        let row = self
            .terminals
            .rename_workload(&self.fence, &workload_target, &request.label)?;
        if let Some(catalog) = &self.catalog {
            if let Ok(mut catalog) = catalog.lock() {
                let _ = catalog.rename(&row.session_id, &row.run_id, &request.label);
            }
        }
        Ok(managed_response::Result::AccountCatalogRow(
            self.merge_live_row(row),
        ))
    }

    fn dispatch_task_output(
        &mut self,
        request: AccountCatalogInspect,
    ) -> Result<managed_response::Result, ManagedErrorCode> {
        if !self.account_operator {
            return Err(ManagedErrorCode::ManagedPermissionDenied);
        }
        self.check_account_fence(request.fence.as_ref())?;
        if !valid_uuid(&request.session_id) || !valid_uuid(&request.run_id) {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        Self::validate_workload_selector(
            request.workload_id.as_deref(),
            request.workload_generation,
        )?;
        if request.workload_id.is_some() {
            let (live, busy) = self.live_projection(&request.session_id, &request.run_id)?;
            if busy {
                return Err(ManagedErrorCode::ManagedConflict);
            }
            let row = live.ok_or(ManagedErrorCode::ManagedNotFound)?;
            if row.workload_id.as_deref() != request.workload_id.as_deref()
                || row.workload_generation != request.workload_generation
            {
                return Err(ManagedErrorCode::ManagedStaleAttachment);
            }
            let record = self
                .find_catalog_record(&request.session_id, &request.run_id)?
                .unwrap_or_else(|| guardian_catalog::Record {
                    session_id: request.session_id.clone(),
                    run_id: request.run_id.clone(),
                    boot_id: self.fence.service_boot_id.clone(),
                    service_id: self.fence.service_id.clone(),
                    scope_id: self.scope_id().unwrap_or("").into(),
                    project_id: row.project_id.clone(),
                    policy: "guarded".into(),
                    kind: row.kind.clone(),
                    label: row.label.clone(),
                    program: row.program.clone(),
                    created_seq: row.created_seq,
                    mru_seq: row.mru_seq,
                    state: guardian_catalog::State::Live,
                    observed_ms: row.observed_ms,
                    exit_status: None,
                    attachment_generation: row.attachment_generation,
                });
            return self
                .terminals
                .guarded_output(&record)
                .map(managed_response::Result::AccountTaskOutput);
        }
        let row = self.catalog_record(&request)?;
        self.terminals.guarded_output(&row).map(managed_response::Result::AccountTaskOutput)
    }

    fn dispatch_account_stop(
        &mut self,
        request_id: Uuid,
        request: AccountStop,
    ) -> Result<managed_response::Result, ManagedErrorCode> {
        self.check_account_fence(request.fence.as_ref())?;
        if !self.account_operator {
            return Err(ManagedErrorCode::ManagedPermissionDenied);
        }
        if !request.project_id.is_empty() && !valid_uuid(&request.project_id) {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        let project = (!request.project_id.is_empty()).then_some(request.project_id.as_str());
        let target = match request.target.as_ref() {
            Some(target) => {
                if !valid_uuid(&target.session_id) || !valid_uuid(&target.run_id) {
                    return Err(ManagedErrorCode::ManagedInvalidInput);
                }
                Self::validate_workload_selector(
                    target.workload_id.as_deref(),
                    target.workload_generation,
                )?;
                if target.workload_id.is_none() && target.writer_generation != 0 {
                    return Err(ManagedErrorCode::ManagedInvalidInput);
                }
                let key = terminals::StopTargetKey {
                    session_id: target.session_id.clone(),
                    run_id: target.run_id.clone(),
                    workload_id: target.workload_id.clone(),
                    workload_generation: target.workload_generation,
                    writer_generation: target.writer_generation,
                };
                key.validate()?;
                Some(key)
            }
            None => None,
        };
        let runs = self.terminals.stop_target(request_id, project, target)?;
        let mut partial = false;
        let receipts = runs
            .into_iter()
            .map(|run| {
                let outcome = if !run.stop_requested {
                    partial = true;
                    AccountStopOutcome::Unknown
                } else if run.exit_code.is_some() {
                    AccountStopOutcome::Observed
                } else {
                    partial = true;
                    AccountStopOutcome::Requested
                };
                AccountStopReceipt {
                    session_id: run.session_id,
                    run_id: run.run_id,
                    outcome: outcome as i32,
                    exit_status: run.exit_code,
                    workload_id: run.workload_id,
                    workload_generation: run.workload_generation,
                }
            })
            .collect();
        Ok(managed_response::Result::AccountStopReceipts(
            AccountStopReceipts {
                receipts,
                status: if partial {
                    AccountStopStatus::Partial as i32
                } else {
                    AccountStopStatus::Completed as i32
                },
            },
        ))
    }

    fn open_project(
        &mut self,
        root: &Path,
        expected_id: Option<&str>,
    ) -> Result<managed_response::Result, ManagedErrorCode> {
        let root = root.canonicalize().map_err(path_error)?;
        let canonical_root = root.to_str().filter(|_| root.is_dir())
            .ok_or(ManagedErrorCode::ManagedInvalidInput)?.to_owned();
        let handle = open_root(&root).map_err(path_error)?;
        let (id, root_identity) = self.identity.project(&handle).map_err(path_error)?;
        if expected_id.is_some_and(|expected| expected != id) {
            return Err(ManagedErrorCode::ManagedStaleAttachment);
        }
        self.terminals.disconnect(&self.fence.connection_id);
        self.files.clear();
        self.project = Some(Project { root, handle });
        self.fence.project_id = id;
        Ok(managed_response::Result::ProjectOpened(ProjectOpened {
            fence: Some(self.fence.clone()),
            canonical_root,
            root_identity,
        }))
    }

    fn open_guarded_project(
        &mut self,
        request: GuardedProjectOpen,
    ) -> Result<managed_response::Result, ManagedErrorCode> {
        self.check_fence(request.fence.as_ref(), false)?;
        if self.account_guardian.is_none() || !self.account_operator || self.project.is_some() {
            return Err(ManagedErrorCode::ManagedPermissionDenied);
        }
        if !valid_uuid(&request.session_id) || !valid_uuid(&request.run_id) {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        let (root, project_id) = self.terminals.guarded_project(
            &self.fence, &request.session_id, &request.run_id,
        )?;
        self.open_project(&root, Some(&project_id)).map_err(|error| match error {
            ManagedErrorCode::ManagedNotFound => ManagedErrorCode::ManagedStaleAttachment,
            error => error,
        })
    }

    fn check_project(&self, fence: Option<&ManagedFence>) -> Result<(), ManagedErrorCode> {
        self.check_fence(fence, true)?;
        if !same_root(self.project.as_ref().unwrap()).map_err(path_error)? {
            return Err(ManagedErrorCode::ManagedStaleAttachment);
        }
        Ok(())
    }

    fn check_fence(
        &self,
        fence: Option<&ManagedFence>,
        project: bool,
    ) -> Result<(), ManagedErrorCode> {
        let Some(fence) = fence else {
            return Err(ManagedErrorCode::ManagedStaleAttachment);
        };
        if !self.initialized
            || fence.service_id != self.fence.service_id
            || fence.service_boot_id != self.fence.service_boot_id
            || fence.connection_id != self.fence.connection_id
            || if project {
                self.project.is_none() || fence.project_id != self.fence.project_id
            } else {
                !fence.project_id.is_empty()
            }
        {
            return Err(ManagedErrorCode::ManagedStaleAttachment);
        }
        Ok(())
    }
}

fn path_error(error: std::io::Error) -> ManagedErrorCode {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        ManagedErrorCode::ManagedPermissionDenied
    } else if error.kind() == std::io::ErrorKind::NotFound {
        ManagedErrorCode::ManagedNotFound
    } else {
        ManagedErrorCode::ManagedUnavailable
    }
}

#[cfg(unix)]
pub(crate) fn open_root(root: &Path) -> std::io::Result<File> {
    File::open(root)
}

#[cfg(windows)]
pub(crate) fn open_root(root: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x02000000)
        .open(root)
}

#[cfg(unix)]
fn same_root(project: &Project) -> std::io::Result<bool> {
    root_matches(&project.handle, &project.root)
}

#[cfg(unix)]
pub(crate) fn root_matches(handle: &File, root: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let owned = handle.metadata()?;
    let current = root.metadata()?;
    Ok(current.is_dir() && owned.dev() == current.dev() && owned.ino() == current.ino())
}

#[cfg(windows)]
fn same_root(project: &Project) -> std::io::Result<bool> {
    root_matches(&project.handle, &project.root)
}

#[cfg(windows)]
pub(crate) fn root_matches(handle: &File, root: &Path) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION},
    };
    fn identity(file: &File) -> std::io::Result<(u32, u32, u32)> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // Both handles are owned directory handles valid throughout this native call.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
            .map_err(std::io::Error::other)?;
        Ok((
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ))
    }
    Ok(identity(handle)? == identity(&open_root(root)?)?)
}

/// Serial bounded reads provide backpressure and at most one response in flight.
pub async fn serve_stdio() -> Result<(), ProtocolError> {
    service::proxy_stdio().await
}

pub async fn serve_account_service() -> Result<(), ProtocolError> {
    service::serve().await
}

pub async fn serve_guardian() -> Result<(), ProtocolError> {
    guardian::serve().await
}

fn guardian_route(name: &str) -> Option<Route> {
    match name {
        "ssh" => Some(Route::Ssh),
        "wsl" if cfg!(all(target_os = "linux", feature = "wsl_companion")) => Some(Route::Wsl),
        _ => None,
    }
}

/// Installed helper only: bridge verified stdio to the account guardian.
/// The GUI invokes this flag on the verified installed helper.
pub async fn serve_guardian_stdio(route: &str) -> Result<(), &'static str> {
    let route = guardian_route(route).ok_or("unknown route")?;
    let directory = guardian::scope_directory(route)
        .await
        .map_err(|_| "route scope")?;
    let scope = identity::Identity::open(&directory)
        .map_err(|_| "scope identity")?
        .service_id;
    let (stream, guardian, boot) = guardian::connect(route)
        .await
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::InvalidData => "guardian IPC or guest image verification",
            std::io::ErrorKind::Unsupported => "guardian ABI",
            std::io::ErrorKind::PermissionDenied => "guardian IPC or guest image permissions",
            std::io::ErrorKind::TimedOut => "guardian startup deadline",
            std::io::ErrorKind::WouldBlock => "guardian connection capacity",
            _ => "guardian startup or IPC",
        })?;
    service::forward_stdio(stream, Some((scope, guardian, boot)))
        .await
        .map_err(|error| match error {
            ProtocolError::Io(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                "guardian route identity"
            }
            _ => "managed forwarding",
        })
}

pub async fn serve_guest_mcp(program: String) -> anyhow::Result<()> {
    guests::serve_mcp(program).await
}

pub(crate) fn data_directory() -> std::io::Result<PathBuf> {
    let directory = dirs::data_local_dir()
        .ok_or_else(|| std::io::Error::other("Companion data directory unavailable"))?
        .join("warpai")
        .join(if cfg!(feature = "wsl_companion") { "wsl-remote" } else { "remote" });
    #[cfg(all(feature = "wsl_companion", target_os = "linux"))]
    let directory = {
        let distribution = std::env::var("WSL_DISTRO_NAME")
            .map_err(|_| std::io::Error::other("WSL distribution identity unavailable"))?;
        directory.join(guests::distribution_namespace(&distribution)?)
    };
    Ok(directory)
}

pub fn import_memory(source: &Path) -> anyhow::Result<usize> {
    let directory = data_directory()?;
    identity::private_directory(&directory)?;
    crate::memory_library::import(&directory, source)
}

pub fn export_memory(destination: &Path) -> anyhow::Result<usize> {
    let directory = data_directory()?;
    identity::private_directory(&directory)?;
    crate::memory_library::export(&directory, destination)
}

#[cfg(all(feature = "wsl_companion", target_os = "linux"))]
pub(crate) fn guest_preferences_path() -> std::io::Result<PathBuf> {
    Ok(data_directory()?.join("mcp-settings.json"))
}

async fn serve_channel<S>(
    stream: S,
    directory: &Path,
    boot: &str,
    terminals: std::sync::Arc<terminals::Terminals>,
    tasks: std::sync::Arc<tasks::Projects>,
    peer_pid: Option<u32>,
    route: Option<Route>,
    catalog: Option<CatalogHandle>,
    account_guardian: Option<Uuid>,
    account_operator: bool,
) -> Result<(), ProtocolError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (reader, writer) = tokio::io::split(stream);
    let mut reader = reader.compat();
    let mut writer = writer.compat_write();
    let directory = directory.to_owned();
    let mut companion = tokio::task::spawn_blocking(move || Companion::new(&directory))
        .await
        .map_err(std::io::Error::other)??;
    companion.fence.service_boot_id = boot.into();
    companion.terminals = terminals;
    companion.tasks = tasks;
    companion.peer_pid = peer_pid;
    companion.route = route;
    companion.catalog = catalog;
    companion.account_guardian = account_guardian;
    companion.account_operator = account_operator;
    if let Some(pid) = companion.peer_pid {
        companion
            .terminals
            .register_peer(&companion.fence.connection_id, pid);
    }
    let result = loop {
        let request =
            match read_message_with_limit::<ClientMessage>(&mut reader, MAX_MANAGED_MESSAGE_SIZE)
                .await
            {
                Ok(request) => request,
                Err(ProtocolError::UnexpectedEof) => break Ok(()),
                Err(error) => break Err(error),
            };
        // Native spawn/lease operations cannot block the async executor or Agent IO.
        let (owner, reply) = tokio::task::spawn_blocking(move || {
            let reply = companion.handle(request);
            (companion, reply)
        })
        .await
        .map_err(std::io::Error::other)?;
        companion = owner;
        if let Err(error) = write_message_with_limit(&mut writer, &reply, MAX_MANAGED_MESSAGE_SIZE).await {
            break Err(error);
        }
    };
    // Native leases and staging cleanup can wait on locks or filesystem IO.
    tokio::task::spawn_blocking(move || drop(companion))
        .await
        .map_err(std::io::Error::other)?;
    result
}

impl Drop for Companion {
    fn drop(&mut self) {
        self.terminals.disconnect(&self.fence.connection_id);
        self.terminals.unregister_peer(&self.fence.connection_id);
    }
}

#[cfg(test)]
#[path = "companion_tests.rs"]
mod tests;
