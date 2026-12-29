//! Managed service-owned PTYs; guarded runs survive connection loss, legacy runs do not.
use super::*;
use crate::native_pty::{NativePty, Size};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    io::{Read, Write},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, TryLockError,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_SESSIONS: usize = 32;
const BUFFER_BYTES: usize = 256 * 1024;
const PAGE_BYTES: usize = 32 * 1024;
const MAX_LABEL: usize = 128;
const MAX_INPUT_BYTES: usize = 4096;
const MAX_INPUT_RECEIPTS: usize = 64;
const MAX_PENDING_INPUT_BYTES: usize = 64 * 1024;
const GUARDED_BUFFER_BUDGET: usize = 64 * 1024 * 1024;
const ENDED_RETENTION: Duration = Duration::from_secs(5);
const STOP_GRACE: Duration = Duration::from_secs(1);
const WAKE_PACING: Duration = Duration::from_millis(300);
const WAKE_RECONCILE: Duration = Duration::from_secs(5);
const HOSTED_WRAPPER_SETTLE: Duration = Duration::from_secs(2);

fn hosted_settle_duration(program: &str) -> Option<Duration> {
    let name = program.rsplit('/').next().unwrap_or(program).to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    if name.starts_with("warpai-companion") || name.starts_with("warpai-wsl-companion") {
        return Some(HOSTED_WRAPPER_SETTLE);
    }
    match name {
        "sh" | "dash" | "bash" | "zsh" | "fish" | "ksh" | "mksh" | "ash" | "busybox" | "pwsh"
        | "powershell" | "cmd" => Some(HOSTED_WRAPPER_SETTLE),
        _ => None,
    }
}

async fn drive_guarded_wakes(
    mut changes: tokio::sync::watch::Receiver<()>,
    mut native: tokio::sync::watch::Receiver<()>,
    mut advance: impl FnMut() -> Option<Duration> + Send + 'static,
) {
    use tokio::time::{sleep_until, Instant};
    let mut available_at = Instant::now() + WAKE_PACING;
    let mut deadline = available_at;
    loop {
        tokio::select! {
            result = changes.changed() => {
                if result.is_err() { break; }
                sleep_until(available_at).await;
            }
            result = native.changed() => {
                if result.is_err() { break; }
                sleep_until(available_at).await;
            }
            _ = sleep_until(deadline) => {}
        }
        changes.borrow_and_update();
        native.borrow_and_update();
        let Ok((step, Some(delay))) = tokio::task::spawn_blocking(move || {
            let delay = advance();
            (advance, delay)
        }).await else { break; };
        advance = step;
        let now = Instant::now();
        available_at = now + WAKE_PACING;
        deadline = now + delay.max(WAKE_PACING);
    }
}
type Error = ManagedErrorCode;
type Owner = Arc<Mutex<Session>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Policy {
    ConnectionOwned,
    Guarded,
}

enum NativeInput {
    /// Human input carries the attachment generation, epoch and accepted sequence.
    User {
        attachment: u64,
        epoch: u64,
        sequence: u64,
        bytes: Vec<u8>,
    },
    Peer { wake: crate::transport::Wake, bytes: Vec<u8>, submit: bool },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum InputState {
    Accepted,
    Writing,
    Written,
    Cancelled,
    Failed,
    Unknown,
}

impl InputState {
    fn pending(self) -> bool {
        matches!(self, Self::Accepted | Self::Writing)
    }
    fn terminal(self) -> bool {
        // Unknown delivery is unresolved evidence, not safely evictable history.
        matches!(self, Self::Written | Self::Cancelled | Self::Failed)
    }
    fn disposition(self) -> InputDisposition {
        match self {
            Self::Accepted => InputDisposition::InputAccepted,
            Self::Writing => InputDisposition::InputWriting,
            Self::Written => InputDisposition::InputWritten,
            Self::Cancelled => InputDisposition::InputCancelled,
            Self::Failed => InputDisposition::InputFailed,
            Self::Unknown => InputDisposition::InputUnknown,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct InputRecord {
    attachment: u64,
    sequence: u64,
    id: String,
    digest: [u8; 32],
    len: usize,
    written: usize,
    state: InputState,
}

impl InputRecord {
    fn proto(&self) -> InputReceipt {
        InputReceipt {
            attachment_generation: self.attachment,
            input_sequence: self.sequence,
            receipt_id: self.id.clone(),
            disposition: self.state.disposition() as i32,
            written_bytes: self.written as u64,
        }
    }
}

/// Bounded per-attachment ledger. Only pending entries count against the byte budget.
#[derive(Default)]
struct InputLedger {
    entries: VecDeque<InputRecord>,
    pending_bytes: usize,
}

impl InputLedger {
    fn find(&self, attachment: u64, sequence: u64) -> Option<&InputRecord> {
        self.entries
            .iter()
            .find(|entry| entry.attachment == attachment && entry.sequence == sequence)
    }
    fn reserve(
        &mut self,
        attachment: u64,
        sequence: u64,
        id: String,
        digest: [u8; 32],
        len: usize,
    ) -> Result<InputRecord, Error> {
        if sequence == 0 || len == 0 || len > MAX_INPUT_BYTES {
            return Err(Error::ManagedInvalidInput);
        }
        if self.find(attachment, sequence).is_some() {
            return Err(Error::ManagedInputConflict);
        }
        while self.entries.len() >= MAX_INPUT_RECEIPTS {
            if !self
                .entries
                .front()
                .is_some_and(|entry| entry.state.terminal())
            {
                return Err(Error::ManagedCapacityExceeded);
            }
            self.entries.pop_front();
        }
        if self
            .pending_bytes
            .checked_add(len)
            .is_none_or(|total| total > MAX_PENDING_INPUT_BYTES)
        {
            return Err(Error::ManagedCapacityExceeded);
        }
        let record = InputRecord {
            attachment,
            sequence,
            id,
            digest,
            len,
            written: 0,
            state: InputState::Accepted,
        };
        self.pending_bytes += len;
        self.entries.push_back(record.clone());
        Ok(record)
    }
    fn remove(&mut self, attachment: u64, sequence: u64) {
        if let Some(index) = self.entries.iter().position(|entry| {
            entry.attachment == attachment && entry.sequence == sequence
        }) {
            if self.entries[index].state.pending() {
                self.pending_bytes = self.pending_bytes.saturating_sub(self.entries[index].len);
            }
            self.entries.remove(index);
        }
    }
    fn mark_writing(&mut self, attachment: u64, sequence: u64) -> bool {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.attachment == attachment && entry.sequence == sequence)
        else {
            return false;
        };
        if entry.state == InputState::Accepted {
            entry.state = InputState::Writing;
        }
        entry.state == InputState::Writing
    }
    fn cancel(&mut self, attachment: u64, sequence: u64) {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.attachment == attachment && entry.sequence == sequence)
        else {
            return;
        };
        let was_pending = entry.state.pending();
        entry.state = match entry.state {
            InputState::Accepted => InputState::Cancelled,
            InputState::Writing => InputState::Unknown,
            state => state,
        };
        if was_pending {
            self.pending_bytes = self.pending_bytes.saturating_sub(entry.len);
        }
    }
    fn cancel_pending(&mut self) {
        for entry in &mut self.entries {
            entry.state = match entry.state {
                InputState::Accepted => InputState::Cancelled,
                InputState::Writing => InputState::Unknown,
                state => state,
            };
        }
        self.pending_bytes = 0;
    }
    fn fail_pending(&mut self) {
        for entry in &mut self.entries {
            if entry.state.pending() {
                entry.state = InputState::Unknown;
            }
        }
        self.pending_bytes = 0;
    }
    fn finish(&mut self, attachment: u64, sequence: u64, written: usize, state: InputState) {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.attachment == attachment && entry.sequence == sequence)
        else {
            return;
        };
        let was_pending = entry.state.pending();
        entry.written = written.min(entry.len);
        entry.state = state;
        if was_pending {
            self.pending_bytes = self.pending_bytes.saturating_sub(entry.len);
        }
    }
    fn clear(&mut self) {
        self.entries.clear();
        self.pending_bytes = 0;
    }
}

fn input_digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Report how many bytes reached the PTY even when a later write or flush fails.
/// Cancellation is checked between writes; an in-flight syscall still completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteEnd {
    Complete,
    Cancelled,
}

fn write_counted(
    writer: &mut impl Write,
    bytes: &[u8],
    mut cancelled: impl FnMut() -> bool,
) -> (usize, std::io::Result<WriteEnd>) {
    let mut written = 0;
    while written < bytes.len() {
        if cancelled() {
            return (written, Ok(WriteEnd::Cancelled));
        }
        match writer.write(&bytes[written..]) {
            Ok(0) => {
                return (
                    written,
                    Err(std::io::Error::from(std::io::ErrorKind::WriteZero)),
                )
            }
            Ok(count) => written += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return (written, Err(error)),
        }
    }
    (written, Ok(WriteEnd::Complete))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RotateOutcome {
    Rotated,
    Busy,
    Unavailable,
}

/// Orders writer replacement against native input. A superseded attachment must not
/// start a write after takeover, and a takeover must not rotate over an in-flight write.
struct WriteFence {
    attachment: AtomicU64,
    epoch: AtomicU64,
    gate: Mutex<()>,
}
impl Default for WriteFence {
    fn default() -> Self {
        Self {
            attachment: AtomicU64::new(1),
            epoch: AtomicU64::new(1),
            gate: Mutex::new(()),
        }
    }
}
impl WriteFence {
    fn rotate(&self, attachment: u64) -> RotateOutcome {
        let _gate = match self.gate.try_lock() {
            Ok(gate) => gate,
            Err(TryLockError::WouldBlock) => return RotateOutcome::Busy,
            Err(TryLockError::Poisoned(_)) => return RotateOutcome::Unavailable,
        };
        if self
            .epoch
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |epoch| epoch.checked_add(1))
            .is_err()
        {
            return RotateOutcome::Unavailable;
        }
        self.attachment.store(attachment, Ordering::SeqCst);
        RotateOutcome::Rotated
    }
    /// Detach/transport loss invalidates queued input without waiting for a blocked write.
    fn cancel_input(&self) {
        // Wrapping is safe here: queued input carries the old epoch and must never match.
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WorkloadTarget {
    pub session_id: String,
    pub run_id: String,
    pub workload_id: Option<String>,
    pub workload_generation: u64,
}

impl WorkloadTarget {
    pub(super) fn validate(&self) -> Result<(), Error> {
        if !valid_id(&self.session_id) || !valid_id(&self.run_id) {
            return Err(Error::ManagedInvalidInput);
        }
        match self.workload_id.as_deref() {
            Some(id) if self.workload_generation > 0 && valid_id(id) => Ok(()),
            None if self.workload_generation == 0 => Ok(()),
            _ => Err(Error::ManagedInvalidInput),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StopTargetKey {
    pub(super) session_id: String,
    pub(super) run_id: String,
    pub(super) workload_id: Option<String>,
    pub(super) workload_generation: u64,
    pub(super) writer_generation: u64,
}

impl StopTargetKey {
    pub(super) fn validate(&self) -> Result<(), Error> {
        if !valid_id(&self.session_id) || !valid_id(&self.run_id) {
            return Err(Error::ManagedInvalidInput);
        }
        match self.workload_id.as_deref() {
            Some(id) if self.workload_generation > 0 && valid_id(id) => Ok(()),
            None if self.workload_generation == 0 => Ok(()),
            _ => Err(Error::ManagedInvalidInput),
        }
    }
}

struct StopBatch {
    project_id: Option<String>,
    target: Option<StopTargetKey>,
    runs: Vec<StoppedRun>,
}

#[derive(Default)]
pub(super) struct Terminals {
    owners: Mutex<BTreeMap<String, Owner>>,
    pending_launches: Mutex<BTreeSet<String>>,
    guarded_buffers: Arc<AtomicUsize>,
    stop_batches: Mutex<BTreeMap<Uuid, StopBatch>>,
    workload_revision: AtomicU64,
    workload_seq: AtomicU64,
    workload_rows: Mutex<BTreeMap<String, AccountCatalogRow>>,
    peers: Mutex<BTreeMap<String, u32>>,
}

struct GuardedBuffers {
    total: Arc<AtomicUsize>,
    bytes: usize,
    screen_extent: Option<Size>,
}

impl GuardedBuffers {
    fn charge(screen: Option<Size>) -> usize {
        let screen_bytes = screen.map_or(0, |size| {
            let rows = usize::from(size.rows);
            let columns = usize::from(size.columns);
            // Both grids plus spare vector capacity, row descriptors and bounded OSC state.
            4 * rows * (columns * std::mem::size_of::<vt100::Cell>() + 32) + 24 * 1024
        });
        BUFFER_BYTES + MAX_PENDING_INPUT_BYTES + screen_bytes
    }

    fn new(total: Arc<AtomicUsize>, screen: Option<Size>) -> Result<Self, Error> {
        let mut reservation = Self { total, bytes: 0, screen_extent: None };
        reservation.set_extent(screen)?;
        Ok(reservation)
    }

    fn set_extent(&mut self, extent: Option<Size>) -> Result<(), Error> {
        let bytes = Self::charge(extent);
        if bytes > self.bytes {
            let increase = bytes - self.bytes;
            self.total.fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(increase).filter(|total| *total <= GUARDED_BUFFER_BUDGET)
            }).map_err(|_| Error::ManagedCapacityExceeded)?;
        } else if bytes < self.bytes {
            self.total.fetch_sub(self.bytes - bytes, Ordering::AcqRel);
        }
        self.bytes = bytes;
        self.screen_extent = extent;
        Ok(())
    }

    fn reserve_resize(&mut self, size: Size) -> Result<(), Error> {
        if let Some(extent) = self.screen_extent {
            self.set_extent(Some(Size {
                columns: extent.columns.max(size.columns),
                rows: extent.rows.max(size.rows),
            }))?;
        }
        Ok(())
    }
}

impl Drop for GuardedBuffers {
    fn drop(&mut self) {
        self.total.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
struct LaunchSlot<'a> {
    pending: &'a Mutex<BTreeSet<String>>,
    session_id: String,
}

impl Drop for LaunchSlot<'_> {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&self.session_id);
        }
    }
}

#[derive(Default)]
struct Output {
    bytes: VecDeque<u8>,
    end: u64,
    closed: bool,
    screen: Option<crate::screen_detection::native::NativeScreen>,
    guarded_buffers: Option<GuardedBuffers>,
}
impl Output {
    fn append(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let end = self
            .end
            .checked_add(bytes.len() as u64)
            .ok_or(Error::ManagedUnavailable)?;
        let retained = &bytes[bytes.len().saturating_sub(BUFFER_BYTES)..];
        let discard = self.bytes.len().saturating_sub(BUFFER_BYTES - retained.len());
        // Trim first so appending to a full ring does not double its allocation.
        self.bytes.drain(..discard);
        self.bytes.extend(retained);
        if let Some(screen) = &mut self.screen {
            screen.process(bytes);
        }
        self.end = end;
        Ok(())
    }
}
#[derive(Clone)]
pub(super) struct Workload {
    pub id: String,
    pub generation: u64,
    native: Option<guests::NativeForeground>,
    pub program: String,
    pub label: Option<String>,
    pub alias: Option<String>,
    pub retained: bool,
    pub degraded: bool,
    pub logs_available: bool,
    pub seq: u64,
    pub observed_ms: i64,
}

struct Session {
    launch: TerminalLaunch,
    retain_on_loss: bool,
    workload: Option<Workload>,
    workload_counter: u64,
    observation_degraded: bool,
    pending_foreground: Option<(guests::NativeForeground, Instant)>,
    scope_id: String,
    #[cfg(unix)]
    kept_owner: Option<GuestOwner>,
    guarded_root: Option<PathBuf>,
    policy: Policy,
    label: Option<String>,
    run_id: String,
    binding: Option<tasks::RunBinding>,
    pty: NativePty,
    output: Arc<Mutex<Output>>,
    wake_signal: Option<tokio::sync::watch::Sender<()>>,
    input: Option<mpsc::SyncSender<NativeInput>>,
    connection: Option<String>,
    attachment_id: String,
    writer: Arc<WriteFence>,
    ledger: Arc<Mutex<InputLedger>>,
    sequence: u64,
    last_resize: Option<(u64, Size)>,
    failed: Arc<AtomicBool>,
    revoked: Arc<AtomicBool>,
    stop_requested: bool,
    stop_started: Option<Instant>,
    stop_escalated: bool,
    ended_at: Option<Instant>,
    boot_id: String,
    service_id: String,
    project_id: String,
    end_reported: bool,
    catalog_generation: u64,
}
pub(super) struct PendingAttachment {
    pub session_id: String,
    pub run_id: String,
    pub boot_id: String,
    pub service_id: String,
    pub generation: u64,
}

/// Exact native identity captured when a guarded run reaches observed exit.
pub(super) struct EndedSession {
    pub session_id: String,
    pub run_id: String,
    pub boot_id: String,
    pub service_id: String,
    pub exit_code: Option<i32>,
}

/// One account-owned stop outcome; never proof of task cancellation.
#[derive(Clone)]
pub(super) struct StoppedRun {
    pub session_id: String,
    pub run_id: String,
    pub workload_id: Option<String>,
    pub workload_generation: u64,
    pub stop_requested: bool,
    pub exit_code: Option<i32>,
}

fn unix_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as i64)
}

