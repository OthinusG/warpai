//! Private `ctl` dispatcher for tasks owned by the remote Companion.
use crate::{
    companion::{guardian, Route},
    ssh_remote::{ConnectionError, HostClient},
};
use remote_protocol::proto::*;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU8, Ordering},
    time::Duration,
};

const EXIT_OK: i32 = 0;
const EXIT_DOMAIN: i32 = 1;
const EXIT_SYNTAX: i32 = 2;
const PAGE_LIMIT: u32 = 16;
/// UTF-8 survives the Windows console and direct Unix PTY paths.
pub const DETACH_INPUT: &[u8] = "\u{effe}warpai:detach".as_bytes();
const GUARD_ATTACHED_MARKER: &[u8] = b"\x1b]9278;g;1\x07";
const GUARD_DETACHED_MARKER: &[u8] = b"\x1b]9278;g;0\x07";
const GUARD_ID_PREFIX: &[u8] = b"\x1b]9278;w;";
const HELP: &str = "\
warpai run <program> [args...] [--name <name>] [--background]
    Start a guarded task. --background returns to the shell with its ID.
    The name defaults to the executable's filename.
    Use run -- <program> [args...] to forward every program argument literally.

warpai shell
    Open a native Unix shell in this project. It stops on disconnect until keep succeeds.
    Use Warpai Processes or keep on the same account to retain a running command.
warpai keep <id|name|agent-alias> | keep --id <id> [--project <path>]
    Retain a running managed workload when the pane closes. Agent aliases are
    resolved exactly once through the account broker.
warpai unkeep <id|name|agent-alias> | unkeep --id <id> [--project <path>]
    Restore stop-on-disconnect for an attached managed workload. A detached
    retained workload must be resumed before unkeep; stop remains available.
warpai list [--json] [--project <path>] [--id <workload-id>]
    List live managed workloads for this account. JSON id values are workload
    IDs; names are display labels or executable names.

warpai resume [<id|name|agent-alias>] [--id <workload-id>] [--project <path>] [--takeover]
    Attach the selected workload or the most recently used detached retained workload.
    Resume reattaches the same workload without relaunching it. Use Warpai's
    Detach guarded task shortcut, or EOF, to leave the task running.

warpai stop [<id|name|agent-alias>] [--id <workload-id>] [--project <path>]
    Stop one exact resolved workload, or stop every guarded run in this account
    when no selector is given. Bare stop covers the whole account; desktop row
    actions always send an explicit target.

warpai logs <id|name|--id workload-id> [--project <path>]
    Print the task's retained output as plain text when the workload can be isolated.

warpai rename <id|name|--id workload-id> [--project <path>] <new-name>
    Change the display label, keeping the original workload ID and policy.

Exit codes: 0 success, 1 domain failure or unconfirmed stop, 2 invalid syntax
or an ambiguous target. Use --project to narrow lookup without changing the
login PTY's original scope. IDs may be positional when unambiguous; use a full
workload ID for collisions or non-unique prefixes.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    All,
    Id(String),
    Name(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    #[cfg(unix)]
    Shell,
    Retention { selection: Selection, keep: bool, project: Option<String> },
    Foreground { program: String, arguments: Vec<String> },
    Launch {
        name: Option<String>,
        program: String,
        arguments: Vec<String>,
        background: bool,
    },
    List {
        json: bool,
        project: Option<String>,
        id: Option<String>,
    },
    Resume {
        project: Option<String>,
        selection: Selection,
        takeover: bool,
    },
    Stop {
        project: Option<String>,
        selection: Selection,
    },
    InspectTask {
        project: Option<String>,
        selection: Selection,
        rename_to: Option<String>,
    },
    ResolveProject {
        id: String,
    },
}

fn agent_identity(name: &str) -> bool {
    name.len() <= 64 && name.match_indices('-').any(|(index, _)| {
        let suffix = &name[index + 1..];
        index > 0 && (suffix.len() == 8 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
            || suffix.len() == 36 && uuid::Uuid::parse_str(suffix).is_ok())
    })
}

/// Parse a control command without evaluating any shell input.
pub fn parse(arguments: &[String]) -> Result<Command, String> {
    let Some(command) = arguments.first().map(String::as_str) else {
        return Err("Missing command. Use warpai help.".into());
    };
    let rest = &arguments[1..];
    match command {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" | "version" => Ok(Command::Version),
        #[cfg(unix)]
        "shell" if rest.is_empty() => Ok(Command::Shell),
        "keep" | "unkeep" => {
            let flags = parse_flags(rest, true, false)?;
            if flags.help { return Ok(Command::Help); }
            let keep = command == "keep";
            let selection = match (flags.name, flags.id) {
                (Some(name), None) => Selection::Name(name),
                (None, Some(id)) => Selection::Id(id),
                (None, None) => return Err("Use a workload ID, name or exact Agent alias.".into()),
                (Some(_), Some(_)) => return Err("Use a name or --id, not both".into()),
            };
            Ok(Command::Retention { selection, keep, project: flags.project })
        }
        "__foreground" => match rest {
            [program, args @ ..] if crate::screen_detection::has_manifest(program)
                && args.len() <= 61 && args.iter().all(|arg| arg.len() <= 8192 && !arg.contains('\0')) =>
                Ok(Command::Foreground { program: program.clone(), arguments: args.to_vec() }),
            _ => Err("Invalid foreground Agent.".into()),
        },
        "run" => parse_launch(rest),
        "list" => parse_list(rest),
        "resume" => parse_resume(rest),
        "stop" => parse_stop(rest),
        "logs" => parse_task_management(rest, false),
        "rename" => parse_task_management(rest, true),
        "__resolve-project" => match rest {
            [flag, id]
                if flag == "--id"
                    && uuid::Uuid::parse_str(id).is_ok_and(|id| !id.is_nil()) =>
            {
                Ok(Command::ResolveProject { id: id.clone() })
            }
            _ => Err("Usage: __resolve-project --id <workload-id>".into()),
        },
        other => Err(format!("Unknown command: {other}")),
    }
}

fn parse_launch(arguments: &[String]) -> Result<Command, String> {
    if matches!(arguments, [flag] if flag == "--help" || flag == "-h") {
        return Ok(Command::Help);
    }
    let mut background = false;
    let (mut name, mut command) = match arguments {
        [flag, separator, command @ ..] if flag == "--background" && separator == "--" => {
            background = true;
            (None, command)
        }
        [flag, option, name, separator, command @ ..]
            if flag == "--background" && option == "--name" && separator == "--" => {
            background = true;
            (Some(name), command)
        }
        [separator, command @ ..] if separator == "--" => (None, command),
        [flag, name, separator, command @ ..] if flag == "--name" && separator == "--" => {
            (Some(name), command)
        }
        [program, ..] if !program.starts_with('-') => (None, arguments),
        _ => return Err("Usage: warpai run <program> [args...] [--name <name>] [--background]".into()),
    };
    if command.len() == arguments.len() {
        while command.len() > 1 {
            match &command[1..] {
                [.., flag, value] if flag == "--name" && name.is_none() => {
                    name = Some(value);
                    command = &command[..command.len() - 2];
                }
                [.., flag] if flag == "--background" && !background => {
                    background = true;
                    command = &command[..command.len() - 1];
                }
                [.., flag] if flag == "--name" => return Err("Missing value for --name.".into()),
                _ => break,
            }
        }
    }
    if let Some(name) = name {
        validate_name(name)?;
    }
    let (program, arguments) = command.split_first().ok_or("Missing executable.")?;
    if program.is_empty() || program.len() > 4096 || program.chars().any(char::is_control)
        || arguments.len() > 64
        || arguments.iter().any(|argument| argument.len() > 8192 || argument.contains('\0'))
        || arguments.iter().map(String::len).sum::<usize>() > 65536
    {
        return Err("Invalid native command or arguments.".into());
    }
    Ok(Command::Launch { name: name.cloned(), program: program.clone(), arguments: arguments.to_vec(), background })
}

struct Flags {
    project: Option<String>,
    id: Option<String>,
    name: Option<String>,
    takeover: bool,
    help: bool,
}

fn parse_flags(
    arguments: &[String],
    allow_name: bool,
    allow_takeover: bool,
) -> Result<Flags, String> {
    let mut flags = Flags {
        project: None,
        id: None,
        name: None,
        takeover: false,
        help: false,
    };
    let mut literal = false;
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if !literal {
            match argument {
                "--" => {
                    literal = true;
                    continue;
                }
                "-h" | "--help" => {
                    flags.help = true;
                    continue;
                }
                "--takeover" if allow_takeover => {
                    if flags.takeover {
                        return Err("Duplicate --takeover".into());
                    }
                    flags.takeover = true;
                    continue;
                }
                _ => {}
            }
            if let Some(value) = argument.strip_prefix("--project=") {
                set_once(&mut flags.project, value, "--project")?;
                continue;
            }
            if let Some(value) = argument.strip_prefix("--id=") {
                set_once(&mut flags.id, value, "--id")?;
                continue;
            }
            match argument {
                "--project" | "--id" => {
                    let value = arguments
                        .get(index)
                        .ok_or_else(|| format!("Missing value for {argument}"))?;
                    index += 1;
                    set_once(
                        if argument == "--project" {
                            &mut flags.project
                        } else {
                            &mut flags.id
                        },
                        value,
                        argument,
                    )?;
                    continue;
                }
                value if value.starts_with('-') => {
                    return Err(format!("Unknown option: {value}"));
                }
                _ => {}
            }
        }
        if !allow_name {
            return Err("Unexpected argument. list accepts only --project and --id.".into());
        }
        if flags.name.replace(argument.to_owned()).is_some() {
            return Err("Only one session name is accepted".into());
        }
    }
    if flags.help {
        return Ok(flags);
    }
    if let Some(project) = &flags.project {
        validate_path(project)?;
    }
    if let Some(id) = &flags.id {
        validate_session_id(id)?;
    }
    if let Some(name) = &flags.name {
        validate_name(name)?;
    }
    if flags.id.is_some() && flags.name.is_some() {
        return Err("Use a name or --id, not both".into());
    }
    Ok(flags)
}

fn set_once(slot: &mut Option<String>, value: &str, flag: &str) -> Result<(), String> {
    if slot.replace(value.to_owned()).is_some() {
        return Err(format!("Duplicate {flag}"));
    }
    Ok(())
}

fn validate_path(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
        return Err("Invalid project path".into());
    }
    Ok(())
}

fn validate_session_id(value: &str) -> Result<(), String> {
    if uuid::Uuid::parse_str(value).is_ok()
        || ((8..=32).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Ok(());
    }
    Err("Use a full task ID or a prefix of at least eight hexadecimal digits.".into())
}

fn matches_id(id: &str, selector: &str) -> bool {
    if let Ok(full) = uuid::Uuid::parse_str(selector) {
        return uuid::Uuid::parse_str(id).is_ok_and(|id| id == full);
    }
    let id = id.bytes().filter(|byte| *byte != b'-');
    id.take(selector.len()).eq(selector.bytes().map(|byte| byte.to_ascii_lowercase()))
}

fn validate_name(value: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.len() > 128 || value.chars().any(char::is_control) {
        return Err("Invalid session name".into());
    }
    Ok(())
}

