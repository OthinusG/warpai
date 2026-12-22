//! Existing SSH selection shared by file tools. Content uses the system SFTP client.
use super::ssh_remote::{ConnectionError, HostClient, SshProfile};
use remote_protocol::proto::*;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, OnceLock, Weak,
    },
};
use tokio::{io::AsyncWriteExt, process::Command, sync::Mutex};

struct AccessPolicy {
    enabled: bool,
    generation: u64,
}
impl AccessPolicy {
    fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.generation = self.generation.wrapping_add(1);
        }
    }
    fn epoch(&self, wsl: bool) -> Result<Option<u64>, ConnectionError> {
        if wsl { return Ok(None); }
        if !self.enabled { return Err(ConnectionError::FeatureUnavailable); }
        Ok(Some(self.generation))
    }
}
static SSH_ACCESS: std::sync::Mutex<AccessPolicy> = std::sync::Mutex::new(AccessPolicy { enabled: true, generation: 0 });

/// Desktop opt-in revokes existing SSH Companion clients without touching OpenSSH's master.
/// Standalone protocol clients remain enabled unless their embedding application sets this policy.
pub fn set_ssh_enabled(enabled: bool) {
    if let Ok(mut policy) = SSH_ACCESS.lock() { policy.set_enabled(enabled); }
    if !enabled {
        if let Some(attachments) = ATTACHMENTS.get() {
            if let Ok(attachments) = attachments.try_lock() {
                for files in attachments.values().filter_map(Weak::upgrade) {
                    if !files.connection.is_wsl() { files.disconnect(); }
                }
            }
        }
    }
}
fn connection_epoch(connection: &SshConnection) -> Result<Option<u64>, ConnectionError> {
    if connection.is_wsl() { return Ok(None); }
    SSH_ACCESS.lock().map_err(|_| ConnectionError::ConnectionLost)?.epoch(false)
}
pub(crate) fn check_ssh_access(epoch: Option<u64>) -> Result<(), ConnectionError> {
    if let Some(epoch) = epoch {
        let current = SSH_ACCESS.lock().map_err(|_| ConnectionError::ConnectionLost)?.epoch(false)?;
        if current != Some(epoch) { return Err(ConnectionError::StaleAttachment); }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SshConnection {
    #[cfg(windows)]
    Wsl { distribution: String, user: String },
    Multiplexed {
        socket: PathBuf,
        wsl: Option<String>,
    },
    Native {
        arguments: Vec<String>,
        session: String,
    },
}
/// Stable control-channel result codes. Raw stderr is never surfaced or retained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlFailure {
    MissingGuardian,
    NoManagedOwner,
    NameCollision,
    StaleTarget,
    UnsupportedPeer,
    LostReply,
    InvalidTarget,
    PermissionDenied,
    CapacityExceeded,
    Conflict,
    Unavailable,
}
impl ControlFailure {
    pub fn key(self) -> &'static str {
        match self {
            Self::MissingGuardian => "missing_guardian",
            Self::NoManagedOwner => "no_managed_owner",
            Self::NameCollision => "name_collision",
            Self::StaleTarget => "stale_target",
            Self::UnsupportedPeer => "unsupported_peer",
            Self::LostReply => "lost_reply",
            Self::InvalidTarget => "invalid_target",
            Self::PermissionDenied => "permission_denied",
            Self::CapacityExceeded => "capacity_exceeded",
            Self::Conflict => "conflict",
            Self::Unavailable => "unavailable",
        }
    }
    fn parse(value: &str) -> Option<Self> {
        Some(match value.trim() {
            "missing_guardian" => Self::MissingGuardian,
            "no_managed_owner" => Self::NoManagedOwner,
            "name_collision" => Self::NameCollision,
            "stale_target" => Self::StaleTarget,
            "unsupported_peer" => Self::UnsupportedPeer,
            "lost_reply" => Self::LostReply,
            "invalid_target" => Self::InvalidTarget,
            "permission_denied" => Self::PermissionDenied,
            "capacity_exceeded" => Self::CapacityExceeded,
            "conflict" => Self::Conflict,
            "unavailable" => Self::Unavailable,
            _ => return None,
        })
    }
}
const CONTROL_MARKER: &[u8] = b"warpai-control-result:";
const CONTROL_MARKER_LIMIT: usize = 128;
const CONTROL_STDERR_LIMIT: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlOutput {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub failure: Option<ControlFailure>,
}

/// Apply the same time and output limits to local and remote control calls.
/// Both pipes are bounded and drained concurrently; only structured result codes leave stderr.
pub async fn guarded_control(mut command: Command, epoch: Option<u64>) -> Result<ControlOutput, ConnectionError> {
    use tokio::io::AsyncReadExt;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| ConnectionError::SshUnavailable)?;
    let stdout = child.stdout.take().ok_or(ConnectionError::ConnectionLost)?;
    let stderr = child.stderr.take().ok_or(ConnectionError::ConnectionLost)?;
    let result = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        let read_out = async {
            let mut bytes = Vec::new();
            stdout.take(1024 * 1024 + 1).read_to_end(&mut bytes).await
                .map_err(|_| ConnectionError::ConnectionLost)?;
            if bytes.len() > 1024 * 1024 {
                return Err(ConnectionError::InvalidInput);
            }
            Ok::<_, ConnectionError>(bytes)
        };
        let read_err = async {
            let mut bytes = Vec::new();
            stderr.take(CONTROL_STDERR_LIMIT as u64 + 1).read_to_end(&mut bytes).await
                .map_err(|_| ConnectionError::ConnectionLost)?;
            if bytes.len() > CONTROL_STDERR_LIMIT {
                bytes.truncate(CONTROL_STDERR_LIMIT);
            }
            Ok::<_, ConnectionError>(bytes)
        };
        let (stdout, stderr) = tokio::try_join!(read_out, read_err)?;
        let status = child.wait().await.map_err(|_| ConnectionError::ConnectionLost)?;
        check_ssh_access(epoch)?;
        let code = status.code().unwrap_or(-1);
        let failure = (code != 0).then(|| {
            stderr
                .split(|byte| *byte == b'\n' || *byte == b'\r')
                .filter_map(|line| line.strip_prefix(CONTROL_MARKER))
                .find_map(|value| {
                    if value.len() > CONTROL_MARKER_LIMIT {
                        return None;
                    }
                    std::str::from_utf8(value).ok().and_then(ControlFailure::parse)
                })
        }).flatten();
        Ok(ControlOutput { status: code, stdout, failure })
    })
    .await;
    match result {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(error)) => Err(error),
        Err(_) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            Err(ConnectionError::ConnectionLost)
        }
    }
}