fn workload_program(launch: &TerminalLaunch) -> String {
    let basename = Path::new(&launch.executable)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("process");
    basename.chars().take(64).collect()
}

fn same_native(left: &guests::NativeForeground, right: &guests::NativeForeground) -> bool {
    left.session == right.session
        && left.tty == right.tty
        && left.group == right.group
        && (left.started == right.started
            || left.members.iter().any(|member| right.members.contains(member)))
}

fn launch_kind_name(kind: Option<i32>) -> &'static str {
    match kind.and_then(|value| TerminalSessionKind::try_from(value).ok()) {
        Some(TerminalSessionKind::Agent | TerminalSessionKind::ForegroundAgent) => "agent",
        Some(TerminalSessionKind::Shell | TerminalSessionKind::ForegroundShell) => "shell",
        Some(TerminalSessionKind::Command) => "command",
        _ => "shell",
    }
}

fn lock<T>(mutex: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, Error> {
    mutex.lock().map_err(|_| Error::ManagedUnavailable)
}
fn dimensions(columns: u32, rows: u32) -> Result<Size, Error> {
    if !(1..=1000).contains(&columns) || !(1..=1000).contains(&rows) {
        return Err(Error::ManagedInvalidInput);
    }
    Ok(Size {
        columns: columns as u16,
        rows: rows as u16,
    })
}
fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|id| !id.is_nil())
}
fn valid_label(label: Option<&str>) -> bool {
    label.is_none_or(|label| {
        !label.is_empty()
            && label.len() <= MAX_LABEL
            && !label.chars().any(char::is_control)
    })
}
/// Guarded launches declare their kind explicitly; Agent-ness must match the binding.
fn launch_kind(
    guarded: bool,
    kind: Option<i32>,
    has_agent: bool,
) -> Result<Option<catalog::SessionKind>, Error> {
    match (guarded, kind) {
        (false, None) => Ok(None),
        (false, Some(_)) => Err(Error::ManagedInvalidInput),
        (true, None) => Err(Error::ManagedInvalidInput),
        (true, Some(value)) => {
            let kind =
                catalog::SessionKind::from_proto(value).ok_or(Error::ManagedInvalidInput)?;
            match (kind, has_agent) {
                (catalog::SessionKind::Agent, true)
                | (catalog::SessionKind::Shell | catalog::SessionKind::Command, false) => {
                    Ok(Some(kind))
                }
                _ => Err(Error::ManagedInvalidInput),
            }
        }
    }
}

/// True resumes the same writer; false acquires a new attachment after a fenced takeover.
fn attach_decision(
    policy: Policy,
    held: u64,
    held_attachment: &str,
    presented: u64,
    presented_attachment: &str,
    takeover: bool,
    same_connection: bool,
    occupied: bool,
) -> Result<bool, Error> {
    if policy != Policy::Guarded {
        return Err(Error::ManagedFeatureUnavailable);
    }
    let exact = presented == held
        && !presented_attachment.is_empty()
        && presented_attachment == held_attachment;
    if exact && (same_connection || !occupied) {
        return Ok(true);
    }
    if takeover {
        // Takeover must fence the current epoch; a fresh or stale observation cannot acquire.
        if presented == 0 {
            return Err(Error::ManagedConflict);
        }
        if presented != held {
            return Err(Error::ManagedStaleAttachment);
        }
        if !presented_attachment.is_empty() && presented_attachment != held_attachment {
            return Err(Error::ManagedStaleAttachment);
        }
        return Ok(false);
    }
    // A detached guarded run has no writer; first attach acquires rather than steals.
    if !occupied && !same_connection {
        return Ok(false);
    }
    if exact && occupied {
        return Err(Error::ManagedConflict);
    }
    Err(if presented == 0 {
        Error::ManagedConflict
    } else {
        Error::ManagedStaleAttachment
    })
}

/// Legacy connections use only their admission; guarded controls must carry the exact writer tuple.
fn holds_attachment(
    session: &Session,
    fence: &ManagedFence,
    request: &TerminalControl,
) -> bool {
    session.connection.as_deref() == Some(fence.connection_id.as_str())
        && !request.attachment_id.is_empty()
        && request.attachment_id == session.attachment_id
        && request.attachment_generation == session.writer.attachment.load(Ordering::SeqCst)
}

fn may_control(session: &Session, fence: &ManagedFence, request: &TerminalControl) -> bool {
    if session.connection.as_deref() != Some(fence.connection_id.as_str()) {
        return false;
    }
    match session.policy {
        Policy::ConnectionOwned => true,
        Policy::Guarded => holds_attachment(session, fence, request),
    }
}

impl Session {
    fn hosted_shell(&self) -> bool {
        self.launch.session_kind == Some(TerminalSessionKind::ForegroundShell as i32)
    }

    fn matches_agent(&self, fence: &ManagedFence, name: &str) -> Result<bool, Error> {
        if self.service_id != fence.service_id || self.boot_id != fence.service_boot_id
            || (!fence.project_id.is_empty() && self.project_id != fence.project_id)
            || self.stop_requested
            || self.launch.session_kind != Some(TerminalSessionKind::ForegroundAgent as i32)
        {
            return Ok(false);
        }
        let Some(binding) = &self.binding else { return Ok(false) };
        binding.broker.agent_retention(&binding.terminal, &self.run_id, name, None)
            .map_err(|_| Error::ManagedUnavailable)
    }
}

fn finalize_workload(session: &mut Session) -> bool {
    session.pending_foreground = None;
    let changed = session.workload.take().is_some();
    if changed {
        session.retain_on_loss = false;
        session.label = None;
        if session.hosted_shell() {
            session.stop_requested = false;
            session.stop_started = None;
            session.stop_escalated = false;
        }
        #[cfg(unix)]
        {
            session.kept_owner = None;
        }
    }
    changed
}

fn settle_pending_hosted_job(
    session: &mut Session,
    workload_seq: &AtomicU64,
    workload_revision: &AtomicU64,
) {
    if !session.hosted_shell() || session.workload.is_some() {
        return;
    }
    let Some((job, _)) = session.pending_foreground.take() else {
        return;
    };
    let seq = workload_seq.fetch_add(1, Ordering::AcqRel).saturating_add(1);
    if let Some(workload) = new_hosted_workload(session, job, seq) {
        session.workload = Some(workload);
        session.retain_on_loss = false;
        #[cfg(unix)]
        {
            session.kept_owner = None;
        }
        workload_revision.fetch_add(1, Ordering::AcqRel);
    }
}

fn new_hosted_workload(
    session: &mut Session,
    job: guests::NativeForeground,
    seq: u64,
) -> Option<Workload> {
    let generation = session
        .workload_counter
        .checked_add(1)
        .filter(|generation| *generation > 0)?;
    session.workload_counter = generation;
    session.retain_on_loss = false;
    session.label = None;
    session.stop_requested = false;
    session.stop_started = None;
    session.stop_escalated = false;
    #[cfg(unix)]
    {
        session.kept_owner = None;
    }
    Some(Workload {
        id: Uuid::new_v4().to_string(),
        generation,
        program: job.program.clone(),
        label: None,
        alias: None,
        retained: false,
        degraded: false,
        logs_available: false,
        seq,
        observed_ms: unix_ms(),
        native: Some(job),
    })
}

/// Observe a session's live workload. Only a confirmed exit removes its policy.
fn refresh_session_workload(
    session: &mut Session,
    suppressed: &HashSet<u32>,
    workload_seq: &AtomicU64,
    workload_revision: &AtomicU64,
) -> bool {
    if session.policy != Policy::Guarded {
        return false;
    }
    let mut changed = false;
    if session.hosted_shell() {
        let exited = session.pty.exit_code().ok().flatten().is_some()
            && !session.pty.is_active().unwrap_or(true);
        if exited {
            session.observation_degraded = false;
            session.pending_foreground = None;
            if finalize_workload(session) {
                workload_revision.fetch_add(1, Ordering::AcqRel);
                changed = true;
            }
            return changed;
        }
        if session.stop_requested {
            // Still observe after a stop request so confirmed exit clears the row.
        }
        match guests::observe_foreground(&session.pty, suppressed) {
            guests::ForegroundObservation::Idle => {
                session.observation_degraded = false;
                session.pending_foreground = None;
                match session.workload.as_ref() {
                    None => {}
                    Some(workload) => {
                        let transport_group = workload
                            .native
                            .as_ref()
                            .is_some_and(|native| suppressed.contains(&native.group));
                        let presence = workload
                            .native
                            .as_ref()
                            .map_or(guests::NativePresence::Unknown, guests::native_presence);
                        if transport_group || presence == guests::NativePresence::Gone {
                            finalize_workload(session);
                            workload_revision.fetch_add(1, Ordering::AcqRel);
                            changed = true;
                        } else if let Some(workload) = session.workload.as_mut() {
                            if !workload.degraded {
                                workload.degraded = true;
                                workload_revision.fetch_add(1, Ordering::AcqRel);
                                changed = true;
                            }
                        }
                    }
                }
            }
            guests::ForegroundObservation::Job(job) => {
                session.observation_degraded = false;
                let same = session
                    .workload
                    .as_ref()
                    .and_then(|workload| workload.native.as_ref())
                    .is_some_and(|old| same_native(old, &job));
                if same {
                    session.pending_foreground = None;
                    if let Some(workload) = session.workload.as_mut() {
                        let mut updated = false;
                        if workload.degraded {
                            workload.degraded = false;
                            workload.observed_ms = unix_ms();
                            updated = true;
                        }
                        if workload.program != job.program && workload.label.is_none() {
                            workload.program = job.program.clone();
                            updated = true;
                        }
                        workload.native = Some(job);
                        if updated {
                            workload_revision.fetch_add(1, Ordering::AcqRel);
                            changed = true;
                        }
                    }
                } else {
                    let previous_live = session
                        .workload
                        .as_ref()
                        .and_then(|workload| workload.native.as_ref())
                        .map_or(true, |old| {
                            guests::native_presence(old) == guests::NativePresence::Gone
                        });
                    if previous_live {
                        let settled = match hosted_settle_duration(&job.program) {
                            None => {
                                session.pending_foreground = None;
                                true
                            }
                            Some(duration) => match session.pending_foreground.as_ref() {
                                Some((pending, since)) if same_native(pending, &job) => {
                                    since.elapsed() >= duration
                                }
                                _ => {
                                    session.pending_foreground =
                                        Some((job.clone(), Instant::now()));
                                    false
                                }
                            },
                        };
                        if settled {
                            session.pending_foreground = None;
                            let seq = workload_seq.fetch_add(1, Ordering::AcqRel).saturating_add(1);
                            if let Some(workload) = new_hosted_workload(session, job, seq) {
                                session.workload = Some(workload);
                                session.retain_on_loss = false;
                                #[cfg(unix)]
                                {
                                    session.kept_owner = None;
                                }
                                workload_revision.fetch_add(1, Ordering::AcqRel);
                                changed = true;
                            }
                        }
                    } else {
                        session.pending_foreground = None;
                        if let Some(workload) = session.workload.as_mut() {
                            if !workload.degraded {
                                workload.degraded = true;
                                workload_revision.fetch_add(1, Ordering::AcqRel);
                                changed = true;
                            }
                        }
                    }
                }
            }
            guests::ForegroundObservation::Unavailable => {
                session.pending_foreground = None;
                if !session.observation_degraded {
                    session.observation_degraded = true;
                    changed = true;
                }
                if let Some(workload) = session.workload.as_mut() {
                    if !workload.degraded {
                        workload.degraded = true;
                        workload_revision.fetch_add(1, Ordering::AcqRel);
                        changed = true;
                    }
                }
            }
            guests::ForegroundObservation::Unsupported => {
                session.pending_foreground = None;
                if !session.observation_degraded {
                    session.observation_degraded = true;
                    changed = true;
                }
                if let Some(workload) = session.workload.as_mut() {
                    if !workload.degraded {
                        workload.degraded = true;
                        workload_revision.fetch_add(1, Ordering::AcqRel);
                        changed = true;
                    }
                }
            }
        }
        return changed;
    }
    match session.pty.is_active() {
        Ok(false) => {
            if session.pty.exit_code().ok().flatten().is_some() {
                if finalize_workload(session) {
                    workload_revision.fetch_add(1, Ordering::AcqRel);
                    changed = true;
                }
            } else if let Some(workload) = session.workload.as_mut() {
                if !workload.degraded {
                    workload.degraded = true;
                    workload_revision.fetch_add(1, Ordering::AcqRel);
                    changed = true;
                }
            }
        }
        Ok(true) => {
            if let Some(workload) = session.workload.as_mut() {
                if workload.degraded {
                    workload.degraded = false;
                    workload.observed_ms = unix_ms();
                    workload_revision.fetch_add(1, Ordering::AcqRel);
                    changed = true;
                }
            }
        }
        Err(_) => {
            if let Some(workload) = session.workload.as_mut() {
                if !workload.degraded {
                    workload.degraded = true;
                    workload_revision.fetch_add(1, Ordering::AcqRel);
                    changed = true;
                }
            }
        }
    }
    changed
}

/// Allow in-flight exit acknowledgement after the writer drains final output.
fn retain_session(session: &mut Session, now: Instant) -> bool {
    let owned = session.pty.is_active().unwrap_or(true);
    if !owned {
        session.revoked.store(true, Ordering::Release);
        session.input.take();
        if let Some(signal) = session.wake_signal.take() {
            let _ = signal.send(());
        }
        session.binding.take();
    }
    let Ok(output) = session.output.try_lock() else {
        return true;
    };
    let closed = output.closed;
    if !owned && closed && session.connection.is_none() {
        if session.policy != Policy::Guarded {
            return false;
        }
        match session.ended_at {
            None => session.ended_at = Some(now),
            Some(ended) if session.end_reported && now.saturating_duration_since(ended) >= ENDED_RETENTION => return false,
            Some(_) => {}
        }
    } else {
        session.ended_at = None;
    }
    session.connection.is_some() || owned || !closed || session.ended_at.is_some()
}

fn ended_session(session: &mut Session) -> Option<Instant> {
    if session.policy != Policy::Guarded {
        return None;
    }
    if !session.end_reported {
        return None;
    }
    let ended = session.ended_at?;
    (session.connection.is_none()
        && !session.pty.is_active().unwrap_or(true)
        && session.output.try_lock().is_ok_and(|output| output.closed))
    .then_some(ended)
}

/// Expire retention normally; at admission pressure, evict oldest ended output first.
fn prune_sessions(sessions: &mut BTreeMap<String, Owner>, now: Instant, under_pressure: impl Fn(usize) -> bool) {
    sessions.retain(|_, owner| {
        // A control request can hold the owner after releasing the registry.
        if Arc::strong_count(owner) > 1 {
            return true;
        }
        let Ok(mut session) = owner.try_lock() else {
            return true;
        };
        retain_session(&mut session, now)
    });
    if !under_pressure(sessions.len()) {
        return;
    }
    let mut ended: Vec<_> = sessions
        .iter()
        .filter_map(|(id, owner)| {
            if Arc::strong_count(owner) > 1 {
                return None;
            }
            let mut session = owner.try_lock().ok()?;
            ended_session(&mut session).map(|ended| (ended, id.clone()))
        })
        .collect();
    ended.sort_by_key(|(ended, _)| *ended);
    for (_, id) in ended {
        if !under_pressure(sessions.len()) {
            break;
        }
        sessions.remove(&id);
    }
}