fn parse_list(arguments: &[String]) -> Result<Command, String> {
    let (json, arguments) = match arguments {
        [flag, arguments @ ..] if flag == "--json" => (true, arguments),
        _ => (false, arguments),
    };
    let flags = parse_flags(arguments, false, false)?;
    if flags.help {
        return Ok(Command::Help);
    }
    Ok(Command::List {
        json,
        project: flags.project,
        id: flags.id,
    })
}

fn parse_resume(arguments: &[String]) -> Result<Command, String> {
    let flags = parse_flags(arguments, true, true)?;
    if flags.help {
        return Ok(Command::Help);
    }
    let selection = match (flags.id, flags.name) {
        (Some(id), None) => Selection::Id(id),
        (None, Some(name)) => Selection::Name(name),
        (None, None) => Selection::All,
        (Some(_), Some(_)) => return Err("Use a name or --id, not both".into()),
    };
    Ok(Command::Resume {
        project: flags.project,
        selection,
        takeover: flags.takeover,
    })
}

fn parse_stop(arguments: &[String]) -> Result<Command, String> {
    let flags = parse_flags(arguments, true, false)?;
    if flags.help {
        return Ok(Command::Help);
    }
    let selection = match (flags.id, flags.name) {
        (Some(id), None) => Selection::Id(id),
        (None, Some(name)) => Selection::Name(name),
        (None, None) => Selection::All,
        (Some(_), Some(_)) => return Err("Use a name or --id, not both".into()),
    };
    Ok(Command::Stop {
        project: flags.project,
        selection,
    })
}

fn parse_task_management(arguments: &[String], rename: bool) -> Result<Command, String> {
    if matches!(arguments, [flag] if flag == "--help" || flag == "-h") {
        return Ok(Command::Help);
    }
    let (arguments, rename_to) = if rename {
        let (label, arguments) = arguments.split_last().ok_or("Missing new task name.")?;
        validate_name(label)?;
        (arguments, Some(label.clone()))
    } else {
        (arguments, None)
    };
    let flags = parse_flags(arguments, true, false)?;
    let selection = flags.id.map(Selection::Id).or_else(|| flags.name.map(Selection::Name))
        .ok_or("Provide a task name or --id.")?;
    Ok(Command::InspectTask { project: flags.project, selection, rename_to })
}

fn route() -> Route {
    #[cfg(all(target_os = "linux", feature = "wsl_companion"))]
    {
        Route::Wsl
    }
    #[cfg(not(all(target_os = "linux", feature = "wsl_companion")))]
    {
        Route::Ssh
    }
}

const CONTROL_MARKER_PREFIX: &str = "warpai-control-result:";
const CODE_NONE: u8 = 0;
const CODE_UNAVAILABLE: u8 = 1;
const CODE_MISSING_GUARDIAN: u8 = 2;
const CODE_NO_OWNER: u8 = 3;
const CODE_NAME_COLLISION: u8 = 4;
const CODE_STALE: u8 = 5;
const CODE_UNSUPPORTED: u8 = 6;
const CODE_LOST_REPLY: u8 = 7;
const CODE_INVALID: u8 = 8;
const CODE_PERMISSION: u8 = 9;
const CODE_CAPACITY: u8 = 10;
const CODE_CONFLICT: u8 = 11;
static CONTROL_CODE: AtomicU8 = AtomicU8::new(CODE_NONE);

fn set_control_code(code: u8) {
    let _ = CONTROL_CODE.compare_exchange(CODE_NONE, code, Ordering::AcqRel, Ordering::Acquire);
}
fn control_code_name(code: u8) -> &'static str {
    match code {
        CODE_MISSING_GUARDIAN => "missing_guardian",
        CODE_NO_OWNER => "no_managed_owner",
        CODE_NAME_COLLISION => "name_collision",
        CODE_STALE => "stale_target",
        CODE_UNSUPPORTED => "unsupported_peer",
        CODE_LOST_REPLY => "lost_reply",
        CODE_INVALID => "invalid_target",
        CODE_PERMISSION => "permission_denied",
        CODE_CAPACITY => "capacity_exceeded",
        CODE_CONFLICT => "conflict",
        _ => "unavailable",
    }
}
fn classify_error(error: ConnectionError) -> u8 {
    match error {
        ConnectionError::ConnectionLost | ConnectionError::DeliveryUnknown => CODE_LOST_REPLY,
        ConnectionError::CompanionUnavailable
        | ConnectionError::SshUnavailable
        | ConnectionError::SshAuthenticationUnavailable => CODE_MISSING_GUARDIAN,
        ConnectionError::IncompatibleVersion | ConnectionError::FeatureUnavailable => CODE_UNSUPPORTED,
        ConnectionError::NotFound => CODE_NO_OWNER,
        ConnectionError::Conflict => CODE_CONFLICT,
        ConnectionError::StaleAttachment => CODE_STALE,
        ConnectionError::InvalidInput | ConnectionError::InvalidProfile => CODE_INVALID,
        ConnectionError::PermissionDenied => CODE_PERMISSION,
        ConnectionError::CapacityExceeded => CODE_CAPACITY,
    }
}
fn fail_code(code: u8, message: impl AsRef<str>) -> i32 {
    eprintln!("{}", message.as_ref());
    CONTROL_CODE.store(code, Ordering::Release);
    EXIT_DOMAIN
}
fn log_error<T>(result: Result<T, ConnectionError>) -> Result<T, ConnectionError> {
    if let Err(error) = &result {
        set_control_code(classify_error(*error));
    }
    result
}

/// Entry point; returns the process exit code.
pub async fn run(arguments: &[String]) -> i32 {
    use base64::Engine;
    CONTROL_CODE.store(CODE_NONE, Ordering::Release);
    let decoded;
    let raw_arguments = if let [flag, payload] = arguments {
        if flag == "--encoded-argv" {
            let parsed = (payload.len() <= 16384)
                .then(|| base64::engine::general_purpose::STANDARD.decode(payload).ok())
                .flatten()
                .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok());
            let Some(parsed) = parsed else {
                return EXIT_SYNTAX;
            };
            decoded = parsed;
            decoded.as_slice()
        } else {
            arguments
        }
    } else {
        arguments
    };
    let (control_result, arguments) = match raw_arguments {
        [flag, rest @ ..] if flag == "--control-result" => (true, rest),
        _ => (false, raw_arguments),
    };
    let code = run_command(arguments).await;
    if control_result && code != 0 {
        let stored = CONTROL_CODE.load(Ordering::Acquire);
        let code_name = if stored == CODE_NONE {
            if code == EXIT_SYNTAX { "invalid_target" } else { "unavailable" }
        } else {
            control_code_name(stored)
        };
        eprintln!("{CONTROL_MARKER_PREFIX}{code_name}");
    }
    code
}

async fn run_command(arguments: &[String]) -> i32 {
    #[cfg(unix)]
    if matches!(arguments, [flag] if flag == "__supports-ssh-shell") { return EXIT_OK; }
    #[cfg(unix)]
    if let [flag, script] = arguments {
        if flag == "__ssh-shell" {
            use std::io::IsTerminal;
            let shell = std::env::var("SHELL").unwrap_or_default();
            if !std::io::stdin().is_terminal() || !Path::new(&shell).is_absolute()
                || !matches!(Path::new(&shell).file_name().and_then(|s| s.to_str()), Some("bash" | "zsh"))
                || !script.starts_with("export TERM_PROGRAM=") || script.len() > 8192
            {
                set_control_code(CODE_INVALID);
                return EXIT_SYNTAX;
            }
            return launch(None, &shell, vec!["-c".into(), script.clone()], false,
                TerminalSessionKind::ForegroundShell).await;
        }
    }
    // This silent capability probe also works when the Windows child inherits console handles.
    if matches!(arguments, [flag] if flag == "__supports-foreground") { return EXIT_OK; }
    let command = match parse(arguments) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("{message}");
            set_control_code(CODE_INVALID);
            return EXIT_SYNTAX;
        }
    };
    match command {
        Command::Help => {
            println!("{HELP}");
            EXIT_OK
        }
        Command::Version => {
            println!(
                "warpai-companion {} protocol {}",
                crate::installation::RELEASE_VERSION,
                remote_protocol::managed::PROTOCOL_MAJOR
            );
            EXIT_OK
        }
        #[cfg(unix)]
        Command::Shell => {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            if !Path::new(&shell).is_absolute() || !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
                eprintln!("An interactive terminal and an absolute shell path are required.");
                return EXIT_DOMAIN;
            }
            launch(None, &shell, vec!["-i".into()], false, TerminalSessionKind::ForegroundShell).await
        }
        Command::Launch { name, program, arguments, background } => {
            launch(name, &program, arguments, background, TerminalSessionKind::Command).await
        }
        Command::Foreground { program, arguments } => launch(None, &program, arguments, false, TerminalSessionKind::ForegroundAgent).await,
        Command::Retention { selection, keep, project } => {
            retention(project, selection, keep).await
        }
        Command::List { json, project, id } => list(project, id, json).await,
        Command::Resume {
            project,
            selection,
            takeover,
        } => resume(project, selection, takeover).await,
        Command::Stop { project, selection } => stop(project, selection).await,
        Command::InspectTask { project, selection, rename_to } => {
            manage_task(project, selection, rename_to).await
        }
        Command::ResolveProject { id } => resolve_project(id).await,
    }
}

fn resolve_executable(program: &str, root: &Path) -> Option<PathBuf> {
    fn usable(path: PathBuf) -> Option<PathBuf> {
        let metadata = path.metadata().ok()?;
        if !metadata.is_file() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o111 == 0 {
                return None;
            }
        }
        #[cfg(windows)]
        if !path.extension().and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("exe") || value.eq_ignore_ascii_case("com"))
        {
            return None;
        }
        #[cfg(all(feature = "wsl_companion", target_os = "linux"))]
        if !crate::wsl_setup::native_executable(&path) {
            return None;
        }
        // Interpreters such as virtualenv Python use the invoked path to find their environment.
        Some(path)
    }

    let program = Path::new(program);
    if program.is_absolute() || program.components().count() != 1 {
        return usable(root.join(program));
    }
    for entry in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        let candidate = root.join(entry).join(program);
        if let Some(executable) = usable(candidate.clone()) {
            return Some(executable);
        }
        #[cfg(windows)]
        if candidate.extension().is_none() {
            if let Some(executable) = usable(candidate.with_extension("exe"))
                .or_else(|| usable(candidate.with_extension("com")))
            {
                return Some(executable);
            }
        }
    }
    None
}