/// Compatibility tuple view for callers that only inspect status and bounded stdout.
pub async fn guarded_output(command: Command, epoch: Option<u64>) -> Result<(i32, Vec<u8>), ConnectionError> {
    guarded_control(command, epoch).await.map(|output| (output.status, output.stdout))
}
impl SshConnection {
    pub async fn guardian_cli(
        &self,
        profile: &SshProfile,
        arguments: &[&str],
    ) -> Result<(i32, Vec<u8>), ConnectionError> {
        let epoch = connection_epoch(self)?;
        guarded_output(profile.guardian_cli_command(self, arguments, false)?, epoch).await
    }

    pub async fn guardian_control(
        &self,
        profile: &SshProfile,
        arguments: &[&str],
    ) -> Result<ControlOutput, ConnectionError> {
        let epoch = connection_epoch(self)?;
        guarded_control(profile.guardian_cli_command(self, arguments, false)?, epoch).await
    }

    pub fn guardian_resume_argv(
        &self,
        profile: &SshProfile,
        id: uuid::Uuid,
    ) -> Result<Vec<String>, ConnectionError> {
        connection_epoch(self)?;
        let command = profile.guardian_cli_command(self, &["resume", "--id", &id.to_string()], true)?;
        std::iter::once(command.as_std().get_program()).chain(command.as_std().get_args())
            .map(|arg| arg.to_str().filter(|arg| !arg.chars().any(char::is_control))
                .map(str::to_owned).ok_or(ConnectionError::InvalidProfile))
            .collect()
    }
    pub fn is_wsl(&self) -> bool {
        #[cfg(windows)]
        { matches!(self, Self::Wsl { .. }) }
        #[cfg(not(windows))]
        { false }
    }

    pub fn scope_key(&self) -> String {
        match self {
            #[cfg(windows)]
            Self::Wsl { distribution, user } => format!("wsl:{distribution:?}:{user:?}"),
            Self::Multiplexed { socket, wsl } => format!("master:{socket:?}:{wsl:?}"),
            Self::Native { session, .. } => format!("native:{session}"),
        }
    }
    pub async fn connect(&self, profile: &SshProfile) -> Result<HostClient, ConnectionError> {
        let epoch = connection_epoch(self)?;
        let mut client = self.connect_for_mcp_cleanup(profile).await?;
        client.restrict_ssh_access(epoch)?;
        Ok(client)
    }

    /// Explicit shutdown cleanup must revoke native MCP even after desktop access is off.
    /// Project and file operations must use `connect` instead.
    pub async fn connect_for_mcp_cleanup(&self, profile: &SshProfile) -> Result<HostClient, ConnectionError> {
        match self {
            #[cfg(windows)]
            Self::Wsl { distribution, user } => HostClient::connect_wsl(profile, distribution, user).await,
            Self::Multiplexed { socket, wsl } => {
                HostClient::connect_session(profile, socket, wsl.as_deref()).await
            }
            Self::Native { arguments, .. } => {
                HostClient::connect_arguments(profile, arguments).await
            }
        }
    }
    fn sftp_command(&self) -> Result<Command, ConnectionError> {
        let mut command = match self {
            Self::Multiplexed {
                wsl: Some(distribution),
                ..
            } => {
                let mut command = Command::new("wsl");
                command.args(["--distribution", distribution, "--exec", "sftp"]);
                command
            }
            _ => Command::new("sftp"),
        };
        crate::session::without_terminal_binding(&mut command);
        #[cfg(windows)]
        command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
        command.env_remove("VIBE_MCP_SERVERS");
        command.args([
            "-b",
            "-",
            "-oBatchMode=yes",
            "-oStrictHostKeyChecking=yes",
            "-oForwardAgent=no",
            "-oForwardX11=no",
            "-oPermitLocalCommand=no",
            "-oConnectTimeout=10",
            "-oClearAllForwardings=yes",
        ]);
        match self {
            #[cfg(windows)]
            Self::Wsl { .. } => return Err(ConnectionError::InvalidProfile),
            Self::Multiplexed { socket, wsl } => {
                let path = socket.to_str().ok_or(ConnectionError::InvalidProfile)?;
                if !super::ssh_remote::valid_control_socket(socket, wsl.is_some()) {
                    return Err(ConnectionError::InvalidProfile);
                }
                command.args(["-oControlMaster=no", "-oProxyCommand=false"]);
                command.arg(format!("-oControlPath={path}"));
                command.arg("warpai-session");
            }
            Self::Native { arguments, .. } => {
                command.args(sftp_arguments(arguments)?);
            }
        }
        command.kill_on_drop(true);
        Ok(command)
    }
    async fn local_sftp_path(&self, path: &Path) -> Result<String, ConnectionError> {
        let path = path.to_str().ok_or(ConnectionError::InvalidInput)?;
        if let Self::Multiplexed {
            wsl: Some(distribution),
            ..
        } = self
        {
            use tokio::io::AsyncReadExt;
            let mut command = Command::new("wsl");
            #[cfg(windows)]
            command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
            let mut child = command.args([
                    "--distribution",
                    distribution,
                    "--exec",
                    "wslpath",
                    "-u",
                    path,
                ])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|_| ConnectionError::SshUnavailable)?;
            let bytes = tokio::time::timeout(std::time::Duration::from_secs(10), async {
                let output = child.stdout.take().ok_or(ConnectionError::ConnectionLost)?;
                let mut bytes = Vec::new();
                output
                    .take(4097)
                    .read_to_end(&mut bytes)
                    .await
                    .map_err(|_| ConnectionError::ConnectionLost)?;
                if bytes.len() > 4096 {
                    return Err(ConnectionError::InvalidInput);
                }
                if !child
                    .wait()
                    .await
                    .map_err(|_| ConnectionError::ConnectionLost)?
                    .success()
                {
                    return Err(ConnectionError::InvalidInput);
                }
                Ok(bytes)
            })
            .await
            .map_err(|_| ConnectionError::ConnectionLost)??;
            String::from_utf8(bytes)
                .map(|v| v.trim_end_matches(['\r', '\n']).to_owned())
                .map_err(|_| ConnectionError::InvalidInput)
        } else {
            Ok(path.replace('\\', "/"))
        }
    }
}