#[derive(Clone)]
pub(super) enum WorkloadProjection {
    Live(AccountCatalogRow),
    Hidden { session_id: String, run_id: String },
    Busy { session_id: String, row: Option<AccountCatalogRow> },
}

impl Terminals {
    pub(super) fn register_peer(&self, connection: &str, peer_pid: u32) {
        if peer_pid > 1 {
            if let Ok(mut peers) = self.peers.lock() {
                peers.insert(connection.to_owned(), peer_pid);
            }
        }
    }

    pub(super) fn unregister_peer(&self, connection: &str) {
        if let Ok(mut peers) = self.peers.lock() {
            peers.remove(connection);
        }
    }

    fn suppressed_peers(&self) -> HashSet<u32> {
        self.peers
            .lock()
            .map(|peers| peers.values().copied().collect())
            .unwrap_or_default()
    }

    pub(super) fn set_session_scope(&self, session_id: &str, scope: &str) {
        let Ok(owners) = self.owners.lock() else {
            return;
        };
        let Some(owner) = owners.get(session_id) else {
            return;
        };
        let Ok(mut session) = owner.lock() else {
            return;
        };
        if session.scope_id.is_empty() && !scope.is_empty() {
            session.scope_id = scope.chars().take(32).collect();
        }
    }

    pub(super) fn workload_revision(&self) -> u64 {
        self.workload_revision.load(Ordering::Acquire)
    }

    fn workload_row(session: &Session, workload: &Workload) -> AccountCatalogRow {
        let state = if workload.degraded { "unknown" } else { "live" };
        AccountCatalogRow {
            session_id: session.launch.session_id.clone(),
            run_id: session.run_id.clone(),
            project_id: session.project_id.clone(),
            kind: launch_kind_name(session.launch.session_kind).into(),
            policy: "guarded".into(),
            label: workload.label.clone(),
            state: state.into(),
            created_seq: workload.seq,
            mru_seq: workload.seq,
            observed_ms: workload.observed_ms,
            exit_status: None,
            attachment_generation: session.writer.attachment.load(Ordering::SeqCst),
            writer_attached: (!workload.degraded).then_some(session.connection.is_some()),
            program: Some(workload.program.clone()),
            workload_id: Some(workload.id.clone()),
            workload_generation: workload.generation,
            retained: (!workload.degraded).then_some(workload.retained),
            agent_alias: workload.alias.clone(),
            logs_available: (!workload.degraded).then_some(workload.logs_available),
        }
    }

    fn workload_ack(session: &Session, workload: &Workload) -> CurrentGuardedSession {
        CurrentGuardedSession {
            session_id: session.launch.session_id.clone(),
            run_id: session.run_id.clone(),
            workload_id: Some(workload.id.clone()),
            workload_generation: workload.generation,
            retained: Some(workload.retained),
            writer_generation: session.writer.attachment.load(Ordering::SeqCst),
            writer_attached: Some(session.connection.is_some()),
        }
    }

    fn scope_project_matches(filter_scope: &str, filter_project: &str, session: &Session) -> bool {
        (filter_scope.is_empty() || filter_scope == session.scope_id)
            && (filter_project.is_empty() || filter_project == session.project_id)
    }

    /// Refresh live work and return one projection per visible workload.
    pub(super) fn projections(
        &self,
        filter_scope: &str,
        filter_project: &str,
    ) -> Vec<WorkloadProjection> {
        let suppressed = self.suppressed_peers();
        let Ok(owners) = self.owners.lock() else {
            return Vec::new();
        };
        let present = owners.keys().cloned().collect::<BTreeSet<_>>();
        let mut rows = Vec::new();
        let mut snapshots = Vec::new();
        for (session_id, owner) in owners.iter() {
            let mut session = match owner.try_lock() {
                Ok(session) => session,
                Err(TryLockError::Poisoned(_)) => {
                    continue;
                }
                Err(TryLockError::WouldBlock) => {
                    // Keep the verified row identity visible while its snapshot is
                    // unavailable; never fabricate a fresh live proof or target.
                    let row = self.workload_rows.lock().ok()
                        .and_then(|rows| rows.get(session_id).cloned())
                        .map(|mut row| {
                            row.state = "unknown".into();
                            row.writer_attached = None;
                            row.retained = None;
                            row.logs_available = None;
                            row
                        });
                    rows.push(WorkloadProjection::Busy {
                        session_id: session_id.clone(),
                        row,
                    });
                    continue;
                }
            };
            if session.policy != Policy::Guarded {
                snapshots.push((session_id.clone(), None));
                continue;
            }
            refresh_session_workload(
                &mut session,
                &suppressed,
                &self.workload_seq,
                &self.workload_revision,
            );
            Self::advance_disconnected_workload(&mut session);
            if let Some(workload) = session.workload.as_ref() {
                let row = Self::workload_row(&session, workload);
                snapshots.push((session_id.clone(), Some(row.clone())));
                if Self::scope_project_matches(filter_scope, filter_project, &session) {
                    rows.push(WorkloadProjection::Live(row));
                }
            } else {
                snapshots.push((session_id.clone(), None));
                if Self::scope_project_matches(filter_scope, filter_project, &session) {
                    rows.push(WorkloadProjection::Hidden {
                        session_id: session.launch.session_id.clone(),
                        run_id: session.run_id.clone(),
                    });
                }
            }
        }
        drop(owners);
        if let Ok(mut cached) = self.workload_rows.lock() {
            for (session_id, row) in snapshots {
                if let Some(row) = row {
                    cached.insert(session_id, row);
                } else {
                    cached.remove(&session_id);
                }
            }
            cached.retain(|session_id, _| present.contains(session_id));
        }
        rows
    }

    fn advance_disconnected_workload(session: &mut Session) {
        if session.hosted_shell() && session.connection.is_none() && !session.stop_requested {
            match session.workload.as_ref() {
                Some(workload) if !workload.degraded && !workload.retained => {
                    if session.stop_process().unwrap_or(false) {
                        session.stop_requested = true;
                        session.stop_started.get_or_insert_with(Instant::now);
                    }
                }
                Some(_) => {}
                None if !session.observation_degraded => {
                    if session.retire_host().unwrap_or(false) {
                        session.stop_requested = true;
                        session.stop_started.get_or_insert_with(Instant::now);
                    }
                }
                None => {}
            }
        }
        if !session.stop_requested || session.stop_escalated {
            return;
        }
        let Some(started) = session.stop_started else { return };
        if started.elapsed() < STOP_GRACE {
            return;
        }
        if session.hosted_shell()
            && session.connection.is_none()
            && !session.observation_degraded
            && session.workload.is_none()
        {
            // Interactive shells can ignore SIGTERM; only force a detached idle host.
            if session.pty.is_active().unwrap_or(false) && session.pty.force_stop().is_ok() {
                session.stop_escalated = true;
            }
            return;
        }
        #[cfg(unix)]
        {
            if session.hosted_shell() {
                let Some(workload) = session.workload.as_ref().filter(|workload| !workload.degraded) else {
                    return;
                };
                let Some(native) = workload.native.as_ref() else { return };
                if guests::native_presence(native) != guests::NativePresence::Present {
                    return;
                }
                if session.pty.foreground_group().ok() != Some(native.group) {
                    return;
                }
                if session.pty.terminate_foreground_group(native.group, libc::SIGKILL).is_ok() {
                    session.stop_escalated = true;
                }
            } else if session.pty.is_active().unwrap_or(false) && session.pty.force_stop().is_ok() {
                session.stop_escalated = true;
            }
        }
        #[cfg(not(unix))]
        {
            if !session.hosted_shell()
                && session.pty.is_active().unwrap_or(false)
                && session.pty.force_stop().is_ok()
            {
                session.stop_escalated = true;
            }
        }
    }

    fn valid_agent_name(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= 64
            && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    }

    /// Apply a retention transition to an already validated live workload.
    fn apply_retention(
        session: &mut Session,
        keep: Option<bool>,
        alias: Option<&str>,
        workload_revision: &AtomicU64,
    ) -> Result<(), Error> {
        let Some(workload) = session.workload.as_ref() else {
            return Err(Error::ManagedNotFound);
        };
        if workload.degraded {
            return Err(Error::ManagedConflict);
        }
        match keep {
            None if !workload.retained => return Err(Error::ManagedConflict),
            Some(false) if session.connection.is_none() => return Err(Error::ManagedConflict),
            Some(true) if session.connection.is_none() && !workload.retained => {
                return Err(Error::ManagedConflict);
            }
            _ => {}
        }
        if session.stop_requested && keep.is_some() {
            return Err(Error::ManagedConflict);
        }
        let mut changed = false;
        if let Some(keep) = keep {
            if workload.retained != keep {
                if let Some(workload) = session.workload.as_mut() {
                    workload.retained = keep;
                }
                changed = true;
            }
            session.retain_on_loss = keep;
            if !keep {
                #[cfg(unix)]
                {
                    session.kept_owner = None;
                }
            }
        }
        if let Some(alias) = alias {
            if session.workload.as_ref().and_then(|workload| workload.alias.as_deref()) != Some(alias) {
                if let Some(workload) = session.workload.as_mut() {
                    workload.alias = Some(alias.to_owned());
                }
                changed = true;
            }
        }
        if changed {
            workload_revision.fetch_add(1, Ordering::AcqRel);
        }
        Ok(())
    }

    fn workload_matches_target(
        session: &Session,
        workload: &Workload,
        target: &WorkloadTarget,
    ) -> Result<(), Error> {
        match target.workload_id.as_deref() {
            Some(id) if workload.id == id && workload.generation == target.workload_generation => Ok(()),
            Some(_) => Err(Error::ManagedStaleAttachment),
            None if !session.hosted_shell() && workload.id == session.launch.session_id => Ok(()),
            None => Err(Error::ManagedStaleAttachment),
        }
    }

    pub(super) fn set_workload_retention(
        &self,
        fence: &ManagedFence,
        target: &WorkloadTarget,
        keep: Option<bool>,
        writer_generation: u64,
        alias: Option<&str>,
    ) -> Result<CurrentGuardedSession, Error> {
        if let Some(alias) = alias {
            if !Self::valid_agent_name(alias) {
                return Err(Error::ManagedInvalidInput);
            }
        }
        let suppressed = self.suppressed_peers();
        let owner = lock(&self.owners)?
            .get(&target.session_id)
            .cloned()
            .ok_or(Error::ManagedNotFound)?;
        let mut session = lock(&owner)?;
        if session.service_id != fence.service_id
            || session.boot_id != fence.service_boot_id
            || (!fence.project_id.is_empty() && session.project_id != fence.project_id)
            || session.policy != Policy::Guarded
        {
            return Err(Error::ManagedNotFound);
        }
        if session.run_id != target.run_id {
            return Err(Error::ManagedStaleAttachment);
        }
        refresh_session_workload(
            &mut session,
            &suppressed,
            &self.workload_seq,
            &self.workload_revision,
        );
        if writer_generation > 0
            && session.writer.attachment.load(Ordering::SeqCst) != writer_generation
        {
            return Err(Error::ManagedStaleAttachment);
        }
        let workload = session.workload.as_ref().ok_or(Error::ManagedNotFound)?;
        Self::workload_matches_target(&session, workload, target)?;
        Self::apply_retention(&mut session, keep, alias, &self.workload_revision)?;
        let workload = session.workload.as_ref().ok_or(Error::ManagedNotFound)?;
        Ok(Self::workload_ack(&session, workload))
    }

    pub(super) fn rename_workload(
        &self,
        fence: &ManagedFence,
        target: &WorkloadTarget,
        label: &str,
    ) -> Result<AccountCatalogRow, Error> {
        if label.trim().is_empty() || !valid_label(Some(label)) {
            return Err(Error::ManagedInvalidInput);
        }
        let suppressed = self.suppressed_peers();
        let owner = lock(&self.owners)?
            .get(&target.session_id)
            .cloned()
            .ok_or(Error::ManagedNotFound)?;
        let mut session = lock(&owner)?;
        if session.service_id != fence.service_id
            || session.boot_id != fence.service_boot_id
            || (!fence.project_id.is_empty() && session.project_id != fence.project_id)
            || session.policy != Policy::Guarded
        {
            return Err(Error::ManagedNotFound);
        }
        if session.run_id != target.run_id {
            return Err(Error::ManagedStaleAttachment);
        }
        refresh_session_workload(
            &mut session,
            &suppressed,
            &self.workload_seq,
            &self.workload_revision,
        );
        let workload = session.workload.as_ref().ok_or(Error::ManagedNotFound)?;
        Self::workload_matches_target(&session, workload, target)?;
        if workload.degraded {
            return Err(Error::ManagedConflict);
        }
        let changed = workload.label.as_deref() != Some(label);
        if changed {
            if let Some(workload) = session.workload.as_mut() {
                workload.label = Some(label.to_owned());
            }
            session.label = Some(label.to_owned());
            self.workload_revision.fetch_add(1, Ordering::AcqRel);
        }
        let workload = session.workload.as_ref().ok_or(Error::ManagedNotFound)?;
        Ok(Self::workload_row(&session, workload))
    }

