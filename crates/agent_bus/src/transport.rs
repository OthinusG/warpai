//! Authenticated, bounded local IPC. Warp alone creates and activates terminal bindings.
use crate::{
    binding_inactive, capacity_exceeded, coordinator_unavailable, epoch_expired, invalid_input,
    invalid_state, panel_budget::bound_panel, scope_denied, unauthorized, Agent, ControllerOperation,
    DomainError, Operation, Store, Task, MAX_FRAME, MUTATION_EPOCH,
};
use anyhow::{anyhow, ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
#[cfg(windows)]
use tokio::net::windows::named_pipe::ClientOptions;
#[cfg(windows)]
#[path = "windows_pipe.rs"]
pub(crate) mod windows_pipe;
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
use uuid::Uuid;
use subtle::ConstantTimeEq;

use crate::readiness::{Activity, Draft};
#[path = "transport_orchestration.rs"]
mod orchestration;
mod observer;

pub const ENDPOINT: &str = "WARP_AGENT_ENDPOINT";
pub const CAPABILITY: &str = "WARP_AGENT_CAPABILITY";
pub const TERMINAL: &str = "WARP_TERMINAL_SESSION_UUID";
pub const PROTOCOL_MAJOR: u16 = 2;
pub const LOCAL_FEATURES: &[&str] = &[
    "task_control", "dependencies", "threads", "reservations", "evidence_refs", "event_resume", "task_history", "correlated_results", "decision_questions", "project_supervision", "context_resources", "structured_task_messages", "execution_threads", "project_memory", "handoff_briefs_v1", "followup_reconcile",
];
const WAIT: Duration = Duration::from_secs(20);
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub protocol_major: u16,
    pub terminal: String,
    pub capability: String,
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub defer_initial_ready: bool,
    /// Authenticated launch-relay lifecycle, never an MCP tool argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_activity: Option<Activity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    pub operation: Operation,
}
#[derive(Serialize, Deserialize)]
pub struct Response {
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<DomainError>,
}
struct Terminal {
    automatic_workspace: bool,
    capability: String,
    workspace: Option<crate::storage::WorkspaceBinding>,
    physical_root: Option<(std::path::PathBuf, std::fs::File)>,
    revoked: bool,
    live: Option<Live>,
}
/// A current native run/input/output fence; screen text never enters this token.
#[derive(Clone)]
pub struct ScreenContext {
    pub program: String,
    run: String,
    generation: u64,
    output: Instant,
    input: Instant,
    observed: Instant,
}
impl ScreenContext {
    pub fn quiet(&self) -> Duration { self.output.elapsed().min(self.input.elapsed()).min(self.observed.elapsed()) }
    pub fn input_quiet(&self) -> Duration { self.input.elapsed() }
    /// Reuse evidence only until the native run, input or output changes.
    pub fn same_screen(&self, previous: &Self) -> bool {
        self.run == previous.run && self.output == previous.output && self.input == previous.input
    }
}

struct Live {
    idle_peers: Option<HashMap<String, String>>,
    kept: bool,
    origin_agent: Option<Agent>,
    program: String,
    project: String,
    run: String,
    agent: Option<Agent>,
    waiting: bool,
    ready: Option<Instant>,
    last_output: Instant,
    last_input: Instant,
    observed: Instant,
    draft: Draft,
    rich_draft: bool,
    rich_draft_is_native: bool,
    blocked: bool,
    activity: Activity,
    native_activity: Option<Activity>,
    paused: bool,
    readiness_source: &'static str,
    generation: u64,
    wake: Option<Wake>,
    observer: observer::Observer,
    delivered: HashSet<String>,
    delivery: Option<(Wake, &'static str, bool)>,
    initial_prompt: bool,
    started: Instant,
    expired: bool,
}

impl Live {
    fn idle_for_assignment(&self) -> bool {
        self.activity.is_idle() && self.draft.is_empty() && !self.rich_draft
            && self.wake_ready_at().is_some_and(|ready| ready <= Instant::now())
    }

    fn wake_ready_at(&self) -> Option<Instant> {
        if self.waiting || self.paused || self.expired || self.started.elapsed() >= MUTATION_EPOCH
            || self.blocked || self.wake.is_some()
            || self.native_activity.is_some_and(|activity| !activity.is_idle())
        {
            return None;
        }
        Some((self.ready? + Duration::from_millis(750))
            .max(self.last_output + Duration::from_millis(500))
            .max(self.last_input + Duration::from_millis(500)))
    }
}
/// A run-scoped delivery claim. PTY submission never acknowledges the underlying message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wake {
    pub terminal: String,
    pub run: String,
    pub message_id: String,
    generation: u64,
    task_id: Option<String>,
    revision: Option<u32>,
}
struct State {
    store: Store,
    terminals: HashMap<String, Terminal>,
    programs: Option<HashSet<String>>,
}
impl State {
    // Sample presence under the same Broker lock as the versioned transition.
    fn execute_scoped(&self, actor: &Agent, run: &str, operation: &Operation) -> Result<Value> {
        let online = matches!(operation, Operation::ProjectBootstrap { .. }
            | Operation::SupervisionIndex { .. } | Operation::TaskCancel { .. })
            .then(|| self.terminals.values().filter(|binding| !binding.revoked)
                .filter_map(|binding| binding.live.as_ref())
                .filter(|live| !live.expired && live.started.elapsed() < MUTATION_EPOCH)
                .filter_map(|live| {
                    let peer = live.agent.as_ref()?;
                    (peer.project == actor.project).then_some((peer.id.as_str(), live.run.as_str()))
                }).collect::<Vec<_>>());
        self.store.execute_with_presence(actor, run, operation, online.as_deref())
    }

    fn wake_candidate(&self, terminal: &str, live: &Live) -> Option<(u64, Option<String>, Wake)> {
        if live.wake_ready_at()? > Instant::now() {
            return None;
        }
        let actor = live.agent.as_ref()?;
        let message = self.store.next_wake_notice(actor, &live.run, &live.delivered).ok()??;
        if live.observing() && message.task_id.is_none() && matches!(message.kind.as_str(), "message" | "request") { return None; }
        let pool = (message.kind == "available").then(|| message.task_id.clone()).flatten();
        Some((message.sequence as u64, pool, Wake {
            terminal: terminal.to_owned(),
            run: live.run.clone(),
            message_id: message.id,
            generation: live.generation,
            task_id: message.task_id,
            revision: message.revision.map(|revision| revision as u32),
        }))
    }
}
struct Shared {
    state: Mutex<State>,
    forwarded: Mutex<HashMap<String, Broker>>,
    changed: Condvar,
    native_changes: tokio::sync::watch::Sender<()>,
    revision: AtomicUsize,
    stopped: AtomicBool,
    connections: AtomicUsize,
    shutdown: tokio::sync::Notify,
}
impl Shared {
    fn notify_change(&self) {
        self.revision.fetch_add(1, Ordering::Release);
        self.changed.notify_all();
        let _ = self.native_changes.send(());
    }
}
#[derive(Clone)]
pub struct Broker {
    shared: Arc<Shared>,
    pub endpoint: String,
    _project_lease: Option<Arc<()>>,
}
/// Live native MCP bindings in a single project.
#[derive(Clone)]
pub struct Peer {
    pub terminal: String,
    pub run: String,
    pub name: String,
    pub program: String,
}
pub struct RunningBroker {
    pub broker: Broker,
    thread: Option<thread::JoinHandle<()>>,
    directory: std::path::PathBuf,
}
/// Trusted native panel query; cursors are scoped to the selected project.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PanelQuery {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub worktree: bool,
    pub project: String,
    pub scope: Option<String>,
    pub terminal: Option<String>,
    pub agent_after: Option<String>,
    pub task_after: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention_after: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_after: Option<u64>,
    pub selected_task: Option<String>,
    pub event_after: Option<u64>,
    pub wait: bool,
    pub spaces: bool,
    pub space_after: Option<String>,
    pub reservation_after: Option<u64>,
    pub task_state: Option<String>,
    pub task_assignee: Option<String>,
    pub include_archived: bool,
    pub message_query: Option<String>,
    pub selected_thread: Option<String>,
    pub message_after: Option<u64>,
    pub history: bool,
    pub history_after: Option<u64>,
    /// Task-scoped unresolved follow-up page; independent of the attention cursor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followup_task: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followup_after: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followup_limit: Option<u32>,
}
impl RunningBroker {
    pub fn start(database: &Path) -> Result<Self> {
        let memory = database.parent().filter(|_| database != Path::new(":memory:"))
            .map(crate::memory_library::library_path);
        Self::start_with_memory(database, memory)
    }

    pub(crate) fn start_with_memory(database: &Path, memory: Option<std::path::PathBuf>) -> Result<Self> {
        let store = Store::open(
            database
                .to_str()
                .ok_or_else(|| anyhow!("Database path must be UTF-8"))?,
        )?.with_memory_library(memory);
        store.clear_worktree_runs()?;
        #[cfg(unix)]
        let runtime_root = std::path::PathBuf::from("/tmp");
        #[cfg(windows)]
        let runtime_root = std::env::temp_dir();
        // macOS TMPDIR can exceed the Unix socket path limit before adding a filename.
        let directory = runtime_root.join(format!("warpai-agent-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
        }
        #[cfg(unix)]
        let endpoint = directory.join("bus.sock").to_string_lossy().into_owned();
        #[cfg(windows)]
        let endpoint = format!(r"\\.\pipe\warpai-agent-{}", Uuid::new_v4());
        // The listener already owns a dedicated thread. Requests run on the blocking pool.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _entered = runtime.enter();
            #[cfg(unix)]
            let listener = UnixListener::bind(&endpoint)?;
            #[cfg(windows)]
            let listener = windows_pipe::create(&endpoint, true)?;
            listener
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&endpoint, std::fs::Permissions::from_mode(0o600))?;
        }
        let shared = Arc::new(Shared {
            forwarded: Mutex::new(HashMap::new()),
            state: Mutex::new(State {
                store,
                terminals: HashMap::new(),
                programs: None,
            }),
            changed: Condvar::new(),
            native_changes: tokio::sync::watch::channel(()).0,
            revision: AtomicUsize::new(1),
            stopped: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
            shutdown: tokio::sync::Notify::new(),
        });
        let broker = Broker {
            shared: shared.clone(),
            endpoint,
            _project_lease: None,
        };
        let server = broker.clone();
        #[cfg(windows)]
        let endpoint = broker.endpoint.clone();
        let thread = thread::spawn(move || {
            runtime.block_on(async move {
                #[cfg(windows)]
                let mut listener = listener;
                loop {
                    let stream = tokio::select! {
                        _ = shared.shutdown.notified() => break,
                        connection = async {
                            #[cfg(unix)]
                            { listener.accept().await.map(|(stream, _)| stream) }
                            #[cfg(windows)]
                            {
                                listener.connect().await?;
                                // Keep a listening instance alive before handing off the connected pipe.
                                let next = windows_pipe::create(&endpoint, false).map_err(std::io::Error::other)?;
                                Ok::<_, std::io::Error>(std::mem::replace(&mut listener, next))
                            }
                        } => match connection { Ok(stream) => stream, Err(_) => break },
                    };
                    if shared.connections.fetch_add(1, Ordering::AcqRel) >= 32 {
                        shared.connections.fetch_sub(1, Ordering::AcqRel);
                        continue;
                    }
                    let broker = server.clone();
                    tokio::spawn(async move {
                        struct Connection(Arc<Shared>);
                        impl Drop for Connection {
                            fn drop(&mut self) {
                                self.0.connections.fetch_sub(1, Ordering::AcqRel);
                            }
                        }
                        let _connection = Connection(broker.shared.clone());
                        let _ = handle(stream, broker).await;
                    });
                }
            });
            runtime.shutdown_timeout(Duration::from_secs(1));
        });
        Ok(Self {
            broker,
            thread: Some(thread),
            directory,
        })
    }
}
impl Drop for RunningBroker {
    fn drop(&mut self) {
        self.broker.shared.stopped.store(true, Ordering::Release);
        self.broker.shared.notify_change();
        self.broker.shared.shutdown.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}
impl Broker {
    pub(crate) fn with_project_lease(&self, lease: &Arc<()>) -> Self {
        Self { _project_lease: Some(lease.clone()), ..self.clone() }
    }

