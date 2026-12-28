//! Native MCP follows the remote Agent process lifetime, independently of UI attachments.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::Mutex,
};
#[cfg(target_os = "linux")]
use std::os::unix::fs::MetadataExt;

struct Process {
    parent: u32,
    group: u32,
    session: u32,
    tty: i64,
    foreground: i64,
    started: u64,
    program: String,
}

/// Bounded, shell-safe program basename; never includes arguments or paths.
fn sanitize_program(value: &str) -> String {
    let value = value.rsplit(['/', '\\']).next().unwrap_or(value);
    let value: String = value
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect();
    if value.is_empty() { "process".into() } else { value }
}

fn path_program(path: &Path) -> Option<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(sanitize_program)
        .filter(|name| name != "process")
}

pub(super) fn distribution_namespace(distribution: &str) -> std::io::Result<String> {
    use sha2::Digest;
    if distribution.is_empty()
        || distribution.len() > 256
        || distribution.chars().any(char::is_control)
    {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    // Imported guests can share a home mount; their service state must still stay separate.
    Ok(format!(
        "{:x}",
        sha2::Sha256::digest(distribution.as_bytes())
    ))
}

#[cfg(target_os = "linux")]
fn process(pid: u32) -> std::io::Result<Process> {
    if pid <= 1 {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let directory = PathBuf::from(format!("/proc/{pid}"));
    // Kernel process metadata proves account ownership without reading command arguments.
    if directory.metadata()?.uid() != unsafe { libc::geteuid() } {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let stat = std::fs::read_to_string(directory.join("stat"))?;
    let mut process = parse_stat(&stat)?;
    if let Some(program) = std::fs::read_link(directory.join("exe"))
        .ok()
        .and_then(|path| path_program(&path))
    {
        process.program = program;
    }
    Ok(process)
}

#[cfg(target_os = "linux")]
fn parse_stat(stat: &str) -> std::io::Result<Process> {
    let invalid = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    if stat.len() > 16384 {
        return Err(invalid());
    }
    let (_, rest) = stat.split_once('(').ok_or_else(invalid)?;
    let (comm, rest) = rest.rsplit_once(')').ok_or_else(invalid)?;
    let fields: Vec<_> = rest.split_whitespace().collect();
    if fields.len() < 20 {
        return Err(invalid());
    }
    if matches!(fields[0], "Z" | "X" | "x") {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    Ok(Process {
        parent: fields[1].parse().map_err(|_| invalid())?,
        group: fields[2].parse().map_err(|_| invalid())?,
        session: fields[3].parse().map_err(|_| invalid())?,
        tty: fields[4].parse().map_err(|_| invalid())?,
        foreground: fields[5].parse().map_err(|_| invalid())?,
        started: fields[19].parse().map_err(|_| invalid())?,
        program: sanitize_program(comm),
    })
}

#[cfg(unix)]
fn foreground_owner(peer: u32) -> std::io::Result<u32> {
    let mut current = peer;
    for _ in 0..32 {
        let parent = process(current)?;
        // MCP plugin hosts can create a child group; the live foreground ancestor owns the pane.
        if parent.tty != 0 && parent.foreground == i64::from(parent.group) {
            let owner = ancestor(current, parent.group)?;
            if owner.tty == parent.tty && owner.foreground == i64::from(parent.group) {
                return Ok(parent.group);
            }
        }
        if parent.parent <= 1 || parent.parent == current { break; }
        current = parent.parent;
    }
    Err(std::io::ErrorKind::PermissionDenied.into())
}

#[cfg(target_os = "linux")]
pub(super) fn native_directory(agent: u32) -> std::io::Result<PathBuf> {
    let owner = process(agent)?;
    let directory = std::fs::read_link(format!("/proc/{agent}/cwd"))?.canonicalize()?;
    if process(agent)?.started != owner.started {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    Ok(directory)
}

#[cfg(target_os = "macos")]
fn process(pid: u32) -> std::io::Result<Process> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&info);
    if pid <= 1 {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    if pid > i32::MAX as u32 {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let count = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0,
        (&mut info as *mut libc::proc_bsdinfo).cast(), size as i32) };
    if count != size as i32 {
        if unsafe { libc::kill(pid as i32, 0) } == 0 {
            // proc_pidinfo returns zero bytes for exiting/zombie tasks that can still be signalled.
            return Err(std::io::ErrorKind::NotFound.into());
        }
        let error = std::io::Error::last_os_error();
        return Err(match error.raw_os_error() {
            Some(libc::ESRCH) => std::io::ErrorKind::NotFound.into(),
            Some(libc::EPERM) | Some(libc::EACCES) => std::io::ErrorKind::PermissionDenied.into(),
            _ => error,
        });
    }
    if info.pbi_uid != unsafe { libc::geteuid() } {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    if info.pbi_status == 5 /* SZOMB */ {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let session = unsafe { libc::getsid(pid as i32) };
    if session < 0 {
        let error = std::io::Error::last_os_error();
        return Err(match error.raw_os_error() {
            Some(libc::ESRCH) => std::io::ErrorKind::NotFound.into(),
            _ => error,
        });
    }
    let mut path = [0u8; 4096];
    let length = unsafe { libc::proc_pidpath(pid as i32, path.as_mut_ptr().cast(), path.len() as u32) };
    let program = (length > 0)
        .then(|| std::str::from_utf8(&path[..length as usize]).ok())
        .flatten()
        .and_then(|path| path_program(Path::new(path)))
        .unwrap_or_else(|| {
            let bytes: Vec<u8> = info.pbi_name.iter().map(|&byte| byte as u8).collect();
            let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
            sanitize_program(&String::from_utf8_lossy(&bytes[..end]))
        });
    Ok(Process { parent: info.pbi_ppid, group: info.pbi_pgid, session: session as u32,
        tty: if info.e_tdev == u32::MAX { 0 } else { i64::from(info.e_tdev) },
        foreground: i64::from(info.e_tpgid),
        started: info.pbi_start_tvsec.checked_mul(1_000_000)
            .and_then(|value| value.checked_add(info.pbi_start_tvusec))
            .ok_or(std::io::ErrorKind::InvalidData)?,
        program,
    })
}

#[cfg(not(target_os = "linux"))]
fn process_snapshot(pid: u32) -> std::io::Result<sysinfo::System> {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[sysinfo::Pid::from_u32(pid)]),
        true, sysinfo::ProcessRefreshKind::nothing()
            .with_cwd(sysinfo::UpdateKind::Always).with_exe(sysinfo::UpdateKind::Always));
    if system.process(sysinfo::Pid::from_u32(pid)).is_none() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    Ok(system)
}

#[cfg(windows)]
fn process(pid: u32) -> std::io::Result<Process> {
    use windows::{core::Owned, Win32::{Foundation::FILETIME, System::Threading::{
        OpenProcess, GetProcessTimes, GetExitCodeProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    }}};
    if pid <= 1 { return Err(std::io::ErrorKind::PermissionDenied.into()); }
    let handle = unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        .map_err(std::io::Error::other)?) };
    let owner = crate::transport::windows_pipe::process_user_sid(*handle)
        .map_err(std::io::Error::other)?;
    if owner != crate::transport::windows_pipe::current_user_sid().map_err(std::io::Error::other)? {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetProcessTimes(*handle, &mut created, &mut exited, &mut kernel, &mut user) }
        .map_err(std::io::Error::other)?;
    let snapshot = process_snapshot(pid)?;
    let entry = snapshot.process(sysinfo::Pid::from_u32(pid));
    let parent = entry.and_then(|value| value.parent())
        .ok_or(std::io::ErrorKind::PermissionDenied)?.as_u32();
    let program = entry.and_then(|value| value.exe()).and_then(path_program)
        .unwrap_or_else(|| "process".into());
    let mut status = 0;
    unsafe { GetExitCodeProcess(*handle, &mut status) }.map_err(std::io::Error::other)?;
    if status != 259 /* STILL_ACTIVE */ { return Err(std::io::ErrorKind::NotFound.into()); }
    Ok(Process { parent, group: 0, session: 0, tty: 0, foreground: 0,
        started: (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime),
        program })
}

#[cfg(not(target_os = "linux"))]
pub(super) fn native_directory(agent: u32) -> std::io::Result<PathBuf> {
    let owner = process(agent)?;
    let snapshot = process_snapshot(agent)?;
    let path = snapshot.process(sysinfo::Pid::from_u32(agent)).and_then(|value| value.cwd())
        .ok_or(std::io::ErrorKind::PermissionDenied)?.canonicalize()?;
    if process(agent)?.started != owner.started { return Err(std::io::ErrorKind::PermissionDenied.into()); }
    Ok(path)
}

#[cfg(windows)]
fn foreground_owner(peer: u32) -> std::io::Result<u32> {
    // Windows consoles have no Unix foreground group. Verify the live child of a
    // native interactive shell in this MCP peer's ancestry instead of inventing a tty.
    let mut current = peer;
    for _ in 0..32 {
        let owner = process(current)?;
        let parent = process(owner.parent)?;
        let snapshot = process_snapshot(owner.parent)?;
        let name = snapshot.process(sysinfo::Pid::from_u32(owner.parent))
            .and_then(|value| value.exe()).and_then(|path| path.file_name())
            .and_then(|name| name.to_str()).unwrap_or("").to_ascii_lowercase();
        if matches!(name.as_str(), "cmd.exe" | "powershell.exe" | "pwsh.exe") && current != peer {
            if process(owner.parent)?.started == parent.started { return Ok(current); }
        }
        if owner.parent <= 1 || owner.parent == current { break; }
        current = owner.parent;
    }
    Err(std::io::ErrorKind::PermissionDenied.into())
}

fn native_owner_matches(owner: &Process, pid: u32, peer: u32) -> bool {
    #[cfg(unix)]
    { let _ = peer; owner.group == pid && owner.tty != 0 && owner.foreground == i64::from(pid) }
    #[cfg(windows)]
    { let _ = owner; foreground_owner(peer).is_ok_and(|candidate| candidate == pid) }
}

fn ancestor(mut peer: u32, agent: u32) -> std::io::Result<Process> {
    for _ in 0..32 {
        let current = process(peer)?;
        if peer == agent {
            return Ok(current);
        }
        if current.parent == peer {
            break;
        }
        peer = current.parent;
    }
    Err(std::io::ErrorKind::PermissionDenied.into())
}

#[cfg(unix)]
pub(super) fn owns_foreground(owner: &GuestOwner, leader: u32) -> bool {
    owner.pid > 1 && owner.pid <= i32::MAX as u32
        && process(owner.pid).is_ok_and(|p| p.started == owner.started
            && p.tty != 0 && p.group == owner.pid && p.foreground == i64::from(owner.pid))
        && unsafe { libc::getsid(owner.pid as i32) } == leader as i32
}

/// One verified native foreground process group in a Guardian-owned shell PTY.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NativeForeground {
    pub(super) group: u32,
    pub(super) started: u64,
    pub(super) session: u32,
    pub(super) tty: i64,
    pub(super) program: String,
    pub(super) members: Vec<(u32, u64)>,
}