/// Translate admitted SSH flags; notably ssh -p/-b/-l have different SFTP meanings.
fn sftp_arguments(arguments: &[String]) -> Result<Vec<String>, ConnectionError> {
    if arguments.len() > 128 || arguments.iter().any(|arg| arg.len() > 4096) {
        return Err(ConnectionError::InvalidProfile);
    }
    let mut result = Vec::new();
    let (destination, options) = arguments
        .split_last()
        .ok_or(ConnectionError::InvalidProfile)?;
    if destination.starts_with('-')
        || destination.is_empty()
        || destination.chars().any(char::is_control)
    {
        return Err(ConnectionError::InvalidProfile);
    }
    let mut index = 0;
    while index < options.len() {
        let option = &options[index];
        if matches!(option.as_str(), "-4" | "-6" | "-C") {
            result.push(option.clone());
            index += 1;
            continue;
        }
        if option == "--" {
            index += 1;
            continue;
        }
        let flag = option.get(..2).ok_or(ConnectionError::InvalidProfile)?;
        let value = if option.len() == 2 {
            index += 1;
            options
                .get(index)
                .ok_or(ConnectionError::InvalidProfile)?
                .clone()
        } else {
            option[2..].to_owned()
        };
        if value.is_empty() || value.chars().any(char::is_control) {
            return Err(ConnectionError::InvalidProfile);
        }
        match flag {
            "-F" | "-i" | "-J" | "-o" => {
                result.push(flag.into());
                result.push(value);
            }
            "-p" => {
                result.push("-P".into());
                result.push(value);
            }
            "-l" | "-b" | "-B" | "-c" | "-m" | "-I" => {
                let name = match flag {
                    "-l" => "User",
                    "-b" => "BindAddress",
                    "-B" => "BindInterface",
                    "-c" => "Ciphers",
                    "-m" => "MACs",
                    _ => "PKCS11Provider",
                };
                result.push(format!("-o{name}={value}"));
            }
            _ => return Err(ConnectionError::InvalidProfile),
        }
        index += 1;
    }
    result.push(destination.clone());
    Ok(result)
}

fn batch_path(path: &str) -> Result<String, ConnectionError> {
    if path.is_empty() || path.chars().any(char::is_control) {
        return Err(ConnectionError::InvalidInput);
    }
    let mut result = String::from("\"");
    for character in path.chars() {
        // OpenSSH's batch parser escapes glob characters inside quotes itself.
        if "\\\"".contains(character) {
            result.push('\\');
        }
        result.push(character);
    }
    result.push('"');
    Ok(result)
}

fn windows_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    if let Some(unc) = path.strip_prefix("//?/UNC/") {
        format!("//{unc}")
    } else if path.starts_with("//?/") && path.as_bytes().get(5) == Some(&b':') {
        path[4..].into()
    } else {
        path
    }
}

fn windows_sftp_path(path: &str) -> String {
    let path = windows_path(path);
    // Unix SFTP clients otherwise interpret a drive-qualified remote path as relative.
    if path.as_bytes().get(1) == Some(&b':') {
        format!("/{path}")
    } else {
        path
    }
}

fn relative_path(root: &str, path: &str, windows: bool) -> Result<String, ConnectionError> {
    let normalize = |s: &str| {
        if windows {
            windows_path(s)
        } else {
            s.to_owned()
        }
    };
    let root = normalize(root);
    let path = normalize(path);
    let relative = if path == root || (windows && path.eq_ignore_ascii_case(&root)) {
        ""
    } else {
        let prefix = format!("{}/", root.trim_end_matches('/'));
        if windows
            && path
                .get(..prefix.len())
                .is_some_and(|value| value.eq_ignore_ascii_case(&prefix))
        {
            &path[prefix.len()..]
        } else {
            path.strip_prefix(&prefix)
                .ok_or(ConnectionError::InvalidInput)?
        }
    };
    if path.len() > 4096
        || relative.chars().any(char::is_control)
        || relative
            .split('/')
            .any(|part| matches!(part, "." | "..") || (part.is_empty() && !relative.is_empty()))
    {
        return Err(ConnectionError::InvalidInput);
    }
    Ok(relative.into())
}

fn cache_path(directory: &Path, relative: &str) -> Result<PathBuf, ConnectionError> {
    if relative.is_empty() {
        return Err(ConnectionError::InvalidInput);
    }
    // Remote names need not be representable on the desktop (Windows drives,
    // reserved names and case aliases). A digest prevents local traversal.
    let name = format!("{:x}", Sha256::digest(relative.as_bytes()));
    let extension = Path::new(relative)
        .extension()
        .and_then(|v| v.to_str())
        .filter(|v| v.len() <= 16 && v.bytes().all(|b| b.is_ascii_alphanumeric()));
    Ok(directory.join(match extension {
        Some(extension) => format!("{name}.{extension}"),
        None => name,
    }))
}

async fn transfer_batch(mut command: Command, batch: &str) -> Result<(), ConnectionError> {
    let diagnose = cfg!(debug_assertions) && std::env::var_os("WARP_TEST_SSH_CONFIG").is_some();
    command.kill_on_drop(true);
    let mut child = command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(if diagnose {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .spawn()
        .map_err(|_| ConnectionError::SshUnavailable)?;
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        let mut input = child.stdin.take().ok_or(ConnectionError::ConnectionLost)?;
        let written = input.write_all(batch.as_bytes()).await;
        drop(input);
        let stderr = child.stderr.take();
        let (status, diagnostic) = tokio::join!(child.wait(), async {
            use tokio::io::AsyncReadExt;
            let mut bytes = Vec::new();
            if let Some(stderr) = stderr {
                let _ = stderr.take(4096).read_to_end(&mut bytes).await;
            }
            bytes
        });
        let status = status.map_err(|_| ConnectionError::ConnectionLost)?;
        if status.success() && written.is_ok() {
            Ok(())
        } else {
            if diagnose {
                eprintln!(
                    "Owned SFTP exit: {:?}, batch written: {}",
                    status.code(),
                    written.is_ok()
                );
                let diagnostic = String::from_utf8_lossy(&diagnostic).to_lowercase();
                for (marker, label) in [
                    ("subsystem", "subsystem"),
                    ("permission denied", "permission"),
                    ("no such file", "path"),
                    ("not found", "path"),
                    ("usage:", "arguments"),
                    ("connection", "connection"),
                    ("invalid command", "batch syntax"),
                    ("invalid argument", "argument"),
                ] {
                    if diagnostic.contains(marker) {
                        eprintln!("Owned SFTP failure category: {label}");
                    }
                }
            }
            Err(ConnectionError::ConnectionLost)
        }
    })
    .await
    .unwrap_or(Err(ConnectionError::ConnectionLost))
}

type Attachments = std::collections::HashMap<(SshProfile, SshConnection), Weak<RemoteFiles>>;
static ATTACHMENTS: OnceLock<Mutex<Attachments>> = OnceLock::new();