    pub(crate) fn has_connections(&self) -> bool {
        self.shared.connections.load(Ordering::Acquire) != 0
    }
    /// App settings are authoritative; tests may retain an unrestricted broker.
    pub fn set_programs(&self, programs: Option<HashSet<String>>) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.programs = programs;
            let allowed = state.programs.clone();
            let State { store, terminals, .. } = &mut *state;
            for binding in terminals.values_mut() {
                if binding.live.as_ref().is_some_and(|live| {
                    allowed
                        .as_ref()
                        .is_some_and(|programs| !programs.contains(&live.program))
                }) {
                    if let Some(live) = &binding.live {
                        if let Some(actor) = &live.agent {
                            store.observe_tasks(actor, &live.run, json!({"activity":live.activity,"blocked":live.blocked,"connected":false,"source":"native_disconnect"}))
                                .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
                            let _ = store.worktree_offline(&actor.id, &live.run);
                        }
                        if live.origin_agent.is_some() { binding.workspace = None; }
                    }
                    binding.live = None;
                }
            }
        }
        self.shared.notify_change();
    }
    pub fn peers(&self, terminal: &str) -> Vec<Peer> {
        if let Some(broker) = self.forwarded(terminal) { return broker.peers(terminal); }
        let Ok(state) = self.shared.state.lock() else {
            return vec![];
        };
        let Some(source) = state.terminals.get(terminal).and_then(|t| t.live.as_ref()) else {
            return vec![];
        };
        if source.agent.as_ref().is_none_or(|actor| state.store.authorize(actor).is_err()) {
            return vec![];
        }
        let mut peers: Vec<_> = state
            .terminals
            .iter()
            .filter_map(|(id, binding)| {
                let live = binding.live.as_ref()?;
                let agent = live.agent.as_ref()?;
                (id != terminal && !binding.revoked && !live.expired
                    && live.started.elapsed() < MUTATION_EPOCH && live.project == source.project
                    && state.store.authorize(agent).is_ok()
                    && source.agent.as_ref().is_some_and(|actor|
                        state.store.can_communicate(actor, agent).unwrap_or(false))).then(|| Peer {
                    terminal: id.clone(),
                    run: live.run.clone(),
                    name: agent.name.clone(),
                    program: live.program.clone(),
                })
            })
            .collect();
        peers.sort_by(|a, b| a.name.cmp(&b.name));
        peers
    }

    pub fn run(&self, terminal: &str) -> Option<String> {
        if let Some(broker) = self.forwarded(terminal) { return broker.run(terminal); }
        self.shared
            .state
            .lock()
            .ok()?
            .terminals
            .get(terminal)?
            .live
            .as_ref()
            .filter(|live| live.agent.is_some())
            .map(|live| live.run.clone())
    }

    pub fn prepare(&self, terminal: &str) -> Result<String> {
        self.prepare_binding(terminal, None)
    }

    /// Only the trusted app selects a mapped workspace for a fresh shared pane.
    pub fn prepare_in_workspace(&self, terminal: &str, workspace_id: &str) -> Result<String> {
        let workspace = self.store()?.store.workspace_binding(workspace_id)?;
        self.prepare_binding(terminal, Some(workspace))
    }

    /// Admit exactly the scope reviewed by the user; remapping cannot change that intent.
    pub fn prepare_bound_workspace(&self, terminal: &str, binding: &crate::WorkspaceBinding) -> Result<String> {
        self.prepare_binding(terminal, Some(binding.clone()))
    }

    pub fn validate_workspace(&self, binding: &crate::WorkspaceBinding) -> Result<()> {
        self.store()?.store.authorize_workspace(binding)
    }

    pub(crate) fn worktree_binding(&self, root: &str) -> Result<Option<crate::WorkspaceBinding>> {
        self.store()?.store.worktree_binding(root)
    }

    fn prepare_binding(&self, terminal: &str, workspace: Option<crate::storage::WorkspaceBinding>) -> Result<String> {
        let capability = format!("{}{}", Uuid::new_v4(), Uuid::new_v4());
        let mut state = self
            .shared
            .state
            .lock()
            .map_err(|_| anyhow!("Broker unavailable"))?;
        ensure!(
            state.terminals.len() < 1000,
            capacity_exceeded("Terminal capacity reached")
        );
        ensure!(!state.terminals.contains_key(terminal), invalid_state("Terminal is already prepared; open a fresh pane"));
        if let Some(workspace) = &workspace { state.store.authorize_workspace(workspace)?; }
        state.terminals.insert(
            terminal.into(),
            Terminal {
                automatic_workspace: false,
                capability: capability.clone(),
                workspace,
                physical_root: None,
                revoked: false,
                live: None,
            },
        );
        Ok(capability)
    }
    pub fn activate(
        &self,
        terminal: &str,
        program: &str,
        project: &str,
        initial_prompt: bool,
    ) -> Result<()> {
        if let Some(broker) = self.forwarded(terminal) { return broker.activate(terminal, program, project, initial_prompt); }
        let mut state = self
            .shared
            .state
            .lock()
            .map_err(|_| anyhow!("Broker unavailable"))?;
        ensure!(
            state
                .programs
                .as_ref()
                .is_none_or(|programs| programs.contains(program)),
            scope_denied("Agent communication is disabled for this program")
        );
        let binding = state.terminals.get(terminal).ok_or_else(|| unauthorized("Terminal is not bound"))?;
        ensure!(!binding.revoked, scope_denied("Terminal participation was revoked"));
        let binding = state.terminals.get(terminal).unwrap();
        let project = if let Some(workspace) = &binding.workspace {
            state.store.authorize_workspace(workspace)?;
            ensure!(crate::project_root(Path::new(project))? == workspace.root,
                scope_denied("Native directory does not match the selected workspace"));
            workspace.domain()
        } else { project.to_owned() };
        let physical = state.terminals.get(terminal).unwrap().workspace.as_ref()
            .map(|workspace| workspace.root.clone()).unwrap_or_else(|| project.clone());
        let physical_root = Path::new(&physical).join(".git").exists().then(|| {
                let root = std::path::PathBuf::from(&physical);
                let handle = crate::companion::open_root(&root)?;
                Ok::<_, anyhow::Error>((root, handle))
            }).transpose()?;
        if let Some(live) = state.terminals.get(terminal).and_then(|binding| binding.live.as_ref()) {
            if let Some(actor) = &live.agent { state.store.worktree_offline(&actor.id, &live.run)?; }
        }
        let binding = state.terminals.get_mut(terminal).unwrap();
        if physical_root.is_some() { binding.physical_root = physical_root; }
        binding.live = Some(Live {
            idle_peers: None,
            kept: false,
            origin_agent: None,
            program: program.into(),
            project,
            run: Uuid::new_v4().to_string(),
            agent: None,
            waiting: false,
            ready: None,
            last_output: Instant::now(),
            last_input: Instant::now(),
            observed: Instant::now(),
            draft: Draft::default(),
            rich_draft: false,
            rich_draft_is_native: true,
            blocked: false,
            activity: Activity::Starting,
            native_activity: None,
            paused: false,
            readiness_source: "startup",
            generation: 0,
            wake: None,
            observer: Default::default(),
            delivered: HashSet::new(),
            delivery: None,
            initial_prompt,
            started: Instant::now(),
            expired: false,
        });
        self.shared.notify_change();
        Ok(())
    }
    pub(crate) fn agent_retention(&self, terminal: &str, run: &str, name: &str, keep: Option<bool>) -> Result<bool> {
        if let Some(broker) = self.forwarded(terminal) {
            return broker.agent_retention(terminal, run, name, keep);
        }
        let mut state = self.store()?;
        let Some(live) = state.terminals.get_mut(terminal).filter(|t| !t.revoked)
            .and_then(|t| t.live.as_mut())
            .filter(|live| !live.expired && live.started.elapsed() < MUTATION_EPOCH
                && live.run == run && live.agent.as_ref().is_some_and(|agent| agent.name == name))
        else { return Ok(false) };
        if let Some(keep) = keep {
            live.kept = keep;
            drop(state);
            self.shared.notify_change();
        }
        Ok(true)
    }

    /// Only the owning companion admits a native remote process to private MCP.
    pub(crate) fn prepare_remote_run(
        &self, terminal: &str, program: &str, root: &Path, run: &str,
    ) -> Result<String> {
        let project = root.to_str().ok_or_else(|| invalid_input("Project path must be UTF-8"))?;
        let handle = crate::companion::open_root(root)?;
        let workspace = self.worktree_binding(&crate::project_root(root)?)?;
        let capability = self.prepare_binding(terminal, workspace)?;
        if let Err(error) = self.activate_project(terminal, program, project, false) {
            self.revoke_remote_run(terminal, None);
            return Err(error);
        }
        let mut state = self.store()?;
        let binding = state.terminals.get_mut(terminal).unwrap();
        binding.physical_root = Some((root.to_owned(), handle));
        binding.live.as_mut().unwrap().run = run.into();
        drop(state);
        // Prepared native runs must not wait for a model turn to become discoverable.
        if let Err(error) = self.execute(&Request {
            protocol_major: PROTOCOL_MAJOR, terminal: terminal.into(), capability: capability.clone(),
            run: Some(run.into()), defer_initial_ready: true, native_activity: None, directory: None,
            operation: Operation::AgentRegister { name: String::new() },
        }) {
            self.revoke_remote_run(terminal, Some(run));
            return Err(error);
        }
        Ok(capability)
    }
    pub(crate) fn revoke_remote_run(&self, terminal: &str, run: Option<&str>) {
        if let Some(broker) = self.forwarded(terminal) {
            let owns = broker.store().ok().is_some_and(|state| state.terminals.get(terminal)
                .is_none_or(|binding| binding.live.as_ref().is_none_or(|live| run.is_none() || Some(live.run.as_str()) == run)));
            broker.revoke_remote_run(terminal, run);
            if owns { if let Ok(mut routes) = self.shared.forwarded.lock() { routes.remove(terminal); } }
            return;
        }
        if let Ok(mut state) = self.shared.state.lock() {
            if let Some(live) = state.terminals.get(terminal).and_then(|binding| binding.live.as_ref())
                .filter(|live| run.is_none() || run == Some(live.run.as_str())) {
                if let Some(actor) = &live.agent {
                    state.store.observe_tasks(actor, &live.run, json!({"activity":live.activity,"blocked":live.blocked,"connected":false,"source":"native_disconnect"}))
                        .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
                    let _ = state.store.worktree_offline(&actor.id, &live.run);
                }
            }
            if state.terminals.get(terminal).is_some_and(|binding|
                run.is_none() || binding.live.as_ref().is_some_and(|live|
                    Some(live.run.as_str()) == run)) {
                state.terminals.remove(terminal);
            }
        }
        self.shared.notify_change();
    }
    pub fn end(&self, terminal: &str) {
        if let Some(broker) = self.forwarded(terminal) { broker.end(terminal); return; }
        if let Ok(mut state) = self.shared.state.lock() {
            if let Some(live) = state.terminals.get(terminal).and_then(|binding| binding.live.as_ref()) {
                if let Some(actor) = &live.agent {
                    state.store.observe_tasks(actor, &live.run, json!({"activity":live.activity,"blocked":live.blocked,"connected":false,"source":"native_disconnect"}))
                        .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
                    let _ = state.store.worktree_offline(&actor.id, &live.run);
                }
            }
            if let Some(binding) = state.terminals.get_mut(terminal) {
                if binding.automatic_workspace || binding.live.as_ref().is_some_and(|live| live.origin_agent.is_some()) {
                    binding.workspace = None;
                    binding.physical_root = None;
                    binding.automatic_workspace = false;
                }
                binding.live = None;
            }
        }
        self.shared.notify_change();
    }
    /// Fences every pending request of this terminal's current run without ending the session.
    #[doc(hidden)]
    pub fn expire_epoch(&self, terminal: &str) {
        if let Some(broker) = self.forwarded(terminal) { broker.expire_epoch(terminal); return; }
        if let Ok(mut state) = self.shared.state.lock() {
            if let Some(live) = state
                .terminals
                .get_mut(terminal)
                .and_then(|binding| binding.live.as_mut())
            {
                live.expired = true;
            }
        }
        self.shared.notify_change();
    }
    pub fn screen_context(&self, terminal: &str) -> Option<ScreenContext> {
        if let Some(broker) = self.forwarded(terminal) { return broker.screen_context(terminal); }
        let state = self.shared.state.lock().ok()?;
        let binding = state.terminals.get(terminal)?;
        if binding.revoked { return None; }
        let live = binding.live.as_ref()?;
        if live.expired { return None; }
        Some(ScreenContext { program: live.program.clone(), run: live.run.clone(),
            generation: live.generation, output: live.last_output, input: live.last_input, observed: live.observed })
    }
    /// Apply only evidence sampled from this run and before any intervening input/redraw.
    pub fn observe_screen(&self, terminal: &str, context: &ScreenContext, activity: Activity) -> bool {
        if let Some(broker) = self.forwarded(terminal) { return broker.observe_screen(terminal, context, activity); }
        let Ok(mut state) = self.shared.state.lock() else { return false; };
        let Some(binding) = state.terminals.get_mut(terminal) else { return false; };
        if binding.revoked { return false; }
        let Some(live) = binding.live.as_mut() else { return false; };
        if live.expired || live.run != context.run || live.generation != context.generation
            || live.last_output != context.output || live.last_input != context.input || live.observed != context.observed { return false; }
        // Herdr treats these integrations' native lifecycle as authoritative over screen guesses.
        if live.readiness_source == "native" && matches!(live.program.as_str(), "pi" | "omp" | "opencode") {
            return live.activity == activity;
        }
        // Stable samples must preserve the idle lease and any in-flight wake.
        if live.activity == activity && live.native_activity == Some(activity)
            && !(activity.is_idle() && live.paused) { return true; }
        if activity.is_idle() && context.quiet() < Duration::from_millis(700) { return false; }
        live.generation += 1;
        live.activity = activity;
        live.native_activity = Some(activity);
        // A confirmed idle prompt ends the transient cancellation hold.
        if activity.is_idle() { live.paused = false; }
        live.readiness_source = "native_screen";
        live.observed = Instant::now();
        live.ready = activity.is_idle().then(Instant::now);
        live.initial_prompt = false;
        if let Some(wake) = live.wake.take() { live.delivered.remove(&wake.message_id); }
        let observation = live.agent.clone().map(|actor| (actor, live.run.clone(), live.blocked));
        if let Some((actor, run, blocked)) = observation {
            state.store.observe_tasks(&actor, &run, json!({"activity":activity,"blocked":blocked,"connected":true,"source":"native_screen"}))
                .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
        }
        self.shared.notify_change();
        true
    }
    pub fn terminal_activity(&self, terminal: &str) -> Option<Activity> {
        if let Some(broker) = self.forwarded(terminal) { return broker.terminal_activity(terminal); }
        self.shared.state.lock().ok()?.terminals.get(terminal)?.live.as_ref().map(|live| live.activity)
    }
    /// Called by native lifecycle completion/busy events; model readiness covers clients without hooks.
    pub fn readiness(&self, terminal: &str, ready: bool) {
        self.activity(terminal, if ready { Activity::Idle } else { Activity::Working });
    }
    pub fn activity(&self, terminal: &str, activity: Activity) {
        if let Some(broker) = self.forwarded(terminal) { broker.activity(terminal, activity); return; }
        if let Ok(mut state) = self.shared.state.lock() {
            let mut observation = None;
            if let Some(live) = state
                .terminals
                .get_mut(terminal)
                .and_then(|binding| binding.live.as_mut())
            {
                if live.activity != activity {
                    observation = live.agent.clone().map(|actor| (actor, live.run.clone(), live.blocked));
                }
                live.generation += 1;
                live.activity = activity;
                live.readiness_source = "native"; live.observed = Instant::now();
                live.ready = activity.is_idle().then(Instant::now);
                if activity.is_idle() { live.paused = false; }
                if !activity.is_idle() {
                    live.initial_prompt = false;
                    if let Some(wake) = live.wake.take() {
                        live.delivered.remove(&wake.message_id);
                    }
                }
            }
            if let Some((actor, run, blocked)) = observation {
                state.store.observe_tasks(&actor, &run, json!({"activity":activity,"blocked":blocked,"connected":true,"source":"native"}))
                    .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
            }
        }
        self.shared.notify_change();
    }
    /// User input always wins over automatic submission, including an Enter timer already scheduled.
    pub fn user_input(&self, terminal: &str, submitted_or_cancelled: bool) {
        if let Some(broker) = self.forwarded(terminal) { broker.user_input(terminal, submitted_or_cancelled); return; }
        if let Ok(mut state) = self.shared.state.lock() {
            let mut observation = None;
            if let Some(live) = state
                .terminals
                .get_mut(terminal)
                .and_then(|binding| binding.live.as_mut())
            {
                if submitted_or_cancelled {
                    if live.activity != Activity::Working {
                        observation = live.agent.clone().map(|actor| (actor, live.run.clone(), Activity::Working, live.blocked));
                    }
                    live.draft.clear();
                    live.activity = Activity::Working;
                    live.paused = false;
                    live.readiness_source = "user_submit"; live.observed = Instant::now();
                    live.ready = None;
                } else {
                    live.draft.invalidate();
                }
                if submitted_or_cancelled { live.initial_prompt = false; }
                live.generation += 1;
                if let Some(wake) = live.wake.take() {
                    live.delivered.remove(&wake.message_id);
                }
            }
            if let Some((actor, run, activity, blocked)) = observation {
                state.store.observe_tasks(&actor, &run, json!({"activity":activity,"blocked":blocked,"connected":true,"source":"user_input"}))
                    .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
            }
        }
        self.shared.notify_change();
    }
    /// Track actual native edits while retaining the lifecycle's idle evidence.
    pub fn input_bytes(&self, terminal: &str, bytes: &[u8]) {
        if let Some(broker) = self.forwarded(terminal) { broker.input_bytes(terminal, bytes); return; }
        if bytes.is_empty() { return; }
        let mut lifecycle_changed = false;
        if let Ok(mut state) = self.shared.state.lock() {
            let mut observation = None;
            if let Some(live) = state.terminals.get_mut(terminal).and_then(|binding| binding.live.as_mut()) {
                if let Some(activity) = live.draft.input(bytes) {
                    if live.activity != activity {
                        lifecycle_changed = true;
                        observation = live.agent.clone().map(|actor| (actor, live.run.clone(), activity, live.blocked));
                    }
                    live.activity = activity;
                    live.paused = activity == Activity::Cancelled;
                    live.readiness_source = "user_input"; live.observed = Instant::now();
                    live.ready = None;
                }
                if live.activity != Activity::Starting { live.initial_prompt = false; }
                live.generation += 1;
                live.last_input = Instant::now(); live.observed = live.last_input;
                if let Some(wake) = live.wake.take() { live.delivered.remove(&wake.message_id); }
            }
            if let Some((actor, run, activity, blocked)) = observation {
                state.store.observe_tasks(&actor, &run, json!({"activity":activity,"blocked":blocked,"connected":true,"source":"user_input"}))
                    .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
            }
        }
        if lifecycle_changed { self.shared.notify_change(); }
    }
    /// Remote native editors report only whether they contain text, never its content.
    pub fn input_guard(&self, terminal: &str, rich_draft: bool, blocked: bool) {
        self.set_input_guard(terminal, rich_draft, blocked, true);
    }
    /// App composer text and attachments are separate from the native prompt being submitted.
    pub fn composer_guard(&self, terminal: &str, rich_draft: bool, blocked: bool) {
        self.set_input_guard(terminal, rich_draft, blocked, false);
    }
    fn set_input_guard(&self, terminal: &str, rich_draft: bool, blocked: bool, native: bool) {
        if let Some(broker) = self.forwarded(terminal) { broker.set_input_guard(terminal, rich_draft, blocked, native); return; }
        let mut changed = false;
        if let Ok(mut state) = self.shared.state.lock() {
            let mut observation = None;
            if let Some(live) = state.terminals.get_mut(terminal).and_then(|binding| binding.live.as_mut()) {
                if live.rich_draft != rich_draft || live.blocked != blocked || live.rich_draft_is_native != native {
                    changed = true;
                    if live.blocked != blocked {
                        observation = live.agent.clone().map(|actor| (actor, live.run.clone(), live.activity));
                    }
                    if live.blocked != blocked || (live.rich_draft && live.rich_draft_is_native) != (rich_draft && native) {
                        live.generation += 1;
                        if let Some(wake) = live.wake.take() { live.delivered.remove(&wake.message_id); }
                    }
                    live.rich_draft = rich_draft;
                    live.rich_draft_is_native = native;
                    live.blocked = blocked;
                    live.last_input = Instant::now(); live.observed = live.last_input;
                }
            }
            if let Some((actor, run, activity)) = observation {
                state.store.observe_tasks(&actor, &run, json!({"activity":activity,"blocked":blocked,"connected":true,"source":"native_guard"}))
                    .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
            }
        }
        if changed { self.shared.notify_change(); }
    }
    /// Remote editors send edit epochs and guards, never their draft text.
    pub fn native_input(&self, terminal: &str, submitted: bool, cancelled: bool) {
        if let Some(broker) = self.forwarded(terminal) { broker.native_input(terminal, submitted, cancelled); return; }
        let mut lifecycle_changed = false;
        if let Ok(mut state) = self.shared.state.lock() {
            let mut observation = None;
            if let Some(live) = state.terminals.get_mut(terminal).and_then(|binding| binding.live.as_mut()) {
                let next_activity = if cancelled { Activity::Cancelled } else if submitted { Activity::Working } else { live.activity };
                if live.activity != next_activity {
                    lifecycle_changed = true;
                    observation = live.agent.clone().map(|actor| (actor, live.run.clone(), next_activity, live.blocked));
                }
                live.generation += 1;
                live.initial_prompt = false;
                live.last_input = Instant::now();
                if cancelled { live.paused = true; live.activity = Activity::Cancelled; live.ready = None; }
                else if submitted { live.paused = false; live.activity = Activity::Working; live.ready = None; }
                if let Some(wake) = live.wake.take() { live.delivered.remove(&wake.message_id); }
            }
            if let Some((actor, run, activity, blocked)) = observation {
                state.store.observe_tasks(&actor, &run, json!({"activity":activity,"blocked":blocked,"connected":true,"source":"user_input"}))
                    .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
            }
        }
        if lifecycle_changed { self.shared.notify_change(); }
    }
    pub fn output(&self, terminal: &str) {
        if let Some(broker) = self.forwarded(terminal) { broker.output(terminal); return; }
        if let Ok(mut state) = self.shared.state.lock() {
            if let Some(live) = state
                .terminals
                .get_mut(terminal)
                .and_then(|binding| binding.live.as_mut())
            {
                live.last_output = Instant::now(); live.observed = live.last_output;
            }
        }
    }

    pub(crate) fn native_changes(&self, terminal: &str) -> tokio::sync::watch::Receiver<()> {
        if let Some(broker) = self.forwarded(terminal) {
            return broker.native_changes(terminal);
        }
        self.shared.native_changes.subscribe()
    }

    pub(crate) fn native_wake_delay(&self, terminal: &str) -> Option<Duration> {
        if let Some(broker) = self.forwarded(terminal) {
            return broker.native_wake_delay(terminal);
        }
        let state = self.shared.state.lock().ok()?;
        let deadline = state.terminals.get(terminal)?.live.as_ref()?.wake_ready_at()?;
        deadline.checked_duration_since(Instant::now()).filter(|delay| !delay.is_zero())
    }

    pub(crate) fn native_wake(&self, terminal: &str) -> Option<Wake> {
        if let Some(broker) = self.forwarded(terminal) {
            return broker.native_wake(terminal);
        }
        let state = self.shared.state.lock().ok()?;
        let (_, pool, wake) = state.wake_candidate(terminal, state.terminals.get(terminal)?.live.as_ref()?)?;
        if pool.is_none() {
            return Some(wake);
        }
        drop(state);
        self.wakeups().into_iter().find(|wake| wake.terminal == terminal)
    }
    /// Empty-queue projections can be reused until a mutation; forwarded Stores keep polling.
    pub fn work_revision(&self) -> Option<usize> {
        if !self.shared.forwarded.lock().ok()?.is_empty() { return None; }
        Some(self.shared.revision.load(Ordering::Acquire))
    }
    pub fn wakeups(&self) -> Vec<Wake> {
        let Ok(state) = self.shared.state.lock() else {
            return Vec::new();
        };
        // Pool notices are broadcast for visibility, but only one eligible terminal is woken.
        // A submitted notice stays outstanding until claim; do not paste it into a second model.
        let dispatched_pools = dispatched_pools(&state);
        let mut candidates: Vec<_> = state
            .terminals
            .iter()
            .filter_map(|(terminal, binding)| {
                let live = binding.live.as_ref()?;
                let (sequence, pool, wake) = state.wake_candidate(terminal, live)?;
                if pool.as_ref().is_some_and(|task| dispatched_pools.contains(task)) {
                    return None;
                }
                Some((live.project.clone(), sequence, pool, wake))
            })
            .collect();
        candidates.sort_by(|left, right| (&left.0, left.1, &left.3.terminal)
            .cmp(&(&right.0, right.1, &right.3.terminal)));
        let mut pools = HashSet::new();
        let mut wakes: Vec<_> = candidates.into_iter().filter_map(|(_, _, pool, wake)| {
            if pool.is_some_and(|task| !pools.insert(task)) { None } else { Some(wake) }
        }).collect();
        drop(state);
        wakes.extend(self.forwarded_wakes(false));
        wakes
    }
    /// Surface queued work even when the receiver is busy or has not announced readiness.
    pub fn pending_work(&self) -> Vec<Wake> {
        let Ok(state) = self.shared.state.lock() else {
            return vec![];
        };
        let mut wakes: Vec<_> = state
            .terminals
            .iter()
            .filter_map(|(terminal, binding)| {
                let live = binding.live.as_ref()?;
                let message = state
                    .store
                    .first_deliverable(live.agent.as_ref()?, false)
                    .ok()??;
                Some(Wake {
                    terminal: terminal.clone(),
                    run: live.run.clone(),
                    message_id: message.id,
                    generation: live.generation,
                    task_id: message.task_id,
                    revision: message.revision,
                })
            })
            .collect();
        drop(state);
        wakes.extend(self.forwarded_wakes(true));
        wakes
    }
    pub fn claim_wake(&self, wake: &Wake) -> bool {
        if let Some(broker) = self.forwarded(&wake.terminal) { return broker.claim_wake(wake); }
        let Ok(mut state) = self.shared.state.lock() else {
            return false;
        };
        let Some(live) = state
            .terminals
            .get(&wake.terminal)
            .and_then(|binding| binding.live.as_ref())
        else {
            return false;
        };
        if live.run != wake.run
            || live.paused
            || live.expired || live.started.elapsed() >= MUTATION_EPOCH
            || live.generation != wake.generation
            || live.blocked
            || live.ready.is_none()
            || live.native_activity.is_some_and(|activity| !activity.is_idle())
            || live.waiting
            || live.wake.is_some()
            || live.delivered.contains(&wake.message_id)
        {
            return false;
        }
        let Some(actor) = live.agent.as_ref() else {
            return false;
        };
        let Ok(Some(message)) = state.store.next_wake_notice(actor, &live.run, &live.delivered) else {
            return false;
        };
        if (live.observing() && message.task_id.is_none() && matches!(message.kind.as_str(), "message" | "request"))
            || message.id != wake.message_id
            || message.task_id != wake.task_id || message.revision.map(|revision| revision as u32) != wake.revision
            || (message.kind == "available" && message.task_id.as_ref()
                .is_some_and(|task| dispatched_pools(&state).contains(task)))
        {
            return false;
        }
        if state.store.observe_native_delivery(actor, &wake.run, &wake.message_id,
            wake.task_id.as_deref(), wake.revision, "claimed").is_err() {
            return false;
        }
        let live = state
            .terminals
            .get_mut(&wake.terminal)
            .unwrap()
            .live
            .as_mut()
            .unwrap();
        live.delivered.insert(wake.message_id.clone());
        live.delivery = Some((wake.clone(), "claimed", true));
        live.wake = Some(wake.clone());
        self.shared.notify_change();
        true
    }
    pub fn wake_valid(&self, wake: &Wake) -> bool {
        if let Some(broker) = self.forwarded(&wake.terminal) { return broker.wake_valid(wake); }
        self.shared.state.lock().ok().is_some_and(|state| {
            state
                .terminals
                .get(&wake.terminal)
                .and_then(|binding| binding.live.as_ref())
                .is_some_and(|live| {
                    live.agent.as_ref().is_some_and(|actor| state.store.authorize(actor).is_ok() && state.store.authorize_orchestration(actor, &live.run, &Operation::AgentReady).is_ok()) && live.run == wake.run && !live.paused && !live.expired && live.started.elapsed() < MUTATION_EPOCH && !live.blocked && live.ready.is_some() && !live.waiting && live.native_activity.is_none_or(Activity::is_idle) && live.wake.as_ref() == Some(wake)
                })
        })
    }
    /// Discard native draft tracking only for a currently claimed idle delivery.
    /// Returns whether the owner-authorized native editor clear is required.
    pub fn discard_native_draft(&self, wake: &Wake) -> bool {
        if let Some(broker) = self.forwarded(&wake.terminal) { return broker.discard_native_draft(wake); }
        if !self.wake_valid(wake) { return false; }
        let Ok(mut state) = self.shared.state.lock() else { return false; };
        let Some(live) = state.terminals.get_mut(&wake.terminal).and_then(|binding| binding.live.as_mut())
            .filter(|live| live.run == wake.run && live.wake.as_ref() == Some(wake)
                && !live.blocked && !live.paused
                && live.native_activity.is_none_or(Activity::is_idle)) else { return false; };
        let discard = !live.draft.is_empty() || (live.rich_draft && live.rich_draft_is_native);
        live.draft.clear();
        if live.rich_draft_is_native { live.rich_draft = false; }
        discard
    }

    pub fn finish_wake(&self, wake: &Wake, submitted: bool) {
        if let Some(broker) = self.forwarded(&wake.terminal) { broker.finish_wake(wake, submitted); return; }
        if let Ok(mut state) = self.shared.state.lock() {
            let actor = state.terminals.get(&wake.terminal).and_then(|binding| binding.live.as_ref())
                .filter(|live| live.wake.as_ref() == Some(wake)).and_then(|live| live.agent.clone());
            let phase = if submitted { "submitted" } else { "cancelled" };
            let retained = actor.as_ref().is_some_and(|actor| state.store.observe_native_delivery(actor,
                &wake.run, &wake.message_id, wake.task_id.as_deref(), wake.revision, phase).is_ok());
            if let Some(live) = state
                .terminals
                .get_mut(&wake.terminal)
                .and_then(|binding| binding.live.as_mut())
            {
                if live.wake.as_ref() == Some(wake) {
                    live.delivery = Some((wake.clone(), phase, retained));
                    live.wake = None;
                    if !submitted {
                        live.delivered.remove(&wake.message_id);
                        live.ready = Some(Instant::now());
                        live.activity = Activity::Idle;
                        live.readiness_source = "retry"; live.observed = Instant::now();
                        live.generation += 1;
                    }
                    else { live.ready = None; live.activity = Activity::Working; live.readiness_source = "peer_submit"; live.observed = Instant::now(); }
                }
            }
            self.shared.notify_change();
        }
    }
    fn execute(&self, request: &Request) -> Result<Value> {
        if let Some(broker) = self.forwarded(&request.terminal) { return broker.execute(request); }
        ensure!(
            !self.shared.stopped.load(Ordering::Acquire),
            coordinator_unavailable("Broker stopped")
        );
        let startup = request.run.is_none() && request.native_activity.is_none()
            && matches!(request.operation, Operation::MemoryBrief {});
        let allow_unregistered = startup || matches!(request.operation, Operation::AgentRegister { .. });
        {
            let state = self.store()?;
            authenticate(&state, request, allow_unregistered)?;
        }
        let directory_root = request.directory.as_ref().map(|directory| {
            ensure!(Path::new(directory).is_absolute(), invalid_input("Native workspace must be absolute"));
            Ok::<_, anyhow::Error>((Path::new(directory).canonicalize()?, crate::project_root(Path::new(directory))?))
        }).transpose()?;
        let mut state = self
            .shared
            .state
            .lock()
            .map_err(|_| coordinator_unavailable("Broker unavailable"))?;
        let live = authenticate(&state, request, allow_unregistered)?;
        let mut selected_project = None;
        if let Some((directory, canonical_project)) = &directory_root {
            let binding = state.terminals.get(&request.terminal).unwrap();
            let project = if let Some((root, _)) = &binding.physical_root {
                ensure!(directory.starts_with(root),
                    scope_denied("Native directory does not match the selected project"));
                if binding.workspace.is_some() { canonical_project.clone() }
                else { root.to_str().ok_or_else(|| invalid_input("Project path must be UTF-8"))?.to_owned() }
            } else { canonical_project.clone() };
            if let Some(workspace) = &binding.workspace {
                ensure!(project == workspace.root, scope_denied("Native directory does not match the selected workspace"));
            } else {
                selected_project = Some(project);
            }
        }
        if startup {
            ensure!(selected_project.as_ref().is_none_or(|project| project == &live.project),
                scope_denied("Startup memory requires the active native project"));
            if let Some(actor) = &live.agent {
                state.store.authorize_orchestration(actor, &live.run, &request.operation)?;
            }
            let mut brief = state.store.memory_brief(&live.project)?;
            brief["run"] = json!(live.run);
            return Ok(brief);
        }
        if let Some(project) = selected_project {
            let live = state.terminals.get_mut(&request.terminal).unwrap().live.as_mut().unwrap();
            if live.agent.is_some() {
                ensure!(live.project == project,
                    invalid_state("Native workspace changed; start a fresh managed CLI session"));
            } else {
                live.project = project;
            }
        }
        {
            let live = state
                .terminals
                .get_mut(&request.terminal)
                .unwrap()
                .live
                .as_mut()
                .unwrap();
            if request.defer_initial_ready && live.agent.is_none() {
                live.initial_prompt = false;
                live.ready = None;
            }
        }
        let live = state
            .terminals
            .get(&request.terminal)
            .unwrap()
            .live
            .as_ref()
            .unwrap();
        let run = live.run.clone();
        if let Some(activity) = request.native_activity {
            let live = state.terminals.get_mut(&request.terminal).unwrap().live.as_mut().unwrap();
            let observation = (live.native_activity != Some(activity)).then(|| live.agent.clone().map(|actor| (actor, live.run.clone(), live.blocked))).flatten();
            live.native_activity = Some(activity);
            live.activity = activity;
            if activity.is_idle() { live.paused = false; }
            live.readiness_source = "native"; live.observed = Instant::now();
            live.ready = activity.is_idle().then(Instant::now);
            live.generation += 1;
            live.initial_prompt = false;
            if let Some(wake) = live.wake.take() { live.delivered.remove(&wake.message_id); }
            let response = json!({"activity": live.activity, "ready": live.ready.is_some()});
            if let Some((actor, run, blocked)) = observation {
                state.store.observe_tasks(&actor, &run, json!({"activity":activity,"blocked":blocked,"connected":true,"source":"native"}))
                    .unwrap_or_else(|_| eprintln!("Warpai: task observation persistence unavailable"));
            }
            self.shared.notify_change();
            return Ok(response);
        }
        let live = state.terminals.get(&request.terminal).unwrap().live.as_ref().unwrap();
        if let Operation::AgentRegister { name } = &request.operation {
            let automatic = name.is_empty();
            let name = if automatic {
                format!(
                    "{}-{}",
                    live.program,
                    &Uuid::new_v4().simple().to_string()[..8]
                )
            } else {
                name.clone()
            };
            if let Some(agent) = &live.agent {
                if automatic || agent.name == name {
                    return Ok(registration_result(agent, &run));
                }
                ensure!(
                    !state.store.has_work(agent)?,
                    invalid_state("This identity already has work; preserve it instead of rebinding")
                );
            }
            let program = live.program.clone();
            let project = live.project.clone();
            let name = match state.terminals[&request.terminal].workspace.as_ref() {
                Some(workspace) if state.store.worktree_domain(&workspace.root).ok().flatten().as_deref() == Some(project.as_str())
                    && state.store.agent(&project, &name).ok()
                    .is_some_and(|existing| state.store.physical_root(&existing).ok().as_deref() != Some(workspace.root.as_str())) => {
                    format!("{}-{}", name.chars().take(55).collect::<String>(), workspace.id.chars().take(8).collect::<String>())
                }
                _ => name,
            };
            ensure!(
                !state
                    .terminals
                    .iter()
                    .any(|(terminal, binding)| terminal != &request.terminal
                        && binding
                            .live
                            .as_ref()
                            .and_then(|live| live.agent.as_ref())
                            .is_some_and(|agent| agent.project == project && agent.name == name)),
                invalid_state("Agent name is owned by another live terminal")
            );
            // An offline name is reclaimed explicitly, preserving its pending work across new panes.
            let agent = match &state.terminals.get(&request.terminal).unwrap().workspace {
                Some(workspace) => state.store.register_in_workspace(&request.terminal, &program, workspace, &name)?,
                None => state.store.register(&request.terminal, &program, &project, &name)?,
            };
            state.store.recover(&agent, &run)?;
            let live = state
                .terminals
                .get_mut(&request.terminal)
                .unwrap()
                .live
                .as_mut()
                .unwrap();
            live.agent = Some(agent.clone());
            // Native discovery precedes the first model turn on bare interactive launches.
            // Startup acknowledgements and draft edits retain it; actual work revokes it.
            if live.initial_prompt && live.activity == Activity::Starting && !live.blocked && !live.paused {
                live.ready = Some(Instant::now());
                live.activity = Activity::Idle;
                live.readiness_source = "startup"; live.observed = Instant::now();
            }
            live.initial_prompt = false;
            self.shared.notify_change();
            let mut result = registration_result(&agent, &run);
            result["capacity"] = state.store.capacity(&project)?;
            let root = state.store.physical_root(&agent)?;
            if state.terminals[&request.terminal].workspace.is_some()
                && state.store.worktree_domain(&root).ok().flatten().as_deref() == Some(project.as_str()) {
                state.store.initialize_project_mode(&project)?;
                state.store.set_worktree_role(&agent, &run, "worker")?;
            }
            drop(state);
            if Path::new(&root).join(".git").exists() {
                self.enroll_worktree_agents(self, &root)?;
                let state = self.store()?;
                let live = state.terminals[&request.terminal].live.as_ref().unwrap();
                result["agent"] = json!(live.agent);
            }
            return Ok(result);
        }
        let actor = live
            .agent
            .clone()
            .ok_or_else(|| invalid_state("Register before using communication tools"))?;
        state.store.authorize_orchestration(&actor, &run, &request.operation)?;
        if let Operation::AgentObserve { busy, draft, submitted } = &request.operation {
            return state.observe(&request.terminal, &actor, *busy, *draft, submitted.as_deref());
        }
        // A discovered ID is bound to the observed run. Explicit named queues keep their semantics.
        if let Operation::TaskAssign { to, request_id, .. } = &request.operation {
            if let Some(peers) = &live.idle_peers {
                if Uuid::parse_str(to).is_ok() && !state.store.request_seen(&actor.id, request_id)? {
                    let eligible = peers.get(to).is_some_and(|run| state.terminals.values()
                        .filter(|binding| !binding.revoked)
                        .filter_map(|binding| binding.live.as_ref())
                        .any(|peer| &peer.run == run && peer.idle_for_assignment()
                            && peer.agent.as_ref().is_some_and(|agent| &agent.id == to)));
                    ensure!(eligible && state.store.inbox_count(to)? == 0 && !state.store.running_task(to)?,
                        invalid_state("Assignee no longer idle. Refresh warp_agent_list."));
                }
            }
        }
        let recipients: Vec<&str> = match &request.operation {
            Operation::AgentSend { to, .. } => vec![to.as_str()],
            Operation::TaskAssign { to, reviewer, .. } => {
                let mut recipients = vec![to.as_str()];
                if let Some(reviewer) = reviewer {
                    recipients.push(reviewer.as_str());
                }
                recipients
            }
            _ => vec![],
        };
        for recipient in recipients {
            if recipient == actor.id || recipient == actor.name {
                continue;
            }
            let live_match = state
                .terminals
                .values()
                .filter(|terminal| !terminal.revoked)
                .filter_map(|t| t.live.as_ref())
                .filter(|live| !live.expired && live.started.elapsed() < MUTATION_EPOCH)
                .any(|live| {
                    live.agent.as_ref().is_some_and(|agent| {
                        state.store.authorize(agent).is_ok() && agent.project == actor.project
                            && (agent.id == recipient || agent.name == recipient)
                    })
                });
            if live_match {
                continue;
            }
            if let Operation::TaskAssign { to, request_id, .. } = &request.operation {
                if recipient == to && !state.store.request_seen(&actor.id, request_id)? {
                    return Err(invalid_state("Assignee offline. Refresh warp_agent_list before assigning."));
                }
            }
            // Offline teammates remain addressable while their program stays enabled.
            let known = state.store.agent(&actor.project, recipient).ok();
            let allowed = known.as_ref().is_some_and(|agent| {
                state.store.authorize(agent).is_ok() && state
                    .programs
                    .as_ref()
                    .is_none_or(|programs| programs.contains(&agent.program))
            });
            ensure!(
                allowed,
                scope_denied("Recipient is not a known enabled agent in this project")
            );
        }
        if matches!(request.operation, Operation::AgentReady) {
            let executing = state.store.execution_in_run(&actor.id, &run)?;
            let live = state
                .terminals
                .get_mut(&request.terminal)
                .unwrap()
                .live
                .as_mut()
                .unwrap();
            if executing {
                live.ready = None;
                return Ok(json!({"ready":false, "activity":live.activity,
                    "instruction":"Resolve the task you started: submit its result, report failure or confirm requested cancellation before announcing readiness."}));
            }
            if live.native_activity.is_some_and(|activity| !activity.is_idle()) || live.blocked {
                return Ok(json!({"ready": false, "activity": live.activity, "instruction": "Finish this turn now. Native session completion will establish readiness after work and approval dialogs end."}));
            }
            live.ready = Some(Instant::now());
            live.activity = Activity::Idle;
            live.readiness_source = "model"; live.observed = Instant::now();
            live.paused = false;
            live.generation += 1;
            if let Some(wake) = live.wake.take() {
                live.delivered.remove(&wake.message_id);
            }
            return Ok(
                json!({"ready": true, "instruction": "Finish this turn now. Warp will submit a new inbox notification when peer work arrives."}),
            );
        }
        if matches!(request.operation, Operation::AgentWait) {
            let deadline = Instant::now() + WAIT;
            loop {
                ensure!(
                    !self.shared.stopped.load(Ordering::Acquire),
                    coordinator_unavailable("Broker stopped")
                );
                authenticate(&state, request, false)?;
                let live = state.terminals[&request.terminal].live.as_ref().unwrap();
                if let Some(message) = state.store.next_unnotified(&actor, &run, &live.delivered)? {
                    state.store.observe_native_delivery(&actor,&run,&message.id,message.task_id.as_deref(),message.revision,"mcp_wait")?;
                    let live = state.terminals.get_mut(&request.terminal).unwrap().live.as_mut().unwrap();
                    live.waiting = false;
                    live.delivered.insert(message.id.clone());
                    return Ok(json!({"message": message, "idle": false}));
                }
                if !live.paused && !live.blocked && !live.expired && live.started.elapsed()<MUTATION_EPOCH {
                    if let Some(id) = state.store.reminder(&actor,&run,None)? {
                        state.terminals.get_mut(&request.terminal).unwrap().live.as_mut().unwrap().waiting=false;
                        return Ok(json!({"idle":false,"message":null,"reminder":id,"instruction":"Check the outstanding request in your inbox. Report progress or a result. Do not restart work."}));
                    }
                }
                if Instant::now() >= deadline {
                    state
                        .terminals
                        .get_mut(&request.terminal)
                        .unwrap()
                        .live
                        .as_mut()
                        .unwrap()
                        .waiting = false;
                    return Ok(
                        json!({"message": null, "idle": true, "instruction": "No new notification. Reassess new instructions and all outstanding work; continue dispatching or messaging as needed. Wait again only when no immediate action remains, or retain supervision and yield with warp_agent_ready. A timeout is not a task outcome."}),
                    );
                }
                state
                    .terminals
                    .get_mut(&request.terminal)
                    .unwrap()
                    .live
                    .as_mut()
                    .unwrap()
                    .waiting = true;
                let (next, _) = self
                    .shared
                    .changed
                    .wait_timeout(state, deadline.saturating_duration_since(Instant::now()))
                    .map_err(|_| coordinator_unavailable("Broker unavailable"))?;
                state = next;
            }
        }
        let replayed = match &request.operation {
            Operation::TaskStart { request_id, .. }
            | Operation::TaskSubmit { request_id, .. }
            | Operation::TaskFinishCancel { request_id, .. }
            | Operation::TaskFail { request_id, .. } => state.store.request_seen(&actor.id, request_id)?,
            _ => false,
        };
        let changes = state.store.mutation_count()?;
        let mut result = state.execute_scoped(&actor, &run, &request.operation)?;
        if let Operation::AgentAsk { reply_to:Some(parent), .. } = &request.operation {
            state.terminals.get_mut(&request.terminal).unwrap().live.as_mut().unwrap().delivered.insert(parent.clone());
        }
        // A replay returns its historical response; it must not rewrite current lifecycle state.
        let current_transition = match &request.operation {
            Operation::TaskStart { task_id, .. }
            | Operation::TaskSubmit { task_id, .. }
            | Operation::TaskFinishCancel { task_id, .. }
            | Operation::TaskFail { task_id, .. } => {
                let current = state.store.task(&actor, task_id)?;
                !replayed && result["version"].as_u64() == Some(current.version)
                    && result["state"].as_str() == Some(current.state.as_str())
            }
            _ => false,
        };
        if current_transition && matches!(request.operation, Operation::TaskStart { .. }) {
            let live = state.terminals.get_mut(&request.terminal).unwrap().live.as_mut().unwrap();
            live.activity = Activity::Working;
            live.readiness_source = "task_start"; live.observed = Instant::now();
            live.ready = None;
            live.generation += 1;
            if let Some(wake) = live.wake.take() { live.delivered.remove(&wake.message_id); }
        }
        if current_transition && matches!(request.operation, Operation::TaskSubmit { .. } | Operation::TaskFinishCancel { .. } | Operation::TaskFail { .. }) {
            let live = state.terminals.get_mut(&request.terminal).unwrap().live.as_mut().unwrap();
            live.activity = Activity::Idle;
            live.readiness_source = "task_finished"; live.observed = Instant::now();
            live.ready = Some(Instant::now());
            result["instruction"] = json!("Task execution has finished. Before ending your turn, call warp_agent_ready as your final tool action; native completion also restores readiness. Continue coordinating your dynamic supervision set, including any new authorized work.");
        }
        if matches!(request.operation, Operation::AgentList) {
            result.as_array_mut().unwrap().retain(|agent| {
                if agent["id"].as_str() == Some(actor.id.as_str()) {
                    return false;
                }
                state
                    .terminals
                    .values()
                    .filter(|binding| !binding.revoked)
                    .filter_map(|t| t.live.as_ref())
                    .filter(|live| !live.expired && live.started.elapsed() < MUTATION_EPOCH)
                    .any(|live| {
                        live.agent
                            .as_ref()
                            .is_some_and(|a| Some(a.id.as_str()) == agent["id"].as_str())
                    })
            });
            let mut idle_peers = HashMap::new();
            for agent in result.as_array_mut().unwrap() {
                let online = state
                    .terminals
                    .values()
                    .filter_map(|t| t.live.as_ref())
                    .find(|live| {
                        live.agent
                            .as_ref()
                            .is_some_and(|a| Some(a.id.as_str()) == agent["id"].as_str())
                    });
                agent["online"] = json!(online.is_some());
                let roles = state.store.worktree_roles(&actor.project)?;
                agent["worktree_role"] = json!(roles.iter().find(|role| Some(role.agent.as_str()) == agent["id"].as_str()).map(|role| &role.role));
                agent["workspace"] = json!(online.and_then(|live| live.agent.as_ref()).and_then(|peer| state.store.physical_root(peer).ok()));
                agent["waiting"] = json!(online.is_some_and(|live| live.waiting));
                if let Some(live) = online {
                    agent["ready"] = json!(live.ready.is_some());
                    agent["activity"] = json!(live.activity);
                    agent["observer_online"] = json!(live.observing());
                    agent["observer_supported"] = json!(crate::adapters::native_observer(&live.program));
                    agent["native_activity"] = json!(live.native_activity);
                    agent["readiness_source"] = json!(live.readiness_source);
                    agent["last_observed_ms"] = json!(live.observed.elapsed().as_millis() as u64);
                    agent["last_output_ms"] = json!(live.last_output.elapsed().as_millis() as u64);
                    agent["observation_confirmed"] = json!(matches!(live.readiness_source, "native" | "native_screen"));
                    agent["paused"] = json!(live.paused);
                    agent["has_draft"] = json!(!live.draft.is_empty() || live.rich_draft);
                    agent["draft_state"] = json!(if live.rich_draft { "present" } else { live.draft.state() });
                    let mut blockers = Vec::new();
                    if live.ready.is_none() { blockers.push("lifecycle_not_idle"); }
                    if live.native_activity.is_some_and(|activity| !activity.is_idle()) { blockers.push("native_not_idle"); }
                    if live.paused { blockers.push("cancelled"); }
                    if live.blocked { blockers.push("permission_or_question"); }
                    if live.waiting { blockers.push("cooperative_wait"); }
                    if live.wake.is_some() { blockers.push("dispatching"); }
                    if live.ready.is_some_and(|ready| ready.elapsed() < Duration::from_millis(750)) || live.last_output.elapsed() < Duration::from_millis(500) || live.last_input.elapsed() < Duration::from_millis(500) { blockers.push("settling"); }
                    if live.expired || live.started.elapsed() >= MUTATION_EPOCH { blockers.push("run_expired"); }
                    agent["can_auto_submit"] = json!(blockers.is_empty());
                    agent["delivery_blockers"] = json!(blockers);
                }
                let mut pending = 0;
                if let Some(peer) = online.and_then(|live| live.agent.as_ref()) {
                    pending = state.store.inbox_count(&peer.id)? as usize;
                }
                agent["pending_count"] = json!(pending);
                let mut tasks = state
                    .store
                    .task_states(&actor, agent["id"].as_str().unwrap())?;
                for task in &mut tasks {
                    let stored = state.store.task(&actor, task["id"].as_str().unwrap())?;
                    task["interrupted"] = json!(task_runtime(&state, &stored).1);
                }
                let id = agent["id"].as_str().unwrap();
                if let Some(peer) = online.filter(|peer| peer.idle_for_assignment()) {
                    if pending == 0 && !state.store.running_task(id)? {
                        idle_peers.insert(id.to_owned(), peer.run.clone());
                    }
                }
                agent["can_start_task"] = json!(idle_peers.contains_key(id));
                agent["tasks"] = json!(tasks);
            }
            if let Some(caller) = state.terminals.get_mut(&request.terminal).and_then(|t| t.live.as_mut()) {
                caller.idle_peers = Some(idle_peers);
            }
        }
        if matches!(&request.operation, Operation::TaskList { .. }) {
            annotate_task_availability(&state, &mut result);
        }
        if let Operation::TaskGet { task_id } = &request.operation {
            let task = state.store.task(&actor, task_id)?;
            let (online, interrupted) = task_runtime(&state, &task);
            result["assignee_online"] = json!(online);
            result["interrupted"] = json!(interrupted);
            result["supervision"]["assignee_online"] = json!(online);
            result["supervision"]["execution_uncertain"] = json!(
                result["supervision"]["execution_uncertain"].as_bool().unwrap_or(false)
                    || (interrupted && matches!(task.state.as_str(), "running" | "cancel_requested")));
        }
        if matches!(
            request.operation,
            Operation::AgentSend { .. } | Operation::AgentReply { .. } | Operation::TaskAssign { .. }
        ) {
            result["delivery"] = json!("queued");
            result["instruction"] = json!("Work is queued, not completed or acknowledged. Add this task or result-bearing message ID to your dynamic supervision set. Continue assigning new authorized tasks and sending messages at any time while other work is outstanding; do not exclusively watch this recipient. Refresh the whole set with warp_task_list, warp_task_get and warp_agent_inbox, including offline assignees. Remove handled final results or resolved terminal task outcomes; submitted tasks await review and blocked or execution-uncertain work remains outstanding. Use warp_agent_wait only when no immediate action is available, then reassess new work before waiting again. You may retain supervision and yield the current turn with warp_agent_ready when no immediate action remains and you own no executing work; do not claim pending work is complete.");
        }
        if matches!(request.operation, Operation::AgentSend { expects_result:false, .. }) {
            result["instruction"] = json!("Your informational notification is durably queued. No processing result was requested; queue admission does not establish that the recipient read it.");
        }
        if matches!(request.operation, Operation::AgentReply { .. }) {
            result["instruction"] = json!("Your correlated result is durably queued for the original sender. Its handling is separate from your completion; do not wait for a reply to this result. Finish any remaining owned work, then announce readiness as your final action.");
        }
        if changes != state.store.mutation_count()? {
            self.shared.notify_change();
        }
        Ok(result)
    }
    fn store(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        let state = self.shared.state.lock()
            .map_err(|_| coordinator_unavailable("Broker unavailable"))?;
        Ok(state)
    }
    /// Trusted local panel mutations under the deterministic operator principal.
    pub fn operator(&self, project: &str, operation: &Operation) -> Result<Value> {
        let state = self.store()?;
        let changes = state.store.mutation_count()?;
        let result = state.execute_scoped(&Store::operator(project), crate::storage::OPERATOR_EPOCH, operation);
        if changes != state.store.mutation_count()? {
            self.shared.notify_change();
        }
        result
    }
    /// Trusted explicit file-view intent; remote references never resolve on this device.
    pub fn local_evidence_file(&self, project: &str, evidence_id: &str) -> Result<std::path::PathBuf> {
        self.store()?.store.local_evidence_file(project, evidence_id)
    }

    /// Space, workspace, evidence, archive and history control operations.
    pub fn control(&self, project: &str, operation: &ControllerOperation) -> Result<Value> {
        if matches!(operation, ControllerOperation::WorktreeCoordinator { .. } | ControllerOperation::WorktreeWorker { .. }) {
            let result = self.enroll_worktree(self, operation)?;
            if let ControllerOperation::WorktreeCoordinator { root, .. } = operation {
                self.enroll_worktree_agents(self, root)?;
            }
            return Ok(result);
        }
        ensure!(!matches!(operation,
            ControllerOperation::InvitationCreate { .. } | ControllerOperation::DeviceList
            | ControllerOperation::DeviceRevoke { .. } | ControllerOperation::DeviceGrantUpdate { .. }
            | ControllerOperation::RemoteWorkspaceMap { .. }),
            crate::domain("feature_unavailable", "Device federation has been retired; SSH projects are not available in this build", false, None));
        let mut state = self.store()?;
        if matches!(operation, ControllerOperation::WorktreeMode { .. }) {
            let domain = if crate::worktrees::Worktree::discover(Path::new(project)).is_ok() {
                if state.store.worktree_binding(project)?.is_none() {
                    state.store.execute_controller(project, &ControllerOperation::WorktreeJoin {
                        root:project.into(), request_id:Uuid::new_v4().to_string(),
                    })?;
                }
                state.store.worktree_binding(project)?.unwrap().domain()
            } else { project.into() };
            let result = state.store.execute_controller(&domain, operation)?;
            for binding in state.terminals.values_mut() {
                if let Some(live) = binding.live.as_mut().filter(|live| live.project == domain) {
                    live.generation += 1;
                    if let Some(wake) = live.wake.take() { live.delivered.remove(&wake.message_id); }
                }
            }
            self.shared.notify_change();
            return Ok(result);
        }
        if matches!(operation, ControllerOperation::WorktreeCreate { .. }) {
            let roles = state.store.worktree_roles(project)?;
            ensure!(roles.iter().any(|role| role.role == "coordinator" && role.run.as_ref().is_some_and(|run| orchestration::active_agent(&state, &role.agent, run))),
                invalid_state("Select an active Coordinator first"));
        }
        let result = state.store.execute_controller(project, operation)?;
        if let ControllerOperation::MessageForceCancel { message_id, .. } = operation {
            for live in state.terminals.values_mut().filter_map(|binding| binding.live.as_mut()) {
                if live.project == project && live.wake.as_ref().is_some_and(|wake| &wake.message_id == message_id) {
                    live.wake = None;
                    live.generation += 1;
                }
            }
        }
        // Removing an admission is permanent for this capability, even if metadata is later restored.
        let revoked: Vec<_> = state.terminals.iter().filter_map(|(terminal, binding)| {
            let invalid_workspace = binding.workspace.as_ref().is_some_and(|workspace| state.store.authorize_workspace(workspace).is_err());
            let invalid_actor = binding.live.as_ref().and_then(|live| live.agent.as_ref()).is_some_and(|actor| state.store.authorize(actor).is_err());
            let replaced_root = binding.physical_root.as_ref().is_some_and(|(root, handle)| !crate::companion::root_matches(handle, root).unwrap_or(false));
            (invalid_workspace || invalid_actor || replaced_root).then(|| terminal.clone())
        }).collect();
        for terminal in revoked {
            if let Some(live) = state.terminals[&terminal].live.as_ref() {
                if let Some(actor) = &live.agent { state.store.worktree_offline(&actor.id, &live.run)?; }
            }
            let binding = state.terminals.get_mut(&terminal).unwrap();
            binding.revoked = true;
            binding.live = None;
        }
        self.shared.notify_change();
        Ok(result)
    }
    /// Panel reads span the whole project, unlike caller-scoped agent tools.
    pub fn operator_agents(&self, project: &str) -> Result<Value> {
        let state = self.store()?;
        Ok(json!(state.store.agents(project)?))
    }
    pub fn operator_tasks(
        &self,
        project: &str,
        task_state: Option<&str>,
        assignee: Option<&str>,
        cursor: Option<u64>,
        limit: Option<u32>,
        include_archived: bool,
    ) -> Result<Value> {
        let state = self.store()?;
        state.store.operator_tasks(
            project,
            task_state,
            assignee,
            cursor,
            limit,
            include_archived,
            false,
        )
    }
    pub fn operator_task(&self, project: &str, task_id: &str) -> Result<Value> {
        let state = self.store()?;
        Ok(json!(state.store.operator_task(project, task_id)?))
    }
    pub fn operator_events(&self, project: &str, after: Option<u64>, limit: Option<u32>) -> Result<Value> {
        let state = self.store()?;
        state.store.events(project, after, limit)
    }

    /// Bounded read projection and resumable events, off the UI thread. A timeout also
    /// refreshes volatile readiness, which deliberately does not enter durable history.
    pub fn operator_panel(&self, query: &PanelQuery) -> Result<Value> {
        let worktree_identity = if query.worktree && Path::new(&query.project).join(".git").exists() {
            Some(crate::worktrees::Worktree::discover(Path::new(&query.project))?.repository)
        } else { None };
        if query.worktree && Path::new(&query.project).join(".git").exists() {
            self.enroll_worktree_agents(self, &query.project)?;
        }
        if query.worktree && !Path::new(&query.project).join(".git").exists() {
            return Ok(json!({"project":query.project,"admission":"private","worktree_available":false,"worktree_mode":false,
                "worktree_joined":false,"worktree_root":query.project,"worktree_branch":null,
                "roles":[],"candidates":[],"worktrees":[],"coordinator_online":false,
                "agents":[],"agent_cursor":null,"tasks":[],"task_cursor":null,"task":null,"task_runtime":null,
                "attention":{"tasks":[],"total":0,"truncated":false,"counts":{"answer":0,"review":0,"permission":0,"recovery":0,"unreachable":0,"dependency":0,"overdue":0,"reconcile":0}},
                "followups":null,
                "events":[],"event_cursor":null,"spaces":[],"space_cursor":null,
                "reservations":[],"reservation_cursor":null,"messages":[],"message_cursor":null,"history":null}));
        }
        let mut state = self.store()?;
        let changes = state.store.mutation_count()?;
        let binding = query.terminal.as_ref().and_then(|terminal| state.terminals.get(terminal));
        let admission = match binding {
            Some(binding) if binding.revoked => "revoked",
            Some(binding) if binding.workspace.as_ref().is_some_and(|workspace| workspace.root != query.project) => "directory_mismatch",
            Some(binding) if binding.workspace.as_ref().is_some_and(|workspace| state.store.authorize_workspace(workspace).is_err()) => "revoked",
            Some(binding) if binding.workspace.is_some() => "shared",
            _ => "private",
        };
        let joined = state.store.worktree_binding(&query.project).ok().flatten();
        let replaced_repository = joined.as_ref().is_some_and(|current| binding
            .and_then(|binding| binding.workspace.as_ref())
            .is_some_and(|previous| previous.root == query.project && previous.space != current.space
                && state.store.authorize_workspace(previous).is_err()));
        let project = binding.and_then(|binding| binding.workspace.as_ref())
            .filter(|workspace| workspace.root == query.project && !replaced_repository)
            .map(crate::WorkspaceBinding::domain)
            .or_else(|| query.terminal.as_ref()
            .and_then(|terminal| state.terminals.get(terminal))
            .filter(|binding| !binding.revoked)
            .and_then(|binding| binding.live.as_ref())
            .and_then(|live| live.agent.as_ref())
            .filter(|agent| state.store.authorize(agent).is_ok() && state.store.physical_root(agent).ok().as_deref() == Some(query.project.as_str()))
            .map(|agent| agent.project.clone()))
            .or_else(|| {
                if binding.is_some_and(|binding| (binding.revoked || binding.live.is_some()) && !replaced_repository)
                    || state.store.worktree_opted_out(&query.project).unwrap_or(true) { return None; }
                joined.as_ref().map(crate::WorkspaceBinding::domain)
                    .or_else(|| state.store.worktree_domain(&query.project).ok().flatten())
            })
            .unwrap_or_else(|| query.project.clone());
        let project = if query.worktree {
            match state.store.worktree_domain(&query.project)? {
                Some(domain) => domain,
                None => format!("worktree:{}", worktree_identity.as_ref().unwrap()),
            }
        } else { project };
        let same_scope = query.scope.as_deref() == Some(project.as_str());
        let after = same_scope.then_some(query.event_after).flatten();
        let mut events = state.store.events(&project, after, Some(50))?;
        if query.wait && same_scope && events["events"].as_array().is_some_and(Vec::is_empty) {
            let (next, _) = self.shared.changed.wait_timeout(state, Duration::from_secs(1))
                .map_err(|_| coordinator_unavailable("Broker unavailable"))?;
            state = next;
            events = state.store.events(&project, after, Some(50))?;
        }
        ensure!(!self.shared.stopped.load(Ordering::SeqCst), coordinator_unavailable("Broker unavailable"));
        let agents = state.store.agents(&project)?;
        let participant_names: HashMap<_, _> = agents.iter().map(|agent| (agent.id.clone(), agent.name.clone())).collect();
        let remaining: Vec<_> = agents.into_iter()
            .filter(|agent| orchestration::active_agent(&state, &agent.id,
                state.terminals.get(&agent.terminal).and_then(|binding| binding.live.as_ref())
                    .map(|live| live.run.as_str()).unwrap_or("")))
            .filter(|agent| !same_scope || query.agent_after.as_ref().is_none_or(|after| &agent.name > after))
            .collect();
        let agent_cursor = (remaining.len() > 50).then(|| remaining[49].name.clone());
        let mut agents: Vec<_> = remaining.into_iter().take(50).map(|agent| {
            let live = state.terminals.values().filter(|binding| !binding.revoked)
                .filter_map(|binding| binding.live.as_ref())
                .find(|live| !live.expired && live.started.elapsed() < MUTATION_EPOCH
                    && live.agent.as_ref().is_some_and(|actor| actor.id == agent.id));
            let device = agent.terminal.strip_prefix("remote:")
                .and_then(|qualified| qualified.split_once(':')).map(|(device, _)| device.to_owned())
                .unwrap_or_else(|| "local".into());
            let workspace = state.store.physical_root(&agent).ok();
            let observed = live.map(|live| live.observed.elapsed().as_millis() as u64);
            json!({"agent": agent, "kept": live.is_some_and(|live| live.kept), "online": live.is_some(), "run": live.map(|live| &live.run),
                "device": device, "workspace": workspace, "last_observed_ms": observed,
                "observation_source": if live.is_some() { Some("local observation") } else { None },
                "delivery_phase": live.and_then(|live| live.delivery.as_ref()).map(|(_, phase, _)| *phase),
                "delivery_retained": live.and_then(|live| live.delivery.as_ref()).map(|(_, _, retained)| *retained),
                "activity": live.map(|live| live.activity),
                "draft": live.map(|live| if live.rich_draft { "present" } else { live.draft.state() }),
                "blocked": live.is_some_and(|live| live.blocked),
                "observer_online": live.is_some_and(Live::observing),
                "paused": live.is_some_and(|live| live.paused),
                "ready": live.is_some_and(|live| live.ready.is_some()),
                "readiness_source": live.map(|live| live.readiness_source)})
        }).collect();
        let mut tasks = state.store.operator_tasks(&project, query.task_state.as_deref(), query.task_assignee.as_deref(), same_scope.then_some(query.task_after).flatten(), Some(50), query.include_archived, !query.history && !query.include_archived && query.task_state.is_none())?;
        annotate_task_availability(&state, &mut tasks);
        let attention = state.store.operator_attention_page(&project, query.task_state.as_deref(),
            query.task_assignee.as_deref(), query.include_archived,
            same_scope.then_some(query.attention_after).flatten(), Some(50))?;
        let followups = match query.followup_task.as_ref().filter(|_| same_scope) {
            Some(task_id) => Some(state.store.task_followups_page(&project, task_id,
                query.followup_after, query.followup_limit)?),
            None => None,
        };
        if query.worktree {
            if let Some(rows) = tasks["tasks"].as_array_mut() {
                for row in rows { row["integration"] = json!(state.store.worktree_integration(&project, row["id"].as_str().unwrap())?); }
            }
        }
        let task = query.selected_task.as_ref().filter(|_| same_scope).map(|id| state.store.operator_task(&project, id))
            .transpose()?;
        let last_report = task.as_ref().map(|task| state.store.last_task_report(task)).transpose()?.flatten();
        let runtime = task.as_ref().map(|task| {
            let (online, interrupted) = task_runtime(&state, task);
            let delivery = state.terminals.values().filter_map(|binding| binding.live.as_ref())
                .filter(|live| live.agent.as_ref().is_some_and(|actor| actor.id == task.assignee))
                .filter_map(|live| live.delivery.as_ref())
                .find(|(wake, _, _)| wake.task_id.as_deref() == Some(task.id.as_str()) && wake.revision == Some(task.revision));
            json!({"online": online, "interrupted": interrupted, "offline_cancel": interrupted, "last_report": last_report,
                "delivery_phase": delivery.map(|(_, phase, _)| *phase),
                "delivery_retained": delivery.map(|(_, _, retained)| *retained)})
        });
        let outstanding_count = state.store.outstanding_count(&project)?;
        let mut messages = if let Some(thread) = query.selected_thread.as_ref().filter(|_| same_scope) {
            state.store.execute(&Store::operator(&project), crate::storage::OPERATOR_EPOCH, &Operation::ThreadGet {
                thread_id: thread.clone(), cursor: query.message_after, limit: Some(50),
            })?
        } else if query.message_query.as_deref() == Some("") {
            state.store.outstanding_messages(&project, same_scope.then_some(query.message_after).flatten())?
        } else if let Some(query_text) = &query.message_query {
            state.store.execute(&Store::operator(&project), crate::storage::OPERATOR_EPOCH, &Operation::MessageSearch {
                query: query_text.clone(), task_id: None, thread_id: None,
                cursor: same_scope.then_some(query.message_after).flatten(), limit: Some(50),
            })?
        } else { json!({"messages": [], "cursor": null}) };
        if let Some(rows) = messages["messages"].as_array_mut() {
            for row in rows {
                let message: crate::Message = serde_json::from_value(row.clone())?;
                row["status"] = state.store.delivery_status(&project, &message)?;
                row["status"]["online"] = json!(state.terminals.values().filter(|binding| !binding.revoked)
                    .filter_map(|binding| binding.live.as_ref()).any(|live| live.agent.as_ref().is_some_and(|peer|
                        peer.project == project && peer.id == message.to)));
            }
        }
        let reservations = state.store.operator_reservations(&project, &query.project, None,
            same_scope.then_some(query.reservation_after).flatten(), Some(50), true)?;
        let spaces = if query.spaces {
            state.store.execute_controller(&project, &ControllerOperation::SpaceList { cursor: query.space_after.clone(), limit: Some(50) })?
        } else { json!({"spaces": [], "cursor": null}) };
        let history = if query.history {
            let page = state.store.execute_controller(&project, &ControllerOperation::HistoryExport {
                after: same_scope.then_some(query.history_after).flatten(), limit: Some(50),
            })?;
            let preview = state.store.execute_controller(&project, &ControllerOperation::PurgePreview)?;
            Some(json!({"capacity": state.store.capacity(&project)?, "preview": preview,
                "records": page["records"], "cursor": page["cursor"]}))
        } else { None };
        let contexts = state.store.execute(&Store::operator(&project), crate::storage::OPERATOR_EPOCH, &Operation::ContextList { cursor: same_scope.then_some(query.context_after).flatten(), limit: Some(50) })?;
        let roles = state.store.worktree_roles(&project)?;
        let coordinator_online = roles.iter().any(|role| role.role == "coordinator" && role.run.as_ref().is_some_and(|run| orchestration::active_agent(&state, &role.agent, run)));
        let worktree_mode = state.store.worktree_mode(&project)?;
        if changes != state.store.mutation_count()? { self.shared.notify_change(); }
        drop(state);
        // Git can wait on subprocesses; never hold the native input mutex while querying it.
        let mut branches = HashMap::new();
        branches.insert(query.project.clone(), crate::worktrees::branch(&query.project));
        let worktree_branch = branches[&query.project].clone();
        for agent in &mut agents {
            let branch = agent["workspace"].as_str().and_then(|root| branches.entry(root.to_owned())
                .or_insert_with(|| crate::worktrees::branch(root)).clone());
            agent["worktree_branch"] = json!(branch);
        }
        let candidates = if query.worktree { self.worktree_candidates(&query.project).unwrap_or_default() } else { vec![] };
        let worktrees = if query.worktree { crate::worktrees::list(&query.project).unwrap_or_default() } else { vec![] };
        let mut panel = json!({"outstanding_count":outstanding_count,"handoff_briefs_v1":true, "project": project, "worktree_mode":worktree_mode, "admission": admission, "agents": agents, "agent_cursor": agent_cursor, "participant_names":participant_names,
            "roles": roles, "coordinator_online":coordinator_online, "candidates":candidates, "worktrees":worktrees,
            "worktree_joined": joined.is_some(), "worktree_root": query.project,
            "worktree_branch": worktree_branch,
            "worktree_available": Path::new(&query.project).join(".git").exists(),
            "resources": contexts["resources"], "context_cursor": contexts["cursor"],
            "tasks": tasks["tasks"], "task_cursor": tasks["cursor"],
            "task": task, "task_runtime": runtime, "attention": attention, "followups": followups,
            "events": events["events"],
            "event_cursor": events["cursor"], "history": history, "spaces": spaces["spaces"], "space_cursor": spaces["cursor"], "reservations": reservations["reservations"], "reservation_cursor": reservations["cursor"], "messages": messages["messages"], "message_cursor": messages["cursor"]});
        bound_panel(&mut panel, crate::MAX_PANEL_RESPONSE)?;
        Ok(panel)
    }
}
fn registration_result(agent: &Agent, run: &str) -> Value {
    let features: Vec<_> = LOCAL_FEATURES.iter().copied()
        .chain([crate::memory_library::FEATURE, crate::memory_library::SCOPED_FEATURE, crate::memory_library::MANAGEMENT_FEATURE]).collect();
    json!({"agent": agent, "run": run, "protocol_major": PROTOCOL_MAJOR,
        "protocol_minor": 0, "features": features})
}
fn dispatched_pools(state: &State) -> HashSet<String> {
    state.terminals.values()
        .filter_map(|binding| binding.live.as_ref())
        .filter(|live| !live.delivered.is_empty() && !live.expired && live.started.elapsed() < MUTATION_EPOCH)
        .filter_map(|live| state.store.delivered_pool_tasks(live.agent.as_ref()?, &live.delivered).ok())
        .flatten()
        .collect()
}
fn annotate_task_availability(state: &State, page: &mut Value) {
    if let Some(rows) = page["tasks"].as_array_mut() {
        for row in rows {
            if let Some(id) = row["assignee"].as_str().filter(|id| !id.is_empty()) {
                let online = live_assignee(state, id).is_some();
                row["assignee_online"] = json!(online);
            }
        }
    }
}