    pub(super) fn launch(
        &self,
        request: TerminalLaunch,
        fence: &ManagedFence,
        root: &Path,
        tasks: &tasks::Projects,
        allow_working_directory: bool,
        catalog_enabled: bool,
        reserve: impl Fn(&str, bool) -> Result<(), Error>,
    ) -> Result<TerminalState, Error> {
        if !valid_id(&request.session_id) {
            return Err(Error::ManagedInvalidInput);
        }
        if !valid_label(request.label.as_deref())
            || (request.label.is_some() && !request.guarded)
        {
            return Err(Error::ManagedInvalidInput);
        }
        if request.agent_program.as_ref().is_some_and(|program| {
            program.is_empty()
                || program.len() > 64
                || program == crate::OPERATOR_PROGRAM
                || !program
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        }) {
            return Err(Error::ManagedInvalidInput);
        }
        launch_kind(
            request.guarded,
            request.session_kind,
            request.agent_program.is_some(),
        )?;
        let size = dimensions(request.columns, request.rows)?;
        let reconcile = |sessions: &BTreeMap<String, Owner>| -> Result<Option<TerminalState>, Error> {
            if let Some(owner) = sessions.get(&request.session_id) {
                let mut session = lock(owner)?;
                let original = &session.launch;
                if session.service_id != fence.service_id
                    || session.boot_id != fence.service_boot_id
                    || session.project_id != fence.project_id
                    || original.executable != request.executable
                    || original.arguments != request.arguments
                    || original.columns != request.columns
                    || original.rows != request.rows
                    || original.agent_program != request.agent_program
                    || original.working_directory != request.working_directory
                    || original.guarded != request.guarded
                    || original.label != request.label
                    || original.session_kind != request.session_kind
                {
                    return Err(Error::ManagedConflict);
                }
                if session.connection.as_deref() != Some(&fence.connection_id) {
                    return Err(Error::ManagedStaleAttachment);
                }
                // Relaunch reconciles only the original connection; adoption goes through attach.
                return session.state(fence, None, None).map(Some);
            }
            if sessions.len() >= MAX_SESSIONS {
                return Err(Error::ManagedCapacityExceeded);
            }
            Ok(None)
        };
        {
            let mut sessions = lock(&self.owners)?;
            prune_sessions(&mut sessions, Instant::now(), |count| count >= MAX_SESSIONS);
            if let Some(state) = reconcile(&sessions)? { return Ok(state); }
        }
        if request.working_directory.is_some() && !allow_working_directory {
            return Err(Error::ManagedFeatureUnavailable);
        }
        let working_directory = match request.working_directory.as_deref() {
            Some(directory) if directory.len() <= 4096 && !directory.contains('\0')
                && Path::new(directory).is_absolute() => {
                let directory = Path::new(directory).canonicalize().map_err(path_error)?;
                if !directory.is_dir() { return Err(Error::ManagedInvalidInput); }
                if is_foreground(request.session_kind)
                    && crate::project_root(&directory).map_err(|_| Error::ManagedInvalidInput)?
                        != crate::project_root(root).map_err(|_| Error::ManagedInvalidInput)? {
                    return Err(Error::ManagedPermissionDenied);
                }
                directory
            }
            Some(_) => return Err(Error::ManagedInvalidInput),
            None => root.to_owned(),
        };
        if request.agent_program.is_some() {
            let executable = Path::new(&request.executable);
            if !executable.is_absolute() || request.executable.len() > 4096
                || request.executable.contains('\0') || request.arguments.len() > 61 {
                return Err(Error::ManagedInvalidInput);
            }
        }
        let screen_extent = request.agent_program.is_some().then_some(size);
        let requested_bytes = if request.guarded { GuardedBuffers::charge(screen_extent) } else { 0 };
        if requested_bytes > GUARDED_BUFFER_BUDGET {
            return Err(Error::ManagedCapacityExceeded);
        }
        let (_slot, guarded_buffers) = {
            let mut sessions = lock(&self.owners)?;
            let mut pending = lock(&self.pending_launches)?;
            if sessions.contains_key(&request.session_id) {
                if let Some(state) = reconcile(&sessions)? { return Ok(state); }
            }
            if pending.contains(&request.session_id) {
                return Err(Error::ManagedConflict);
            }
            prune_sessions(&mut sessions, Instant::now(), |count| {
                count + pending.len() >= MAX_SESSIONS
                    || self.guarded_buffers.load(Ordering::Acquire) + requested_bytes > GUARDED_BUFFER_BUDGET
            });
            if sessions.len() + pending.len() >= MAX_SESSIONS {
                return Err(Error::ManagedCapacityExceeded);
            }
            let guarded_buffers = request.guarded.then(|| {
                GuardedBuffers::new(self.guarded_buffers.clone(), screen_extent)
            }).transpose()?;
            pending.insert(request.session_id.clone());
            (LaunchSlot {
                pending: &self.pending_launches,
                session_id: request.session_id.clone(),
            }, guarded_buffers)
        };
        if let Some(program) = &request.agent_program {
            tasks.prepare_agent(program, Path::new(&request.executable))?;
        }
        let run_id = Uuid::new_v4().to_string();
        let binding = request
            .agent_program
            .as_deref()
            .map(|program| tasks.bind_run(fence, root, &request.session_id, &run_id, program))
            .transpose()?;
        let (executable, arguments) = if let Some(program) = &request.agent_program {
            let vendor = Path::new(&request.executable);
            if !vendor.is_absolute()
                || request.executable.len() > 4096
                || request.executable.contains('\0')
                || request.arguments.len() > 61
            {
                return Err(Error::ManagedInvalidInput);
            }
            let executable = std::env::current_exe().map_err(path_error)?;
            let mut arguments = vec![
                "--bound-agent".into(),
                program.clone(),
                request.executable.clone(),
            ];
            arguments.extend(request.arguments.iter().cloned());
            (executable, arguments)
        } else {
            (
                PathBuf::from(&request.executable),
                request.arguments.clone(),
            )
        };
        reserve(&run_id, true)?;
        let pty = match NativePty::spawn_with_environment(
            &executable,
            &arguments,
            &working_directory,
            size,
            binding
                .as_ref()
                .map_or(&[], |binding| binding.environment.as_slice()),
        ) {
            Ok(pty) => pty,
            Err(error) => {
                reserve(&run_id, false)?;
                return Err(path_error(error));
            }
        };
        let mut reader = pty.reader.try_clone().map_err(path_error)?;
        let mut writer = pty.writer.try_clone().map_err(path_error)?;
        let output = Arc::new(Mutex::new(Output {
            screen: binding.as_ref().map(|_| {
                crate::screen_detection::native::NativeScreen::new(size.rows, size.columns)
            }),
            guarded_buffers,
            ..Default::default()
        }));
        let revoked = Arc::new(AtomicBool::new(false));
        let writer_fence = Arc::new(WriteFence::default());
        let ledger = Arc::new(Mutex::new(InputLedger::default()));
        let (input, receiver) = mpsc::sync_channel::<NativeInput>(16);
        let failed = Arc::new(AtomicBool::new(false));
        let collected = output.clone();
        let wake_signal = (request.guarded && binding.is_some() && tokio::runtime::Handle::try_current().is_ok())
            .then(|| tokio::sync::watch::channel(()).0);
        let output_signal = wake_signal.clone();
        let observed = binding.as_ref().map(|binding| (binding.broker.clone(), binding.terminal.clone()));
        std::thread::spawn(move || {
            let mut buffer = [0; 8192];
            loop {
                let count = match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => count,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                if let Some((broker, terminal)) = &observed { broker.output(terminal); }
                {
                    let Ok(mut output) = collected.lock() else { return; };
                    if output.append(&buffer[..count]).is_err() { break; }
                }
                if let Some((broker, terminal)) = &observed { broker.output(terminal); }
                if let Some(signal) = &output_signal { let _ = signal.send(()); }
            }
            if let Ok(mut output) = collected.lock() {
                output.closed = true;
            }
        });
        if let Some(binding) = &binding {
            let broker = binding.broker.clone();
            let terminal = binding.terminal.clone();
            let output = output.clone();
            let stopped = revoked.clone();
            let input = input.clone();
            let guarded = wake_signal.is_some();
            let changes = guarded.then(|| broker.native_changes(&terminal));
            let mut sampled: Option<crate::transport::ScreenContext> = None;
            let mut delivery: Option<(crate::transport::Wake, bool)> = None;
            let mut advance = move || {
                if stopped.load(Ordering::Acquire) { return None; }
                let context = broker.screen_context(&terminal)?;
                let mut delay = WAKE_RECONCILE;
                if !sampled.as_ref().is_some_and(|previous| context.same_screen(previous)) {
                    let until_quiet = Duration::from_millis(700).saturating_sub(context.quiet());
                    if !until_quiet.is_zero() { delay = delay.min(until_quiet); }
                    let activity = output.lock().ok().and_then(|output| {
                        output.screen.as_ref()?.activity(&context)
                    });
                    if let Some(activity) = activity {
                        if broker.observe_screen(&terminal, &context, activity) { sampled = Some(context); }
                    }
                }
                if let Some((wake, paste)) = delivery.take() {
                    if !broker.wake_valid(&wake) { broker.finish_wake(&wake, false); return Some(WAKE_PACING); }
                    let bytes = if paste {
                        let text = format!("Warpai peer work is waiting (message {}). Call warp_agent_inbox, process this message or task, and acknowledge it through MCP. Before ending your turn, call warp_agent_ready.", wake.message_id);
                        if output.lock().is_ok_and(|output| output.screen.as_ref()
                            .is_some_and(|screen| screen.bracketed_paste())) {
                            [b"\x1b[200~".as_slice(), text.as_bytes(), b"\x1b[201~".as_slice()].concat()
                        } else { text.into_bytes() }
                    } else { b"\r".to_vec() };
                    if input.try_send(NativeInput::Peer { wake: wake.clone(), bytes, submit: !paste }).is_err() {
                        broker.finish_wake(&wake, false);
                    } else if paste { delivery = Some((wake, false)); }
                    return Some(WAKE_PACING);
                }
                let wake = if guarded {
                    broker.native_wake(&terminal)
                } else {
                    broker.wakeups().into_iter().find(|wake| wake.terminal == terminal)
                };
                if let Some(wake) = wake {
                    if Uuid::parse_str(&wake.message_id).is_err() || !broker.claim_wake(&wake) { return Some(WAKE_PACING); }
                    if broker.discard_native_draft(&wake)
                        && input.try_send(NativeInput::Peer { wake: wake.clone(), bytes: b"\x03".to_vec(), submit: false }).is_err() {
                        broker.finish_wake(&wake, false);
                    } else { delivery = Some((wake, true)); }
                    return Some(WAKE_PACING);
                }
                if !guarded { return Some(WAKE_PACING); }
                Some(delay.min(broker.native_wake_delay(&terminal).unwrap_or(WAKE_RECONCILE)))
            };
            if let (Some(changes), Some(signal)) = (changes, wake_signal.clone()) {
                tokio::spawn(drive_guarded_wakes(changes, signal.subscribe(), advance));
            } else {
                std::thread::spawn(move || loop {
                    std::thread::sleep(WAKE_PACING);
                    if advance().is_none() { break; }
                });
            }
        }
        let write_revoked = revoked.clone();
        let write_failed = failed.clone();
        let write_writer = writer_fence.clone();
        let write_ledger = ledger.clone();
        let write_binding = binding.as_ref().map(|binding| binding.broker.clone());
        std::thread::spawn(move || {
            while let Ok(input) = receiver.recv() {
                if write_revoked.load(Ordering::Acquire) || write_failed.load(Ordering::Acquire) {
                    match input {
                        NativeInput::User { attachment, sequence, .. } => {
                            if let Ok(mut ledger) = write_ledger.lock() {
                                ledger.cancel(attachment, sequence);
                            }
                        }
                        NativeInput::Peer { wake, .. } => {
                            if let Some(broker) = &write_binding {
                                broker.finish_wake(&wake, false);
                            }
                        }
                    }
                    continue;
                }
                let (bytes, delivery, user) = match input {
                    // Input queued by an attachment that has since been replaced never reaches the PTY.
                    NativeInput::User { attachment, epoch, sequence, bytes } => {
                        (bytes, None, Some((attachment, epoch, sequence)))
                    }
                    NativeInput::Peer { wake, bytes, submit } => {
                        let Some(broker) = &write_binding else { continue; };
                        if !broker.wake_valid(&wake) { broker.finish_wake(&wake, false); continue; }
                        (bytes, Some((wake, submit)), None)
                    }
                };
                let gate = match user {
                    Some((attachment, epoch, sequence)) => {
                        let Ok(gate) = write_writer.gate.lock() else {
                            if let Ok(mut ledger) = write_ledger.lock() { ledger.fail_pending(); }
                            write_failed.store(true, Ordering::Release);
                            continue;
                        };
                        if write_writer.epoch.load(Ordering::SeqCst) != epoch {
                            if let Ok(mut ledger) = write_ledger.lock() { ledger.cancel(attachment, sequence); }
                            continue;
                        }
                        let queued = match write_ledger.lock() {
                            Ok(mut ledger) => ledger.mark_writing(attachment, sequence),
                            Err(_) => {
                                write_failed.store(true, Ordering::Release);
                                continue;
                            }
                        };
                        if !queued { continue; }
                        Some(gate)
                    }
                    None => None,
                };
                let (written, end) = write_counted(&mut writer, &bytes, || match user {
                    Some((_, epoch, _)) => write_writer.epoch.load(Ordering::SeqCst) != epoch,
                    None => write_revoked.load(Ordering::Acquire) || write_failed.load(Ordering::Acquire),
                });
                // A failed flush means the bytes may have reached the PTY; keep them unknown.
                let (outcome, io_failed) = match end {
                    Ok(WriteEnd::Complete) => {
                        let flush_failed = writer.flush().is_err();
                        (if flush_failed { InputState::Unknown } else { InputState::Written }, flush_failed)
                    }
                    Ok(WriteEnd::Cancelled) => (
                        if written == 0 { InputState::Cancelled } else { InputState::Unknown },
                        false,
                    ),
                    Err(_) => (InputState::Failed, true),
                };
                let success = outcome == InputState::Written;
                if let Some((attachment, _, sequence)) = user {
                    if let Ok(mut ledger) = write_ledger.lock() {
                        ledger.finish(attachment, sequence, written, outcome);
                    } else {
                        write_failed.store(true, Ordering::Release);
                    }
                }
                drop(gate);
                if let (Some(broker), Some((wake, submit))) = (&write_binding, delivery) {
                    if submit || !success { broker.finish_wake(&wake, success && submit); }
                }
                if io_failed {
                    if let Ok(mut ledger) = write_ledger.lock() { ledger.fail_pending(); }
                    write_failed.store(true, Ordering::Release);
                }
            }
        });
        let policy = if request.guarded {
            Policy::Guarded
        } else {
            Policy::ConnectionOwned
        };
        let label = request.label.clone();
        let hosted = request.session_kind == Some(TerminalSessionKind::ForegroundShell as i32);
        let mut session = Session {
            #[cfg(unix)]
            kept_owner: None,
            retain_on_loss: policy == Policy::Guarded,
            workload: None,
            workload_counter: 0,
            observation_degraded: false,
            pending_foreground: None,
            scope_id: String::new(),
            launch: request,
            guarded_root: (policy == Policy::Guarded).then(|| root.to_owned()),
            policy,
            label,
            run_id,
            binding,
            pty,
            output,
            wake_signal,
            input: Some(input),
            connection: Some(fence.connection_id.clone()),
            attachment_id: Uuid::new_v4().to_string(),
            writer: writer_fence,
            ledger,
            sequence: 0,
            last_resize: None,
            failed,
            revoked,
            stop_requested: false,
            stop_started: None,
            stop_escalated: false,
            ended_at: None,
            boot_id: fence.service_boot_id.clone(),
            service_id: fence.service_id.clone(),
            project_id: fence.project_id.clone(),
            end_reported: policy != Policy::Guarded || !catalog_enabled,
            catalog_generation: 0,
        };
        if policy == Policy::Guarded && !hosted {
            let seq = self.workload_seq.fetch_add(1, Ordering::AcqRel).saturating_add(1);
            let program = workload_program(&session.launch);
            let label = session.launch.label.clone();
            session.workload_counter = 1;
            session.workload = Some(Workload {
                id: session.launch.session_id.clone(),
                generation: 1,
                native: None,
                program,
                label,
                alias: None,
                retained: true,
                degraded: false,
                logs_available: true,
                seq,
                observed_ms: unix_ms(),
            });
            session.retain_on_loss = true;
        } else if hosted {
            session.retain_on_loss = false;
        }
        let state = session.state(fence, None, None)?;
        lock(&self.owners)?.insert(
            session.launch.session_id.clone(),
            Arc::new(Mutex::new(session)),
        );
        Ok(state)
    }