async fn launch(name: Option<String>, program: &str, arguments: Vec<String>, background: bool, kind: TerminalSessionKind) -> i32 {
    let foreground = crate::companion::is_foreground(Some(kind as i32));
    let Ok(root) = std::env::current_dir() else {
        return fail_code(CODE_UNAVAILABLE, "Remote working directory is unavailable.");
    };
    let Some(project) = root.to_str().filter(|path| validate_path(path).is_ok()) else {
        return fail_code(CODE_INVALID, "Remote working directory is invalid.");
    };
    let Some(executable) = resolve_executable(program, &root)
        .and_then(|file| file.to_str().map(str::to_owned)) else {
        return fail_code(CODE_NO_OWNER, "Native executable was not found for this remote account.");
    };
    // Hold the startup connection until the writer has been admitted.
    let Ok(startup) = guardian::connect(route()).await else {
        return fail_code(CODE_MISSING_GUARDIAN, "Could not start the native account guardian.");
    };
    let scope = if foreground { crate::project_root(&root).ok() } else { Some(project.into()) };
    if scope.is_none() { return fail_code(CODE_INVALID, "Remote working directory is invalid."); }
    let Ok((mut client, _)) = connect(&scope, true).await else {
        return EXIT_DOMAIN;
    };
    drop(startup);
    let (columns, rows) = terminal_size();
    let label = name.or_else(|| Path::new(program).file_name().and_then(|value| value.to_str())
        .filter(|value| validate_name(value).is_ok()).map(str::to_owned));
    let kind = if kind == TerminalSessionKind::Command && arguments.is_empty() && matches!(
        Path::new(program).file_stem().and_then(|value| value.to_str()),
        Some("bash" | "zsh" | "sh" | "fish" | "powershell" | "pwsh" | "cmd")
    ) { TerminalSessionKind::Shell } else { kind };
    let bootstrap = kind == TerminalSessionKind::ForegroundShell && arguments.first().is_some_and(|a| a == "-c");
    match client.terminal_launch(TerminalLaunch {
        fence: client.fence().cloned(),
        session_id: uuid::Uuid::new_v4().to_string(),
        executable,
        arguments,
        columns,
        rows,
        guarded: true,
        agent_program: (kind == TerminalSessionKind::ForegroundAgent).then(|| program.to_owned()),
        working_directory: foreground.then(|| project.to_owned()),
        label,
        session_kind: Some(kind as i32),
        ..Default::default()
    }).await {
        Ok(state) if background => {
            detach(&mut client, &state).await;
            client.disconnect();
            println!("Started task {}", state.session_id);
            EXIT_OK
        }
        Ok(mut state) => attach_loop(&mut client, &mut state, false, bootstrap).await,
        Err(error) => {
            set_control_code(classify_error(error));
            eprintln!("Guarded task could not start ({error}).");
            EXIT_DOMAIN
        }
    }
}

fn encode_text(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn short_id(value: &str) -> &str {
    value.get(..8).unwrap_or(value)
}

fn row_line(row: &AccountCatalogRow, id: &str) -> String {
    let state = if row.state.is_empty() { "unknown" } else { row.state.as_str() };
    let label = display_name(row).map(encode_text).unwrap_or_else(|| "-".into());
    let exit = row.exit_status.map(|code| format!(" (exit {code})")).unwrap_or_default();
    let writer = match row.writer_attached {
        Some(true) => "attached",
        Some(false) => "free",
        None => "-",
    };
    let observed = (row.observed_ms > 0).then(|| chrono::DateTime::from_timestamp_millis(row.observed_ms))
        .flatten().map(|time| time.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "-".into());
    format!(
        "{:<8}  {state:<8}  {writer:<8}  {observed:<19}  {:<8}  {:<7}  {label}{exit}",
        encode_text(id),
        encode_text(short_id(&row.project_id)),
        encode_text(&row.kind),
    )
}

fn is_live(row: &AccountCatalogRow) -> bool {
    row.state == "live"
}

fn route_name(route: Route) -> &'static str {
    match route {
        Route::Ssh => "ssh",
        Route::Wsl => "wsl",
    }
}

/// Read-only desktop discovery must never start Guardian or probe a guest route.
pub async fn local_agent_panel(root: &str) -> Option<serde_json::Value> {
    let (stream, guardian, boot) = guardian::probe(Route::Ssh, false).await.ok()?;
    let mut client = HostClient::connect_guardian_stream(stream, None).await.ok()?;
    let fence = client.account_fence()?;
    if !client.is_account_guardian() || fence.guardian_id != guardian.to_string()
        || fence.boot_id != boot.to_string() { return None; }
    let project = crate::project_root(Path::new(root)).ok()?;
    client.open_project(&project).await.ok()?;
    let query = crate::transport::PanelQuery::default();
    let mut reply = client.project_tasks(&crate::companion::TaskCommand::Panel(query), 0).await.ok()?;
    Some(reply.get_mut("value")?.get_mut("agents")?.take())
}

/// Account discovery and bare stop do not require a project admission.
async fn connect(
    project: &Option<String>,
    attach: bool,
) -> Result<(HostClient, String), i32> {
    let active = route();
    let (stream, guardian, boot) = match guardian::probe(active, attach).await {
        Ok(connected) => connected,
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
            return Err(fail_code(
                CODE_CONFLICT,
                "Guardian connection capacity is busy. Try again after another attachment closes.",
            ));
        }
        Err(_) => {
            return Err(fail_code(CODE_MISSING_GUARDIAN, "Guardian is unavailable for this account."));
        }
    };
    let mut client = match log_error(HostClient::connect_guardian_stream(stream, None).await) {
        Ok(client) => client,
        Err(_) => {
            set_control_code(CODE_MISSING_GUARDIAN);
            return Err(fail_code(
                CODE_MISSING_GUARDIAN,
                "Guardian connection or project admission failed.",
            ));
        }
    };
    if !client.is_account_guardian() || !client.account_fence().is_some_and(|fence| {
        fence.guardian_id == guardian.to_string() && fence.boot_id == boot.to_string()
    }) {
        return Err(fail_code(
            CODE_UNSUPPORTED,
            "Installed Companion does not provide guardian sessions.",
        ));
    }
    if let Some(root) = project.as_deref() {
        if let Err(error) = log_error(client.open_project(root).await) {
            let _ = error;
            return Err(fail_code(CODE_UNSUPPORTED, "Project admission failed."));
        }
    }
    let filter = client
        .fence()
        .map(|fence| fence.project_id.clone())
        .unwrap_or_default();
    Ok((client, filter))
}

pub(crate) async fn rows(client: &mut HostClient, scope_id: &str, project_id: &str) -> Result<Vec<AccountCatalogRow>, i32> {
    let filter = AccountCatalogFilter {
        scope_id: scope_id.to_owned(),
        project_id: project_id.to_owned(),
    };
    let mut cursor = String::new();
    let mut rows = Vec::new();
    loop {
        let page = match log_error(client
            .account_catalog_list(filter.clone(), PAGE_LIMIT, cursor.clone())
            .await)
        {
            Ok(page) => page,
            Err(_) => {
                return Err(fail_code(
                    CODE_MISSING_GUARDIAN,
                    "Guardian catalog is unavailable or changed. Try again.",
                ));
            }
        };
        let advanced = !page.rows.is_empty();
        rows.extend(page.rows);
        match page.next {
            None => return Ok(rows),
            Some(next) if advanced && rows.len() < page.total as usize && next != cursor => {
                cursor = next;
            }
            Some(_) => {
                return Err(fail_code(CODE_UNSUPPORTED, "Guardian catalog returned an invalid page."));
            }
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct GuardedProcess {
    pub id: String,
    pub name: Option<String>,
    pub program: Option<String>,
    pub state: String,
    pub attached: Option<bool>,
    #[serde(default)]
    pub retained: Option<bool>,
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logs_available: Option<bool>,
}

fn workload_identity(row: &AccountCatalogRow) -> &str {
    row.workload_id.as_deref().unwrap_or(&row.session_id)
}
fn display_name(row: &AccountCatalogRow) -> Option<&str> {
    row.label.as_deref().or(row.program.as_deref())
}
fn row_visible(row: &AccountCatalogRow) -> bool {
    row.state == "live" || (row.state == "unknown" && row.workload_id.is_some())
}

async fn list(project: Option<String>, id: Option<String>, json: bool) -> i32 {
    let (mut client, filter) = match connect(&project, false).await {
        Ok(value) => value,
        Err(code) => return code,
    };
    let rows = match rows(&mut client, if json { route_name(route()) } else { "" }, &filter).await {
        Ok(rows) => rows,
        Err(code) => return code,
    };
    let shown: Vec<_> = rows.iter().filter(|row| row_visible(row))
        .filter(|row| id.as_ref().is_none_or(|id| matches_id(workload_identity(row), id)))
        .collect();
    if json {
        let processes: Vec<_> = shown.into_iter().map(|row| GuardedProcess {
            id: workload_identity(row).to_owned(),
            name: display_name(row).map(encode_text),
            program: row.program.clone(),
            state: row.state.clone(),
            attached: row.writer_attached,
            retained: row.retained,
            project_id: Some(row.project_id.clone()),
            agent_alias: row.agent_alias.clone(),
            logs_available: row.logs_available,
        }).collect();
        match serde_json::to_string(&processes) {
            Ok(serialized) => {
                println!("{serialized}");
                return EXIT_OK;
            }
            Err(_) => return fail_code(CODE_UNAVAILABLE, "Could not serialize process list."),
        }
    }
    if shown.is_empty() {
        println!("No managed workloads.");
        return EXIT_OK;
    }
    println!("ID        STATE     WRITER    UPDATED (UTC)        PROJECT   TYPE     NAME");
    for row in shown {
        let full_id = workload_identity(row);
        let prefix = short_id(full_id);
        let collides = rows.iter().filter(|candidate| matches_id(workload_identity(candidate), prefix)).take(2).count() > 1;
        let id = if id.is_some() || collides { full_id } else { prefix };
        println!("{}", row_line(row, id));
    }
    EXIT_OK
}

/// Unique name, full or unique short workload ID, or most recently used live task.
fn select<'a>(rows: &'a [AccountCatalogRow], selection: &Selection) -> Result<&'a AccountCatalogRow, i32> {
    select_task(rows.iter().filter(|row| is_live(row)), selection, rows)
}

fn select_task<'a>(
    rows: impl Iterator<Item = &'a AccountCatalogRow>,
    selection: &Selection,
    all_rows: &[AccountCatalogRow],
) -> Result<&'a AccountCatalogRow, i32> {
    let matching: Vec<_> = match selection {
        Selection::Id(id) => rows.filter(|row| matches_id(workload_identity(row), id)).collect(),
        Selection::Name(selector) => rows
            .filter(|row| {
                display_name(row) == Some(selector.as_str())
                    || (selector.len() >= 8 && matches_id(workload_identity(row), selector))
            })
            .collect(),
        Selection::All => {
            return rows.max_by(|left, right| {
                left.mru_seq.cmp(&right.mru_seq)
                    .then_with(|| left.created_seq.cmp(&right.created_seq))
                    .then_with(|| workload_identity(right).cmp(workload_identity(left)))
            }).ok_or_else(|| {
                fail_code(CODE_NO_OWNER, "No live workload is available.")
            });
        }
    };
    match matching.as_slice() {
        [] => {
            let degraded = all_rows.iter().any(|row| row_visible(row) && row.state != "live" && match selection {
                Selection::Id(id) => matches_id(workload_identity(row), id),
                Selection::Name(selector) => {
                    display_name(row) == Some(selector.as_str())
                        || (selector.len() >= 8 && matches_id(workload_identity(row), selector))
                }
                Selection::All => false,
            });
            if degraded {
                Err(fail_code(CODE_STALE, "The process or connection changed. Refresh and try again."))
            } else {
                Err(fail_code(CODE_NO_OWNER, "No managed workload matches this selector."))
            }
        }
        [only] => Ok(only),
        _ => {
            eprintln!("More than one process matches. Use a full workload ID:");
            for row in matching {
                println!("  {}", workload_identity(row));
            }
            set_control_code(CODE_NAME_COLLISION);
            Err(EXIT_SYNTAX)
        }
    }
}