fn live_assignee<'a>(state: &'a State, id: &str) -> Option<&'a Live> {
    state
        .terminals
        .values()
        .filter(|binding| !binding.revoked)
        .filter_map(|binding| binding.live.as_ref())
        .filter(|live| !live.expired && live.started.elapsed() < MUTATION_EPOCH)
        .find(|live| {
            live.agent
                .as_ref()
                .is_some_and(|agent| agent.id == id)
        })
}

fn task_runtime(state: &State, task: &Task) -> (bool, bool) {
    let live = live_assignee(state, &task.assignee);
    (
        live.is_some(),
        matches!(task.state.as_str(), "running" | "cancel_requested")
            && !live.is_some_and(|live| task.executing_run.as_deref() == Some(live.run.as_str())),
    )
}
fn authenticate<'a>(state: &'a State, request: &Request, allow_unregistered: bool) -> Result<&'a Live> {
    ensure!(request.protocol_major == PROTOCOL_MAJOR,
        crate::domain("protocol_incompatible", "Install the matching Warpai application and communication companion", false, None));
    let binding = state
        .terminals
        .get(&request.terminal)
        .ok_or_else(|| unauthorized("Invalid terminal binding"))?;
    ensure!(!binding.revoked, scope_denied("Terminal participation was revoked"));
    if let Some(workspace) = &binding.workspace { state.store.authorize_workspace(workspace)?; }
    if let Some((root, handle)) = &binding.physical_root {
        ensure!(crate::companion::root_matches(handle, root).unwrap_or(false),
            scope_denied("Selected remote project was replaced or is unavailable"));
    }
    ensure!(
        bool::from(binding.capability.as_bytes().ct_eq(request.capability.as_bytes())),
        unauthorized("Invalid terminal capability")
    );
    let live = binding
        .live
        .as_ref()
        .ok_or_else(|| binding_inactive("No managed agent owns this terminal"))?;
    if !allow_unregistered || request.run.is_some() {
        ensure!(
            request.run.as_deref() == Some(&live.run),
            unauthorized("Expired agent run; register again")
        );
    }
    if let Some(actor) = &live.agent { state.store.authorize(actor)?; }
    // Reads stay available; a fencing epoch rejects every stale mutation before it can commit.
    if request.operation.request_id().is_some() {
        ensure!(
            !live.expired && live.started.elapsed() < MUTATION_EPOCH,
            epoch_expired("Terminal mutation epoch expired; start a fresh managed CLI session")
        );
    }
    Ok(live)
}
pub(crate) async fn receive<T: serde::de::DeserializeOwned>(
    stream: &mut (impl AsyncRead + Unpin),
    deadline: Instant,
) -> Result<T> {
    tokio::time::timeout_at(deadline.into(), async {
        let mut header = [0; 4];
        stream
            .read_exact(&mut header)
            .await
            .map_err(|_| anyhow!("Local IPC header read failed"))?;
        let length = u32::from_be_bytes(header) as usize;
        ensure!(
            length > 0 && length <= MAX_FRAME,
            "Invalid local IPC frame size"
        );
        let mut bytes = vec![0; length];
        stream
            .read_exact(&mut bytes)
            .await
            .map_err(|_| anyhow!("Local IPC frame read failed"))?;
        serde_json::from_slice(&bytes).map_err(|_| anyhow!("Invalid local IPC payload"))
    })
    .await
    .map_err(|_| anyhow!("Local IPC read deadline exceeded"))?
}
pub(crate) async fn send<T: Serialize>(
    stream: &mut (impl AsyncWrite + Unpin),
    value: &T,
    deadline: Instant,
) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    ensure!(
        bytes.len() <= MAX_FRAME,
        "Local IPC response exceeds capacity; acknowledge old messages"
    );
    tokio::time::timeout_at(deadline.into(), async {
        stream
            .write_all(&(bytes.len() as u32).to_be_bytes())
            .await?;
        stream.write_all(&bytes).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| anyhow!("Local IPC write deadline exceeded"))?
    .map_err(|_| anyhow!("Local IPC write failed"))
}
async fn handle(mut stream: impl AsyncRead + AsyncWrite + Unpin, broker: Broker) -> Result<()> {
    let request: Request = receive(&mut stream, Instant::now() + Duration::from_secs(5)).await?;
    let result = tokio::task::spawn_blocking(move || broker.execute(&request))
        .await
        .map_err(|_| anyhow!("Broker unavailable"))?;
    let response = match result {
        Ok(result) => Response {
            result: Some(result),
            error: None,
        },
        Err(error) => Response {
            result: None,
            error: Some(DomainError::from_error(error)),
        },
    };
    send(
        &mut stream,
        &response,
        Instant::now() + Duration::from_secs(5),
    )
    .await?;
    // Windows pipe close may discard queued data; wait for the client to confirm frame receipt.
    let mut acknowledged = [0];
    tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut acknowledged)).await??;
    ensure!(acknowledged == [1], "Invalid frame acknowledgement");
    Ok(())
}
#[cfg(unix)]
pub(crate) async fn connect(endpoint: &str) -> std::io::Result<UnixStream> {
    UnixStream::connect(endpoint).await
}
#[cfg(windows)]
pub(crate) async fn connect(
    endpoint: &str,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    loop {
        match ClientOptions::new().open(endpoint) {
            // ERROR_PIPE_BUSY: an accepted pipe is being replaced by the next listening instance.
            Err(error) if error.raw_os_error() == Some(231) => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            result => return result,
        }
    }
}
pub fn call(endpoint: &str, request: &Request) -> Result<Value> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut stream = tokio::time::timeout(Duration::from_secs(5), connect(endpoint))
                .await
                .map_err(|_| anyhow!("Local IPC connect deadline exceeded"))??;
            send(
                &mut stream,
                request,
                Instant::now() + Duration::from_secs(5),
            )
            .await?;
            let response: Response =
                receive(&mut stream, Instant::now() + WAIT + Duration::from_secs(5)).await?;
            tokio::time::timeout(Duration::from_secs(5), async {
                stream.write_all(&[1]).await?;
                stream.flush().await
            })
            .await
            .map_err(|_| anyhow!("Local IPC acknowledgement deadline exceeded"))??;
            if let Some(error) = response.error {
                return Err(anyhow::Error::from(error));
            }
            response
                .result
                .ok_or_else(|| anyhow!("Missing broker result"))
        })
}

/// Old clients receive a clean refusal; no legacy descriptor or service is opened.
pub async fn retired_remote_stdio() -> Result<()> {
    let error = DomainError {
        code: "feature_unavailable".into(),
        message: "Device federation has been retired; SSH projects are not available in this build".into(),
        retryable: false,
        version: None,
    };
    let bytes = serde_json::to_vec(&json!({"type": "error", "error": error}))?;
    let mut output = tokio::io::stdout();
    output.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
    output.write_all(&bytes).await?;
    // Tokio stdio shutdown is a no-op; await its blocking writer before returning an error.
    output.flush().await?;
    Err(crate::domain("feature_unavailable", "Device federation has been retired; SSH projects are not available in this build", false, None))
}