    pub(super) fn control(
        &self,
        request: TerminalControl,
        fence: &ManagedFence,
        allow_guarded: bool,
    ) -> Result<TerminalState, Error> {
        let owner = lock(&self.owners)?
            .get(&request.session_id)
            .cloned()
            .ok_or(Error::ManagedStaleAttachment)?;
        let mut session = lock(&owner)?;
        if session.service_id != fence.service_id
            || session.boot_id != fence.service_boot_id
            || session.project_id != fence.project_id
            || request.run_id != session.run_id
        {
            return Err(Error::ManagedStaleAttachment);
        }
        if session.policy == Policy::Guarded && !allow_guarded {
            return Err(Error::ManagedFeatureUnavailable);
        }
        let action =
            TerminalAction::try_from(request.action).map_err(|_| Error::ManagedInvalidInput)?;
        if action != TerminalAction::TerminalInput
            && (!request.input.is_empty() || request.input_sequence != 0)
            || action != TerminalAction::TerminalResize
                && (request.columns != 0 || request.rows != 0 || request.resize_sequence != 0)
            || action != TerminalAction::TerminalRead && request.output_offset != 0
            || (!request.attachment_id.is_empty() && !valid_id(&request.attachment_id))
        {
            return Err(Error::ManagedInvalidInput);
        }
        let workload_selector = match (request.workload_id.as_deref(), request.workload_generation) {
            (None, 0) => None,
            (Some(id), generation) if generation > 0 && valid_id(id) => {
                Some((id.to_owned(), generation))
            }
            _ => return Err(Error::ManagedInvalidInput),
        };
        if workload_selector.is_some() && action != TerminalAction::TerminalAttach {
            return Err(Error::ManagedInvalidInput);
        }
        if session.policy == Policy::Guarded {
            let suppressed = self.suppressed_peers();
            refresh_session_workload(
                &mut session,
                &suppressed,
                &self.workload_seq,
                &self.workload_revision,
            );
        }
        if let Some((id, generation)) = &workload_selector {
            let matches = session.workload.as_ref().is_some_and(|workload| {
                !workload.degraded
                    && workload.id == *id
                    && workload.generation == *generation
            });
            if !matches {
                return Err(Error::ManagedStaleAttachment);
            }
        }
        let mut receipt = None;
        match action {
            TerminalAction::TerminalInput => {
                if !may_control(&session, fence, &request) {
                    return Err(Error::ManagedStaleAttachment);
                }
                if request.input.is_empty()
                    || request.input.len() > MAX_INPUT_BYTES
                    || request.input_sequence == 0
                {
                    return Err(Error::ManagedInvalidInput);
                }
                let digest = input_digest(&request.input);
                let attachment = session.writer.attachment.load(Ordering::SeqCst);
                if request.input_sequence == session.sequence && session.sequence > 0 {
                    // A retry of the accepted tail is idempotent only for identical bytes.
                    match session.receipt(attachment, session.sequence) {
                        Some(existing)
                            if existing.digest == digest && existing.len == request.input.len() =>
                        {
                            receipt = Some(existing);
                        }
                        Some(_) => return Err(Error::ManagedInputConflict),
                        None => return Err(Error::ManagedDeliveryUnknown),
                    }
                } else {
                    let Some(next) = session.sequence.checked_add(1) else {
                        // Sequence overflow invalidates the attachment instead of wrapping.
                        session.failed.store(true, Ordering::Release);
                        return Err(Error::ManagedInputConflict);
                    };
                    if next != request.input_sequence {
                        return Err(Error::ManagedInputConflict);
                    }
                    if session.failed.load(Ordering::Acquire)
                        || session.pty.exit_code().map_err(path_error)?.is_some()
                    {
                        return Err(Error::ManagedUnavailable);
                    }
                    let input = session.input.as_ref().ok_or(Error::ManagedUnavailable)?;
                    let len = request.input.len();
                    session.ledger.lock().map_err(|_| Error::ManagedUnavailable)?.reserve(
                        attachment,
                        request.input_sequence,
                        Uuid::new_v4().to_string(),
                        digest,
                        len,
                    )?;
                    if let Some(binding) = &session.binding {
                        binding.broker.input_bytes(&binding.terminal, &request.input);
                    }
                    if let Some(signal) = &session.wake_signal { let _ = signal.send(()); }
                    let sequence = request.input_sequence;
                    if input
                        .try_send(NativeInput::User {
                            attachment,
                            epoch: session.writer.epoch.load(Ordering::SeqCst),
                            sequence,
                            bytes: request.input,
                        })
                        .is_err()
                    {
                        if let Ok(mut ledger) = session.ledger.lock() {
                            ledger.remove(attachment, sequence);
                        }
                        return Err(Error::ManagedCapacityExceeded);
                    }
                    session.sequence = sequence;
                    receipt = session.receipt(attachment, sequence);
                }
            }
            TerminalAction::TerminalResize => {
                if !may_control(&session, fence, &request) {
                    return Err(Error::ManagedStaleAttachment);
                }
                let size = dimensions(request.columns, request.rows)?;
                if session.policy == Policy::Guarded {
                    let previous = session.last_resize.map_or(0, |(sequence, _)| sequence);
                    if request.resize_sequence == previous && previous != 0 {
                        if session.last_resize != Some((previous, size)) {
                            return Err(Error::ManagedConflict);
                        }
                        return session.state(fence, None, None);
                    }
                    if previous.checked_add(1) != Some(request.resize_sequence) {
                        return Err(Error::ManagedConflict);
                    }
                } else if request.resize_sequence != 0 {
                    return Err(Error::ManagedInvalidInput);
                }
                {
                    let mut output = lock(&session.output)?;
                    let previous = output.guarded_buffers.as_ref().and_then(|buffers| buffers.screen_extent);
                    if let Some(buffers) = &mut output.guarded_buffers {
                        buffers.reserve_resize(size)?;
                    }
                    if let Err(error) = session.pty.resize(size) {
                        if let Some(buffers) = &mut output.guarded_buffers {
                            buffers.set_extent(previous)?;
                        }
                        return Err(path_error(error));
                    }
                    if let Some(screen) = &mut output.screen {
                        screen.resize(size.rows, size.columns);
                    }
                }
                if session.policy == Policy::Guarded {
                    session.last_resize = Some((request.resize_sequence, size));
                }
                if let Some(binding) = &session.binding {
                    binding.broker.output(&binding.terminal);
                }
                if let Some(signal) = &session.wake_signal { let _ = signal.send(()); }
            }
            TerminalAction::TerminalStop => {
                // This slice has no authenticated operator role; stop stays writer-bound.
                if !may_control(&session, fence, &request) {
                    return Err(Error::ManagedStaleAttachment);
                }
                if session.policy == Policy::Guarded && session.hosted_shell() {
                    let safe = session.workload.as_ref().is_some_and(|workload| {
                        !workload.degraded && workload.native.is_some()
                    });
                    if !safe {
                        return Err(Error::ManagedConflict);
                    }
                    let requested = session.stop_process().map_err(path_error)?;
                    if !requested {
                        return Err(Error::ManagedConflict);
                    }
                    session.stop_requested = true;
                    session.stop_started.get_or_insert_with(Instant::now);
                } else {
                    session.pty.stop().map_err(path_error)?;
                    session.stop_requested = true;
                    session.stop_started.get_or_insert_with(Instant::now);
                }
            }
            TerminalAction::TerminalRead => {
                if !may_control(&session, fence, &request) {
                    return Err(Error::ManagedStaleAttachment);
                }
            }
            TerminalAction::TerminalAttach => {
                let held = session.writer.attachment.load(Ordering::SeqCst);
                let same_connection =
                    session.connection.as_deref() == Some(fence.connection_id.as_str());
                let occupied = session.connection.is_some() && !same_connection;
                let reattach = attach_decision(
                    session.policy,
                    held,
                    &session.attachment_id,
                    request.attachment_generation,
                    &request.attachment_id,
                    request.takeover,
                    same_connection,
                    occupied,
                )?;
                if reattach {
                    session.connection = Some(fence.connection_id.clone());
                } else {
                    let next = held.checked_add(1).ok_or(Error::ManagedUnavailable)?;
                    match session.writer.rotate(next) {
                        RotateOutcome::Rotated => {}
                        RotateOutcome::Busy => return Err(Error::ManagedConflict),
                        RotateOutcome::Unavailable => {
                            if let Ok(mut ledger) = session.ledger.lock() {
                                ledger.fail_pending();
                            }
                            session.failed.store(true, Ordering::Release);
                            return Err(Error::ManagedUnavailable);
                        }
                    }
                    session.ledger.lock().map_err(|_| Error::ManagedUnavailable)?.clear();
                    session.attachment_id = Uuid::new_v4().to_string();
                    // Input sequences and receipts are scoped to one attachment.
                    session.sequence = 0;
                    session.last_resize = None;
                    session.connection = Some(fence.connection_id.clone());
                }
            }
            TerminalAction::TerminalDetach => {
                if session.policy != Policy::Guarded {
                    return Err(Error::ManagedFeatureUnavailable);
                }
                if !may_control(&session, fence, &request) {
                    return Err(Error::ManagedStaleAttachment);
                }
                // The attachment identity survives so the same writer can reattach after a transport loss.
                session.connection = None;
                session.writer.cancel_input();
                if let Ok(mut ledger) = session.ledger.lock() {
                    ledger.cancel_pending();
                }
                if session.hosted_shell() {
                    match session.workload.as_ref() {
                        None if !session.observation_degraded => {
                            if session.retire_host().map_err(path_error)? {
                                session.stop_requested = true;
                                session.stop_started.get_or_insert_with(Instant::now);
                            }
                        }
                        Some(workload) if !workload.degraded && !workload.retained => {
                            if session.stop_process().map_err(path_error)? {
                                session.stop_requested = true;
                                session.stop_started.get_or_insert_with(Instant::now);
                            }
                        }
                        _ => {}
                    }
                } else {
                    let unretained = session
                        .workload
                        .as_ref()
                        .is_some_and(|workload| !workload.degraded && !workload.retained);
                    if unretained {
                        session.revoked.store(true, Ordering::Release);
                        session.binding.take();
                        let requested = session.pty.stop().map_err(path_error)?;
                        session.stop_requested |= requested;
                        session.stop_started.get_or_insert_with(Instant::now);
                    }
                }
            }
            TerminalAction::TerminalRelease => {
                if !may_control(&session, fence, &request) {
                    return Err(Error::ManagedStaleAttachment);
                }
                if !session.end_reported
                    || session.pty.exit_code().map_err(path_error)?.is_none()
                    || session.pty.is_active().map_err(path_error)?
                    || !lock(&session.output)?.closed
                {
                    return Err(Error::ManagedConflict);
                }
                let state = session.state(fence, None, None)?;
                drop(session);
                let mut sessions = lock(&self.owners)?;
                if sessions
                    .get(&request.session_id)
                    .is_none_or(|current| !Arc::ptr_eq(current, &owner))
                {
                    return Err(Error::ManagedStaleAttachment);
                }
                sessions.remove(&request.session_id);
                return Ok(state);
            }
            _ => return Err(Error::ManagedInvalidInput),
        }
        let mut reply = session.state(
            fence,
            (action == TerminalAction::TerminalRead).then_some(request.output_offset),
            receipt,
        )?;
        #[cfg(target_os = "linux")]
        if action == TerminalAction::TerminalDetach && session.hosted_shell() && reply.retained == Some(true) {
            reply.detached_shell_directory = guests::native_directory(session.pty.session_leader())
                .ok()
                .and_then(|path| path.into_os_string().into_string().ok());
        }
        Ok(reply)
    }

    /// Account-owned stop of guarded runs; the requesting socket never owns the batch.
    pub(super) fn stop_guarded(
        &self,
        request_id: Uuid,
        project_id: Option<&str>,
        target: Option<(&str, &str)>,
    ) -> Result<Vec<StoppedRun>, Error> {
        let target = target.map(|(session_id, run_id)| StopTargetKey {
            session_id: session_id.to_owned(),
            run_id: run_id.to_owned(),
            workload_id: None,
            workload_generation: 0,
            writer_generation: 0,
        });
        self.stop_target(request_id, project_id, target)
    }

    pub(super) fn stop_target(
        &self,
        request_id: Uuid,
        project_id: Option<&str>,
        target: Option<StopTargetKey>,
    ) -> Result<Vec<StoppedRun>, Error> {
        if let Some(target) = &target {
            target.validate()?;
        }
        let mut batches = lock(&self.stop_batches)?;
        if let Some(batch) = batches.get(&request_id) {
            if batch.project_id.as_deref() != project_id || batch.target != target {
                return Err(Error::ManagedConflict);
            }
            return Ok(batch.runs.clone());
        }
        // Evicting a receipt within this boot could turn a retry into a new stop-all.
        const MAX_STOP_BATCHES: usize = 1024;
        if batches.len() >= MAX_STOP_BATCHES {
            return Err(Error::ManagedCapacityExceeded);
        }
        let suppressed = self.suppressed_peers();
        let mut stopped = Vec::new();
        if let Some(target) = &target {
            let owner = lock(&self.owners)?
                .get(&target.session_id)
                .cloned()
                .ok_or(Error::ManagedNotFound)?;
            let mut session = match owner.lock() {
                Ok(session) => session,
                Err(error) => error.into_inner(),
            };
            if session.policy != Policy::Guarded
                || project_id.is_some_and(|project| project != session.project_id)
            {
                return Err(Error::ManagedNotFound);
            }
            if session.run_id != target.run_id {
                return Err(Error::ManagedStaleAttachment);
            }
            refresh_session_workload(
                &mut session,
                &suppressed,
                &self.workload_seq,
                &self.workload_revision,
            );
            if target.writer_generation > 0
                && session.writer.attachment.load(Ordering::SeqCst) != target.writer_generation
            {
                return Err(Error::ManagedStaleAttachment);
            }
            let canonical = target.workload_id.is_some();
            let workload = if canonical {
                let workload = session
                    .workload
                    .as_ref()
                    .filter(|workload| {
                        workload.id == target.workload_id.as_deref().unwrap_or_default()
                            && workload.generation == target.workload_generation
                    })
                    .ok_or(Error::ManagedStaleAttachment)?;
                if workload.degraded {
                    return Err(Error::ManagedConflict);
                }
                Some(workload)
            } else if session.hosted_shell() {
                // A session/run pair can host successive jobs; never retarget a
                // delayed Stop to whichever command now owns the shell.
                return Err(Error::ManagedStaleAttachment);
            } else {
                None
            };
            if session.workload.as_ref().is_some_and(|workload| workload.degraded) {
                return Err(Error::ManagedConflict);
            }
            let workload_id = workload.map(|workload| workload.id.clone());
            let workload_generation = workload.map_or(0, |workload| workload.generation);
            let (stop_requested, exit_code) = if session.hosted_shell() {
                let requested = if owner.is_poisoned() {
                    false
                } else {
                    match session.stop_process() {
                        Ok(requested) => requested,
                        Err(_) => false,
                    }
                };
                if requested {
                    session.stop_requested = true;
                    session.stop_started.get_or_insert_with(Instant::now);
                }
                (requested, None)
            } else if owner.is_poisoned() {
                (false, None)
            } else {
                match session.pty.is_active() {
                    Ok(false) => (true, session.pty.exit_code().ok().flatten()),
                    Ok(true) => {
                        let requested = session.stop_process().is_ok();
                        if requested {
                            session.stop_requested = true;
                            session.stop_started.get_or_insert_with(Instant::now);
                        }
                        (requested, None)
                    }
                    Err(_) => (false, None),
                }
            };
            stopped.push(StoppedRun {
                session_id: session.launch.session_id.clone(),
                run_id: session.run_id.clone(),
                workload_id,
                workload_generation,
                stop_requested,
                exit_code,
            });
        } else {
            let owners = lock(&self.owners)?.values().cloned().collect::<Vec<_>>();
            for owner in owners {
                let mut session = match owner.lock() {
                    Ok(session) => session,
                    Err(error) => error.into_inner(),
                };
                if session.policy != Policy::Guarded
                    || project_id.is_some_and(|project| project != session.project_id)
                {
                    continue;
                }
                refresh_session_workload(
                    &mut session,
                    &suppressed,
                    &self.workload_seq,
                    &self.workload_revision,
                );
                let (stop_requested, exit_code) = if owner.is_poisoned() {
                    (false, None)
                } else if session.hosted_shell() {
                    let requested = session
                        .workload
                        .as_ref()
                        .is_some_and(|workload| !workload.degraded && workload.native.is_some())
                        && session.stop_process().unwrap_or(false);
                    if requested {
                        session.stop_requested = true;
                        session.stop_started.get_or_insert_with(Instant::now);
                    }
                    (requested, None)
                } else {
                    match session.pty.is_active() {
                        Ok(false) => (true, session.pty.exit_code().ok().flatten()),
                        Ok(true) => {
                            let requested = session.stop_process().is_ok();
                            if requested {
                                session.stop_requested = true;
                                session.stop_started.get_or_insert_with(Instant::now);
                            }
                            (requested, None)
                        }
                        Err(_) => (false, None),
                    }
                };
                let live = session
                    .workload
                    .as_ref()
                    .filter(|workload| !workload.degraded);
                stopped.push(StoppedRun {
                    session_id: session.launch.session_id.clone(),
                    run_id: session.run_id.clone(),
                    workload_id: live.map(|workload| workload.id.clone()),
                    workload_generation: live.map_or(0, |workload| workload.generation),
                    stop_requested,
                    exit_code,
                });
            }
        }
        if stopped.is_empty() && target.is_some() {
            return Err(Error::ManagedNotFound);
        }
        batches.insert(
            request_id,
            StopBatch {
                project_id: project_id.map(str::to_owned),
                target,
                runs: stopped.clone(),
            },
        );
        Ok(stopped)
    }