fn checked_workload_selector(
    workload_id: Option<&str>,
    workload_generation: u64,
) -> Result<(Option<String>, u64), i32> {
    match (workload_id, workload_generation) {
        (None, 0) => Ok((None, 0)),
        (Some(id), generation)
            if generation > 0
                && uuid::Uuid::parse_str(id).is_ok_and(|id| !id.is_nil()) =>
        {
            Ok((Some(id.to_owned()), generation))
        }
        _ => Err(fail_code(
            CODE_STALE,
            "The process or connection changed. Refresh and try again.",
        )),
    }
}

fn mutation_failure(error: ConnectionError, unkeep: bool) -> i32 {
    match error {
        ConnectionError::NotFound => fail_code(CODE_NO_OWNER, "This process is outside a managed terminal."),
        ConnectionError::Conflict => fail_code(
            CODE_CONFLICT,
            if unkeep {
                "The process or connection changed. Resume the task before using unkeep."
            } else {
                "The process or connection changed."
            },
        ),
        ConnectionError::StaleAttachment => {
            fail_code(CODE_STALE, "The process or connection changed. Refresh and try again.")
        }
        ConnectionError::FeatureUnavailable | ConnectionError::IncompatibleVersion => {
            fail_code(CODE_UNSUPPORTED, "Update Companion to manage this process.")
        }
        ConnectionError::ConnectionLost | ConnectionError::DeliveryUnknown => {
            fail_code(CODE_LOST_REPLY, "Retention status is unknown. Keep the pane open.")
        }
        ConnectionError::InvalidInput | ConnectionError::InvalidProfile => {
            fail_code(CODE_INVALID, "The process or connection changed.")
        }
        ConnectionError::PermissionDenied => fail_code(CODE_PERMISSION, "Permission denied."),
        ConnectionError::CapacityExceeded => {
            fail_code(CODE_CAPACITY, "The host has reached its managed process limit.")
        }
        ConnectionError::CompanionUnavailable
        | ConnectionError::SshUnavailable
        | ConnectionError::SshAuthenticationUnavailable => {
            fail_code(CODE_MISSING_GUARDIAN, "Guardian is unavailable on this host.")
        }
    }
}

fn stop_failure(error: ConnectionError) -> i32 {
    match error {
        ConnectionError::NotFound | ConnectionError::StaleAttachment => {
            fail_code(CODE_STALE, "The process or connection changed. Refresh and try again.")
        }
        ConnectionError::Conflict => fail_code(CODE_CONFLICT, "The process or connection changed."),
        ConnectionError::FeatureUnavailable | ConnectionError::IncompatibleVersion => {
            fail_code(CODE_UNSUPPORTED, "Update Companion to manage this process.")
        }
        ConnectionError::ConnectionLost | ConnectionError::DeliveryUnknown => {
            fail_code(CODE_LOST_REPLY, "Stop status is unknown. Check the process list before retrying.")
        }
        ConnectionError::InvalidInput | ConnectionError::InvalidProfile => {
            fail_code(CODE_INVALID, "The process or connection changed.")
        }
        error => fail_code(classify_error(error), "Guardian refused the stop request."),
    }
}

fn run_matches_row(run: &CurrentGuardedSession, row: &AccountCatalogRow) -> bool {
    if run.session_id != row.session_id || run.run_id != row.run_id {
        return false;
    }
    match (run.workload_id.as_deref(), run.workload_generation) {
        (Some(id), generation) => {
            row.workload_id.as_deref() == Some(id) && row.workload_generation == generation
        }
        (None, 0) => true,
        _ => false,
    }
}

fn select_resolved<'a>(
    rows: &'a [AccountCatalogRow],
    run: &CurrentGuardedSession,
) -> Result<&'a AccountCatalogRow, i32> {
    let matching: Vec<_> = rows
        .iter()
        .filter(|row| is_live(row) && run_matches_row(run, row))
        .collect();
    match matching.as_slice() {
        [only] => Ok(only),
        [] => Err(fail_code(
            CODE_STALE,
            "The process or connection changed. Refresh and try again.",
        )),
        _ => Err(fail_code(
            CODE_CONFLICT,
            "More than one process matches. Use a full workload ID.",
        )),
    }
}

async fn retention(project: Option<String>, selection: Selection, keep: bool) -> i32 {
    if let Selection::Name(name) = &selection {
        if agent_identity(name) {
            let (mut client, _) = match connect(&project, false).await {
                Ok(value) => value,
                Err(code) => return code,
            };
            return match client.agent_retention(name, Some(keep)).await {
                Ok(run) => {
                    let identity = run
                        .workload_id
                        .as_deref()
                        .unwrap_or(run.session_id.as_str());
                    if keep {
                        println!(
                            "{} ({}) is kept alive. You may close the original pane.",
                            encode_text(identity),
                            encode_text(name)
                        );
                    } else {
                        println!(
                            "{} ({}) will stop on detach or disconnect.",
                            encode_text(identity),
                            encode_text(name)
                        );
                    }
                    EXIT_OK
                }
                Err(error) => mutation_failure(error, !keep),
            };
        }
    }
    let (mut client, filter) = match connect(&project, false).await {
        Ok(value) => value,
        Err(code) => return code,
    };
    let rows = match rows(&mut client, route_name(route()), &filter).await {
        Ok(rows) => rows,
        Err(code) => return code,
    };
    let selected = match select(&rows, &selection) {
        Ok(row) => row.clone(),
        Err(code) => return code,
    };
    let workload_capable = client.supports_workload_retention();
    if workload_capable {
        if selected.workload_id.is_none() || selected.workload_generation == 0 {
            return fail_code(
                CODE_STALE,
                "The process or connection changed. Refresh and try again.",
            );
        }
    } else if keep {
        return fail_code(
            CODE_UNSUPPORTED,
            "Update Companion to manage this process.",
        );
    }
    if !keep && selected.writer_attached != Some(true) {
        return if selected.writer_attached == Some(false) {
            fail_code(CODE_CONFLICT, "Resume the task before using unkeep.")
        } else {
            fail_code(
                CODE_STALE,
                "The process or connection changed. Refresh and try again.",
            )
        };
    }
    if project.is_none() {
        if let Err(error) = log_error(client.open_guarded_project(&selected).await) {
            return mutation_failure(error, !keep);
        }
    }
    match client
        .set_workload_retention(&selected, Some(keep), selected.attachment_generation)
        .await
    {
        Ok(run) => {
            let identity = run
                .workload_id
                .as_deref()
                .or(selected.workload_id.as_deref())
                .unwrap_or(run.session_id.as_str());
            if keep {
                println!(
                    "{} is kept alive. You may close the original pane.",
                    encode_text(identity)
                );
            } else {
                println!(
                    "{} will stop on detach or disconnect.",
                    encode_text(identity)
                );
            }
            EXIT_OK
        }
        Err(error) => mutation_failure(error, !keep),
    }
}

async fn manage_task(project: Option<String>, selection: Selection, rename_to: Option<String>) -> i32 {
    let (mut client, filter, resolved) = match selected_client(&project, &selection, false).await {
        Ok(value) => value,
        Err(code) => return code,
    };
    let rows = match rows(&mut client, "", &filter).await {
        Ok(rows) => rows,
        Err(code) => return code,
    };
    let selected = if let Some(run) = &resolved {
        select_resolved(&rows, run).cloned()
    } else {
        select(&rows, &selection).cloned()
    };
    let row = match selected {
        Ok(row) => row,
        Err(code) => return code,
    };
    if let Some(label) = rename_to {
        match log_error(client.account_task_rename(&row, label).await) {
            Ok(row) => {
                let identity = workload_identity(&row);
                println!(
                    "Renamed task {} to {}",
                    encode_text(identity),
                    encode_text(row.label.as_deref().unwrap_or("-"))
                );
                EXIT_OK
            }
            Err(ConnectionError::NotFound | ConnectionError::StaleAttachment) => {
                fail_code(CODE_STALE, "The process or connection changed. Refresh and try again.")
            }
            Err(ConnectionError::FeatureUnavailable | ConnectionError::IncompatibleVersion) => {
                fail_code(CODE_UNSUPPORTED, "Update Companion to manage this process.")
            }
            Err(error) => {
                fail_code(classify_error(error), "Task could not be renamed.")
            }
        }
    } else {
        match log_error(client.account_task_output(&row).await) {
            Ok(output) => {
                if output.truncated {
                    eprintln!("[earlier output is no longer retained]");
                }
                print!("{}", plain_log(&output.output));
                EXIT_OK
            }
            Err(ConnectionError::FeatureUnavailable | ConnectionError::IncompatibleVersion) => {
                fail_code(CODE_UNSUPPORTED, "Logs are unavailable for this process.")
            }
            Err(ConnectionError::NotFound | ConnectionError::StaleAttachment) => {
                fail_code(CODE_STALE, "Task output is no longer available. The process or connection changed.")
            }
            Err(ConnectionError::ConnectionLost | ConnectionError::DeliveryUnknown) => {
                fail_code(CODE_LOST_REPLY, "Task output could not be read. Check the process list.")
            }
            Err(error) => {
                fail_code(classify_error(error), "Task output is no longer available or could not be read.")
            }
        }
    }
}

/// Resolve a live workload to its canonical original project root without changing the panel scope.
async fn resolve_project(id: String) -> i32 {
    let (mut client, filter) = match connect(&None, false).await {
        Ok(value) => value,
        Err(code) => return code,
    };
    let rows = match rows(&mut client, route_name(route()), &filter).await {
        Ok(rows) => rows,
        Err(code) => return code,
    };
    let matching: Vec<_> = rows
        .iter()
        .filter(|row| is_live(row) && matches_id(workload_identity(row), &id))
        .collect();
    let row = match matching.as_slice() {
        [] => {
            return fail_code(
                CODE_NO_OWNER,
                "No managed workload matches this selector.",
            )
        }
        [only] => (*only).clone(),
        _ => {
            return fail_code(
                CODE_NAME_COLLISION,
                "More than one process matches. Use a full workload ID.",
            )
        }
    };
    match log_error(client.open_guarded_project(&row).await) {
        Ok(()) => {
            let root = client.canonical_root.clone();
            if validate_path(&root).is_err() {
                return fail_code(CODE_UNAVAILABLE, "The original project root is unavailable.");
            }
            let value = serde_json::json!({
                "root": root,
                "project_id": row.project_id,
            });
            match serde_json::to_string(&value) {
                Ok(serialized) => {
                    println!("{serialized}");
                    EXIT_OK
                }
                Err(_) => fail_code(CODE_UNAVAILABLE, "Could not serialize the project root."),
            }
        }
        Err(ConnectionError::NotFound | ConnectionError::StaleAttachment) => fail_code(
            CODE_STALE,
            "The process or connection changed. Refresh and try again.",
        ),
        Err(ConnectionError::FeatureUnavailable | ConnectionError::IncompatibleVersion) => {
            fail_code(CODE_UNSUPPORTED, "Update Companion to restore this process.")
        }
        Err(error) => fail_code(
            classify_error(error),
            "The original project could not be resolved.",
        ),
    }
}

fn plain_log(output: &[u8]) -> String {
    static ANSI: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|[\]PX^_][^\x07\x1b]*(?:\x07|\x1b\\|$)|[ -/]*[@-Z\\-_])")
            .expect("valid terminal escape pattern")
    });
    let text = String::from_utf8_lossy(output);
    let text = ANSI.replace_all(&text, "");
    text.replace("\r\n", "\n").replace('\r', "\n").chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .collect()
}