/// Confirmed shell prompt, a verified foreground job, or an unavailable observation.
#[derive(Clone, Debug)]
pub(super) enum ForegroundObservation {
    Idle,
    Job(NativeForeground),
    Unavailable,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NativePresence {
    Present,
    Gone,
    Unknown,
}

/// Reconfirm a captured job generation without trusting a reused PID alone.
#[cfg(unix)]
pub(super) fn native_presence(native: &NativeForeground) -> NativePresence {
    let mut unknown = false;
    for (pid, started) in &native.members {
        match process(*pid) {
            Ok(current)
                if current.started == *started
                    && current.group == native.group
                    && current.session == native.session
                    && current.tty == native.tty =>
            {
                return NativePresence::Present;
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => unknown = true,
        }
    }
    if unknown {
        NativePresence::Unknown
    } else {
        NativePresence::Gone
    }
}

#[cfg(not(unix))]
pub(super) fn native_presence(_native: &NativeForeground) -> NativePresence {
    NativePresence::Unknown
}

#[cfg(target_os = "linux")]
fn group_members(group: u32) -> std::io::Result<Vec<u32>> {
    let mut members = Vec::new();
    for (count, entry) in std::fs::read_dir("/proc")?.enumerate() {
        if count >= 16384 {
            return Err(std::io::Error::other("Process scan exceeds its bound"));
        }
        let entry = entry?;
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else {
            continue;
        };
        match process(pid) {
            Ok(process) if process.group == group => {
                members.push(pid);
                if members.len() >= 4096 {
                    return Err(std::io::Error::other("Process group exceeds its bound"));
                }
            }
            Ok(_) => {}
            Err(error) if matches!(error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(members)
}

#[cfg(target_os = "macos")]
fn group_members(group: u32) -> std::io::Result<Vec<u32>> {
    let mut pids = [0i32; 4096];
    let bytes = unsafe {
        libc::proc_listpids(
            2, /* PROC_PGRP_ONLY */
            group,
            pids.as_mut_ptr().cast(),
            std::mem::size_of_val(&pids) as _,
        )
    };
    if bytes <= 0 || bytes as usize >= std::mem::size_of_val(&pids) || bytes as usize % 4 != 0 {
        return Err(std::io::Error::other("Owned foreground group is unavailable"));
    }
    Ok(pids[..bytes as usize / 4]
        .iter()
        .filter(|pid| **pid > 1)
        .map(|pid| *pid as u32)
        .collect())
}

/// True only when the foreground group leader is a verified control/transport
/// peer and every member is that peer or its ancestor. A real job that merely
/// spawns a helper stays visible because the leader is not a peer.
#[cfg(unix)]
fn suppressed_foreground(
    foreground: u32,
    members: &[(u32, u64, String)],
    suppressed: &HashSet<u32>,
) -> bool {
    if members.is_empty() || !suppressed.contains(&foreground) {
        return false;
    }
    let pids: HashSet<u32> = members.iter().map(|(pid, _, _)| *pid).collect();
    let mut allowed = HashSet::new();
    for peer in suppressed.iter().copied().filter(|pid| pids.contains(pid)) {
        allowed.insert(peer);
        let mut current = peer;
        for _ in 0..32 {
            let Ok(process) = process(current) else { break };
            if process.parent <= 1 || !pids.contains(&process.parent) {
                break;
            }
            if !allowed.insert(process.parent) {
                break;
            }
            current = process.parent;
        }
    }
    members.iter().all(|(pid, _, _)| allowed.contains(pid))
}

/// Observe foreground ownership of a Guardian-owned shell without scanning argv.
#[cfg(unix)]
pub(super) fn observe_foreground(
    pty: &crate::native_pty::NativePty,
    suppressed: &HashSet<u32>,
) -> ForegroundObservation {
    let leader = pty.session_leader();
    let tty = pty.tty_device() as i64;
    let foreground = match pty.foreground_group() {
        Ok(foreground) => foreground,
        Err(_) => return ForegroundObservation::Unavailable,
    };
    if foreground <= 1 || foreground == leader {
        return ForegroundObservation::Idle;
    }
    for attempt in 0..2 {
        let pids = match group_members(foreground) {
            Ok(pids) => pids,
            Err(_) => return ForegroundObservation::Unavailable,
        };
        let mut members = Vec::new();
        let mut unavailable = false;
        for pid in pids {
            match process(pid) {
                Ok(process)
                    if process.group == foreground
                        && process.session == leader
                        && process.tty == tty
                        && process.tty != 0
                        && process.foreground == i64::from(foreground)
                        && process.started > 0 =>
                {
                    members.push((pid, process.started, process.program));
                }
                Ok(_) => unavailable = true,
                Err(error) if matches!(error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied) => {
                    unavailable = true;
                }
                Err(_) => return ForegroundObservation::Unavailable,
            }
        }
        members.sort_by_key(|(pid, _, _)| *pid);
        if members.is_empty() {
            // A group can disappear between tcgetpgrp and the bounded scan.
            let now = pty.foreground_group().ok();
            if now.is_none_or(|now| now <= 1 || now == leader) {
                return ForegroundObservation::Idle;
            }
            if attempt == 1 {
                return ForegroundObservation::Unavailable;
            }
            continue;
        }
        if unavailable {
            if attempt == 1 {
                return ForegroundObservation::Unavailable;
            }
            continue;
        }
        if suppressed_foreground(foreground, &members, suppressed) {
            return ForegroundObservation::Idle;
        }
        let leader_entry = members.iter().find(|(pid, _, _)| *pid == foreground);
        let started = leader_entry
            .map(|(_, started, _)| *started)
            .unwrap_or_else(|| members.iter().map(|(_, started, _)| *started).min().unwrap_or(0));
        let program = leader_entry
            .map(|(_, _, program)| program.clone())
            .or_else(|| members.first().map(|(_, _, program)| program.clone()))
            .unwrap_or_else(|| "process".into());
        return ForegroundObservation::Job(NativeForeground {
            group: foreground,
            started,
            session: leader,
            tty,
            program: sanitize_program(&program),
            members: members.into_iter().map(|(pid, started, _)| (pid, started)).collect(),
        });
    }
    ForegroundObservation::Unavailable
}

#[cfg(not(unix))]
pub(super) fn observe_foreground(
    _pty: &crate::native_pty::NativePty,
    _suppressed: &HashSet<u32>,
) -> ForegroundObservation {
    ForegroundObservation::Unsupported
}

struct Guest {
    started: u64,
    shell: u32,
    shell_started: u64,
    input_epoch: Option<u64>,
    native_activity: Option<crate::readiness::Activity>,
    root: PathBuf,
    program: String,
    run: String,
    binding: tasks::RunBinding,
}

pub(super) struct Guests {
    runs: Mutex<HashMap<u32, Guest>>,
    preferences_path: PathBuf,
}

impl Guests {
    pub fn new(preferences_path: PathBuf) -> Self {
        Self {
            runs: Mutex::new(HashMap::new()),
            preferences_path,
        }
    }

    fn programs(&self) -> Option<HashSet<String>> {
        let mut bytes = Vec::new();
        std::fs::File::open(&self.preferences_path)
            .ok()?
            .take(512 * 1024 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > 512 * 1024 {
            return None;
        }
        serde_json::from_slice::<crate::setup::Preferences>(&bytes)
            .ok()
            .map(|preferences| {
                if !preferences.enabled { return HashSet::new(); }
                preferences.selected.values().filter(|entry| entry.active
                    && native_executable(&entry.executable))
                    .map(|entry| entry.program.clone()).collect()
            })
    }

    pub fn reap_and_active(&self) -> bool {
        let Ok(mut guests) = self.runs.lock() else {
            return true;
        };
        if guests.is_empty() {
            return false;
        }
        let programs = self.programs().unwrap_or_default();
        guests.retain(|pid, guest| {
            programs.contains(&guest.program)
                && process(*pid).is_ok_and(|process| process.started == guest.started)
        });
        !guests.is_empty()
    }

    #[cfg(unix)]
    pub(super) fn foreground_owner(&self, root: Option<&Path>, name: &str) -> Result<GuestOwner, ManagedErrorCode> {
        self.reap_and_active();
        let root = root.map(crate::project_root).transpose().map_err(|_| ManagedErrorCode::ManagedInvalidInput)?.map(PathBuf::from);
        let runs = self.runs.lock().map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        let mut found = None;
        for (&pid, guest) in runs.iter().filter(|(_, guest)| root.as_ref().is_none_or(|root| &guest.root == root)) {
            if guest.binding.broker.agent_retention(&guest.binding.terminal, &guest.run, name, None)
                .map_err(|_| ManagedErrorCode::ManagedUnavailable)? {
                if found.is_some() { return Err(ManagedErrorCode::ManagedConflict); }
                found = Some(GuestOwner { pid, started: guest.started, agent_name: name.to_owned() });
            }
        }
        found.ok_or(ManagedErrorCode::ManagedNotFound)
    }

    pub fn native(
        &self,
        root: &Path,
        request: crate::wsl_setup::NativeRequest,
    ) -> Result<Option<crate::wsl_setup::NativeState>, ManagedErrorCode> {
        use crate::wsl_setup::{NativeAction, NativeState};
        self.reap_and_active();
        let root = PathBuf::from(
            crate::project_root(root).map_err(|_| ManagedErrorCode::ManagedInvalidInput)?,
        );
        let shell = process(request.shell_pid).map_err(path_error)?;
        let mut runs = self
            .runs
            .lock()
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        let Some((pid, guest)) = runs.iter_mut().find(|(pid, guest)| {
            guest.root == root
                && (guest.shell == request.shell_pid && guest.shell_started == shell.started
                    || ancestor(**pid, request.shell_pid).is_ok_and(|owner|
                        owner.started == shell.started && owner.tty != 0
                            && owner.foreground == i64::from(**pid)))
        }) else {
            return Ok(None);
        };
        let owner = process(*pid).map_err(path_error)?;
        if owner.started != guest.started
            || cfg!(unix) && (owner.foreground != i64::from(*pid) || owner.tty == 0) {
            return Ok(None);
        }
        let broker = &guest.binding.broker;
        let terminal = &guest.binding.terminal;
        let mut state = NativeState {
            run: guest.run.clone(),
            program: guest.program.clone(),
            wake: None,
            valid: false,
            activity: None,
            pending_work: None,
        };
        match request.action {
            NativeAction::Observe {
                draft,
                blocked,
                input_epoch,
                submitted,
                cancelled,
                native_ready,
                screen_run,
                screen_activity,
            } => {
                if screen_run.as_ref().is_some_and(|run| run != &guest.run) {
                    // A replaced foreground run is discoverable, but old evidence cannot affect it.
                    state.activity = broker.terminal_activity(terminal);
                    return Ok(Some(state));
                }
                if guest.input_epoch.is_some_and(|epoch| epoch != input_epoch) {
                    broker.native_input(terminal, submitted, cancelled);
                }
                guest.input_epoch = Some(input_epoch);
                broker.input_guard(terminal, draft, blocked);
                let native_activity = native_ready.map(|ready| {
                    use crate::readiness::Activity;
                    if ready { Activity::Idle } else if blocked { Activity::WaitingApproval } else { Activity::Working }
                });
                if let Some(activity) = native_activity.filter(|_| native_activity != guest.native_activity) {
                    broker.activity(terminal, activity);
                    guest.native_activity = Some(activity);
                }
                if screen_run.is_some() {
                    if !submitted && !cancelled {
                        if let (Some(activity), Some(context)) = (screen_activity, broker.screen_context(terminal)) {
                            broker.observe_screen(terminal, &context, activity);
                        }
                    }
                    state.activity = broker.terminal_activity(terminal);
                    state.pending_work = Some(broker.pending_work().iter().any(|work| work.terminal == *terminal && work.run == guest.run));
                }
                state.wake = broker
                    .wakeups()
                    .into_iter()
                    .find(|wake| wake.terminal == *terminal && wake.run == guest.run);
            }
            NativeAction::Claim { wake }
            | NativeAction::Validate { wake }
            | NativeAction::Finish { wake, .. }
                if wake.terminal != *terminal || wake.run != guest.run =>
            {
                return Err(ManagedErrorCode::ManagedStaleAttachment);
            }
            NativeAction::Claim { wake } => {
                state.valid = broker.claim_wake(&wake);
                if state.valid { broker.discard_native_draft(&wake); }
                state.wake = Some(wake);
            }
            NativeAction::Validate { wake } => {
                state.valid = broker.wake_valid(&wake);
                state.wake = Some(wake);
            }
            NativeAction::Finish { wake, submitted } => {
                broker.finish_wake(&wake, submitted);
            }
        }
        Ok(Some(state))
    }

    pub fn bind(
        &self,
        projects: &tasks::Projects,
        fence: &ManagedFence,
        root: &Path,
        peer: Option<u32>,
        pid: u32,
        program: &str,
    ) -> Result<GuestMcpBound, ManagedErrorCode> {
        if program.is_empty()
            || program.len() > 64
            || program == crate::OPERATOR_PROGRAM
            || !program
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        if !self
            .programs()
            .is_some_and(|programs| programs.contains(program))
        {
            return Err(ManagedErrorCode::ManagedPermissionDenied);
        }
        let owner = ancestor(peer.ok_or(ManagedErrorCode::ManagedPermissionDenied)?, pid)
            .map_err(path_error)?;
        if !native_owner_matches(&owner, pid, peer.ok_or(ManagedErrorCode::ManagedPermissionDenied)?) {
            return Err(ManagedErrorCode::ManagedPermissionDenied);
        }
        let shell = process(owner.parent).map_err(path_error)?;
        let root = PathBuf::from(
            crate::project_root(root).map_err(|_| ManagedErrorCode::ManagedInvalidInput)?,
        );
        if !projects.wsl_scope && PathBuf::from(crate::project_root(&native_directory(pid).map_err(path_error)?)
            .map_err(|_| ManagedErrorCode::ManagedInvalidInput)?) != root {
            return Err(ManagedErrorCode::ManagedPermissionDenied);
        }
        let mut guests = self
            .runs
            .lock()
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        if guests
            .get(&pid)
            .is_some_and(|guest| guest.started != owner.started)
        {
            guests.remove(&pid);
        }
        if let Some(guest) = guests.get(&pid) {
            if guest.root != root || guest.program != program {
                return Err(ManagedErrorCode::ManagedConflict);
            }
        } else {
            let terminal = Uuid::new_v4().to_string();
            let run = Uuid::new_v4().to_string();
            let binding = projects.bind_run(fence, &root, &terminal, &run, program)?;
            guests.insert(
                pid,
                Guest {
                    started: owner.started,
                    shell: owner.parent,
                    shell_started: shell.started,
                    input_epoch: None,
                    native_activity: None,
                    root,
                    program: program.into(),
                    run,
                    binding,
                },
            );
        }
        let guest = guests
            .get(&pid)
            .ok_or(ManagedErrorCode::ManagedUnavailable)?;
        let value = |name: &str| {
            guest
                .binding
                .environment
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .ok_or(ManagedErrorCode::ManagedUnavailable)
        };
        Ok(GuestMcpBound {
            fence: Some(fence.clone()),
            endpoint: value(crate::transport::ENDPOINT)?,
            terminal: value(crate::transport::TERMINAL)?,
            capability: value(crate::transport::CAPABILITY)?,
            run: guest.run.clone(),
        })
    }
}

pub(super) async fn serve_mcp(program: String) -> anyhow::Result<()> {
    use rmcp::ServiceExt;
    #[cfg(unix)]
    let peer = u32::try_from(unsafe { libc::getppid() })?;
    #[cfg(windows)]
    let peer = std::process::id();
    let agent = foreground_owner(peer)?;
    // Plugin hosts can launch MCP from their own package directory rather than the Agent's checkout.
    let directory = native_directory(agent)?;
    let directory = directory
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("Guest directory must be UTF-8"))?
        .to_owned();
    let mut client = crate::ssh_remote::HostClient::connect_local(&directory)
        .await
        .map_err(|_| anyhow::anyhow!("WSL service unavailable"))?;
    let binding = client
        .guest_mcp_bind(agent, program)
        .await
        .map_err(|_| anyhow::anyhow!("Native Agent binding unavailable"))?;
    let bridge = crate::mcp::Bridge::from_guest_binding(binding, directory);
    // The service holds the process-owned run even when this MCP connection ends.
    drop(client);
    bridge
        .serve(crate::mcp::legacy_transport(rmcp::transport::stdio()).await?)
        .await?
        .waiting()
        .await?;
    Ok(())
}

fn native_executable(path: &Path) -> bool {
    #[cfg(all(feature = "wsl_companion", target_os = "linux"))]
    { crate::wsl_setup::native_executable(path) }
    #[cfg(not(all(feature = "wsl_companion", target_os = "linux")))]
    { path.canonicalize().is_ok_and(|path| path.is_file()) }
}

#[cfg(all(test, not(target_os = "linux")))]
mod native_process_tests {
    use super::*;
    #[test]
    fn native_process_identity_and_directory_are_verified_without_command_arguments() {
        let pid = std::process::id();
        let owner = process(pid).unwrap();
        assert!(owner.started > 0);
        assert_eq!(ancestor(pid, pid).unwrap().started, owner.started);
        assert_eq!(native_directory(pid).unwrap(), std::env::current_dir().unwrap().canonicalize().unwrap());
        assert!(process(u32::MAX).is_err());
        assert!(ancestor(pid, u32::MAX).is_err());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn distributions_remain_distinct_even_with_a_shared_home() {
        let first = distribution_namespace("Custom Linux 多语言").unwrap();
        assert_eq!(first.len(), 64);
        assert_ne!(first, distribution_namespace("Other Linux").unwrap());
        assert!(distribution_namespace("").is_err());
        assert!(distribution_namespace("bad\nname").is_err());
    }
    #[test]
    fn linux_process_identity_handles_parentheses_and_rejects_zombies() {
        let stat = |state: &str| {
            format!("42 (agent (worker)) {state} 7 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 1234 0")
        };
        let owner = parse_stat(&stat("S")).unwrap();
        assert_eq!(owner.parent, 7);
        assert_eq!(owner.started, 1234);
        assert!(matches!(
            parse_stat(&stat("Z")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        ));
        assert!(parse_stat("42 malformed").is_err());
        assert!(ancestor(std::process::id(), std::process::id()).is_ok());
        assert!(ancestor(std::process::id(), u32::MAX).is_err());
    }
    #[test]
    fn native_binding_survives_attachment_and_ends_with_process() {
        check_native_binding(false);
    }
    #[test]
    fn native_git_binding_registers_and_ends_with_process() {
        check_native_binding(true);
    }
    fn check_native_binding(git_project: bool) {
        let directory = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        if git_project { crate::worktrees::tests::git(project.path(), &["init", "-q"]); }
        let projects = tasks::Projects::new(directory.path());
        let installed = crate::setup::Installed {
            active: true,
            program: "fixture".into(),
            executable: "/bin/sh".into(),
            adapter: crate::setup::Adapter::Codex("/unused/fixture.toml".into()),
            bridge: "/unused/bridge".into(),
            server_name: crate::setup::SSH_SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        let preferences = crate::setup::Preferences {
            enabled: true,
            selected: [("fixture".into(), installed)].into_iter().collect(),
            ..Default::default()
        };
        crate::setup::save_preferences(&directory.path().join("mcp-settings.json"), &preferences)
            .unwrap();
        let mut child = crate::native_pty::NativePty::spawn(
            Path::new("/bin/sh"),
            &["-c".into(), "set -m; echo $$; /bin/sleep 30 & echo $!; wait".into()],
            project.path(),
            crate::native_pty::Size {
                columns: 80,
                rows: 24,
            },
        )
        .unwrap();
        let mut output = std::io::BufReader::new(&child.reader);
        let mut pid = String::new();
        std::io::BufRead::read_line(&mut output, &mut pid).unwrap();
        let pid: u32 = pid.trim().parse().unwrap();
        let mut peer = String::new();
        std::io::BufRead::read_line(&mut output, &mut peer).unwrap();
        let peer: u32 = peer.trim().parse().unwrap();
        assert_eq!(foreground_owner(pid).unwrap(), pid);
        assert_eq!(foreground_owner(peer).unwrap(), pid);
        assert_eq!(native_directory(foreground_owner(peer).unwrap()).unwrap(), project.path().canonicalize().unwrap());
        use std::os::unix::process::CommandExt;
        let mut detached_command = std::process::Command::new("/bin/sleep");
        detached_command.arg("30");
        unsafe {
            detached_command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut detached = detached_command.spawn().unwrap();
        assert!(foreground_owner(detached.id()).is_err());
        detached.kill().unwrap();
        detached.wait().unwrap();
        let fence = ManagedFence {
            service_id: Uuid::new_v4().to_string(),
            service_boot_id: Uuid::new_v4().to_string(),
            connection_id: Uuid::new_v4().to_string(),
            project_id: Uuid::new_v4().to_string(),
        };
        let first = projects
            .guests
            .bind(
                &projects,
                &fence,
                project.path(),
                Some(peer),
                pid,
                "fixture",
            )
            .unwrap();
        let visible = projects.guests.runs.lock().unwrap();
        let native_broker = &visible.get(&pid).unwrap().binding.broker;
        let panel = native_broker.operator_panel(&crate::transport::PanelQuery {
            project: project.path().to_str().unwrap().into(), ..Default::default()
        }).unwrap();
        assert!(panel["agents"].as_array().unwrap().iter().any(|agent| agent["agent"]["terminal"] == first.terminal),
            "A verified native process is discoverable before tools/list");
        assert!(native_broker.wakeups().is_empty(), "Discovery cannot invent readiness");
        drop(visible);
        let registered = crate::transport::call(&first.endpoint, &crate::transport::Request {
            protocol_major: crate::transport::PROTOCOL_MAJOR,
            terminal: first.terminal.clone(), capability: first.capability.clone(),
            run: None, defer_initial_ready: true, native_activity: None,
            directory: Some(project.path().to_str().unwrap().into()),
            operation: crate::Operation::AgentRegister { name: String::new() },
        }).unwrap();
        assert_eq!(registered["run"].as_str(), Some(first.run.as_str()));
        let mut later = fence.clone();
        later.connection_id = Uuid::new_v4().to_string();
        let second = projects
            .guests
            .bind(
                &projects,
                &later,
                project.path(),
                Some(peer),
                pid,
                "fixture",
            )
            .unwrap();
        assert_eq!(first.run, second.run);
        assert_eq!(first.terminal, second.terminal);
        let observe = |shell_pid| crate::wsl_setup::NativeRequest {
            shell_pid,
            action: crate::wsl_setup::NativeAction::Observe {
                draft: true,
                blocked: true,
                input_epoch: 1,
                submitted: false,
                cancelled: false,
                native_ready: None,
                screen_run: None,
                screen_activity: None,
            },
        };
        let native = projects
            .guests
            .native(project.path(), observe(std::process::id()))
            .unwrap()
            .unwrap();
        assert_eq!(native.run, first.run);
        assert!(native.wake.is_none());
        assert!(native.activity.is_none(), "legacy clients retain the original response shape");
        let mut stale = observe(std::process::id());
        if let crate::wsl_setup::NativeAction::Observe { screen_run, screen_activity, input_epoch, .. } = &mut stale.action {
            *screen_run = Some(Uuid::new_v4().to_string());
            *screen_activity = Some(crate::readiness::Activity::Idle);
            *input_epoch = 99;
        }
        let replacement = projects.guests.native(project.path(), stale).unwrap().unwrap();
        assert_eq!(replacement.run, first.run);
        assert!(!replacement.valid && replacement.wake.is_none());
        assert_eq!(projects.guests.runs.lock().unwrap()[&pid].input_epoch, Some(1));
        let stale_wake: crate::transport::Wake = serde_json::from_value(serde_json::json!({
            "terminal":first.terminal, "run":Uuid::new_v4().to_string(),
            "message_id":Uuid::new_v4().to_string(), "generation":0, "task_id":null, "revision":null,
        })).unwrap();
        for action in [crate::wsl_setup::NativeAction::Claim { wake:stale_wake.clone() },
            crate::wsl_setup::NativeAction::Validate { wake:stale_wake.clone() },
            crate::wsl_setup::NativeAction::Finish { wake:stale_wake, submitted:true }] {
            assert_eq!(projects.guests.native(project.path(), crate::wsl_setup::NativeRequest {
                shell_pid:std::process::id(), action,
            }).err(), Some(ManagedErrorCode::ManagedStaleAttachment));
        }
        let mut modern = observe(std::process::id());
        if let crate::wsl_setup::NativeAction::Observe { screen_run, .. } = &mut modern.action {
            *screen_run = Some(first.run.clone());
        }
        assert!(projects.guests.native(project.path(), modern.clone()).unwrap().unwrap().activity.is_some());
        for (blocked, ready, expected) in [
            (true, false, crate::readiness::Activity::WaitingApproval),
            (true, false, crate::readiness::Activity::WaitingApproval),
            (false, false, crate::readiness::Activity::Working),
            (false, true, crate::readiness::Activity::Idle),
        ] {
            if let crate::wsl_setup::NativeAction::Observe { blocked: flag, native_ready, .. } = &mut modern.action {
                *flag = blocked;
                *native_ready = Some(ready);
            }
            let state = projects.guests.native(project.path(), modern.clone()).unwrap().unwrap();
            assert_eq!(state.activity, Some(expected), "hook blockers must survive readiness projection");
            assert_eq!(state.run, first.run, "blocking does not disconnect or replace the native MCP run");
            assert!(state.wake.is_none());
        }
        assert!(projects
            .guests
            .native(project.path(), observe(peer))
            .unwrap()
            .is_none());
        assert!(projects
            .guests
            .native(directory.path(), observe(std::process::id()))
            .unwrap()
            .is_none());
        assert!(projects.guests.reap_and_active());
        assert!(projects
            .guests
            .bind(
                &projects,
                &fence,
                project.path(),
                Some(std::process::id()),
                pid,
                "fixture"
            )
            .is_err());
        child.stop().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while child.exit_code().unwrap().is_none() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!projects.guests.reap_and_active());
    }
}

#[cfg(all(test, unix))]
#[test]
fn native_shell_keeps_only_the_registered_foreground_process() {
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let state = tempfile::tempdir().unwrap();
    let projects = tasks::Projects::new(state.path());
    let installed = crate::setup::Installed {
        active: true, program: "fixture".into(), executable: "/bin/sh".into(),
        adapter: crate::setup::Adapter::Codex("/unused/fixture.toml".into()),
        bridge: "/unused/bridge".into(), server_name: crate::setup::SSH_SERVER.into(),
        search_paths: vec![], launch_options: Default::default(),
    };
    crate::setup::save_preferences(&state.path().join("mcp-settings.json"), &crate::setup::Preferences {
        enabled: true, selected: [("fixture".into(), installed)].into_iter().collect(), ..Default::default()
    }).unwrap();
    let fence = ManagedFence {
        service_id: Uuid::new_v4().to_string(), service_boot_id: Uuid::new_v4().to_string(),
        connection_id: Uuid::new_v4().to_string(), project_id: Uuid::new_v4().to_string(),
    };
    let terminals = terminals::Terminals::default();
    let launch = TerminalLaunch {
        fence: Some(fence.clone()), session_id: Uuid::new_v4().to_string(),
        executable: "/bin/sh".into(),
        arguments: vec!["-c".into(), "export TERM_PROGRAM=WarpTerminal; set -m; /bin/sh -c 'echo $$ > pid; read line; echo $$:$line > reply'; read next".into()],
        columns: 80, rows: 24, guarded: true,
        session_kind: Some(TerminalSessionKind::ForegroundShell as i32), ..Default::default()
    };
    let active = terminals.launch(launch, &fence, &root, &projects, false, true, |_, _| Ok(())).unwrap();
    let wait = |file: &str| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(text) = std::fs::read_to_string(root.join(file)) {
                if text.ends_with('\n') { break text.trim().to_owned(); }
            }
            assert!(Instant::now() < deadline, "Missing {file}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let pid = wait("pid").parse::<u32>().unwrap();
    let guest = projects.guests.bind(&projects, &fence, &root, Some(pid), pid, "fixture").unwrap();
    let panel = projects.guests.runs.lock().unwrap()[&pid].binding.broker.operator_panel(
        &crate::transport::PanelQuery { project: root.to_str().unwrap().into(), ..Default::default() }
    ).unwrap();
    let agent = &panel["agents"][0]["agent"];
    assert_eq!(agent["terminal"], guest.terminal);
    let name = agent["name"].as_str().unwrap();
    assert!(projects.guests.foreground_owner(Some(&root), "fixture-incorrect").is_err());
    let owner = projects.guests.foreground_owner(Some(&root), name).unwrap();
    assert_eq!(owner.agent_name, name);
    assert_eq!(projects.guests.foreground_owner(None, name).unwrap(), owner);
    assert!(projects.guests.foreground_owner(Some(state.path()), name).is_err());
    let account = ManagedFence { project_id: String::new(), ..fence.clone() };
    let foreign = ManagedFence { service_id: Uuid::new_v4().to_string(), ..account.clone() };
    assert!(terminals.shell_retention(&foreign, None, owner.clone(), Some(true)).is_err());
    let selected = terminals.shell_retention(&account, None, owner.clone(), Some(true)).unwrap();
    assert_eq!(selected.session_id, active.session_id);
    assert_eq!(selected.retained, Some(true));
    let unkept = terminals.shell_retention(&account, None, owner.clone(), Some(false)).unwrap();
    assert_eq!(unkept.session_id, selected.session_id);
    assert_eq!(unkept.run_id, selected.run_id);
    assert_eq!(unkept.workload_id, selected.workload_id);
    assert_eq!(unkept.workload_generation, selected.workload_generation);
    assert_eq!(unkept.writer_generation, selected.writer_generation);
    assert_eq!(unkept.writer_attached, selected.writer_attached);
    assert_eq!(unkept.retained, Some(false));
    let other = ManagedFence { project_id: Uuid::new_v4().to_string(), ..fence.clone() };
    assert!(terminals.shell_retention(&other, Some(state.path()), owner.clone(), Some(true)).is_err());
    // Login in one scope, cd into the verified guest's checkout before launch.
    let moved = terminals.shell_retention(&other, Some(&root), owner.clone(), Some(true)).unwrap();
    assert_eq!(moved.session_id, active.session_id);
    assert_eq!(moved.retained, Some(true));
    let moved_unkept = terminals.shell_retention(&other, Some(&root), owner.clone(), Some(false)).unwrap();
    assert_eq!(moved_unkept.session_id, moved.session_id);
    assert_eq!(moved_unkept.run_id, moved.run_id);
    assert_eq!(moved_unkept.workload_id, moved.workload_id);
    assert_eq!(moved_unkept.workload_generation, moved.workload_generation);
    assert_eq!(moved_unkept.writer_generation, moved.writer_generation);
    assert_eq!(moved_unkept.retained, Some(false));
    assert!(terminals.shell_retention(&other, Some(&root), owner.clone(), None).is_err());
    let stale = GuestOwner { started: owner.started + 1, ..owner.clone() };
    assert!(terminals.shell_retention(&fence, Some(&root), stale, Some(true)).is_err());
    assert!(terminals.shell_retention(&fence, Some(&root), owner.clone(), None).is_err());
    let kept = terminals.shell_retention(&fence, Some(&root), owner.clone(), Some(true)).unwrap();
    assert_eq!(kept.session_id, active.session_id);
    terminals.disconnect(&fence.connection_id);
    let disconnected = terminals.shell_retention(&fence, Some(&root), owner.clone(), None).unwrap();
    assert_eq!(disconnected.session_id, kept.session_id);
    assert_eq!(disconnected.run_id, kept.run_id);
    assert_eq!(disconnected.workload_id, kept.workload_id);
    assert_eq!(disconnected.workload_generation, kept.workload_generation);
    assert_eq!(disconnected.writer_generation, kept.writer_generation);
    assert_eq!(disconnected.retained, Some(true));
    assert_eq!(disconnected.writer_attached, Some(false));
    assert_eq!(kept.writer_attached, Some(true));
    let next = ManagedFence { connection_id: Uuid::new_v4().to_string(), ..fence };
    let control = TerminalControl {
        fence: Some(next.clone()), session_id: active.session_id, run_id: active.run_id,
        attachment_id: active.attachment_id, attachment_generation: active.attachment_generation,
        action: TerminalAction::TerminalAttach as i32, ..Default::default()
    };
    terminals.control(control.clone(), &next, true).unwrap();
    terminals.control(TerminalControl {
        action: TerminalAction::TerminalInput as i32, input_sequence: 1,
        input: b"continued\n".to_vec(), ..control
    }, &next, true).unwrap();
    assert_eq!(wait("reply"), format!("{pid}:continued"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while process(pid).is_ok() {
        assert!(Instant::now() < deadline, "Foreground child did not exit");
        std::thread::sleep(Duration::from_millis(20));
    }
    terminals.active();
    assert!(terminals.shell_retention(&next, Some(&root), owner, None).is_err());
    terminals.disconnect(&next.connection_id);
}