pub struct RemoteFiles {
    pub profile: SshProfile,
    pub connection: SshConnection,
    pub canonical_root: String,
    pub identity: String,
    client: Mutex<HostClient>,
    connected: AtomicBool,
    access_epoch: AtomicU64,
    cache: tempfile::TempDir,
}

/// A canceled transfer closes its control attachment so owned staging is reclaimed.
struct TransferCancellation<'a>(Option<&'a RemoteFiles>);
impl Drop for TransferCancellation<'_> {
    fn drop(&mut self) {
        if let Some(files) = self.0 {
            files.disconnect();
        }
    }
}
impl std::fmt::Debug for RemoteFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteFiles")
            .field("root", &self.canonical_root)
            .finish_non_exhaustive()
    }
}
impl RemoteFiles {
    /// Connect only to the explicitly provisioned native acceptance server.
    #[cfg(debug_assertions)]
    pub async fn connect_fixture() -> Result<Arc<Self>, ConnectionError> {
        let value = |name| std::env::var(name).map_err(|_| ConnectionError::InvalidProfile);
        Self::connect(
            SshProfile {
                target: "warpai-test".into(),
                config_file: None,
                remote_root: value("WARP_TEST_REMOTE_ROOT")?,
                companion_path: value("WARP_TEST_COMPANION_PATH")?,
                remote_shell: if cfg!(windows) {
                    super::ssh_remote::RemoteShell::PowerShell
                } else {
                    super::ssh_remote::RemoteShell::Posix
                },
            },
            SshConnection::Native {
                arguments: vec![
                    "-F".into(),
                    value("WARP_TEST_SSH_CONFIG")?,
                    "warpai-test".into(),
                ],
                session: "owned-native-file-fixture".into(),
            },
        )
        .await
    }
    pub async fn connect(
        profile: SshProfile,
        connection: SshConnection,
    ) -> Result<Arc<Self>, ConnectionError> {
        let epoch = connection_epoch(&connection)?;
        // ponytail: serialize attachment creation; use per-target locks if concurrent logins become slow.
        let mut attachments = ATTACHMENTS
            .get_or_init(|| Mutex::new(Attachments::new()))
            .lock()
            .await;
        attachments.retain(|_, files| files.strong_count() > 0);
        let key = (profile.clone(), connection.clone());
        if let Some(files) = attachments
            .get(&key)
            .and_then(Weak::upgrade)
            .filter(|files| files.connected())
        {
            return Ok(files);
        }
        check_ssh_access(epoch)?;
        let client = connection.connect(&profile).await?;
        check_ssh_access(epoch)?;
        if !client.capabilities().iter().any(|c| c == "project_files") {
            return Err(ConnectionError::FeatureUnavailable);
        }
        let identity = format!(
            "{}:{}:{}:{}",
            connection.scope_key(),
            client.account_id,
            client.fence().unwrap().service_id,
            client.root_identity
        );
        // Verbatim Windows paths reject mixed separators when extending the remote cwd.
        let canonical_root = if matches!(
            profile.remote_shell,
            super::ssh_remote::RemoteShell::PowerShell
        ) {
            windows_path(&client.canonical_root)
        } else {
            client.canonical_root.clone()
        };
        let cache = tempfile::Builder::new()
            .prefix("warpai-ssh-")
            .tempdir()
            .map_err(|_| ConnectionError::CapacityExceeded)?;
        let files = Arc::new(Self {
            profile,
            connection,
            canonical_root,
            identity,
            client: Mutex::new(client),
            connected: AtomicBool::new(true),
            access_epoch: AtomicU64::new(epoch.unwrap_or_default()),
            cache,
        });
        attachments.insert(key, Arc::downgrade(&files));
        Ok(files)
    }
    /// Reuse the current attachment when cwd is already the repository root.
    pub async fn repository(self: &Arc<Self>) -> Result<Arc<Self>, ConnectionError> {
        let root = self
            .control(ProjectFilesRequest {
                action: ProjectFileAction::ProjectGitRoot as i32,
                ..Default::default()
            })
            .await?
            .git_output
            .trim()
            .to_owned();
        if self
            .relative(&root)
            .is_ok_and(|relative| relative.is_empty())
        {
            return Ok(self.clone());
        }
        let mut profile = self.profile.clone();
        profile.remote_root = root;
        Self::connect(profile, self.connection.clone()).await
    }

    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
            && (self.connection.is_wsl() || check_ssh_access(Some(self.access_epoch.load(Ordering::Acquire))).is_ok())
    }
    pub fn disconnect(&self) {
        self.connected.store(false, Ordering::Release);
        if let Ok(mut client) = self.client.try_lock() {
            client.disconnect();
        }
    }

    /// Explicit reconnect preserves the original account and project identity.
    pub async fn reconnect(&self) -> Result<(), ConnectionError> {
        let epoch = connection_epoch(&self.connection)?;
        let mut previous = self.client.lock().await;
        check_ssh_access(epoch)?;
        let mut replacement = self.connection.connect(&self.profile).await?;
        if replacement.account_id != previous.account_id
            || replacement.root_identity != previous.root_identity
            || replacement.canonical_root != previous.canonical_root
            || !replacement
                .capabilities()
                .iter()
                .any(|capability| capability == "project_files")
        {
            replacement.disconnect();
            return Err(ConnectionError::StaleAttachment);
        }
        if let Err(error) = check_ssh_access(epoch) { replacement.disconnect(); return Err(error); }
        previous.disconnect();
        *previous = replacement;
        self.access_epoch.store(epoch.unwrap_or_default(), Ordering::Release);
        self.connected.store(true, Ordering::Release);
        Ok(())
    }
    pub fn relative(&self, path: &str) -> Result<String, ConnectionError> {
        relative_path(
            &self.canonical_root,
            path,
            matches!(
                self.profile.remote_shell,
                super::ssh_remote::RemoteShell::PowerShell
            ),
        )
    }
    pub fn cache_path(&self, path: &str) -> Result<PathBuf, ConnectionError> {
        cache_path(self.cache.path(), &self.relative(path)?)
    }

    /// Resolve document links using the remote platform, never the desktop filesystem.
    pub fn document_link(&self, document: &str, link: &str) -> Result<String, ConnectionError> {
        if link.contains('\0') || link.len() > 4096 || link.contains("://") {
            return Err(ConnectionError::InvalidInput);
        }
        let link = link.split('#').next().unwrap_or(link);
        let mut decoded = Vec::with_capacity(link.len());
        let mut bytes = link.as_bytes().iter().copied();
        while let Some(byte) = bytes.next() {
            if byte == b'%' {
                let high = bytes.next().and_then(|byte| (byte as char).to_digit(16));
                let low = bytes.next().and_then(|byte| (byte as char).to_digit(16));
                let (high, low) = high.zip(low).ok_or(ConnectionError::InvalidInput)?;
                decoded.push((high * 16 + low) as u8);
            } else {
                decoded.push(byte);
            }
        }
        let link = String::from_utf8(decoded).map_err(|_| ConnectionError::InvalidInput)?;
        let windows = matches!(
            self.profile.remote_shell,
            super::ssh_remote::RemoteShell::PowerShell
        );
        let document = if windows {
            windows_path(document)
        } else {
            document.into()
        };
        let link = if windows { windows_path(&link) } else { link };
        let joined = if link.starts_with('/') || (windows && link.as_bytes().get(1) == Some(&b':'))
        {
            link
        } else {
            format!(
                "{}/{}",
                document
                    .rsplit_once('/')
                    .ok_or(ConnectionError::InvalidInput)?
                    .0,
                link
            )
        };
        let mut parts = Vec::new();
        for part in joined.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop().ok_or(ConnectionError::InvalidInput)?;
                }
                _ => parts.push(part),
            }
        }
        let prefix = if windows && joined.starts_with("//") {
            "//"
        } else if windows {
            ""
        } else {
            "/"
        };
        let path = format!("{prefix}{}", parts.join("/"));
        self.relative(&path)?;
        Ok(path)
    }
    pub async fn control(
        &self,
        request: ProjectFilesRequest,
    ) -> Result<ProjectFilesResult, ConnectionError> {
        if !self.connected() {
            return Err(ConnectionError::ConnectionLost);
        }
        let mut client = self.client.lock().await;
        if !self.connected() {
            client.disconnect();
            return Err(ConnectionError::ConnectionLost);
        }
        let result = client.project_files(request).await;
        if !self.connected() { client.disconnect(); return Err(ConnectionError::ConnectionLost); }
        if matches!(
            result,
            Err(ConnectionError::ConnectionLost
                | ConnectionError::StaleAttachment
                | ConnectionError::IncompatibleVersion)
        ) {
            client.disconnect();
            self.disconnect();
        }
        result
    }
    pub async fn list(
        &self,
        path: &str,
        generation: u64,
    ) -> Result<RepoMetadataSnapshot, ConnectionError> {
        self.control(ProjectFilesRequest {
            action: ProjectFileAction::ProjectFileList as i32,
            path: self.relative(path)?,
            query_generation: generation,
            ..Default::default()
        })
        .await?
        .snapshot
        .ok_or(ConnectionError::IncompatibleVersion)
    }
    async fn transfer(
        &self,
        staged: &str,
        _transfer_id: &str,
        local: &Path,
        upload: bool,
    ) -> Result<(), ConnectionError> {
        let transfer = async {
            if !self.connected() { return Err(ConnectionError::ConnectionLost); }
            #[cfg(windows)]
            if self.connection.is_wsl() {
                return self.transfer_chunks(_transfer_id, local, upload).await;
            }
            let local = self.connection.local_sftp_path(local).await?;
            let remote = if matches!(
                self.profile.remote_shell,
                super::ssh_remote::RemoteShell::PowerShell
            ) {
                windows_sftp_path(staged)
            } else {
                staged.into()
            };
            let (verb, source, destination) = if upload {
                ("put", local, remote)
            } else {
                ("get", remote, local)
            };
            let batch = format!(
                "{verb} {} {}\n",
                batch_path(&source)?,
                batch_path(&destination)?
            );
            transfer_batch(self.connection.sftp_command()?, &batch).await
        };
        let result = if self.connection.is_wsl() { transfer.await } else {
            tokio::select! {
                result = transfer => result,
                _ = async {
                    while self.connected() { tokio::time::sleep(std::time::Duration::from_millis(50)).await; }
                } => Err(ConnectionError::ConnectionLost),
            }
        };
        if result.is_err() {
            self.disconnect();
        }
        result
    }
    #[cfg(windows)]
    async fn transfer_chunks(&self, transfer_id: &str, local: &Path, upload: bool) -> Result<(), ConnectionError> {
        use std::io::{Read, Write};
        let mut file = if upload {
            std::fs::File::open(local)
        } else {
            std::fs::OpenOptions::new().write(true).truncate(true).open(local)
        }.map_err(|_| ConnectionError::InvalidInput)?;
        let total = if upload { file.metadata().map_err(|_| ConnectionError::InvalidInput)?.len() } else { 0 };
        if total > super::companion::files::MAX_FILE_BYTES { return Err(ConnectionError::CapacityExceeded); }
        let mut offset = 0;
        loop {
            let mut data = Vec::new();
            if upload {
                (&mut file).take(super::companion::files::MAX_CHUNK_BYTES as u64)
                    .read_to_end(&mut data).map_err(|_| ConnectionError::InvalidInput)?;
            }
            let length = data.len() as u64;
            let reply = self.control(ProjectFilesRequest {
                action: if upload { ProjectFileAction::ProjectFileWriteChunk } else { ProjectFileAction::ProjectFileReadChunk } as i32,
                transfer_id: transfer_id.into(), offset, data, total_size: total,
                ..Default::default()
            }).await?;
            let received = if upload { length } else { reply.data.len() as u64 };
            if reply.offset != offset + received
                || reply.data.len() > super::companion::files::MAX_CHUNK_BYTES
                || reply.offset > super::companion::files::MAX_FILE_BYTES
                || (!reply.complete && received == 0)
                || (upload && reply.complete != (reply.offset == total)) {
                return Err(ConnectionError::StaleAttachment);
            }
            if !upload { file.write_all(&reply.data).map_err(|_| ConnectionError::CapacityExceeded)?; }
            offset = reply.offset;
            if reply.complete { break; }
            tokio::task::yield_now().await;
        }
        if !upload { file.sync_all().map_err(|_| ConnectionError::CapacityExceeded)?; }
        Ok(())
    }

    pub async fn download(&self, path: &str) -> Result<(PathBuf, String), ConnectionError> {
        let relative = self.relative(path)?;
        let mut cancellation = TransferCancellation(Some(self));
        let staged = self
            .control(ProjectFilesRequest {
                action: ProjectFileAction::ProjectFilePrepareRead as i32,
                path: relative,
                ..Default::default()
            })
            .await;
        let staged = match staged {
            Ok(staged) => staged,
            Err(error) => {
                cancellation.0 = None;
                return Err(error);
            }
        };
        let result = self.download_staged(path, staged).await;
        cancellation.0 = None;
        result
    }
    pub async fn download_base(
        &self,
        path: &str,
        reference: &str,
    ) -> Result<(PathBuf, String), ConnectionError> {
        let relative = self.relative(path)?;
        let mut cancellation = TransferCancellation(Some(self));
        let staged = self
            .control(ProjectFilesRequest {
                action: ProjectFileAction::ProjectGitPrepareBase as i32,
                path: relative,
                destination: reference.into(),
                ..Default::default()
            })
            .await;
        let staged = match staged {
            Ok(staged) => staged,
            Err(error) => {
                cancellation.0 = None;
                return Err(error);
            }
        };
        // Base versions use a separate cache namespace so they cannot overwrite working files.
        let result = self
            .download_staged(
                &format!(
                    "{}{}base-{}",
                    self.canonical_root,
                    if self.canonical_root.ends_with('/') {
                        ""
                    } else {
                        "/"
                    },
                    staged.transfer_id
                ),
                staged,
            )
            .await;
        cancellation.0 = None;
        result
    }
    async fn download_staged(
        &self,
        path: &str,
        staged: ProjectFilesResult,
    ) -> Result<(PathBuf, String), ConnectionError> {
        let result = async {
            let destination = self.cache_path(path)?;
            std::fs::create_dir_all(destination.parent().unwrap())
                .map_err(|_| ConnectionError::CapacityExceeded)?;
            let temporary = tempfile::NamedTempFile::new_in(destination.parent().unwrap())
                .map_err(|_| ConnectionError::CapacityExceeded)?
                .into_temp_path();
            // Windows SFTP opens local files with sharing rules incompatible with an open writer.
            self.transfer(&staged.transfer_path, &staged.transfer_id, &temporary, false)
                .await?;
            let metadata =
                std::fs::metadata(&temporary).map_err(|_| ConnectionError::InvalidInput)?;
            if metadata.len() != staged.size
                || metadata.len() > super::companion::files::MAX_FILE_BYTES
            {
                return Err(ConnectionError::CapacityExceeded);
            }
            let bytes = std::fs::read(&temporary).map_err(|_| ConnectionError::InvalidInput)?;
            if format!("{:x}", Sha256::digest(&bytes)) != staged.sha256 {
                self.disconnect();
                return Err(ConnectionError::StaleAttachment);
            }
            // Do not evict cache files that may back unsaved editor buffers.
            let entries = std::fs::read_dir(self.cache.path())
                .map_err(|_| ConnectionError::CapacityExceeded)?;
            let mut total = metadata.len();
            let mut count = 0;
            for entry in entries {
                let entry = entry.map_err(|_| ConnectionError::CapacityExceeded)?;
                if entry.path() == destination || entry.path() == &*temporary {
                    continue;
                }
                total = total.saturating_add(
                    entry
                        .metadata()
                        .map_err(|_| ConnectionError::CapacityExceeded)?
                        .len(),
                );
                count += 1;
                if total > 128 * 1024 * 1024 || count > 1024 {
                    return Err(ConnectionError::CapacityExceeded);
                }
            }
            temporary
                .persist(&destination)
                .map_err(|_| ConnectionError::CapacityExceeded)?;
            Ok((destination, staged.sha256.clone()))
        }
        .await;
        let release = self
            .control(ProjectFilesRequest {
                action: ProjectFileAction::ProjectFileRelease as i32,
                transfer_id: staged.transfer_id,
                ..Default::default()
            })
            .await;
        result.and_then(|value| release.map(|_| value))
    }
    /// Compare remote content without downloading it or writing the original file.
    pub async fn current_hash(&self, path: &str) -> Result<String, ConnectionError> {
        let relative = self.relative(path)?;
        let mut cancellation = TransferCancellation(Some(self));
        let staged = self.control(ProjectFilesRequest {
            action: ProjectFileAction::ProjectFilePrepareRead as i32,
            path: relative,
            ..Default::default()
        }).await?;
        let released = self.control(ProjectFilesRequest {
            action: ProjectFileAction::ProjectFileRelease as i32,
            transfer_id: staged.transfer_id,
            ..Default::default()
        }).await;
        cancellation.0 = None;
        released?;
        if staged.sha256.len() != 64 || !staged.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ConnectionError::StaleAttachment);
        }
        Ok(staged.sha256)
    }

    pub fn content_hash(content: &[u8]) -> String {
        format!("{:x}", Sha256::digest(content))
    }

    async fn commit_staged(&self, path: String, transfer_id: String, hash: String) -> Result<String, ConnectionError> {
        let reply = self.control(ProjectFilesRequest {
            action: ProjectFileAction::ProjectFileCommitWrite as i32,
            path,
            transfer_id,
            expected_hash: hash.clone(),
            ..Default::default()
        }).await.map_err(|error| match error {
            ConnectionError::ConnectionLost | ConnectionError::StaleAttachment
            | ConnectionError::IncompatibleVersion => ConnectionError::DeliveryUnknown,
            error => error,
        })?;
        if reply.sha256 != hash {
            self.disconnect();
            return Err(ConnectionError::DeliveryUnknown);
        }
        Ok(hash)
    }

    pub async fn save(
        &self,
        path: &str,
        content: &[u8],
        expected_hash: &str,
    ) -> Result<String, ConnectionError> {
        use std::io::Write;
        if content.len() as u64 > super::companion::files::MAX_FILE_BYTES {
            return Err(ConnectionError::CapacityExceeded);
        }
        let relative = self.relative(path)?;
        let mut cancellation = TransferCancellation(Some(self));
        let staged = self
            .control(ProjectFilesRequest {
                action: ProjectFileAction::ProjectFilePrepareWrite as i32,
                path: relative.clone(),
                expected_hash: expected_hash.into(),
                ..Default::default()
            })
            .await;
        let staged = match staged {
            Ok(staged) => staged,
            Err(error) => {
                cancellation.0 = None;
                return Err(error);
            }
        };
        let result = async {
            let mut temporary = tempfile::NamedTempFile::new_in(self.cache.path())
                .map_err(|_| ConnectionError::CapacityExceeded)?;
            temporary
                .write_all(content)
                .map_err(|_| ConnectionError::CapacityExceeded)?;
            let temporary = temporary.into_temp_path();
            self.transfer(&staged.transfer_path, &staged.transfer_id, &temporary, true)
                .await?;
            self.commit_staged(relative, staged.transfer_id.clone(), Self::content_hash(content)).await
        }
        .await;
        if result.is_err() {
            let _ = self
                .control(ProjectFilesRequest {
                    action: ProjectFileAction::ProjectFileRelease as i32,
                    transfer_id: staged.transfer_id,
                    ..Default::default()
                })
                .await;
        }
        cancellation.0 = None;
        result
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[tokio::test]
    async fn missing_commit_reply_is_unknown_before_or_after_the_remote_write() {
        use remote_protocol::protocol::{read_client_message, write_server_message};
        use tokio::net::UnixStream;
        use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

        fn connect(state: &Path, lose_reply: Option<bool>) -> (UnixStream, tokio::task::JoinHandle<()>) {
            let (client, server) = UnixStream::pair().unwrap();
            let state = state.to_owned();
            let server = tokio::spawn(async move {
                let (input, output) = tokio::io::split(server);
                let (mut input, mut output) = (input.compat(), output.compat_write());
                let mut companion = crate::companion::Companion::new(&state).unwrap();
                while let Ok(request) = read_client_message(&mut input).await {
                    let commit = matches!(request.message.as_ref(), Some(client_message::Message::Managed(ManagedRequest {
                        operation: Some(managed_request::Operation::ProjectFiles(query)),
                    })) if query.action == ProjectFileAction::ProjectFileCommitWrite as i32);
                    if commit && lose_reply == Some(false) { break; }
                    let reply = companion.handle(request);
                    if commit && lose_reply == Some(true) {
                        let Some(server_message::Message::Managed(reply)) = reply.message else { panic!("Missing commit receipt") };
                        assert!(matches!(reply.result, Some(managed_response::Result::ProjectFiles(_))));
                        break;
                    }
                    write_server_message(&mut output, &reply).await.unwrap();
                }
            });
            (client, server)
        }

        for applied in [false, true] {
            let owned = tempfile::tempdir().unwrap();
            let root = owned.path().join("workspace");
            let state = owned.path().join("state");
            std::fs::create_dir(&root).unwrap();
            let original = root.join("notes.txt");
            std::fs::write(&original, b"before").unwrap();
            let (stream, server) = connect(&state, Some(applied));
            let client = HostClient::connect_unix(stream, root.to_str()).await.unwrap();
            let connection = SshConnection::Native { arguments: vec![], session: "owned-fixture".into() };
            let files = RemoteFiles {
                canonical_root: client.canonical_root.clone(),
                profile: SshProfile {
                    target: "owned-fixture".into(), config_file: None,
                    remote_root: client.canonical_root.clone(), companion_path: "/unused".into(),
                    remote_shell: super::super::ssh_remote::RemoteShell::Posix,
                },
                identity: "owned-fixture".into(),
                access_epoch: AtomicU64::new(connection_epoch(&connection).unwrap().unwrap()),
                connection,
                client: Mutex::new(client),
                connected: AtomicBool::new(true),
                cache: tempfile::tempdir().unwrap(),
            };
            let path = format!("{}/notes.txt", files.canonical_root);
            let before = files.current_hash(&path).await.unwrap();
            let staged = files.control(ProjectFilesRequest {
                action: ProjectFileAction::ProjectFilePrepareWrite as i32,
                path: "notes.txt".into(), expected_hash: before.clone(), ..Default::default()
            }).await.unwrap();
            std::fs::write(&staged.transfer_path, b"attempt").unwrap();
            let attempted = RemoteFiles::content_hash(b"attempt");
            assert_eq!(files.commit_staged("notes.txt".into(), staged.transfer_id, attempted.clone()).await,
                Err(ConnectionError::DeliveryUnknown));
            assert!(!files.connected());
            server.await.unwrap();

            let (stream, server) = connect(&state, None);
            let replacement = HostClient::connect_unix(stream, root.to_str()).await.unwrap();
            {
                let mut previous = files.client.lock().await;
                assert_eq!(replacement.root_identity, previous.root_identity);
                assert_eq!(replacement.account_id, previous.account_id);
                *previous = replacement;
            }
            files.connected.store(true, Ordering::Release);
            assert_eq!(files.current_hash(&path).await.unwrap(), if applied { attempted } else { before });
            assert_eq!(std::fs::read(original).unwrap(), if applied { b"attempt".as_slice() } else { b"before" });
            drop(files);
            server.await.unwrap();
        }
    }

    #[test]
    fn ssh_master_revokes_old_epochs_without_revoking_wsl_or_restoring_stale_clients() {
        let mut policy = super::AccessPolicy { enabled: true, generation: 0 };
        let original = policy.epoch(false).unwrap();
        policy.set_enabled(true);
        assert_eq!(policy.epoch(false).unwrap(), original);
        policy.set_enabled(false);
        assert!(policy.epoch(false).is_err());
        assert_eq!(policy.epoch(true).unwrap(), None);
        policy.set_enabled(true);
        assert_ne!(policy.epoch(false).unwrap(), original);
        assert_eq!(policy.epoch(true).unwrap(), None);
    }

    use super::*;
    #[cfg(windows)]
    #[test]
    fn wsl_scope_separates_distributions_accounts_and_host_sessions() {
        let one = SshConnection::Wsl { distribution: "Ubuntu".into(), user: "guest".into() };
        for other in [
            SshConnection::Wsl { distribution: "Debian".into(), user: "guest".into() },
            SshConnection::Wsl { distribution: "Ubuntu".into(), user: "other".into() },
            SshConnection::Native { arguments: vec!["localhost".into()], session: "guest".into() },
        ] { assert_ne!(one.scope_key(), other.scope_key()); }
        assert!(one.sftp_command().is_err(), "Direct WSL never falls back to SSH/SFTP");
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn missing_failed_and_stalled_transfer_processes_return_errors() {
        assert_eq!(
            transfer_batch(Command::new("/nonexistent-warpai-test-sftp"), "quit\n")
                .await
                .unwrap_err(),
            ConnectionError::SshUnavailable
        );
        assert_eq!(
            transfer_batch(Command::new("/usr/bin/false"), "quit\n")
                .await
                .unwrap_err(),
            ConnectionError::ConnectionLost
        );
        let mut stalled = Command::new("/bin/sleep");
        stalled.arg("60");
        assert_eq!(
            transfer_batch(stalled, "quit\n").await.unwrap_err(),
            ConnectionError::ConnectionLost
        );
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn system_sftp_transfers_literal_paths_and_binary_bytes() {
        // Run the real native subsystem without authentication or personal SSH config.
        let server = ["/usr/libexec/sftp-server", "/usr/lib/openssh/sftp-server"]
            .into_iter()
            .find(|path| Path::new(path).is_file())
            .expect("System SFTP subsystem");
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("quotes ' \" bracket[1]*? 多语言.bin");
        let downloaded = directory.path().join("downloaded.bin");
        let uploaded = directory.path().join("uploaded ' \" [2]*?.bin");
        let bytes = b"\0literal binary\xff\r\n";
        std::fs::write(&original, bytes).unwrap();
        let batch = format!(
            "get {} {}\nput {} {}\n",
            batch_path(original.to_str().unwrap()).unwrap(),
            batch_path(downloaded.to_str().unwrap()).unwrap(),
            batch_path(downloaded.to_str().unwrap()).unwrap(),
            batch_path(uploaded.to_str().unwrap()).unwrap()
        );
        let mut child = Command::new("sftp")
            .args(["-D", server, "-b", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(batch.as_bytes()).await.unwrap();
        drop(input);
        let output =
            tokio::time::timeout(std::time::Duration::from_secs(10), child.wait_with_output())
                .await
                .unwrap()
                .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(std::fs::read(downloaded).unwrap(), bytes);
        assert_eq!(std::fs::read(uploaded).unwrap(), bytes);
    }
    #[test]
    fn native_paths_cannot_escape_or_alias_in_the_desktop_cache() {
        assert_eq!(
            relative_path("/", "/project/x", false).unwrap(),
            "project/x"
        );
        assert_eq!(relative_path("/project", "/project", false).unwrap(), "");
        assert_eq!(
            windows_path(r"\\?\C:\project\file.md"),
            "C:/project/file.md"
        );
        assert_eq!(
            windows_path(r"\\?\UNC\server\share\file.md"),
            "//server/share/file.md"
        );
        assert_eq!(
            windows_sftp_path(r"\\?\C:\目录\file.md"),
            "/C:/目录/file.md"
        );
        assert_eq!(windows_sftp_path("/C:/project/file"), "/C:/project/file");
        assert_eq!(
            windows_sftp_path(r"\\server\share\file"),
            "//server/share/file"
        );
        assert_eq!(
            relative_path(r"\\?\C:\project", "C:/project/file", true).unwrap(),
            "file"
        );

        assert_eq!(
            relative_path("C:/Project", "c:/project/FILE.md", true).unwrap(),
            "FILE.md"
        );
        assert!(relative_path("C:/Project", "c:/project-other/file", true).is_err());

        assert_eq!(
            relative_path("C:\\project", "C:\\project\\目录\\file.md", true).unwrap(),
            "目录/file.md"
        );
        assert_eq!(
            relative_path("\\\\server\\share", "\\\\server\\share\\file", true).unwrap(),
            "file"
        );
        for bad in [
            "/project-other/x",
            "/project/../x",
            "/project/./x",
            "/project//x",
            "/project/x\nput /other",
        ] {
            assert!(relative_path("/project", bad, false).is_err());
        }
        let cache = tempfile::tempdir().unwrap();
        let mut unique = std::collections::HashSet::new();
        for remote in [
            "C:/reset.md",
            "CON",
            "NUL.txt",
            "a:b",
            "A.txt",
            "a.txt",
            "a.",
            "a",
            "a ",
            "a/b",
            "a\\b",
            "Unicode 多语言.md",
        ] {
            let local = cache_path(cache.path(), remote).unwrap();
            assert_eq!(local.parent(), Some(cache.path()));
            assert!(unique.insert(local));
        }
        assert!(cache_path(cache.path(), "").is_err());
        assert_eq!(
            cache_path(cache.path(), "目录/file.md")
                .unwrap()
                .extension()
                .unwrap(),
            "md"
        );
    }

    #[test]
    fn malformed_routes_are_rejected_before_sftp_launch() {
        for input in [
            vec![],
            vec!["-host"],
            vec!["-p", "host"],
            vec!["-o", "", "host"],
            vec!["-oBad\ncommand", "host"],
            vec!["-L", "port", "host"],
        ] {
            let args = input.into_iter().map(str::to_owned).collect::<Vec<_>>();
            assert!(sftp_arguments(&args).is_err());
        }
        assert!(sftp_arguments(&vec!["-4".into(); 129]).is_err());
        let original = [
            "-Fconf",
            "-iidentity",
            "-Jjump",
            "-oUser=user",
            "-p2222",
            "-Binterface",
            "-ccipher",
            "-mmac",
            "-Iprovider",
            "-4",
            "--",
            "user@[::1]",
        ];
        assert_eq!(
            sftp_arguments(&original.map(str::to_owned)).unwrap(),
            [
                "-F",
                "conf",
                "-i",
                "identity",
                "-J",
                "jump",
                "-o",
                "User=user",
                "-P",
                "2222",
                "-oBindInterface=interface",
                "-oCiphers=cipher",
                "-oMACs=mac",
                "-oPKCS11Provider=provider",
                "-4",
                "user@[::1]"
            ]
        );
        for bad in ["", "name\0", "name\r", "name\t"] {
            assert!(batch_path(bad).is_err());
        }
    }

    #[test]
    fn file_feedback_identity_includes_native_session_and_route() {
        let connection = SshConnection::Native {
            arguments: vec!["-F".into(), "owned.conf".into(), "owned-host".into()],
            session: "first-session".into(),
        };
        assert_eq!(connection, connection.clone());
        let mut other_session = connection.clone();
        let SshConnection::Native { session, .. } = &mut other_session else {
            unreachable!()
        };
        *session = "second-session".into();
        assert_ne!(connection, other_session);
        let mut other_route = connection.clone();
        let SshConnection::Native { arguments, .. } = &mut other_route else {
            unreachable!()
        };
        arguments[2] = "another-host".into();
        assert_ne!(connection, other_route);
    }
    #[test]
    fn sftp_preserves_route_without_ssh_flag_collisions_or_shell_expansion() {
        let input = [
            "-p",
            "2222",
            "-lresearch",
            "-b",
            "127.0.0.1",
            "-J",
            "jump",
            "-i",
            "/key with spaces",
            "user@host",
        ]
        .map(str::to_owned);
        assert_eq!(
            sftp_arguments(&input).unwrap(),
            [
                "-P",
                "2222",
                "-oUser=research",
                "-oBindAddress=127.0.0.1",
                "-J",
                "jump",
                "-i",
                "/key with spaces",
                "user@host"
            ]
        );
        assert_eq!(
            batch_path("/notes/it's $(literal) [1]*?.md").unwrap(),
            "\"/notes/it's $(literal) [1]*?.md\""
        );
        assert!(batch_path("/name\nput other").is_err());
        assert!(sftp_arguments(&["-L".into(), "forward".into(), "host".into()]).is_err());
    }
}