/// Resolve a registered identity before consulting display labels. Never fall back on lookup failure.
async fn selected_client(
    project: &Option<String>, selection: &Selection, attach: bool,
) -> Result<(HostClient, String, Option<CurrentGuardedSession>), i32> {
    let agent = match selection {
        Selection::Name(name) if agent_identity(name) => Some(name.as_str()),
        _ => None,
    };
    let (mut client, filter) = connect(project, attach).await?;
    let resolved = if let Some(name) = agent {
        match log_error(client.agent_retention(name, None).await) {
            Ok(run) => Some(run),
            Err(ConnectionError::NotFound) => {
                return Err(fail_code(
                    CODE_NO_OWNER,
                    "This process is outside a managed terminal. Use --project to narrow the search or --id for an explicit workload.",
                ));
            }
            Err(error) => return Err(mutation_failure(error, false)),
        }
    } else { None };
    if let (Some(_), Some(run)) = (project.as_ref(), &resolved) {
        // The login shell may have started outside the Agent checkout. Reopen
        // its original scope by exact run ID, never by a display label.
        let row = match log_error(client.account_catalog_inspect_run(run).await) {
            Ok(row) => row,
            Err(error) => return Err(mutation_failure(error, false)),
        };
        if !run_matches_row(run, &row) {
            return Err(fail_code(
                CODE_STALE,
                "The process or connection changed. Refresh and try again.",
            ));
        }
        if row.project_id != filter {
            let (mut login, _) = connect(&None, attach).await?;
            if let Err(error) = log_error(login.open_guarded_project(&row).await) {
                return Err(mutation_failure(error, false));
            }
            return Ok((login, row.project_id, resolved));
        }
    }
    Ok((client, filter, resolved))
}

async fn resume(project: Option<String>, selection: Selection, takeover: bool) -> i32 {
    let (mut client, filter, resolved) = match selected_client(&project, &selection, true).await {
        Ok(value) => value,
        Err(code) => return code,
    };
    let workload_capable = client.supports_workload_retention();
    let mut rows = match rows(&mut client, route_name(route()), &filter).await {
        Ok(rows) => rows,
        Err(code) => return code,
    };
    // The managed SSH login shell itself is attached and usually newest.
    // Bare resume only selects confirmed detached retained work.
    if resolved.is_none() && matches!(selection, Selection::All) && !takeover {
        rows.retain(|row| {
            is_live(row)
                && row.writer_attached == Some(false)
                && if workload_capable {
                    row.retained == Some(true)
                } else {
                    row.workload_id.is_none() && row.kind != "shell"
                }
        });
    }
    let current = loop {
        let selected = if let Some(run) = &resolved {
            match select_resolved(&rows, run) {
                Ok(row) => row.clone(),
                Err(code) => return code,
            }
        } else {
            match select(&rows, &selection) {
                Ok(row) => row.clone(),
                Err(code) => return code,
            }
        };
        if client.current_guarded_session().is_some_and(|current| {
            current.session_id == selected.session_id
                && current.run_id == selected.run_id
                && selected.workload_id.as_deref().is_none_or(|id| {
                    current.workload_id.as_deref() == Some(id)
                        && current.workload_generation == selected.workload_generation
                })
        }) {
            println!("Already in the current guarded session.");
            return EXIT_OK;
        }
        let inspected = client.account_catalog_inspect_row(&selected).await;
        let available = match inspected {
            Ok(row) if row.session_id != selected.session_id
                || row.run_id != selected.run_id
                || row.project_id != selected.project_id
                || selected.workload_id.as_deref().is_some_and(|id| {
                    row.workload_id.as_deref() != Some(id)
                        || row.workload_generation != selected.workload_generation
                }) => Err(ConnectionError::StaleAttachment),
            Ok(row) if is_live(&row) && project.is_none() => {
                log_error(client.open_guarded_project(&row).await).map(|()| row)
            }
            Ok(row) if is_live(&row) => Ok(row),
            Ok(_) => Err(ConnectionError::NotFound),
            Err(error) => Err(error),
        };
        match available {
            Ok(row) => {
                if !takeover {
                    let eligible = row.writer_attached == Some(false)
                        && if workload_capable {
                            row.retained == Some(true)
                        } else {
                            row.workload_id.is_none() && row.kind != "shell"
                        };
                    if !eligible {
                        if row.writer_attached == Some(true) {
                            eprintln!("Session is owned by another writer. Rerun with --takeover to acquire it.");
                            return EXIT_DOMAIN;
                        }
                        return fail_code(
                            CODE_STALE,
                            "The process or connection changed. Refresh and try again.",
                        );
                    }
                }
                break row;
            }
            Err(ConnectionError::NotFound)
                if matches!(selection, Selection::All) && resolved.is_none() =>
            {
                let removed_session = selected.session_id.clone();
                let removed_run = selected.run_id.clone();
                let removed_workload = selected.workload_id.clone();
                rows.retain(|row| {
                    !(row.session_id == removed_session
                        && row.run_id == removed_run
                        && row.workload_id == removed_workload)
                });
            }
            Err(ConnectionError::NotFound) => {
                return fail_code(CODE_NO_OWNER, "Selected session is no longer live.");
            }
            Err(ConnectionError::InvalidInput | ConnectionError::FeatureUnavailable)
                if project.is_none() =>
            {
                return fail_code(
                    CODE_UNSUPPORTED,
                    "Selected session project could not be opened. Use --project <root> for an older guardian.",
                );
            }
            Err(error) => {
                return mutation_failure(error, false);
            }
        }
    };
    let attach = TerminalControl {
        fence: client.fence().cloned(),
        session_id: current.session_id.clone(),
        run_id: current.run_id.clone(),
        action: TerminalAction::TerminalAttach as i32,
        attachment_id: String::new(),
        attachment_generation: if takeover {
            current.attachment_generation
        } else {
            0
        },
        takeover,
        workload_id: current.workload_id.clone(),
        workload_generation: current.workload_generation,
        ..Default::default()
    };
    let mut state = match log_error(client.terminal_control(attach).await) {
        Ok(state) => state,
        Err(ConnectionError::Conflict) => {
            if takeover {
                eprintln!("Takeover was rejected; the writer epoch changed.");
            } else {
                eprintln!(
                    "Session is owned by another writer. Rerun with --takeover to acquire it."
                );
            }
            return EXIT_DOMAIN;
        }
        Err(error) => return mutation_failure(error, false),
    };
    if let Some(id) = &current.workload_id {
        if state.workload_id.as_deref() != Some(id.as_str())
            || state.workload_generation != current.workload_generation
        {
            detach(&mut client, &state).await;
            return fail_code(
                CODE_STALE,
                "The process or connection changed. Refresh and try again.",
            );
        }
    }
    attach_loop(&mut client, &mut state, true, false).await
}

/// Direct TTY attachment; output offsets and input receipts stay authoritative.
async fn attach_loop(client: &mut HostClient, state: &mut TerminalState, resume: bool, bootstrap: bool) -> i32 {
    use std::io::IsTerminal;
    use tokio::io::AsyncWriteExt;
    let signals = match TerminationSignals::new() {
        Ok(signals) => signals,
        Err(_) => {
            eprintln!("Could not install terminal cleanup handlers.");
            detach(client, state).await;
            return EXIT_DOMAIN;
        }
    };
    #[cfg(unix)]
    let raw = RawTerminal::enable(libc::STDIN_FILENO);
    #[cfg(windows)]
    let raw = TerminalMode::raw();
    let raw = match raw {
        Ok(raw) => raw,
        Err(_) => {
            eprintln!("Could not configure the local terminal.");
            detach(client, state).await;
            return EXIT_DOMAIN;
        }
    };
    let is_terminal = !bootstrap && std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let mut stdout = tokio::io::stdout();
    if is_terminal {
        let _ = stdout.write_all(b"\x1b]9278;g;1\x07").await;
        let _ = stdout.flush().await;
    }
    let mut alternate = false;
    let result = tokio::select! {
        biased;
        signal = signals.recv() => Err(signal),
        result = attach_inner(client, state, resume, &mut alternate, bootstrap) => Ok(result),
    };
    // Finish releasing the writer before the desktop sees the detach marker.
    let (exit, _restart_directory) = match result {
        Ok(result) => {
            let detached = detach(client, state).await;
            match result {
                Ok(None) if !resume => (EXIT_OK, detached.and_then(|reply| reply.detached_shell_directory)),
                Ok(None) => (EXIT_OK, None),
                Ok(Some(code)) | Err(code) => (code, None),
            }
        }
        Err(signal) => {
            // The in-flight managed frame may be incomplete. Closing the
            // transport detaches without sending another frame on that stream.
            client.disconnect();
            (128 + signal, None)
        }
    };
    if alternate {
        let _ = stdout.write_all(b"\x1b[?1049l").await;
    }
    if is_terminal || bootstrap {
        let _ = stdout.write_all(b"\x1b]9278;g;0\x07").await;
    }
    if alternate || is_terminal || bootstrap {
        let _ = stdout.flush().await;
    }
    drop(raw);
    #[cfg(target_os = "linux")]
    if let Some(directory) = _restart_directory {
        use std::os::unix::process::CommandExt;
        if !Path::new(&directory).is_absolute() || validate_path(&directory).is_err() {
            return EXIT_DOMAIN;
        }
        // Reuse the original bootstrap with a fresh PTY after releasing the kept writer.
        std::process::Command::new("/proc/self/exe")
            .args(std::env::args_os().skip(1))
            .current_dir(directory)
            .exec();
        eprintln!("Could not reopen the remote shell in its previous directory.");
        return EXIT_DOMAIN;
    }
    exit
}

#[cfg(unix)]
struct TerminationSignals {
    interrupt: tokio::signal::unix::Signal,
    terminate: tokio::signal::unix::Signal,
    hangup: tokio::signal::unix::Signal,
    quit: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl TerminationSignals {
    fn new() -> std::io::Result<Self> {
        use tokio::signal::unix::{signal, SignalKind};
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
            hangup: signal(SignalKind::hangup())?,
            quit: signal(SignalKind::quit())?,
        })
    }

    async fn recv(mut self) -> i32 {
        tokio::select! {
            _ = self.interrupt.recv() => libc::SIGINT,
            _ = self.terminate.recv() => libc::SIGTERM,
            _ = self.hangup.recv() => libc::SIGHUP,
            _ = self.quit.recv() => libc::SIGQUIT,
        }
    }
}

#[cfg(windows)]
struct TerminationSignals {
    interrupt: tokio::signal::windows::CtrlC,
    break_event: tokio::signal::windows::CtrlBreak,
}

#[cfg(windows)]
impl TerminationSignals {
    fn new() -> std::io::Result<Self> {
        Ok(Self {
            interrupt: tokio::signal::windows::ctrl_c()?,
            break_event: tokio::signal::windows::ctrl_break()?,
        })
    }

    async fn recv(mut self) -> i32 {
        tokio::select! {
            _ = self.interrupt.recv() => 2,
            _ = self.break_event.recv() => 21,
        }
    }
}

fn read_delay_ms(previous: u64, active: bool) -> u64 {
    // Stdin wakes the attachment independently of the output timer.
    if active { 10 } else { (previous * 2).min(320) }
}