    pub(super) fn unkeep_run(
        &self, fence: &ManagedFence, run: &CurrentGuardedSession, generation: u64,
    ) -> Result<(), Error> {
        let suppressed = self.suppressed_peers();
        let owner = lock(&self.owners)?.get(&run.session_id).cloned().ok_or(Error::ManagedNotFound)?;
        // Serialize the policy change with writer rotation, detach and transport loss.
        let mut session = lock(&owner)?;
        if session.service_id != fence.service_id || session.boot_id != fence.service_boot_id
            || session.project_id != fence.project_id || session.run_id != run.run_id
            || session.policy != Policy::Guarded || session.launch.agent_program.is_some()
        {
            return Err(Error::ManagedNotFound);
        }
        refresh_session_workload(
            &mut session,
            &suppressed,
            &self.workload_seq,
            &self.workload_revision,
        );
        if session.connection.is_none() || generation == 0
            || session.writer.attachment.load(Ordering::SeqCst) != generation
            || session.stop_requested || !session.pty.is_active().map_err(path_error)?
        {
            return Err(Error::ManagedStaleAttachment);
        }
        let workload = session.workload.as_ref().ok_or(Error::ManagedNotFound)?;
        if workload.degraded {
            return Err(Error::ManagedConflict);
        }
        if workload.id != session.launch.session_id {
            return Err(Error::ManagedStaleAttachment);
        }
        Self::apply_retention(&mut session, Some(false), None, &self.workload_revision)?;
        Ok(())
    }

    #[cfg(unix)]
    pub(super) fn shell_retention(
        &self, fence: &ManagedFence, project: Option<&Path>, owner: GuestOwner, keep: Option<bool>,
    ) -> Result<CurrentGuardedSession, Error> {
        if !Self::valid_agent_name(&owner.agent_name) {
            return Err(Error::ManagedInvalidInput);
        }
        let suppressed = self.suppressed_peers();
        let owners = lock(&self.owners)?;
        // A native guest and a separately registered managed Agent must never
        // silently compete for the same name across checkouts.
        for entry in owners.values() {
            let session = lock(entry)?;
            if session.matches_agent(fence, &owner.agent_name)?
                && !guests::owns_foreground(&owner, session.pty.session_leader())
            {
                return Err(Error::ManagedConflict);
            }
        }
        for entry in owners.values() {
            let mut session = lock(entry)?;
            if session.service_id != fence.service_id || session.boot_id != fence.service_boot_id
                || session.stop_requested || session.policy != Policy::Guarded
                || !guests::owns_foreground(&owner, session.pty.session_leader())
            {
                continue;
            }
            // An SSH login PTY predates cd. Only its verified foreground guest
            // can select it from the guest's actual checkout.
            if !fence.project_id.is_empty() && session.project_id != fence.project_id {
                let bootstrap = session.launch.session_kind == Some(TerminalSessionKind::ForegroundShell as i32)
                    && matches!(session.launch.arguments.as_slice(), [flag, body]
                        if flag == "-c" && body.starts_with("export TERM_PROGRAM="));
                if !bootstrap || !guests::native_directory(owner.pid).ok()
                    .and_then(|dir| crate::project_root(&dir).ok())
                    .is_some_and(|root| Some(Path::new(&root)) == project)
                {
                    continue;
                }
            }
            refresh_session_workload(
                &mut session,
                &suppressed,
                &self.workload_seq,
                &self.workload_revision,
            );
            settle_pending_hosted_job(
                &mut session,
                &self.workload_seq,
                &self.workload_revision,
            );
            let Some(workload) = session.workload.as_ref() else {
                return Err(Error::ManagedConflict);
            };
            if workload.degraded {
                return Err(Error::ManagedConflict);
            }
            if session.hosted_shell() {
                let matches_owner = workload.native.as_ref().is_some_and(|native| {
                    native.group == owner.pid
                        && native.started == owner.started
                        && guests::native_presence(native) == guests::NativePresence::Present
                });
                if !matches_owner {
                    return Err(Error::ManagedConflict);
                }
            }
            // Explicit runs already retain their PTY without a separate keep.
            let explicit = !is_foreground(session.launch.session_kind);
            // Ownership was verified above; a retained workload can be
            // resolved by its exact alias even when policy was set by ID.
            if keep.is_none() && !workload.retained {
                return Err(Error::ManagedConflict);
            }
            Self::apply_retention(
                &mut session,
                keep,
                Some(&owner.agent_name),
                &self.workload_revision,
            )?;
            if let Some(keep) = keep {
                session.kept_owner = (keep && !explicit).then_some(owner);
                if keep && !explicit {
                    session.retain_on_loss = true;
                }
            }
            let workload = session.workload.as_ref().ok_or(Error::ManagedConflict)?;
            return Ok(Self::workload_ack(&session, workload));
        }
        Err(Error::ManagedNotFound)
    }

    pub(super) fn agent_retention(
        &self, fence: &ManagedFence, name: &str, keep: Option<bool>,
    ) -> Result<CurrentGuardedSession, Error> {
        if !Self::valid_agent_name(name) {
            return Err(Error::ManagedInvalidInput);
        }
        let suppressed = self.suppressed_peers();
        let owners = lock(&self.owners)?;
        let mut matched = None;
        for owner in owners.values() {
            let session = lock(owner)?;
            if session.matches_agent(fence, name)? && matched.replace(session).is_some() {
                return Err(Error::ManagedConflict);
            }
        }
        let mut session = matched.ok_or(Error::ManagedNotFound)?;
        refresh_session_workload(
            &mut session,
            &suppressed,
            &self.workload_seq,
            &self.workload_revision,
        );
        settle_pending_hosted_job(
            &mut session,
            &self.workload_seq,
            &self.workload_revision,
        );
        let active = session.pty.is_active().map_err(path_error)?;
        let Some(workload) = session.workload.as_ref() else {
            return Err(Error::ManagedNotFound);
        };
        if workload.degraded || !active {
            return Err(Error::ManagedConflict);
        }
        if keep.is_none() && !workload.retained {
            return Err(Error::ManagedConflict);
        }
        if keep.is_some() && session.connection.is_none()
            && (keep == Some(false) || !workload.retained)
        {
            return Err(Error::ManagedConflict);
        }
        let binding = session.binding.as_ref().ok_or(Error::ManagedNotFound)?;
        if !binding.broker.agent_retention(&binding.terminal, &session.run_id, name, keep)
            .map_err(|_| Error::ManagedUnavailable)? {
            return Err(Error::ManagedNotFound);
        }
        // Registered aliases never fall back to a display label; persist the
        // exact broker identity alongside the verified workload.
        Self::apply_retention(
            &mut session,
            keep,
            Some(name),
            &self.workload_revision,
        )?;
        if keep.is_some() {
            #[cfg(unix)]
            {
                session.kept_owner = None;
            }
        }
        let workload = session.workload.as_ref().ok_or(Error::ManagedNotFound)?;
        Ok(Self::workload_ack(&session, workload))
    }

    pub(super) fn disconnect(&self, connection: &str) {
        let suppressed = self.suppressed_peers();
        let Ok(owners) = self
            .owners
            .lock()
            .map(|m| m.values().cloned().collect::<Vec<_>>())
        else {
            return;
        };
        for owner in owners {
            if let Ok(mut session) = owner.lock() {
                if session.connection.as_deref() != Some(connection) {
                    continue;
                }
                session.connection = None;
                session.writer.cancel_input();
                if let Ok(mut ledger) = session.ledger.lock() {
                    ledger.cancel_pending();
                }
                if session.policy != Policy::Guarded {
                    session.revoked.store(true, Ordering::Release);
                    session.binding.take();
                    session.stop_requested = session.stop_process().is_ok();
                    if session.stop_requested {
                        session.stop_started.get_or_insert_with(Instant::now);
                    }
                    continue;
                }
                refresh_session_workload(
                    &mut session,
                    &suppressed,
                    &self.workload_seq,
                    &self.workload_revision,
                );
                if session.hosted_shell() {
                    Self::advance_disconnected_workload(&mut session);
                    continue;
                }
                match session.workload.as_ref() {
                    Some(workload) if workload.degraded || workload.retained => {
                        // Retained and degraded dedicated runs stay intact for
                        // Resume; degraded observations never trigger a stop.
                    }
                    Some(_) => {
                        session.revoked.store(true, Ordering::Release);
                        session.binding.take();
                        if session.stop_process().is_ok() {
                            session.stop_requested = true;
                            session.stop_started.get_or_insert_with(Instant::now);
                        }
                    }
                    None => {
                        session.binding.take();
                    }
                }
            }
        }
    }

    /// Active slices that must count against idle exit: running work, retained output or a writer.
    pub(super) fn active(&self) -> bool {
        let suppressed = self.suppressed_peers();
        let snapshot = {
            let Ok(mut owners) = self.owners.lock() else {
                return true;
            };
            prune_sessions(&mut owners, Instant::now(), |_| false);
            owners.values().cloned().collect::<Vec<_>>()
        };
        let mut active = false;
        for owner in snapshot {
            let mut session = match owner.try_lock() {
                Ok(session) => session,
                Err(TryLockError::Poisoned(_)) => {
                    active = true;
                    continue;
                }
                Err(TryLockError::WouldBlock) => {
                    active = true;
                    continue;
                }
            };
            if session.policy == Policy::Guarded {
                refresh_session_workload(
                    &mut session,
                    &suppressed,
                    &self.workload_seq,
                    &self.workload_revision,
                );
                Self::advance_disconnected_workload(&mut session);
                if session.workload.is_some()
                    || session.connection.is_some()
                    || (session.hosted_shell() && session.observation_degraded)
                    || session.pty.is_active().unwrap_or(true)
                {
                    active = true;
                }
            } else if session.connection.is_some() || session.pty.is_active().unwrap_or(true) {
                active = true;
            }
        }
        active
    }
    pub(super) fn guarded_project(
        &self,
        fence: &ManagedFence,
        session_id: &str,
        run_id: &str,
    ) -> Result<(PathBuf, String), Error> {
        let owner = lock(&self.owners)?
            .get(session_id)
            .cloned()
            .ok_or(Error::ManagedNotFound)?;
        let mut session = lock(&owner)?;
        if session.run_id != run_id
            || session.boot_id != fence.service_boot_id
            || session.service_id != fence.service_id
        {
            return Err(Error::ManagedNotFound);
        }
        let Some(root) = session.guarded_root.clone() else {
            return Err(Error::ManagedNotFound);
        };
        let suppressed = self.suppressed_peers();
        refresh_session_workload(
            &mut session,
            &suppressed,
            &self.workload_seq,
            &self.workload_revision,
        );
        if session.stop_requested
            || !session.pty.is_active().map_err(path_error)?
            || !session
                .workload
                .as_ref()
                .is_some_and(|workload| !workload.degraded)
        {
            return Err(Error::ManagedNotFound);
        }
        Ok((root, session.project_id.clone()))
    }
    pub(super) fn live_attachment(&self, row: &guardian_catalog::Record) -> Option<(bool, Option<String>)> {
        let owned = self.owners.try_lock().ok()?.get(&row.session_id)?.clone();
        let session = owned.try_lock().ok()?;
        #[cfg(unix)]
        let name = session.kept_owner.as_ref().map(|owner| owner.agent_name.clone());
        #[cfg(not(unix))]
        let name = None;
        (session.policy == Policy::Guarded
            && session.run_id == row.run_id
            && session.boot_id == row.boot_id
            && session.service_id == row.service_id
            && session.writer.attachment.load(Ordering::SeqCst) == row.attachment_generation)
            .then_some((session.connection.is_some(), name))
    }

    pub(super) fn guarded_output(&self, row: &guardian_catalog::Record) -> Result<AccountTaskOutput, Error> {
        let suppressed = self.suppressed_peers();
        let owner = lock(&self.owners)?
            .get(&row.session_id)
            .cloned()
            .ok_or(Error::ManagedNotFound)?;
        let mut session = lock(&owner)?;
        if session.policy != Policy::Guarded || session.run_id != row.run_id
            || session.boot_id != row.boot_id || session.service_id != row.service_id
        {
            return Err(Error::ManagedNotFound);
        }
        // A shared login terminal buffer can contain another job's output.
        if session.hosted_shell() {
            return Err(Error::ManagedFeatureUnavailable);
        }
        refresh_session_workload(
            &mut session,
            &suppressed,
            &self.workload_seq,
            &self.workload_revision,
        );
        let workload = session.workload.as_ref().ok_or(Error::ManagedNotFound)?;
        if workload.degraded || !workload.logs_available {
            return Err(Error::ManagedFeatureUnavailable);
        }
        let output = lock(&session.output)?;
        Ok(AccountTaskOutput {
            output: output.bytes.iter().copied().collect(),
            truncated: output.end > output.bytes.len() as u64,
        })
    }

    pub(super) fn current_guarded_session(&self, peer_pid: u32) -> Option<remote_protocol::proto::CurrentGuardedSession> {
        #[cfg(unix)]
        let pid = libc::pid_t::try_from(peer_pid).ok().filter(|pid| *pid > 0)?;
        #[cfg(unix)]
        let leader = u32::try_from(unsafe { libc::getsid(pid) }).ok()?;
        let suppressed = self.suppressed_peers();
        let owners = self.owners.lock().ok()?;
        owners.values().find_map(|owner| {
            let mut session = owner.lock().ok()?;
            #[cfg(unix)]
            let owns_peer = || session.pty.session_leader() == leader;
            #[cfg(windows)]
            let owns_peer = || session.pty.owns_peer(peer_pid);
            if session.policy != Policy::Guarded || !owns_peer() {
                return None;
            }
            refresh_session_workload(
                &mut session,
                &suppressed,
                &self.workload_seq,
                &self.workload_revision,
            );
            let workload = session.workload.as_ref();
            Some(remote_protocol::proto::CurrentGuardedSession {
                session_id: session.launch.session_id.clone(),
                run_id: session.run_id.clone(),
                workload_id: workload.map(|workload| workload.id.clone()),
                workload_generation: workload.map_or(0, |workload| workload.generation),
                retained: workload
                    .filter(|workload| !workload.degraded)
                    .map(|workload| workload.retained),
                writer_generation: workload.map_or(0, |_| {
                    session.writer.attachment.load(Ordering::SeqCst)
                }),
                writer_attached: workload
                    .filter(|workload| !workload.degraded)
                    .map(|_| session.connection.is_some()),
            })
        })
    }
    pub(super) fn pending_attachments(&self) -> Vec<PendingAttachment> {
        let Ok(owners) = self.owners.lock() else {
            return Vec::new();
        };
        owners.values().filter_map(|owner| {
            let session = owner.try_lock().ok()?;
            let generation = session.writer.attachment.load(Ordering::SeqCst);
            (session.policy == Policy::Guarded && !session.end_reported
                && generation > session.catalog_generation).then(|| PendingAttachment {
                    session_id: session.launch.session_id.clone(),
                    run_id: session.run_id.clone(),
                    boot_id: session.boot_id.clone(),
                    service_id: session.service_id.clone(),
                    generation,
                })
        }).collect()
    }
    pub(super) fn mark_attachment_reported(&self, session_id: &str, run_id: &str, generation: u64) {
        let Ok(owners) = self.owners.lock() else {
            return;
        };
        let Some(owner) = owners.get(session_id) else {
            return;
        };
        let Ok(mut session) = owner.try_lock() else {
            return;
        };
        if session.run_id == run_id {
            session.catalog_generation = session.catalog_generation.max(generation);
        }
    }

    /// Native exit plus drained output; no connection read or release is required.
    pub(super) fn ended_guarded(&self) -> Vec<EndedSession> {
        let Ok(owners) = self.owners.lock()
            .map(|owners| owners.values().cloned().collect::<Vec<_>>()) else {
            return Vec::new();
        };
        let mut ended = Vec::new();
        for owner in owners {
            let Ok(mut session) = owner.try_lock() else { continue };
            if session.policy != Policy::Guarded || session.end_reported {
                continue;
            }
            if session.pty.is_active().unwrap_or(true) {
                continue;
            }
            // ConPTY closes its output pipe only after the owned Job's exit is observed.
            let Ok(Some(exit_code)) = session.pty.exit_code() else {
                continue;
            };
            if !session.output.try_lock().is_ok_and(|output| output.closed) {
                continue;
            }
            ended.push(EndedSession {
                session_id: session.launch.session_id.clone(),
                run_id: session.run_id.clone(),
                boot_id: session.boot_id.clone(),
                service_id: session.service_id.clone(),
                exit_code: Some(exit_code),
            });
        }
        ended
    }