async fn attach_inner(
    client: &mut HostClient,
    state: &mut TerminalState,
    resume: bool,
    alternate: &mut bool,
    host_bridge: bool,
) -> Result<Option<i32>, i32> {
    use crate::screen_detection::native::NativeScreen;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut buffer = [0u8; 4096];
    let mut offset = 0u64;
    let mut sequence = 0u64;
    let mut dimensions = None;
    let mut detach_prefix = 0;
    let mut host_attached = false;
    let mut last_workload_id: Option<String> = None;
    let mut nested_attached = false;
    let mut marker_tail = Vec::new();
    let mut truncated_notice = false;
    let mut initial = resume;
    let mut idle_ms = 10u64;
    let mut projection: Option<NativeScreen> = None;
    loop {
        let resized = terminal_size();
        if Some(resized) != dimensions {
            let resize = TerminalControl {
                fence: client.fence().cloned(),
                session_id: state.session_id.clone(),
                run_id: state.run_id.clone(),
                action: TerminalAction::TerminalResize as i32,
                columns: resized.0,
                rows: resized.1,
                resize_sequence: state.accepted_resize_sequence.saturating_add(1),
                attachment_id: state.attachment_id.clone(),
                attachment_generation: state.attachment_generation,
                ..Default::default()
            };
            let Ok(reply) = client.terminal_control(resize).await else {
                eprintln!("\r\nSession resize was rejected.");
                return Err(EXIT_DOMAIN);
            };
            *state = reply;
            dimensions = Some(resized);
            if let Some(screen) = &mut projection {
                screen.resize(resized.1 as u16, resized.0 as u16);
            }
        }
        if std::mem::take(&mut initial) {
            let cut = state.output_end;
            let mut screen = NativeScreen::new(resized.1 as u16, resized.0 as u16);
            // At most one ring of retained output. Replay into a local parser only.
            for _ in 0..8 {
                if offset >= cut {
                    break;
                }
                let reply = client.terminal_control(TerminalControl {
                    fence: client.fence().cloned(),
                    session_id: state.session_id.clone(),
                    run_id: state.run_id.clone(),
                    action: TerminalAction::TerminalRead as i32,
                    output_offset: offset,
                    attachment_id: state.attachment_id.clone(),
                    attachment_generation: state.attachment_generation,
                    ..Default::default()
                }).await.map_err(|_| EXIT_DOMAIN)?;
                truncated_notice |= reply.output_truncated;
                let count = reply.output.len()
                    .min(cut.saturating_sub(reply.output_offset) as usize);
                if count == 0 {
                    break;
                }
                if host_bridge {
                    track_guard_markers(&mut marker_tail, &reply.output[..count], &mut nested_attached);
                }
                screen.process(&reply.output[..count]);
                offset = reply.output_offset + count as u64;
            }
            if truncated_notice {
                stdout.write_all(b"\r\n[earlier output is no longer retained]\r\n")
                    .await.map_err(|_| EXIT_DOMAIN)?;
            }
            if cut > 0 {
                stdout.write_all(&screen.cli_view(*alternate)).await.map_err(|_| EXIT_DOMAIN)?;
                *alternate = screen.alternate_screen();
                offset = cut;
            }
            stdout.flush().await.map_err(|_| EXIT_DOMAIN)?;
            projection = Some(screen);
        }
        let control = TerminalControl {
            fence: client.fence().cloned(),
            session_id: state.session_id.clone(),
            run_id: state.run_id.clone(),
            action: TerminalAction::TerminalRead as i32,
            output_offset: offset,
            attachment_id: state.attachment_id.clone(),
            attachment_generation: state.attachment_generation,
            ..Default::default()
        };
        let reply = match client.terminal_control(control).await {
            Ok(reply) => reply,
            Err(ConnectionError::StaleAttachment) => {
                eprintln!("\r\nSession attachment is stale; resume again.");
                return Err(EXIT_DOMAIN);
            }
            Err(_) => {
                eprintln!("\r\nGuardian connection was lost.");
                return Err(EXIT_DOMAIN);
            }
        };
        if reply.output_truncated && !truncated_notice {
            truncated_notice = true;
            stdout.write_all(b"\r\n[earlier output is no longer retained]\r\n")
                .await.map_err(|_| EXIT_DOMAIN)?;
        }
        if reply.output_truncated {
            if host_bridge {
                track_guard_markers(&mut marker_tail, &reply.output, &mut nested_attached);
            }
            let mut screen = NativeScreen::new(resized.1 as u16, resized.0 as u16);
            screen.process(&reply.output);
            stdout.write_all(&screen.cli_view(*alternate)).await.map_err(|_| EXIT_DOMAIN)?;
            *alternate = screen.alternate_screen();
            projection = Some(screen);
        } else if !reply.output.is_empty() {
            if host_bridge {
                track_guard_markers(&mut marker_tail, &reply.output, &mut nested_attached);
            }
            let screen = projection.get_or_insert_with(|| {
                NativeScreen::new(resized.1 as u16, resized.0 as u16)
            });
            screen.process(&reply.output);
            *alternate = screen.alternate_screen();
            stdout.write_all(&reply.output).await.map_err(|_| EXIT_DOMAIN)?;
        }
        let rendered = reply.output_truncated || !reply.output.is_empty();
        if rendered {
            stdout.flush().await.map_err(|_| EXIT_DOMAIN)?;
        }
        idle_ms = read_delay_ms(idle_ms, rendered);
        offset = reply.output_offset + reply.output.len() as u64;
        *state = reply;
        let current_workload_id = state.workload_id.clone();
        let attached = current_workload_id.is_some();
        if host_bridge && nested_attached {
            // A nested explicit attachment owns the terminal lifetime markers.
            host_attached = false;
            last_workload_id = None;
        } else {
            if attached != host_attached {
                host_attached = attached;
                let marker = if attached {
                    GUARD_ATTACHED_MARKER
                } else {
                    GUARD_DETACHED_MARKER
                };
                stdout.write_all(marker).await.map_err(|_| EXIT_DOMAIN)?;
                stdout.flush().await.map_err(|_| EXIT_DOMAIN)?;
            }
            if current_workload_id != last_workload_id {
                if let Some(id) = current_workload_id.as_deref().filter(|id| {
                    !id.is_empty()
                        && id.len() <= 64
                        && id
                            .bytes()
                            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
                }) {
                    stdout.write_all(GUARD_ID_PREFIX).await.map_err(|_| EXIT_DOMAIN)?;
                    stdout.write_all(id.as_bytes()).await.map_err(|_| EXIT_DOMAIN)?;
                    stdout.write_all(b"\x07").await.map_err(|_| EXIT_DOMAIN)?;
                    stdout.flush().await.map_err(|_| EXIT_DOMAIN)?;
                }
                last_workload_id = current_workload_id;
            }
        }
        if state.processes_active == Some(false)
            && state.output_closed
            && offset == state.output_end
        {
            return Ok(Some(state.exit_code.unwrap_or(EXIT_OK).clamp(0, 255)));
        }
        let wait = if offset < state.output_end { Duration::ZERO } else { Duration::from_millis(idle_ms) };
        tokio::select! {
            biased;
            read = stdin.read(&mut buffer) => {
                idle_ms = 10;
                let count = match read {
                    Ok(count) => count,
                    Err(_) => 0,
                };
                let (send, detach_now) = if count == 0 {
                    // EOF detaches; it never stops the guardian-owned process.
                    (DETACH_INPUT[..detach_prefix].to_vec(), true)
                } else if host_bridge && nested_attached {
                    // A nested explicit attachment owns its detach signal.
                    detach_prefix = 0;
                    (buffer[..count].to_vec(), false)
                } else {
                    filter_detach_signal(&buffer[..count], &mut detach_prefix)
                };
                if send.is_empty() {
                    if detach_now {
                        return Ok((count == 0).then_some(EXIT_OK));
                    }
                    continue;
                }
                sequence += 1;
                let input = TerminalControl {
                    fence: client.fence().cloned(),
                    session_id: state.session_id.clone(),
                    run_id: state.run_id.clone(),
                    action: TerminalAction::TerminalInput as i32,
                    input: send,
                    input_sequence: sequence,
                    attachment_id: state.attachment_id.clone(),
                    attachment_generation: state.attachment_generation,
                    ..Default::default()
                };
                match client.terminal_control(input).await {
                    Ok(reply) => *state = reply,
                    Err(ConnectionError::DeliveryUnknown) => {
                        eprintln!("\r\nInput delivery is unconfirmed; detaching.");
                        return Err(EXIT_DOMAIN);
                    }
                    Err(_) => {
                        eprintln!("\r\nSession input was rejected; detaching.");
                        return Err(EXIT_DOMAIN);
                    }
                }
                if detach_now {
                    return Ok((count == 0).then_some(EXIT_OK));
                }
            }
            _ = tokio::time::sleep(wait) => ()
        }
    }
}

fn track_guard_markers(tail: &mut Vec<u8>, bytes: &[u8], attached: &mut bool) {
    tail.extend_from_slice(bytes);
    let mut index = 0;
    while index < tail.len() {
        if tail[index..].starts_with(GUARD_ATTACHED_MARKER) {
            *attached = true;
            index += GUARD_ATTACHED_MARKER.len();
        } else if tail[index..].starts_with(GUARD_DETACHED_MARKER) {
            *attached = false;
            index += GUARD_DETACHED_MARKER.len();
        } else {
            index += 1;
        }
    }
    let keep = GUARD_ATTACHED_MARKER.len().max(GUARD_DETACHED_MARKER.len()) - 1;
    if tail.len() > keep {
        tail.drain(..tail.len() - keep);
    }
}

fn filter_detach_signal(bytes: &[u8], matched: &mut usize) -> (Vec<u8>, bool) {
    let mut send = Vec::with_capacity(bytes.len() + *matched);
    for &byte in bytes {
        if byte == DETACH_INPUT[*matched] {
            *matched += 1;
            if *matched == DETACH_INPUT.len() {
                *matched = 0;
                return (send, true);
            }
            continue;
        }
        send.extend_from_slice(&DETACH_INPUT[..*matched]);
        // The start byte only occurs once in the signal.
        *matched = usize::from(byte == DETACH_INPUT[0]);
        if *matched == 0 {
            send.push(byte);
        }
    }
    (send, false)
}

async fn detach(client: &mut HostClient, state: &TerminalState) -> Option<TerminalState> {
    match client
        .terminal_control(TerminalControl {
            fence: client.fence().cloned(),
            session_id: state.session_id.clone(),
            run_id: state.run_id.clone(),
            action: TerminalAction::TerminalDetach as i32,
            attachment_id: state.attachment_id.clone(),
            attachment_generation: state.attachment_generation,
            ..Default::default()
        })
        .await
    {
        Ok(reply) => Some(reply),
        Err(_) => {
            client.disconnect();
            None
        }
    }
}

fn stop_target_from_run(run: &CurrentGuardedSession) -> Result<AccountStopTarget, i32> {
    if uuid::Uuid::parse_str(&run.session_id).is_err()
        || uuid::Uuid::parse_str(&run.run_id).is_err()
    {
        return Err(fail_code(
            CODE_STALE,
            "The process or connection changed. Refresh and try again.",
        ));
    }
    let (workload_id, workload_generation) =
        checked_workload_selector(run.workload_id.as_deref(), run.workload_generation)?;
    Ok(AccountStopTarget {
        session_id: run.session_id.clone(),
        run_id: run.run_id.clone(),
        workload_id,
        workload_generation,
        writer_generation: if workload_generation > 0 {
            run.writer_generation
        } else {
            0
        },
    })
}

fn stop_target_from_row(
    row: &AccountCatalogRow,
    workload_capable: bool,
) -> Result<AccountStopTarget, i32> {
    let (workload_id, workload_generation) =
        checked_workload_selector(row.workload_id.as_deref(), row.workload_generation)?;
    if workload_capable && workload_id.is_none() {
        return Err(fail_code(
            CODE_STALE,
            "The process or connection changed. Refresh and try again.",
        ));
    }
    Ok(AccountStopTarget {
        session_id: row.session_id.clone(),
        run_id: row.run_id.clone(),
        workload_id,
        workload_generation,
        writer_generation: if workload_generation > 0 {
            row.attachment_generation
        } else {
            0
        },
    })
}

async fn stop(project: Option<String>, selection: Selection) -> i32 {
    let (mut client, filter, resolved) = match selected_client(&project, &selection, false).await {
        Ok(value) => value,
        Err(code) => return code,
    };
    let workload_capable = client.supports_workload_retention();
    let target = if let Some(run) = &resolved {
        match stop_target_from_run(run) {
            Ok(target) => Some(target),
            Err(code) => return code,
        }
    } else {
        match selection {
            Selection::All => None,
            selection => {
                let rows = match rows(&mut client, "", &filter).await {
                    Ok(rows) => rows,
                    Err(code) => return code,
                };
                let selected = match select(&rows, &selection) {
                    Ok(row) => row.clone(),
                    Err(code) => return code,
                };
                match stop_target_from_row(&selected, workload_capable) {
                    Ok(target) => Some(target),
                    Err(code) => return code,
                }
            }
        }
    };
    let receipts = match log_error(client.account_stop(target, filter).await) {
        Ok(receipts) => receipts,
        Err(error) => return stop_failure(error),
    };
    for receipt in &receipts.receipts {
        let outcome = match AccountStopOutcome::try_from(receipt.outcome) {
            Ok(AccountStopOutcome::Requested) => "requested",
            Ok(AccountStopOutcome::Observed) => "observed",
            _ => "unknown",
        };
        let exit = receipt
            .exit_status
            .map(|code| format!(" exit={code}"))
            .unwrap_or_default();
        let identity = receipt
            .workload_id
            .as_deref()
            .unwrap_or(receipt.session_id.as_str());
        println!(
            "{} run={} {}{}",
            encode_text(identity),
            encode_text(&receipt.run_id),
            outcome,
            exit
        );
    }
    if receipts.receipts.is_empty() {
        println!("No guarded runs to stop.");
    }
    match AccountStopStatus::try_from(receipts.status) {
        Ok(AccountStopStatus::Completed) => EXIT_OK,
        Ok(AccountStopStatus::Partial) | Ok(AccountStopStatus::Rejected) => EXIT_DOMAIN,
        _ => EXIT_DOMAIN,
    }
}

#[cfg(unix)]
fn terminal_size() -> (u32, u32) {
    unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        if libc::ioctl(0, libc::TIOCGWINSZ, &mut size) == 0
            && (1..=1000).contains(&size.ws_col)
            && (1..=1000).contains(&size.ws_row)
        {
            return (size.ws_col as u32, size.ws_row as u32);
        }
    }
    (80, 24)
}

#[cfg(unix)]
struct RawTerminal {
    fd: std::os::fd::RawFd,
    original: Option<libc::termios>,
}

#[cfg(unix)]
impl RawTerminal {
    fn enable(fd: std::os::fd::RawFd) -> std::io::Result<Self> {
        if unsafe { libc::isatty(fd) } != 1 {
            return Ok(Self { fd, original: None });
        }
        unsafe {
            let mut original = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut original) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let mut raw = original;
            libc::cfmakeraw(&mut raw);
            if libc::tcsetattr(fd, libc::TCSANOW, &raw) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self { fd, original: Some(original) })
        }
    }
}

#[cfg(unix)]
impl Drop for RawTerminal {
    fn drop(&mut self) {
        if let Some(original) = &self.original {
            unsafe {
                if libc::tcsetattr(self.fd, libc::TCSANOW, original) == 0 {
                    // Darwin marks pending input for reprocessing when canonical mode returns.
                    libc::tcflush(self.fd, libc::TCIFLUSH);
                }
            }
        }
    }
}

#[cfg(windows)]
pub struct TerminalMode(
    Vec<(
        windows::Win32::Foundation::HANDLE,
        windows::Win32::System::Console::CONSOLE_MODE,
    )>,
);
#[cfg(windows)]
impl TerminalMode {
    pub fn raw() -> anyhow::Result<Self> {
        use std::io::IsTerminal;
        use windows::Win32::System::Console::*;
        let mut modes = Self(Vec::new());
        if !std::io::stdin().is_terminal() {
            return Ok(modes);
        }
        unsafe {
            for (id, input) in [(STD_INPUT_HANDLE, true), (STD_OUTPUT_HANDLE, false)] {
                let handle = GetStdHandle(id)?;
                let mut original = CONSOLE_MODE::default();
                GetConsoleMode(handle, &mut original)?;
                let mode = if input {
                    (original & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT))
                        | ENABLE_VIRTUAL_TERMINAL_INPUT
                } else {
                    original | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING
                };
                modes.0.push((handle, original));
                SetConsoleMode(handle, mode)?;
            }
        }
        Ok(modes)
    }
}
#[cfg(windows)]
impl Drop for TerminalMode {
    fn drop(&mut self) {
        for (handle, original) in &self.0 {
            unsafe {
                let _ = windows::Win32::System::Console::SetConsoleMode(*handle, *original);
            }
        }
    }
}