    /// Only an accepted durable write suppresses re-observation.
    pub(super) fn mark_end_reported(&self, session_id: &str, run_id: &str) {
        let Ok(owners) = self.owners.lock() else {
            return;
        };
        let Some(owner) = owners.get(session_id) else {
            return;
        };
        let Ok(mut session) = owner.try_lock() else {
            return;
        };
        if session.run_id == run_id {
            session.end_reported = true;
        }
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
#[path = "companion_terminal_measurements.rs"]
mod measurements;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarded_buffer_charge_bounds_parallel_viewports_and_releases_on_drop() {
        let total = Arc::new(AtomicUsize::new(0));
        let normal = Size { columns: 120, rows: 40 };
        let ordinary: Vec<_> = (0..MAX_SESSIONS)
            .map(|_| GuardedBuffers::new(total.clone(), Some(normal)).unwrap())
            .collect();
        assert!(total.load(Ordering::Acquire) < GUARDED_BUFFER_BUDGET);
        drop(ordinary);
        assert_eq!(total.load(Ordering::Acquire), 0);

        let large = Size { columns: 512, rows: 512 };
        let mut retained = GuardedBuffers::new(total.clone(), Some(normal)).unwrap();
        retained.reserve_resize(large).unwrap();
        let charged = total.load(Ordering::Acquire);
        retained.reserve_resize(normal).unwrap();
        assert_eq!(total.load(Ordering::Acquire), charged, "The parser may still hold large row capacity");
        assert!(matches!(GuardedBuffers::new(total.clone(), Some(large)), Err(Error::ManagedCapacityExceeded)));
        assert_eq!(retained.reserve_resize(Size { columns: 1000, rows: 1000 }), Err(Error::ManagedCapacityExceeded));
        assert_eq!(total.load(Ordering::Acquire), charged, "Rejected growth must preserve the existing reservation");
        drop(retained);
        let replacement = GuardedBuffers::new(total.clone(), Some(large)).unwrap();
        assert_eq!(total.load(Ordering::Acquire), charged);
        drop(replacement);
        assert_eq!(total.load(Ordering::Acquire), 0);
    }

    #[cfg(unix)]
    #[test]
    fn guarded_buffer_pressure_retires_only_disconnected_ended_output() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let terminals = Terminals::default();
        let projects = tasks::Projects::new(&root);
        let fence = ManagedFence {
            service_id: Uuid::new_v4().to_string(),
            service_boot_id: Uuid::new_v4().to_string(),
            connection_id: Uuid::new_v4().to_string(),
            project_id: Uuid::new_v4().to_string(),
        };
        let launch = |executable: &str| {
            terminals.launch(TerminalLaunch {
                fence: Some(fence.clone()), session_id: Uuid::new_v4().to_string(),
                executable: executable.into(), columns: 80, rows: 24, guarded: true,
                session_kind: Some(TerminalSessionKind::Command as i32), ..Default::default()
            }, &fence, &root, &projects, false, false, |_, _| Ok(())).unwrap()
        };
        let ended = launch("/usr/bin/true");
        let live = launch("/bin/cat");
        terminals.disconnect(&fence.connection_id);
        let deadline = Instant::now() + Duration::from_secs(3);
        let charge = GuardedBuffers::charge(None);
        loop {
            let mut owners = terminals.owners.lock().unwrap();
            prune_sessions(&mut owners, Instant::now(), |_| {
                terminals.guarded_buffers.load(Ordering::Acquire) > charge
            });
            assert!(owners.contains_key(&live.session_id));
            if !owners.contains_key(&ended.session_id) { break; }
            assert!(Instant::now() < deadline, "An ended and drained run must release its buffer charge");
            drop(owners);
            std::thread::sleep(Duration::from_millis(10));
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while terminals.guarded_buffers.load(Ordering::Acquire) != charge {
            assert!(Instant::now() < deadline, "The finished reader must release its last reservation reference");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn channel_eof_waiting_for_native_cleanup_leaves_async_dispatch_available() {
        use crate::ssh_remote::HostClient;
        use tokio::net::UnixStream;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let terminals = Arc::new(Terminals::default());
        let projects = Arc::new(tasks::Projects::new(&root));
        let fence = ManagedFence {
            service_id: Uuid::new_v4().to_string(),
            service_boot_id: Uuid::new_v4().to_string(),
            connection_id: Uuid::new_v4().to_string(),
            project_id: Uuid::new_v4().to_string(),
        };
        let session_id = Uuid::new_v4().to_string();
        terminals.launch(TerminalLaunch {
            fence: Some(fence.clone()), session_id: session_id.clone(),
            executable: "/bin/cat".into(), columns: 80, rows: 24,
            ..Default::default()
        }, &fence, &root, &projects, false, false, |_, _| Ok(())).unwrap();

        let channel = || {
            let (client, server) = UnixStream::pair().unwrap();
            let state = root.join("private");
            let terminals = terminals.clone();
            let projects = projects.clone();
            let boot = fence.service_boot_id.clone();
            let server = tokio::spawn(async move {
                super::super::serve_channel(
                    server, &state, &boot, terminals, projects, None, None, None, None, false,
                ).await.unwrap();
            });
            (client, server)
        };
        let (stream, closing) = channel();
        let closing_client = HostClient::connect_unix(stream, None).await.unwrap();
        let owner = terminals.owners.lock().unwrap()[&session_id].clone();
        let (locked, held) = mpsc::channel();
        let (release, unlocked) = mpsc::channel();
        let holder = std::thread::spawn(move || {
            let _session = owner.lock().unwrap();
            locked.send(()).unwrap();
            unlocked.recv_timeout(Duration::from_secs(3)).is_ok()
        });
        held.recv().unwrap();
        drop(closing_client);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!closing.is_finished());
        let (stream, other) = channel();
        let other_client = HostClient::connect_unix(stream, None).await.unwrap();
        let released_while_locked = release.send(()).is_ok();
        assert!(holder.join().unwrap() && released_while_locked, "EOF cleanup stalled another channel");
        drop(other_client);
        closing.await.unwrap();
        other.await.unwrap();
    }

    #[tokio::test]
    async fn guarded_wakes_sleep_until_change_and_preserve_delivery_pacing() {
        let (notify, changes) = tokio::sync::watch::channel(());
        let (native, native_changes) = tokio::sync::watch::channel(());
        let (observations, mut steps) = tokio::sync::mpsc::unbounded_channel();
        let (release, during_advance) = mpsc::channel();
        let mut evaluations = 0;
        let worker = tokio::spawn(drive_guarded_wakes(changes, native_changes, move || {
            observations.send(Instant::now()).unwrap();
            evaluations += 1;
            if evaluations == 3 {
                during_advance.recv_timeout(Duration::from_secs(2)).unwrap();
            }
            Some(WAKE_RECONCILE)
        }));
        let initial = steps.recv().await.unwrap();
        assert!(tokio::time::timeout(WAKE_PACING * 2, steps.recv()).await.is_err());
        notify.send(()).unwrap();
        let first = tokio::time::timeout(Duration::from_secs(2), steps.recv()).await.unwrap().unwrap();
        assert!(first.duration_since(initial) >= WAKE_PACING);
        for _ in 0..32 { native.send(()).unwrap(); }
        let paced = tokio::time::timeout(Duration::from_secs(2), steps.recv()).await.unwrap().unwrap();
        assert!(paced.duration_since(first) >= WAKE_PACING);
        native.send(()).unwrap();
        release.send(()).unwrap();
        let deferred = tokio::time::timeout(Duration::from_secs(2), steps.recv()).await.unwrap().unwrap();
        assert!(deferred.duration_since(paced) >= WAKE_PACING);
        assert!(tokio::time::timeout(WAKE_PACING * 2, steps.recv()).await.is_err());
        drop(notify);
        worker.await.unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn pending_native_launch_does_not_hold_the_shared_registry() {
        let state = tempfile::tempdir().unwrap();
        let terminals = Terminals::default();
        let projects = tasks::Projects::new(&state.path().join("private"));
        let fence = ManagedFence {
            service_id: Uuid::new_v4().to_string(),
            service_boot_id: Uuid::new_v4().to_string(),
            project_id: Uuid::new_v4().to_string(),
            connection_id: Uuid::new_v4().to_string(),
        };
        let launch = TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::new_v4().to_string(),
            executable: "/bin/cat".into(),
            columns: 80,
            rows: 24,
            ..Default::default()
        };
        let (entered, entered_rx) = mpsc::channel();
        let (resume, resume_rx) = mpsc::channel();
        std::thread::scope(|scope| {
            let (terminals, projects, state, fence, launch) =
                (&terminals, &projects, &state, &fence, &launch);
            scope.spawn(move || {
                let result = terminals.launch(
                    launch.clone(), &fence, state.path(), &projects, false, false,
                    |_, beginning| {
                        if beginning {
                            entered.send(()).unwrap();
                            resume_rx.recv_timeout(Duration::from_secs(2)).unwrap();
                        }
                        Ok(())
                    },
                );
                assert!(result.is_ok());
            });
            entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            let duplicate = terminals.launch(
                launch.clone(), &fence, state.path(), &projects, false, false,
                |_, _| panic!("Concurrent retry must not spawn"),
            );
            let sibling = terminals.launch(
                TerminalLaunch { session_id: Uuid::new_v4().to_string(), ..launch.clone() },
                &fence, state.path(), &projects, false, false,
                |_, _| Ok(()),
            );
            resume.send(()).unwrap();
            assert_eq!(duplicate.unwrap_err(), Error::ManagedConflict);
            assert!(sibling.is_ok());
        });
    }

    #[cfg(unix)]
    #[test]
    fn busy_run_is_retained_without_blocking_maintenance_or_sibling_launch() {
        let state = tempfile::tempdir().unwrap();
        let terminals = Terminals::default();
        let projects = tasks::Projects::new(&state.path().join("private"));
        let fence = ManagedFence {
            service_id: Uuid::new_v4().to_string(),
            service_boot_id: Uuid::new_v4().to_string(),
            project_id: Uuid::new_v4().to_string(),
            connection_id: Uuid::new_v4().to_string(),
        };
        let launch = TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::new_v4().to_string(),
            executable: "/bin/cat".into(),
            columns: 80,
            rows: 24,
            ..Default::default()
        };
        let spawn = |launch| terminals.launch(launch, &fence, state.path(), &projects,
            false, false, |_, _| Ok(()));
        spawn(launch.clone()).unwrap();
        let owner = terminals.owners.lock().unwrap()[&launch.session_id].clone();
        let session = owner.lock().unwrap();
        let (done, complete) = mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(terminals.active());
                assert!(terminals.pending_attachments().is_empty());
                assert!(terminals.ended_guarded().is_empty());
                spawn(TerminalLaunch { session_id: Uuid::new_v4().to_string(), ..launch.clone() }).unwrap();
                done.send(()).unwrap();
            });
            let result = complete.recv_timeout(Duration::from_secs(2));
            drop(session);
            assert!(result.is_ok(), "Busy session blocked sibling work");
        });
    }

    #[test]
    fn screen_and_retained_bytes_advance_to_the_same_cut() {
        let mut output = Output {
            screen: Some(crate::screen_detection::native::NativeScreen::new(24, 80)),
            ..Default::default()
        };
        let text = "多语言".as_bytes();
        output.append(&text[..1]).unwrap();
        assert_eq!(output.end, 1);
        assert!(output.screen.as_ref().unwrap().test_contents().is_empty());
        output.append(&text[1..]).unwrap();
        assert_eq!(output.end, text.len() as u64);
        assert_eq!(output.bytes.iter().copied().collect::<Vec<_>>(), text);
        assert_eq!(output.screen.as_ref().unwrap().test_contents(), "多语言");
    }

    #[test]
    fn output_buffer_preserves_absolute_offsets_when_full() {
        let mut output = Output::default();
        output.append(&vec![1; BUFFER_BYTES]).unwrap();
        output.append(b"tail").unwrap();
        assert_eq!(output.end, BUFFER_BYTES as u64 + 4);
        assert_eq!(output.bytes.len(), BUFFER_BYTES);
        assert_eq!(output.bytes.capacity(), BUFFER_BYTES);
        assert_eq!(
            output
                .bytes
                .iter()
                .rev()
                .take(4)
                .copied()
                .collect::<Vec<_>>(),
            b"liat"
        );
        let mut oversized = vec![2; BUFFER_BYTES + 1];
        oversized[0] = 7;
        output.append(&oversized).unwrap();
        assert_eq!(output.end, (2 * BUFFER_BYTES + 5) as u64);
        assert!(output.bytes.iter().all(|byte| *byte == 2));
        assert_eq!(output.bytes.capacity(), BUFFER_BYTES);
        output.end = u64::MAX;
        assert!(output.append(b"overflow").is_err());
        assert_eq!(output.bytes.len(), BUFFER_BYTES);
    }

    #[test]
    fn attach_requires_matching_writer_or_explicit_takeover() {
        let id = Uuid::new_v4().to_string();
        let other = Uuid::new_v4().to_string();
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 2, &id, false, true, false),
            Ok(true)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 2, &id, false, false, false),
            Ok(true)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 2, &id, false, false, true),
            Err(Error::ManagedConflict)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 2, &id, true, false, true),
            Ok(false)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 2, &id, true, true, false),
            Ok(true)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 2, &other, false, true, false),
            Err(Error::ManagedStaleAttachment)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 1, &id, false, false, false),
            Ok(false)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 0, "", false, false, false),
            Ok(false)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 0, "", true, false, false),
            Err(Error::ManagedConflict)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 1, &id, true, false, false),
            Err(Error::ManagedStaleAttachment)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 2, "", true, false, true),
            Ok(false)
        );
        assert_eq!(
            attach_decision(Policy::Guarded, 2, &id, 2, &other, true, false, true),
            Err(Error::ManagedStaleAttachment)
        );
        assert_eq!(
            attach_decision(Policy::ConnectionOwned, 1, &id, 1, &id, false, true, false),
            Err(Error::ManagedFeatureUnavailable)
        );
    }

    #[test]
    fn writer_rotation_refuses_an_in_flight_native_write() {
        let fence = WriteFence::default();
        let epoch = fence.epoch.load(Ordering::SeqCst);
        let gate = fence.gate.lock().unwrap();
        assert_eq!(fence.rotate(2), RotateOutcome::Busy);
        assert_eq!(fence.attachment.load(Ordering::SeqCst), 1);
        assert_eq!(fence.epoch.load(Ordering::SeqCst), epoch);
        drop(gate);
        assert_eq!(fence.rotate(2), RotateOutcome::Rotated);
        assert_eq!(fence.attachment.load(Ordering::SeqCst), 2);
        assert_ne!(fence.epoch.load(Ordering::SeqCst), epoch);
    }

    #[test]
    fn writer_rotation_fails_closed_when_the_gate_is_poisoned() {
        let fence = Arc::new(WriteFence::default());
        let poisoned = fence.clone();
        let _ = std::thread::spawn(move || {
            let _gate = poisoned.gate.lock().unwrap();
            panic!("poison writer gate");
        })
        .join();
        assert!(fence.gate.is_poisoned());
        let epoch = fence.epoch.load(Ordering::SeqCst);
        assert_eq!(fence.rotate(2), RotateOutcome::Unavailable);
        assert_eq!(fence.attachment.load(Ordering::SeqCst), 1);
        assert_eq!(fence.epoch.load(Ordering::SeqCst), epoch);
    }

    #[test]
    fn input_ledger_tracks_terminal_and_pending_states() {
        let mut ledger = InputLedger::default();
        let digest = input_digest(b"hello");
        let record = ledger
            .reserve(1, 1, "receipt".into(), digest, 5)
            .unwrap();
        assert_eq!(record.state, InputState::Accepted);
        assert_eq!(ledger.pending_bytes, 5);
        assert_eq!(
            ledger.reserve(1, 1, "other".into(), digest, 5),
            Err(Error::ManagedInputConflict)
        );
        assert!(ledger.mark_writing(1, 1));
        assert_eq!(ledger.find(1, 1).unwrap().state, InputState::Writing);
        ledger.cancel(1, 1);
        assert_eq!(ledger.find(1, 1).unwrap().state, InputState::Unknown);
        assert_eq!(ledger.pending_bytes, 0);
        ledger.finish(1, 1, 3, InputState::Failed);
        let record = ledger.find(1, 1).unwrap();
        assert_eq!(record.state, InputState::Failed);
        assert_eq!(record.written, 3);
        assert_eq!(record.proto().disposition, InputDisposition::InputFailed as i32);

        ledger.reserve(1, 2, "queued".into(), digest, 5).unwrap();
        ledger.cancel(1, 2);
        assert_eq!(ledger.find(1, 2).unwrap().state, InputState::Cancelled);
        assert_eq!(ledger.pending_bytes, 0);
        ledger.remove(1, 2);
        assert!(ledger.find(1, 2).is_none());
    }

    #[test]
    fn stale_generation_cannot_cancel_a_new_attachment() {
        let mut ledger = InputLedger::default();
        ledger
            .reserve(1, 1, "old".into(), [1; 32], 1)
            .unwrap();
        ledger.clear();
        ledger
            .reserve(2, 1, "new".into(), [2; 32], 1)
            .unwrap();
        // An old writer message dequeued after takeover must not target the new sequence.
        ledger.cancel(1, 1);
        assert_eq!(ledger.find(2, 1).unwrap().state, InputState::Accepted);
    }

    #[test]
    fn input_ledger_bounds_pending_bytes_and_entries() {
        let mut ledger = InputLedger::default();
        assert_eq!(
            ledger.reserve(1, 0, "zero".into(), [0; 32], 1),
            Err(Error::ManagedInvalidInput)
        );
        assert_eq!(
            ledger.reserve(1, 1, "empty".into(), [0; 32], 0),
            Err(Error::ManagedInvalidInput)
        );
        assert_eq!(
            ledger.reserve(1, 2, "huge".into(), [0; 32], MAX_INPUT_BYTES + 1),
            Err(Error::ManagedInvalidInput)
        );
        for sequence in 1..=16u64 {
            ledger
                .reserve(1, sequence, format!("{sequence}"), [0; 32], MAX_INPUT_BYTES)
                .unwrap();
        }
        assert_eq!(ledger.pending_bytes, MAX_PENDING_INPUT_BYTES);
        assert_eq!(
            ledger.reserve(1, 17, "over".into(), [0; 32], 1),
            Err(Error::ManagedCapacityExceeded)
        );
        ledger.pending_bytes = 0;
        for entry in &mut ledger.entries {
            entry.state = InputState::Written;
        }
        assert!(ledger.reserve(1, 17, "after".into(), [0; 32], 1).is_ok());

        let mut full = InputLedger::default();
        for sequence in 1..=MAX_INPUT_RECEIPTS as u64 {
            full.reserve(1, sequence, format!("{sequence}"), [0; 32], 1)
                .unwrap();
        }
        assert_eq!(
            full.reserve(1, 65, "pending".into(), [0; 32], 1),
            Err(Error::ManagedCapacityExceeded)
        );
        full.pending_bytes = 0;
        for entry in &mut full.entries {
            entry.state = InputState::Written;
        }
        assert!(full.reserve(1, 65, "evicted".into(), [0; 32], 1).is_ok());
        assert_eq!(full.entries.len(), MAX_INPUT_RECEIPTS);
        assert!(full.find(1, 1).is_none());
    }

    #[test]
    fn unknown_receipts_backpressure_instead_of_eviction() {
        let mut ledger = InputLedger::default();
        for sequence in 1..=MAX_INPUT_RECEIPTS as u64 {
            ledger
                .reserve(1, sequence, format!("{sequence}"), [0; 32], 1)
                .unwrap();
            assert!(ledger.mark_writing(1, sequence));
            ledger.cancel(1, sequence);
        }
        assert_eq!(ledger.pending_bytes, 0);
        assert_eq!(
            ledger.reserve(1, MAX_INPUT_RECEIPTS as u64 + 1, "blocked".into(), [0; 32], 1),
            Err(Error::ManagedCapacityExceeded)
        );
        for entry in &mut ledger.entries {
            entry.state = InputState::Failed;
        }
        assert!(ledger
            .reserve(1, MAX_INPUT_RECEIPTS as u64 + 1, "settled".into(), [0; 32], 1)
            .is_ok());
    }

    struct ShortWriter {
        remaining: usize,
        written: usize,
    }

    impl Write for ShortWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let count = bytes.len().min(self.remaining).min(2);
            if count == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::WriteZero));
            }
            self.remaining -= count;
            self.written += count;
            Ok(count)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn counted_writer_reports_short_and_failed_writes() {
        let mut writer = ShortWriter {
            remaining: 5,
            written: 0,
        };
        let (written, result) = write_counted(&mut writer, b"hello", || false);
        assert_eq!(result.unwrap(), WriteEnd::Complete);
        assert_eq!(written, 5);
        assert_eq!(writer.written, 5);

        let mut blocked = ShortWriter {
            remaining: 3,
            written: 0,
        };
        let (written, result) = write_counted(&mut blocked, b"hello", || false);
        assert_eq!(written, 3);
        assert_eq!(
            result.unwrap_err().kind(),
            std::io::ErrorKind::WriteZero
        );

        let mut cancelled = ShortWriter {
            remaining: 5,
            written: 0,
        };
        let mut calls = 0;
        let (written, result) = write_counted(&mut cancelled, b"hello", || {
            calls += 1;
            calls > 1
        });
        assert_eq!(result.unwrap(), WriteEnd::Cancelled);
        assert_eq!(written, 2);
        assert_eq!(cancelled.written, 2);
    }

    #[test]
    fn labels_are_bounded_nonsecret_selectors() {
        assert!(valid_label(None));
        assert!(valid_label(Some("build")));
        assert!(!valid_label(Some("")));
        assert!(!valid_label(Some("bad\u{7}label")));
        assert!(!valid_label(Some("x".repeat(MAX_LABEL + 1).as_str())));
    }

    #[test]
    fn guarded_launch_kinds_are_explicit_and_match_agent_binding() {
        use crate::companion::catalog::SessionKind;
        let kind = |kind: TerminalSessionKind| Some(kind as i32);
        assert!(matches!(launch_kind(false, None, true), Ok(None)));
        assert!(matches!(
            launch_kind(false, kind(TerminalSessionKind::Agent), true),
            Err(Error::ManagedInvalidInput)
        ));
        assert!(matches!(
            launch_kind(true, None, false),
            Err(Error::ManagedInvalidInput)
        ));
        assert!(matches!(
            launch_kind(true, Some(0), false),
            Err(Error::ManagedInvalidInput)
        ));
        assert!(matches!(
            launch_kind(true, Some(99), false),
            Err(Error::ManagedInvalidInput)
        ));
        assert!(matches!(
            launch_kind(true, kind(TerminalSessionKind::Agent), false),
            Err(Error::ManagedInvalidInput)
        ));
        assert!(matches!(
            launch_kind(true, kind(TerminalSessionKind::Shell), true),
            Err(Error::ManagedInvalidInput)
        ));
        assert_eq!(
            launch_kind(true, kind(TerminalSessionKind::Agent), true),
            Ok(Some(SessionKind::Agent))
        );
        assert_eq!(
            launch_kind(true, kind(TerminalSessionKind::ForegroundAgent), true),
            Ok(Some(SessionKind::Agent))
        );
        assert!(matches!(
            launch_kind(true, kind(TerminalSessionKind::ForegroundAgent), false),
            Err(Error::ManagedInvalidInput)
        ));
        assert_eq!(
            launch_kind(true, kind(TerminalSessionKind::Shell), false),
            Ok(Some(SessionKind::Shell))
        );
        assert_eq!(
            launch_kind(true, kind(TerminalSessionKind::Command), false),
            Ok(Some(SessionKind::Command))
        );
    }
}

impl Session {
    fn stop_process(&mut self) -> std::io::Result<bool> {
        #[cfg(unix)]
        {
            if self.hosted_shell() {
                let Some(workload) = self.workload.as_ref().filter(|workload| !workload.degraded) else {
                    return Ok(false);
                };
                let Some(native) = workload.native.as_ref() else {
                    return Ok(false);
                };
                if guests::native_presence(native) != guests::NativePresence::Present {
                    return Ok(false);
                }
                // Recheck the PTY foreground owner immediately before signaling its group.
                let group = self.pty.foreground_group()?;
                if group != native.group {
                    return Ok(false);
                }
                self.pty.terminate_foreground_group(native.group, libc::SIGTERM)?;
                return Ok(true);
            }
        }
        self.pty.stop()
    }

    /// Retire an idle disconnected host without signaling any foreground job.
    fn retire_host(&mut self) -> std::io::Result<bool> {
        if self.workload.is_some() {
            return Ok(false);
        }
        self.pty.stop()
    }

    fn receipt(&self, attachment: u64, sequence: u64) -> Option<InputRecord> {
        if sequence == 0 {
            return None;
        }
        self.ledger
            .lock()
            .ok()
            .and_then(|ledger| ledger.find(attachment, sequence).cloned())
    }

    fn state(
        &mut self,
        fence: &ManagedFence,
        offset: Option<u64>,
        receipt: Option<InputRecord>,
    ) -> Result<TerminalState, Error> {
        let processes_active = Some(self.pty.is_active().map_err(path_error)?);
        let exit_code = self.pty.exit_code().map_err(path_error)?;
        if processes_active == Some(false) {
            self.binding.take();
        }
        let guarded = self.policy == Policy::Guarded;
        let (attachment_generation, attachment_id) = if guarded {
            (
                self.writer.attachment.load(Ordering::SeqCst),
                self.attachment_id.clone(),
            )
        } else {
            (0, String::new())
        };
        let receipt = if guarded {
            let attachment = self.writer.attachment.load(Ordering::SeqCst);
            receipt.or_else(|| self.receipt(attachment, self.sequence))
        } else {
            None
        };
        let output = lock(&self.output)?;
        let first = output.end - output.bytes.len() as u64;
        let requested = offset.unwrap_or(output.end);
        if requested > output.end {
            return Err(Error::ManagedInvalidInput);
        }
        let start = requested.max(first);
        Ok(TerminalState {
            fence: Some(fence.clone()),
            session_id: self.launch.session_id.clone(),
            run_id: self.run_id.clone(),
            stop_requested: self.stop_requested,
            exit_code,
            processes_active,
            output_offset: start,
            output_end: output.end,
            output: if offset.is_some() {
                output
                    .bytes
                    .iter()
                    .skip((start - first) as usize)
                    .take(PAGE_BYTES)
                    .copied()
                    .collect()
            } else {
                Vec::new()
            },
            output_truncated: requested < first,
            accepted_input_sequence: self.sequence,
            accepted_resize_sequence: self.last_resize.map_or(0, |(sequence, _)| sequence),
            input_failed: self.failed.load(Ordering::Acquire),
            output_closed: output.closed,
            detached_shell_directory: None,
            guarded: Some(guarded),
            label: self.label.clone(),
            attachment_generation,
            attachment_id,
            input_receipt: receipt.as_ref().map(InputRecord::proto),
            workload_id: self.workload.as_ref().map(|workload| workload.id.clone()),
            workload_generation: self.workload.as_ref().map_or(0, |workload| workload.generation),
            retained: self
                .workload
                .as_ref()
                .filter(|workload| !workload.degraded)
                .map(|workload| workload.retained),
        })
    }
}

#[cfg(all(test, unix))]
mod workload_identity_tests {
    use super::*;

    #[test]
    fn hosted_wrappers_settle_while_ordinary_jobs_project_immediately() {
        for wrapper in ["bash", "zsh", "fish", "powershell.exe", "warpai-companion", "warpai-companion-new", "warpai-wsl-companion"] {
            assert_eq!(hosted_settle_duration(wrapper), Some(HOSTED_WRAPPER_SETTLE), "{wrapper}");
        }
        for job in ["qodercn", "sleep", "codex", "herdr", "python3"] {
            assert_eq!(hosted_settle_duration(job), None, "{job}");
        }
    }

    #[test]
    fn native_identity_rejects_pid_reuse_without_a_shared_member() {
        let native = |group, started, members: Vec<(u32, u64)>| guests::NativeForeground {
            group,
            started,
            session: 7,
            tty: 9,
            program: "sleep".into(),
            members,
        };
        let original = native(100, 1000, vec![(100, 1000), (101, 1000)]);
        assert!(same_native(&original, &original));
        assert!(same_native(
            &original,
            &native(100, 1000, vec![(100, 1000)])
        ));
        assert!(same_native(
            &original,
            &native(100, 2000, vec![(101, 1000)])
        ));
        assert!(!same_native(
            &original,
            &native(100, 2000, vec![(100, 2000)])
        ));
        assert!(!same_native(
            &original,
            &native(101, 1000, vec![(100, 1000)])
        ));
        let mut other_tty = original.clone();
        other_tty.tty = 10;
        assert!(!same_native(&original, &other_tty));
        let mut other_session = original.clone();
        other_session.session = 8;
        assert!(!same_native(&original, &other_session));
    }

    #[test]
    fn projections_keep_verified_identity_without_live_proof_while_owner_is_busy() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let terminals = Terminals::default();
        let projects = tasks::Projects::new(&root);
        let fence = ManagedFence {
            service_id: Uuid::new_v4().to_string(),
            service_boot_id: Uuid::new_v4().to_string(),
            connection_id: Uuid::new_v4().to_string(),
            project_id: Uuid::new_v4().to_string(),
        };
        let state = terminals
            .launch(
                TerminalLaunch {
                    fence: Some(fence.clone()),
                    session_id: Uuid::new_v4().to_string(),
                    executable: "/bin/sleep".into(),
                    arguments: vec!["30".into()],
                    columns: 80,
                    rows: 24,
                    guarded: true,
                    session_kind: Some(TerminalSessionKind::Command as i32),
                    ..Default::default()
                },
                &fence,
                &root,
                &projects,
                false,
                false,
                |_, _| Ok(()),
            )
            .unwrap();
        let workload_id = state.workload_id.clone().unwrap();
        let live = terminals.projections("", &fence.project_id);
        let live_row = match &live[0] {
            WorkloadProjection::Live(row) => row.clone(),
            _ => panic!("Expected live projection"),
        };
        assert_eq!(live_row.state, "live");
        assert_eq!(live_row.workload_id.as_deref(), Some(workload_id.as_str()));
        assert_eq!(live_row.retained, Some(true));
        assert_eq!(live_row.writer_attached, Some(true));
        assert_eq!(live_row.logs_available, Some(true));

        let owner = terminals
            .owners
            .lock()
            .unwrap()
            .get(&state.session_id)
            .unwrap()
            .clone();
        let guard = owner.lock().unwrap();
        let busy = terminals.projections("", &fence.project_id);
        match busy.as_slice() {
            [WorkloadProjection::Busy { session_id, row }] => {
                assert_eq!(session_id, &state.session_id);
                let row = row.as_ref().expect("Verified snapshot must survive contention");
                assert_eq!(row.state, "unknown");
                assert_eq!(row.session_id, state.session_id);
                assert_eq!(row.run_id, state.run_id);
                assert_eq!(row.workload_id.as_deref(), Some(workload_id.as_str()));
                assert_eq!(row.workload_generation, 1);
                assert_eq!(row.writer_attached, None);
                assert_eq!(row.retained, None);
                assert_eq!(row.logs_available, None);
            }
            _ => panic!("Expected busy projection while owner is locked"),
        }
        drop(guard);
        let restored = terminals.projections("", &fence.project_id);
        match &restored[0] {
            WorkloadProjection::Live(row) => {
                assert_eq!(row.state, "live");
                assert_eq!(row.workload_id.as_deref(), Some(workload_id.as_str()));
                assert_eq!(row.retained, Some(true));
                assert_eq!(row.writer_attached, Some(true));
                assert_eq!(row.logs_available, Some(true));
            }
            _ => panic!("Expected proof to recover after contention"),
        }
    }
}