#[cfg(windows)]
pub fn terminal_size() -> (u32, u32) {
    unsafe {
        use windows::Win32::System::Console::*;
        if let Ok(handle) = GetStdHandle(STD_OUTPUT_HANDLE) {
            let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
            if GetConsoleScreenBufferInfo(handle, &mut info).is_ok() {
                let columns = i32::from(info.srWindow.Right) - i32::from(info.srWindow.Left) + 1;
                let rows = i32::from(info.srWindow.Bottom) - i32::from(info.srWindow.Top) + 1;
                if (1..=1000).contains(&columns) && (1..=1000).contains(&rows) {
                    return (columns as u32, rows as u32);
                }
            }
        }
    }
    (80, 24)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn restore_original_terminal_attributes_on_detach() {
        use std::os::fd::{AsRawFd, FromRawFd};
        let mut master = -1;
        let mut slave = -1;
        let (_master, slave) = unsafe {
            assert_eq!(
                libc::openpty(
                    &mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(),
                ),
                0
            );
            (std::fs::File::from_raw_fd(master), std::fs::File::from_raw_fd(slave))
        };
        let fd = slave.as_raw_fd();
        let attributes = || unsafe {
            let mut attributes: libc::termios = std::mem::zeroed();
            assert_eq!(libc::tcgetattr(fd, &mut attributes), 0);
            attributes
        };
        let original = attributes();
        let raw = RawTerminal::enable(fd).unwrap();
        assert_eq!(attributes().c_lflag & (libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN), 0);
        drop(raw);
        let restored = attributes();
        assert_eq!(restored.c_iflag, original.c_iflag);
        assert_eq!(restored.c_oflag, original.c_oflag);
        assert_eq!(restored.c_cflag, original.c_cflag);
        assert_eq!(restored.c_lflag, original.c_lflag);
        assert_eq!(restored.c_cc, original.c_cc);
        assert_eq!(restored.c_ispeed, original.c_ispeed);
        assert_eq!(restored.c_ospeed, original.c_ospeed);
    }

    fn args(value: &[&str]) -> Vec<String> {
        value.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn idle_reads_back_off_and_activity_restores_interactive_latency() {
        let mut delay = 10;
        for expected in [20, 40, 80, 160, 320, 320] {
            delay = read_delay_ms(delay, false);
            assert_eq!(delay, expected);
        }
        assert_eq!(read_delay_ms(delay, true), 10);
    }

    #[test]
    fn retention_accepts_workload_ids_names_and_exact_agent_aliases() {
        for action in ["keep", "unkeep"] {
            let keep = action == "keep";
            assert_eq!(parse(&args(&[action, "codex-0aa7ec1a"])).unwrap(),
                Command::Retention {
                    selection: Selection::Name("codex-0aa7ec1a".into()),
                    keep,
                    project: None,
                });
            assert_eq!(parse(&args(&[action, "build"])).unwrap(),
                Command::Retention {
                    selection: Selection::Name("build".into()),
                    keep,
                    project: None,
                });
            assert_eq!(parse(&args(&[action, "--id", "12345678"])).unwrap(),
                Command::Retention {
                    selection: Selection::Id("12345678".into()),
                    keep,
                    project: None,
                });
            assert!(matches!(parse(&args(&[action, "codex-0aa7ec1a", "--project", "/repo"])),
                Ok(Command::Retention { project: Some(path), .. }) if path == "/repo"));
            assert!(parse(&args(&[action])).is_err());
            assert!(parse(&args(&[action, ""])).is_err());
            assert!(parse(&args(&[action, "--id", "123"])).is_err());
            assert!(parse(&args(&[action, "build", "--id", "12345678"])).is_err());
        }
        assert!(matches!(parse(&args(&["__foreground", "qodercn"])), Ok(Command::Foreground { .. })));
        assert!(matches!(parse(&args(&["keep", "qoder-cn-43422898"])), Ok(Command::Retention { keep: true, .. })));
        assert!(matches!(parse(&args(&["unkeep", "qoder-cn-43422898"])), Ok(Command::Retention { keep: false, .. })));
        assert!(matches!(parse(&args(&["__foreground", "codex"])), Ok(Command::Foreground { .. })));
        assert!(parse(&args(&["__foreground", "bash"])).is_err());
    }

    #[test]
    fn guarded_launch_preserves_literal_argv_and_validates_the_name() {
        for (program, arg) in [("codex", "--yolo"), ("agy", "resume")] {
            assert_eq!(parse(&args(&["run", program, arg])).unwrap(), Command::Launch {
                name: None, program: program.into(), arguments: args(&[arg]), background: false,
            });
            assert_eq!(parse(&args(&["run", "--background", "--name", "job", "--", program, arg, "--name", "child"])).unwrap(),
                Command::Launch { name: Some("job".into()), program: program.into(),
                    arguments: args(&[arg, "--name", "child"]), background: true });
        }
        let named = Command::Launch {
            name: Some("任务一".into()),
            program: "/opt/my program".into(),
            arguments: args(&["", "$HOME", "--"]),
            background: false,
        };
        assert_eq!(
            parse(&args(&["run", "/opt/my program", "", "$HOME", "--", "--name", "任务一"])).unwrap(),
            named
        );
        assert_eq!(
            parse(&args(&["run", "--name", "任务一", "--", "/opt/my program", "", "$HOME", "--"])).unwrap(),
            named
        );
        assert_eq!(
            parse(&args(&["run", "btop"])).unwrap(),
            Command::Launch { name: None, program: "btop".into(), arguments: vec![], background: false }
        );
        assert_eq!(
            parse(&args(&["run", "python", "3.py", "--name", "py3", "--background"])).unwrap(),
            Command::Launch {
                name: Some("py3".into()),
                program: "python".into(),
                arguments: args(&["3.py"]),
                background: true,
            }
        );
        assert_eq!(
            parse(&args(&["run", "--", "python", "3.py", "--name", "child"])).unwrap(),
            Command::Launch {
                name: None,
                program: "python".into(),
                arguments: args(&["3.py", "--name", "child"]),
                background: false,
            }
        );
        for invalid in [
            vec!["run"],
            vec!["run", "--", ""],
            vec!["run", "--name", "  ", "--", "sh"],
            vec!["run", "sh", "--name", "  "],
            vec!["run", "sh", "--name"],
        ] {
            assert!(parse(&args(&invalid)).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn executable_resolution_preserves_the_invoked_path() {
        let root = tempfile::tempdir().unwrap();
        let launcher = root.path().join("task-tool");
        std::os::unix::fs::symlink("/bin/sh", &launcher).unwrap();
        assert_eq!(
            resolve_executable("./task-tool", root.path()),
            Some(root.path().join("./task-tool"))
        );
    }

    #[test]
    fn parser_accepts_only_the_guardian_commands() {
        #[cfg(unix)]
        {
            assert_eq!(parse(&args(&["shell"])).unwrap(), Command::Shell);
            assert!(parse(&args(&["shell", "command"])).is_err());
        }
        assert_eq!(
            parse(&args(&["list"])).unwrap(),
            Command::List {
                json: false,
                project: None,
                id: None,
            }
        );
        assert_eq!(
            parse(&args(&["resume", "build"])).unwrap(),
            Command::Resume {
                project: None,
                selection: Selection::Name("build".into()),
                takeover: false,
            }
        );
        assert_eq!(
            parse(&args(&[
                "stop",
                "--project",
                "/p",
                "--id",
                "00000000-0000-0000-0000-000000000000"
            ]))
            .unwrap(),
            Command::Stop {
                project: Some("/p".into()),
                selection: Selection::Id("00000000-0000-0000-0000-000000000000".into()),
            }
        );
        assert!(parse(&args(&["start"])).is_err());
        assert!(parse(&args(&["resume", "--takeover", "--takeover"])).is_err());
        assert!(parse(&args(&["stop", "--nope"])).is_err());
        assert!(parse(&args(&["stop", "--id", "not-an-id"])).is_err());
        assert!(parse(&args(&["stop", "one", "two"])).is_err());
    }

    #[test]
    fn literal_marker_and_named_id_conflict_are_rejected() {
        assert_eq!(
            parse(&args(&["resume", "--", "-dash"])).unwrap(),
            Command::Resume {
                project: None,
                selection: Selection::Name("-dash".into()),
                takeover: false,
            }
        );
        assert!(parse(&args(&[
            "resume",
            "name",
            "--id",
            "00000000-0000-0000-0000-000000000000"
        ]))
        .is_err());
        assert!(parse(&args(&["resume", "--project", "/p", "name", "--takeover"])).is_ok());
    }

    #[test]
    fn selection_prefers_exact_id_then_unique_name_then_mru() {
        let row = |id: &str, label: Option<&str>, state: &str, mru: u64| AccountCatalogRow {
            session_id: id.into(),
            run_id: format!("run-{id}"),
            project_id: "p".into(),
            kind: "shell".into(),
            policy: "guarded".into(),
            label: label.map(str::to_owned),
            state: state.into(),
            created_seq: mru,
            mru_seq: mru,
            observed_ms: 0,
            exit_status: None,
            attachment_generation: 0,
            writer_attached: None,
            program: None,
            ..Default::default()
        };
        let rows = vec![
            row("a", Some("same"), "live", 5),
            row("b", Some("same"), "live", 9),
            row("c", Some("only"), "live", 1),
            row("d", Some("gone"), "ended", 99),
        ];
        assert_eq!(select(&rows, &Selection::All).unwrap().session_id, "b");
        assert_eq!(
            select(&rows, &Selection::Name("only".into()))
                .unwrap()
                .session_id,
            "c"
        );
        assert_eq!(
            select(&rows, &Selection::Name("same".into())).unwrap_err(),
            EXIT_SYNTAX
        );
        assert_eq!(
            select(
                &rows,
                &Selection::Id("00000000-0000-0000-0000-000000000000".into())
            )
            .unwrap_err(),
            EXIT_DOMAIN
        );
        let only_live = vec![row("x", None, "live", 1), row("y", None, "unknown", 9)];
        assert_eq!(select(&only_live, &Selection::All).unwrap().session_id, "x");
        let no_history = [
            AccountCatalogRow { created_seq: 2, ..row("a", None, "live", 0) },
            AccountCatalogRow { created_seq: 3, ..row("z", None, "live", 0) },
        ];
        assert_eq!(select(&no_history, &Selection::All).unwrap().session_id, "z");
        assert_eq!(
            select(&[row("z", None, "ended", 3)], &Selection::All).unwrap_err(),
            EXIT_DOMAIN
        );
    }

    #[test]
    fn detach_signal_survives_split_reads_and_passes_ordinary_input() {
        let mut matched = 0;
        assert_eq!(
            filter_detach_signal(b"abc\x02q\x1b", &mut matched),
            (b"abc\x02q\x1b".to_vec(), false)
        );
        let split = 4;
        assert_eq!(
            filter_detach_signal(&DETACH_INPUT[..split], &mut matched),
            (Vec::new(), false)
        );
        assert_eq!(
            filter_detach_signal(b"x", &mut matched),
            ([&DETACH_INPUT[..split], b"x"].concat(), false)
        );
        assert_eq!(
            filter_detach_signal(&DETACH_INPUT[..split], &mut matched),
            (Vec::new(), false)
        );
        assert_eq!(
            filter_detach_signal(&DETACH_INPUT[split..], &mut matched),
            (Vec::new(), true)
        );
        assert_eq!(matched, 0);
    }

    #[test]
    fn row_output_is_bounded_and_control_free() {
        let row = AccountCatalogRow {
            session_id: "id".into(),
            run_id: "run".into(),
            project_id: "p".into(),
            kind: "shell".into(),
            policy: "guarded".into(),
            label: Some("bad\u{7}label".into()),
            state: "live".into(),
            created_seq: 1,
            mru_seq: 2,
            observed_ms: 0,
            exit_status: Some(0),
            attachment_generation: 3,
            writer_attached: Some(false),
            program: None,
            ..Default::default()
        };
        let line = row_line(&row, &row.session_id);
        assert!(line.contains("bad?label"));
        assert!(!line.chars().any(|c| c.is_control()));
        assert_eq!(line.split_whitespace().take(3).collect::<Vec<_>>(), ["id", "live", "free"]);
        assert!(line.ends_with("(exit 0)"));
    }

    #[test]
    fn task_management_selects_short_ids_and_removes_terminal_controls_from_logs() {
        let id = "91827abc-2234-4321-9182-001234567890";
        assert!(validate_session_id("91827ABC").is_ok());
        assert!(validate_session_id("91827AB").is_err());
        assert!(matches_id(id, "91827ABC"));
        assert!(matches_id(id, "91827abc2234"));
        assert!(!matches_id(id, "91827ABD"));
        assert_eq!(
            parse(&args(&["rename", "--id", "91827abc", "new label"])).unwrap(),
            Command::InspectTask {
                project: None,
                selection: Selection::Id("91827abc".into()),
                rename_to: Some("new label".into()),
            }
        );
        assert!(parse(&args(&["logs"])).is_err());
        assert_eq!(
            plain_log(b"\x1b[31mred\x1b[0m\r\n\x1b]52;c;ignored\x07next\x1bPsecret\x1b\\\tfield\x00"),
            "red\nnext\tfield"
        );
    }

    #[test]
    fn workload_identity_precedes_session_id_for_selection_and_display() {
        let workload = "11111111-2222-4333-9444-555555555555";
        let row = AccountCatalogRow {
            session_id: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee".into(),
            run_id: "99999999-8888-4777-8666-555555555555".into(),
            workload_id: Some(workload.into()),
            workload_generation: 7,
            project_id: "p".into(),
            kind: "foreground".into(),
            policy: "guarded".into(),
            label: None,
            program: Some("sleep".into()),
            state: "live".into(),
            writer_attached: Some(true),
            retained: Some(false),
            attachment_generation: 2,
            mru_seq: 4,
            ..Default::default()
        };
        assert_eq!(workload_identity(&row), workload);
        assert_eq!(display_name(&row), Some("sleep"));
        assert_eq!(select(&[row.clone()], &Selection::Id("11111111".into())).unwrap().workload_id.as_deref(), Some(workload));
        assert!(select(&[row.clone()], &Selection::Id("aaaaaaaa".into())).is_err());
        let line = row_line(&row, workload);
        assert!(line.contains("sleep"));
        assert!(line.starts_with("11111111"));
        assert_eq!(checked_workload_selector(Some(workload), 7).unwrap().1, 7);
        assert!(checked_workload_selector(Some(workload), 0).is_err());
        assert!(checked_workload_selector(None, 1).is_err());
        let unknown = AccountCatalogRow {
            state: "unknown".into(),
            retained: None,
            writer_attached: None,
            ..row.clone()
        };
        assert!(row_visible(&unknown));
        assert!(!is_live(&unknown));
        let ended = AccountCatalogRow { state: "ended".into(), ..row.clone() };
        assert!(!row_visible(&ended));
        let legacy = AccountCatalogRow {
            workload_id: None,
            workload_generation: 0,
            ..row
        };
        assert_eq!(checked_workload_selector(None, 0).unwrap(), (None, 0));
        assert_eq!(workload_identity(&legacy), legacy.session_id);
    }

    #[test]
    fn ended_rows_are_never_resumable() {
        let row = AccountCatalogRow {
            session_id: "id".into(),
            run_id: "run".into(),
            project_id: "p".into(),
            kind: "shell".into(),
            policy: "guarded".into(),
            label: None,
            state: "ended".into(),
            created_seq: 1,
            mru_seq: 1,
            observed_ms: 0,
            exit_status: Some(0),
            attachment_generation: 2,
            writer_attached: None,
            program: None,
            ..Default::default()
        };
        assert!(!is_live(&row));
    }

    #[test]
    fn resolve_project_requires_a_full_workload_id() {
        let id = "11111111-2222-4333-9444-555555555555";
        assert_eq!(
            parse(&args(&["__resolve-project", "--id", id])).unwrap(),
            Command::ResolveProject { id: id.into() }
        );
        assert!(parse(&args(&["__resolve-project", "--id", "11111111"])).is_err());
        assert!(parse(&args(&["__resolve-project", id])).is_err());
    }

    #[test]
    fn guarded_markers_survive_split_chunks() {
        let mut tail = Vec::new();
        let mut attached = false;
        for byte in [&GUARD_ATTACHED_MARKER[..3], &GUARD_ATTACHED_MARKER[3..]].concat() {
            track_guard_markers(&mut tail, &[byte], &mut attached);
        }
        assert!(attached);
        for byte in [&GUARD_DETACHED_MARKER[..4], &GUARD_DETACHED_MARKER[4..]].concat() {
            track_guard_markers(&mut tail, &[byte], &mut attached);
        }
        assert!(!attached);
    }
}
