//! Reversible native MCP configuration. Never persist live terminal capabilities.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use uuid::Uuid;

pub const LOCAL_SERVER: &str = "warpai-local-com";
pub const SSH_SERVER: &str = "warpai-ssh-com";
pub const WSL_SERVER: &str = "warpai-wsl-com";
const LEGACY_SHARED_SERVER: &str = "warp-lite-communication";
const LEGACY_WSL_SERVER: &str = "warpai-wsl-communication";
const SERVER_NAMES: &[&str] = &[
    LOCAL_SERVER,
    SSH_SERVER,
    WSL_SERVER,
    LEGACY_SHARED_SERVER,
    LEGACY_WSL_SERVER,
];
#[cfg(not(feature = "wsl_companion"))]
pub const SERVER: &str = LOCAL_SERVER;
#[cfg(feature = "wsl_companion")]
pub const SERVER: &str = WSL_SERVER;
const START: &str = "# BEGIN WARP LITE COMMUNICATION";
const END: &str = "# END WARP LITE COMMUNICATION";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegacyRemoteProfile {
    pub alias: String,
    pub coordinator: Uuid,
    pub device: Uuid,
    pub generation: u64,
    pub spaces: Vec<Uuid>,
    #[serde(default = "cleanup_pending")]
    pub cleanup_pending: bool,
}
fn cleanup_pending() -> bool {
    true
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Preferences {
    pub enabled: bool,
    pub selected: BTreeMap<String, Installed>,
    // Legacy metadata is retained for export/cleanup, never used for SSH admission.
    #[serde(
        default,
        alias = "remote_profiles",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub legacy_remote_profiles: Vec<LegacyRemoteProfile>,
}
impl Preferences {
    /// Rewrite stale native CLI argv names after the MCP scope rename.
    pub fn migrate_server_names(&mut self) -> bool {
        self.selected
            .values_mut()
            .fold(false, |changed, installed| {
                migrate_server_name(installed) || changed
            })
    }

    pub fn legacy_cleanup_pending(&self) -> bool {
        self.legacy_remote_profiles
            .iter()
            .any(|profile| profile.cleanup_pending)
    }
    pub fn programs(&self) -> std::collections::HashSet<String> {
        if !self.enabled {
            return std::collections::HashSet::new();
        }
        self.selected
            .values()
            .filter(|entry| entry.active)
            .map(|entry| entry.program.clone())
            .collect()
    }
}

fn migrate_server_name(installed: &mut Installed) -> bool {
    let Adapter::Cli { add, remove, get, .. } = &mut installed.adapter else {
        return false;
    };
    let mut changed = false;
    for argument in add.iter_mut().chain(remove).chain(get) {
        if argument != &installed.server_name && SERVER_NAMES.contains(&argument.as_str()) {
            *argument = installed.server_name.clone();
            changed = true;
        }
    }
    changed
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Installed {
    pub active: bool,
    pub program: String,
    pub executable: PathBuf,
    pub adapter: Adapter,
    pub bridge: PathBuf,
    #[serde(default = "default_server_name")]
    pub server_name: String,
    #[serde(default)]
    pub search_paths: Vec<PathBuf>,
    #[serde(default)]
    pub launch_options: crate::launch::LaunchOptions,
}
#[derive(Clone, Serialize, Deserialize)]
pub enum Adapter {
    Codex(PathBuf),
    Toml {
        path: PathBuf,
        value: Value,
    },
    Vibe(PathBuf),
    YamlList {
        path: PathBuf,
        key: String,
        value: Value,
    },
    Cordis {
        path: PathBuf,
        value: Value,
    },
    Yaml {
        path: PathBuf,
        key: String,
        value: Value,
    },
    Json {
        path: PathBuf,
        key: String,
        value: Value,
    },
    Cli {
        add: Vec<String>,
        remove: Vec<String>,
        get: Vec<String>,
        get_all: bool,
    },
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Available {
    pub command: String,
    pub program: String,
    pub installed: Option<Installed>,
    pub status: String,
}
fn default_server_name() -> String {
    SERVER.into()
}

pub fn companion() -> Result<PathBuf> {
    let path = companion_path()?;
    ensure!(path.is_file(), "Bundled communication bridge is missing");
    Ok(path)
}
pub fn companion_path() -> Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(if cfg!(windows) {
        "warpai-agent.exe"
    } else {
        "warpai-agent"
    }))
}
fn run(executable: &Path, args: &[String], search_paths: &[PathBuf]) -> Result<(bool, String)> {
    use tokio::io::AsyncReadExt;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(8), async {
                let path = std::env::join_paths(
                    executable
                        .parent()
                        .into_iter()
                        .map(Path::to_owned)
                        .chain(search_paths.iter().cloned())
                        .chain(std::env::split_paths(
                            &std::env::var_os("PATH").unwrap_or_default(),
                        )),
                )?;
                let mut command = tokio::process::Command::new(executable);
                #[cfg(windows)]
                command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
                let mut child = command
                    .args(args)
                    .env("PATH", path)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .kill_on_drop(true)
                    .spawn()?;
                let mut stdout = child.stdout.take().unwrap().take(1024 * 1024);
                let mut stderr = child.stderr.take().unwrap().take(1024 * 1024);
                let mut out = Vec::new();
                let mut err = Vec::new();
                let (_, _, status) = tokio::try_join!(
                    stdout.read_to_end(&mut out),
                    stderr.read_to_end(&mut err),
                    child.wait()
                )?;
                Ok((
                    status.success(),
                    format!(
                        "{}\n{}",
                        String::from_utf8_lossy(&out),
                        String::from_utf8_lossy(&err)
                    ),
                ))
            })
            .await
            .map_err(|_| anyhow::anyhow!("Agent configuration command timed out"))?
        })
}
fn output(executable: &Path, args: &[String], search_paths: &[PathBuf]) -> Result<Option<String>> {
    let (success, text) = run(executable, args, search_paths)?;
    Ok(success.then_some(text))
}
pub fn executable(command: &str, search_paths: &[PathBuf], home: &Path) -> Option<PathBuf> {
    executable_with_environment(
        command,
        search_paths,
        home,
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
    )
}

fn executable_with_environment(
    command: &str,
    search_paths: &[PathBuf],
    home: &Path,
    environment_paths: impl IntoIterator<Item = PathBuf>,
) -> Option<PathBuf> {
    let mut paths: Vec<_> = environment_paths.into_iter().collect();
    paths.splice(0..0, search_paths.iter().cloned());
    // GUI launches may not inherit the login shell's PATH.
    {
        paths.extend([
            home.join(".local/bin"),
            home.join(".cargo/bin"),
            home.join(".npm-global/bin"),
        ]);
        if command == "opencode" {
            paths.push(home.join(".opencode/bin"));
        }
        if matches!(command, "hermes" | "hermes-agent") {
            paths.push(home.join(".hermes/hermes-agent/venv/bin"));
        }
        if matches!(command, "qoder" | "qodercli" | "qoder-cli") {
            paths.push(home.join(".qoder/entry"));
        }
        if matches!(command, "qoder-cn" | "qodercn" | "qoderclicn") {
            paths.extend([
                home.join(".qoder-cn/entry"),
                home.join(".qoder-cn/bin/qoderclicn"),
            ]);
        }
    }
    #[cfg(unix)]
    paths.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    for path in paths {
        for suffix in if cfg!(windows) {
            vec![".exe", ".cmd", ".bat", ""]
        } else {
            vec![""]
        } {
            let candidate = path.join(format!("{command}{suffix}"));
            if candidate.is_file() {
                #[cfg(all(feature = "wsl_companion", target_os = "linux"))]
                if !crate::wsl_setup::native_executable(&candidate) {
                    continue;
                }
                return Some(candidate);
            }
        }
    }
    None
}
/// Probe the current package-manager command; never cache its resolved version path.
pub fn codex_session_options(
    search_paths: &[PathBuf],
    bridge: &Path,
) -> Result<(Vec<String>, crate::launch::LaunchOptions)> {
    let home = dirs::home_dir().ok_or_else(|| anyhow::anyhow!("Home directory unavailable"))?;
    let executable = executable("codex", search_paths, &home)
        .ok_or_else(|| anyhow::anyhow!("Installed Codex command unavailable"))?;
    let help = output(&executable, &["--help".into()], search_paths)?
        .ok_or_else(|| anyhow::anyhow!("Codex capability probe failed"))?;
    let mut options = crate::launch::LaunchOptions::from_help("codex", &help);
    ensure!(
        options.0.contains_key("--no-daemon") && options.0.contains_key("-c"),
        "Installed Codex does not support verified session MCP isolation"
    );
    for subcommand in ["resume", "fork"] {
        if let Ok(Some(help)) = output(
            &executable,
            &[subcommand.into(), "--help".into()],
            search_paths,
        ) {
            options
                .0
                .extend(crate::launch::LaunchOptions::from_help("codex", &help).0);
        }
    }
    Ok((codex_session_prefix(bridge), options))
}

/// Only nonsecret variable names enter the CLI override; capabilities remain in the pane environment.
pub fn codex_session_prefix(bridge: &Path) -> Vec<String> {
    crate::session::codex_mcp_prefix(
        bridge,
        &["mcp".into(), "--native-directory".into()],
        &[
            "WARP_AGENT_ENDPOINT",
            "WARP_AGENT_CAPABILITY",
            "WARP_TERMINAL_SESSION_UUID",
        ],
    )
}

pub fn discover(
    commands: Vec<(String, String)>,
    bridge: &Path,
    search_paths: Vec<PathBuf>,
) -> Vec<Available> {
    discover_named(commands, bridge, search_paths, SERVER)
}

pub fn discover_named(
    commands: Vec<(String, String)>,
    bridge: &Path,
    search_paths: Vec<PathBuf>,
    server_name: &str,
) -> Vec<Available> {
    let Some(home) = dirs::home_dir() else {
        return vec![];
    };
    let mut seen = std::collections::HashSet::new();
    commands
        .into_iter()
        .filter_map(|(program, command)| {
            if cfg!(windows) && command.eq_ignore_ascii_case("cmd") {
                return None;
            }
            let executable = executable(&command, &search_paths, &home)?;
            // Aliases load the same vendor configuration; configure it only once.
            if program != "custom" && !seen.insert(program.clone()) {
                return None;
            }
            let adapter = adapter_named(
                &home,
                &command,
                &executable,
                bridge,
                &search_paths,
                server_name,
            );
            let help = output(&executable, &["--help".into()], &search_paths)
                .ok()
                .flatten()
                .unwrap_or_default();
            let mut launch_options = crate::launch::LaunchOptions::from_help(&program, &help);
            if program == "codex" {
                for command in ["resume", "fork"] {
                    if let Ok(Some(help)) = output(
                        &executable,
                        &[command.into(), "--help".into()],
                        &search_paths,
                    ) {
                        launch_options
                            .0
                            .extend(crate::launch::LaunchOptions::from_help(&program, &help).0);
                    }
                }
            }
            let status = if program == "codex" {
                "Automatic session MCP; installed Codex must support --no-daemon"
            } else if adapter.is_some() {
                "Available"
            } else {
                "Automatic native MCP setup is unavailable for this installed version"
            }
            .into();
            Some(Available {
                command,
                program: program.clone(),
                status,
                installed: adapter.map(|adapter| Installed {
                    active: true,
                    program,
                    executable,
                    adapter,
                    bridge: bridge.to_owned(),
                    server_name: server_name.into(),
                    search_paths: search_paths.clone(),
                    launch_options,
                }),
            })
        })
        .collect()
}
fn adapter(
    home: &Path,
    command: &str,
    executable: &Path,
    bridge: &Path,
    search_paths: &[PathBuf],
) -> Option<Adapter> {
    adapter_named(home, command, executable, bridge, search_paths, SERVER)
}

fn adapter_named(
    home: &Path,
    command: &str,
    executable: &Path,
    bridge: &Path,
    search_paths: &[PathBuf],
    server_name: &str,
) -> Option<Adapter> {
    let standard = json!({"command": bridge, "args": ["mcp"]});
    if matches!(command, "hermes" | "hermes-agent") {
        return Some(Adapter::Yaml {
            path: home.join(".hermes/config.yaml"),
            key: "mcp_servers".into(),
            value: json!({"command":bridge, "args":["mcp"], "env":{"WARP_AGENT_ENDPOINT":"${WARP_AGENT_ENDPOINT}", "WARP_AGENT_CAPABILITY":"${WARP_AGENT_CAPABILITY}", "WARP_TERMINAL_SESSION_UUID":"${WARP_TERMINAL_SESSION_UUID}"}}),
        });
    }
    if matches!(command, "vibe" | "vibe-acp") {
        return Some(Adapter::Vibe(home.join(".vibe/config.toml")));
    }
    if command == "grok" {
        return Some(Adapter::Toml {
            path: home.join(".grok/config.toml"),
            value: standard.clone(),
        });
    }
    if matches!(command, "dsh" | "dsh-tui") {
        return Some(Adapter::Cordis {
            path: home.join(".dsh/cordis.patch.yml"),
            value: json!({"id":server_name, "name":"@deepseek-ai/dsh-mcp-client", "config":{"serverName":server_name,"transport":"stdio","command":bridge,"args":["mcp"]}}),
        });
    }
    if matches!(
        command,
        "trae" | "traecn" | "trae-cli" | "traecn-cli" | "traecli"
    ) {
        let directory = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else if cfg!(windows) {
            home.join("AppData/Roaming")
        } else {
            home.join(".config")
        };
        return Some(Adapter::YamlList {
            path: directory.join("trae_cli/trae_cli.yaml"),
            key: "mcp_servers".into(),
            value: json!({"name":server_name,"type":"stdio","command":bridge,"args":["mcp"]}),
        });
    }
    if command == "goose" {
        return Some(Adapter::Yaml {
            path: home.join(".config/goose/config.yaml"),
            key: "extensions".into(),
            value: json!({"name":server_name, "cmd":bridge, "args":["mcp"], "enabled":true, "type":"stdio", "timeout":300}),
        });
    }
    let json_config = match command {
        "claude" => Some((
            ".claude.json",
            "mcpServers",
            json!({"type":"stdio", "command":bridge, "args":["mcp"]}),
        )),
        "auggie" => Some((".augment/settings.json", "mcpServers", standard.clone())),
        "omp" => Some((".omp/agent/mcp.json", "mcpServers", standard.clone())),
        "pi" => {
            // Older versions require third-party extensions and are intentionally excluded.
            let help = output(executable, &["--help".into()], search_paths).ok()??;
            if !help.lines().any(|line| line.trim_start().starts_with("pi mcp ")) {
                return None;
            }
            Some((".pi/agent/mcp.json", "mcpServers", standard.clone()))
        }
        "gemini" => Some((
            ".gemini/settings.json",
            "mcpServers",
            json!({"command":bridge, "args":["mcp"], "env":{"WARP_AGENT_ENDPOINT":"${WARP_AGENT_ENDPOINT}","WARP_AGENT_CAPABILITY":"${WARP_AGENT_CAPABILITY}","WARP_TERMINAL_SESSION_UUID":"${WARP_TERMINAL_SESSION_UUID}"}}),
        )),
        "opencode" => Some((
            ".config/opencode/opencode.json",
            "mcp",
            json!({"type":"local", "command":[bridge, "mcp"], "enabled":true}),
        )),
        "amp" => Some((
            ".config/amp/settings.json",
            "amp.mcpServers",
            standard.clone(),
        )),
        "agent" | "cursor-agent" => Some((
            ".cursor/mcp.json",
            "mcpServers",
            json!({"command":bridge, "args":["mcp"], "env":{"WARP_AGENT_ENDPOINT":"${env:WARP_AGENT_ENDPOINT}", "WARP_AGENT_CAPABILITY":"${env:WARP_AGENT_CAPABILITY}", "WARP_TERMINAL_SESSION_UUID":"${env:WARP_TERMINAL_SESSION_UUID}"}}),
        )),
        "copilot" => Some((
            ".copilot/mcp-config.json",
            "mcpServers",
            json!({"type":"local", "command":bridge, "args":["mcp"], "tools":["*"]}),
        )),
        "droid" => Some((
            ".factory/mcp.json",
            "mcpServers",
            json!({"type":"stdio", "command":bridge, "args":["mcp"], "disabled":false}),
        )),
        _ => None,
    };
    if command == "codex" {
        return Some(Adapter::Codex(home.join(".codex/config.toml")));
    }
    if let Some((path, key, value)) = json_config {
        return Some(Adapter::Json {
            path: home.join(path),
            key: key.into(),
            value,
        });
    }
    cli_adapter_named(command, executable, bridge, search_paths, server_name)
}

/// Build the same managed adapter for an explicitly selected native remote executable.
pub(crate) fn remote_installed(
    program: &str,
    executable: &Path,
    bridge: &Path,
) -> Result<Installed> {
    let home = dirs::home_dir().ok_or_else(|| anyhow::anyhow!("Home directory unavailable"))?;
    let search_paths = executable
        .parent()
        .into_iter()
        .map(Path::to_owned)
        .collect::<Vec<_>>();
    let adapter = adapter_named(
        &home,
        program,
        executable,
        bridge,
        &search_paths,
        SSH_SERVER,
    )
        .ok_or_else(|| anyhow::anyhow!("Native MCP setup is unavailable for this Agent version"))?;
    Ok(Installed {
        active: true,
        program: program.into(),
        executable: executable.into(),
        adapter,
        bridge: bridge.into(),
        server_name: SSH_SERVER.into(),
        search_paths,
        launch_options: Default::default(),
    })
}
fn cli_adapter(
    command: &str,
    executable: &Path,
    bridge: &Path,
    search_paths: &[PathBuf],
) -> Option<Adapter> {
    cli_adapter_named(command, executable, bridge, search_paths, SERVER)
}

fn cli_adapter_named(
    command: &str,
    executable: &Path,
    bridge: &Path,
    search_paths: &[PathBuf],
    server_name: &str,
) -> Option<Adapter> {
    let output = |args: &[String]| output(executable, args, search_paths);
    let command_code = matches!(command, "commandcode" | "cmd");
    if command == "cmd" && cfg!(windows) {
        return None;
    }
    if command_code {
        let version = output(&["--help".into()]).ok()??;
        if !version.lines().any(|line| line.starts_with("Command Code v")) {
            return None;
        }
    }
    // Qoder/QoderCN and Antigravity expose native setup; custom versions use the same verified contract.
    let help = output(&["mcp".into(), "add".into(), "--help".into()]).ok()??;
    if !help.to_lowercase().contains("mcp")
        || !help.to_lowercase().contains("add")
        || !help.contains("name")
        || !(help.contains("command") || help.contains("COMMAND")
            || (command_code && help.contains("--transport") && help.contains("stdio")
                && help.contains("--scope") && help.contains("user")))
    {
        return None;
    }
    let mut add = vec!["mcp".into(), "add".into()];
    let mut remove = vec!["mcp".into(), "remove".into()];
    let mut get = vec!["mcp".into(), "get".into()];
    if help.contains("--scope") && help.contains("user") {
        add.extend(["--scope".into(), "user".into()]);
        let remove_help = output(&["mcp".into(), "remove".into(), "--help".into()]).ok()??;
        if remove_help.contains("--scope") {
            remove.extend(["--scope".into(), "user".into()]);
        }
    }
    if help.contains("--type") {
        add.extend(["--type".into(), "stdio".into()]);
    } else if help.contains("--transport") {
        add.extend(["--transport".into(), "stdio".into()]);
    }
    add.push(server_name.into());
    if command != "agy" {
        add.push("--".into());
    }
    add.extend([bridge.to_string_lossy().into_owned(), "mcp".into()]);
    remove.push(server_name.into());
    get.push(server_name.into());
    // Inspect the installed contract; unavailable clients are not guessed into readiness.
    let remove_help = output(&["mcp".into(), "remove".into(), "--help".into()]).ok()??;
    if !remove_help.to_lowercase().contains("name") {
        return None;
    }
    let get_help = output(&["mcp".into(), "get".into(), "--help".into()])
        .ok()
        .flatten();
    let get_all = get_help
        .as_ref()
        .is_none_or(|help| !help.to_lowercase().contains("name"));
    if get_all {
        output(&["mcp".into(), "list".into(), "--help".into()]).ok()??;
        get = vec!["mcp".into(), "list".into()];
    } else if get_help
        .as_ref()
        .is_some_and(|help| help.contains("--scope") && help.contains("user"))
    {
        get.extend(["--scope".into(), "user".into()]);
    }
    Some(Adapter::Cli {
        add,
        remove,
        get,
        get_all,
    })
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Invalid configuration path"))?;
    std::fs::create_dir_all(parent)?;
    ensure!(
        !path
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink()),
        "Refusing to replace a configuration symlink"
    );
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(metadata) = std::fs::metadata(path) {
        file.as_file().set_permissions(metadata.permissions())?;
    }
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)
        .map_err(|_| anyhow::anyhow!("Could not replace configuration file"))?;
    Ok(())
}
pub fn save_preferences(path: &Path, preferences: &Preferences) -> Result<()> {
    atomic_write(path, &serde_json::to_vec(preferences)?)
}
fn read_text(path: &Path) -> Result<String> {
    ensure!(
        !path
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink()),
        "Configuration symlink was preserved"
    );
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.into()),
    }
}
fn vibe_servers(path: &Path) -> Result<Vec<Value>> {
    let parsed: toml::Value = toml::from_str(&read_text(path)?)
        .map_err(|_| anyhow::anyhow!("Invalid Vibe TOML; configuration was preserved"))?;
    match parsed.get("mcp_servers") {
        Some(servers) => serde_json::from_value(serde_json::to_value(servers)?)
            .map_err(|_| anyhow::anyhow!("Vibe MCP servers must be a list")),
        None => Ok(vec![]),
    }
}
fn bridge_command(value: &Value) -> Option<String> {
    let command = value.get("command")?;
    command
        .as_str()
        .map(str::to_owned)
        .or_else(|| command.as_array()?.first()?.as_str().map(str::to_owned))
}
fn bridge_args(value: &Value) -> Vec<&str> {
    if let Some(command) = value.get("command").and_then(Value::as_array) {
        return command
            .iter()
            .skip(1)
            .filter_map(Value::as_str)
            .chain(
                value
                    .get("args")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
            .collect();
    }
    value
        .get("args")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}
fn is_warp_communication_entry(value: &Value) -> bool {
    let entry = value.get("config").unwrap_or(value);
    let Some(command) = bridge_command(entry) else {
        return false;
    };
    let basename = Path::new(&command)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        basename.as_str(),
        "warp-agent" | "warp-agent.exe" | "warpai-agent" | "warpai-agent.exe"
            | "warpai-companion" | "warpai-companion.exe"
    ) && bridge_args(entry).first() == Some(&"mcp")
        || cfg!(feature = "wsl_companion")
            && basename == "warpai-wsl-companion"
            && bridge_args(entry).first() == Some(&"mcp")
}
fn is_warp_communication_cli_entry(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("mcp")
        && [
            "warp-agent",
            "warpai-agent",
            "warpai-companion",
            if cfg!(feature = "wsl_companion") {
                "warpai-wsl-companion"
            } else {
                "warpai-agent"
            },
        ]
            .iter()
            .any(|executable| lower.contains(executable))
}
/// Vibe's native environment layer supplies the stdio child env at runtime, never on disk.
pub fn vibe_environment(
    installed: &Installed,
    env: &mut std::collections::HashMap<std::ffi::OsString, std::ffi::OsString>,
    directory: Option<&Path>,
) -> Result<()> {
    let Adapter::Vibe(path) = &installed.adapter else {
        return Ok(());
    };
    let mut servers = vibe_servers(path)?;
    if let Some(directory) = directory {
        let project = directory.join(".vibe/config.toml");
        if project.is_file() {
            let parsed: toml::Value = toml::from_str(&read_text(&project)?)?;
            if parsed.get("mcp_servers").is_some() {
                servers = vibe_servers(&project)?;
            }
        }
    }
    if let Some(existing) = env
        .get(std::ffi::OsStr::new("VIBE_MCP_SERVERS"))
        .cloned()
        .or_else(|| std::env::var_os("VIBE_MCP_SERVERS"))
    {
        servers = serde_json::from_str(
            existing
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("Invalid Vibe MCP environment"))?,
        )?;
    }
    ensure!(
        !servers
            .iter()
            .any(|server| server["name"] == installed.server_name),
        "Communication server belongs to the user; preserved"
    );
    let mut dynamic = serde_json::Map::new();
    for name in [
        "WARP_AGENT_ENDPOINT",
        "WARP_AGENT_CAPABILITY",
        "WARP_TERMINAL_SESSION_UUID",
    ] {
        let value = env
            .get(std::ffi::OsStr::new(name))
            .and_then(|v| v.to_str())
            .ok_or_else(|| anyhow::anyhow!("Missing Warpai terminal binding"))?;
        dynamic.insert(name.into(), Value::String(value.into()));
    }
    servers.push(json!({"name":installed.server_name,"transport":"stdio","command":[installed.bridge],"args":["mcp"],"env":dynamic}));
    env.insert(
        "VIBE_MCP_SERVERS".into(),
        serde_json::to_string(&servers)?.into(),
    );
    Ok(())
}
fn configure_observer(installed: &Installed, enable: bool) -> Result<()> {
    if installed.server_name != LOCAL_SERVER || !crate::adapters::native_observer(&installed.program) { return Ok(()); }
    let Adapter::Json { path, .. } = &installed.adapter else { return Ok(()); };
    let directory = path.with_file_name("extensions");
    let target = directory.join("warpai-communication.js");
    let source = include_str!("observer.mjs").replace("WARPAI_BRIDGE", &serde_json::to_string(&installed.bridge)?);
    if directory.is_symlink() || target.is_symlink() { return Ok(()); }
    if enable && !target.try_exists()? {
        std::fs::create_dir_all(&directory)?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        file.write_all(source.as_bytes())?;
        file.persist_noclobber(target)?;
    } else if !enable && target.is_file() && std::fs::read(&target)? == source.as_bytes() {
        std::fs::remove_file(target)?;
    }
    Ok(())
}

pub fn configure(installed: &Installed, enable: bool, owned: bool) -> Result<()> {
    let mut installed = installed.clone();
    migrate_server_name(&mut installed);
    remove_legacy_entries(&installed, false)?;
    configure_inner(&installed, enable, owned, false)?;
    if configure_observer(&installed, enable).is_err() {
        eprintln!("Warpai: optional Pi observer configuration unavailable");
    }
    Ok(())
}
pub fn uninstall(installed: &Installed) -> Result<()> {
    let mut installed = installed.clone();
    migrate_server_name(&mut installed);
    remove_legacy_entries(&installed, false)?;
    configure_inner(&installed, false, true, true)?;
    if configure_observer(&installed, false).is_err() {
        eprintln!("Warpai: optional Pi observer configuration unavailable");
    }
    Ok(())
}

fn remove_legacy_entries(installed: &Installed, native_codex: bool) -> Result<()> {
    let legacy_names: &[&str] = match installed.server_name.as_str() {
        LOCAL_SERVER | SSH_SERVER => &[LEGACY_SHARED_SERVER],
        WSL_SERVER => &[LEGACY_WSL_SERVER],
        _ => &[],
    };
    for name in legacy_names {
        if matches!(&installed.adapter, Adapter::Codex(_)) && !native_codex {
            continue;
        }
        let mut legacy = installed.clone();
        legacy.server_name = (*name).into();
        if let Adapter::Vibe(path) = &legacy.adapter {
            let text = read_text(path)?;
            let mut root: toml::Value = toml::from_str(&text)?;
            let mut servers = vibe_servers(path)?;
            if let Some(existing) = servers.iter().find(|server| server["name"] == *name) {
                ensure!(
                    is_warp_communication_entry(existing),
                    "Communication server belongs to the user; preserved"
                );
                servers.retain(|server| server["name"] != *name);
                root.as_table_mut()
                    .ok_or_else(|| anyhow::anyhow!("Invalid Vibe configuration"))?
                    .insert("mcp_servers".into(), toml::Value::try_from(servers)?);
                atomic_write(path, toml::to_string(&root)?.as_bytes())?;
            }
            continue;
        }
        if let Adapter::Cli { add, remove, get, .. } = &mut legacy.adapter {
            for arguments in [add, remove, get] {
                for argument in arguments {
                    if argument == &installed.server_name {
                        *argument = (*name).into();
                    }
                }
            }
        }
        configure_inner(&legacy, false, true, true)?;
    }
    Ok(())
}

#[cfg(all(feature = "wsl_companion", target_os = "linux"))]
pub(crate) fn configure_guest(installed: &Installed, enable: bool, owned: bool) -> Result<()> {
    ensure!(
        crate::wsl_setup::native_executable(&installed.executable),
        "Windows Agent configuration cannot be changed by WSL setup"
    );
    configure_native_mcp(installed, enable, owned)
}

pub(crate) fn configure_native_mcp(installed: &Installed, enable: bool, owned: bool) -> Result<()> {
    let mut installed = installed.clone();
    migrate_server_name(&mut installed);
    remove_legacy_entries(&installed, true)?;
    let args = json!(["mcp", installed.program]);
    fn native_entry(value: &mut Value, args: &Value) {
        if let Some(object) = value.as_object_mut() {
            if object.contains_key("args") {
                object.insert("args".into(), args.clone());
                object.remove("env");
            }
            for child in object.values_mut() {
                native_entry(child, args);
            }
        }
    }
    match &mut installed.adapter {
        Adapter::Codex(path) => {
            installed.adapter = Adapter::Toml {
                path: path.clone(),
                value: json!({"command":installed.bridge,"args":args}),
            };
        }
        // OpenCode encodes the entire stdio argv in command, without an args key.
        Adapter::Json { value, .. } if installed.program == "opencode" => {
            value["command"] = json!([installed.bridge, "mcp", installed.program]);
        }
        Adapter::Toml { value, .. }
        | Adapter::Json { value, .. }
        | Adapter::Yaml { value, .. }
        | Adapter::YamlList { value, .. }
        | Adapter::Cordis { value, .. } => native_entry(value, &args),
        Adapter::Cli { add, .. } => add.push(installed.program.clone()),
        Adapter::Vibe(path) => {
            let text = read_text(path)?;
            let mut root: toml::Value = toml::from_str(&text)?;
            let servers = vibe_servers(path)?;
            if let Some(existing) = servers
                .iter()
                .find(|server| server["name"] == installed.server_name)
            {
                ensure!(
                    owned && is_warp_communication_entry(existing),
                    "Communication server belongs to the user; preserved"
                );
            }
            let mut servers: Vec<_> = servers
                .into_iter()
                .filter(|server| server["name"] != installed.server_name)
                .collect();
            if enable {
                servers.push(json!({"name":installed.server_name,"transport":"stdio","command":installed.bridge,"args":args}));
            }
            root.as_table_mut()
                .ok_or_else(|| anyhow::anyhow!("Invalid Vibe configuration"))?
                .insert("mcp_servers".into(), toml::Value::try_from(servers)?);
            return atomic_write(path, toml::to_string(&root)?.as_bytes());
        }
    }
    if let Adapter::Toml { path, value } = &installed.adapter {
        let text = read_text(path)?;
        let parsed: toml::Value = toml::from_str(&text)?;
        if let Some(existing) = parsed
            .get("mcp_servers")
            .and_then(|servers| servers.get(&installed.server_name))
        {
            let existing = serde_json::to_value(existing)?;
            let mut former = value.clone();
            if let Some(home) = installed.bridge.to_str().and_then(|bridge| {
                bridge.strip_suffix("/.config/warpai/wsl/bin/warpai-wsl-companion")
            }) {
                former["command"] = json!(format!(
                    "{home}/.config/.warpai/wsl/bin/warpai-wsl-companion"
                ));
            }
            ensure!(
                owned && (existing == *value || existing == former),
                "Communication configuration was changed or belongs to the user; preserved"
            );
        }
        let mut document = text.parse::<toml_edit::DocumentMut>()?;
        if document.get("mcp_servers").is_none() {
            if !enable {
                return Ok(());
            }
            document["mcp_servers"] = toml_edit::Item::Table(toml_edit::Table::new());
        }
        let servers = document
            .get_mut("mcp_servers")
            .and_then(toml_edit::Item::as_table_mut)
            .ok_or_else(|| anyhow::anyhow!("Invalid MCP server table"))?;
        if enable {
            let entry = toml::Value::try_from(
                json!({"mcp_servers": {installed.server_name.clone():value}}),
            )?;
            let entry = toml::to_string(&entry)?.parse::<toml_edit::DocumentMut>()?;
            let decor = servers
                .get(&installed.server_name)
                .and_then(toml_edit::Item::as_table)
                .map(|table| table.decor().clone());
            let mut replacement = entry["mcp_servers"][&installed.server_name].clone();
            if let (Some(decor), Some(table)) = (decor, replacement.as_table_mut()) {
                *table.decor_mut() = decor;
            }
            servers.insert(&installed.server_name, replacement);
        } else {
            servers.remove(&installed.server_name);
        }
        return atomic_write(path, document.to_string().as_bytes());
    }
    configure_inner(&installed, enable, owned, false)
}
fn configure_inner(
    installed: &Installed,
    enable: bool,
    owned: bool,
    remove_legacy_codex: bool,
) -> Result<()> {
    match &installed.adapter {
        Adapter::Vibe(path) => {
            if enable {
                let servers = vibe_servers(path)?;
                ensure!(
                    !servers
                        .iter()
                        .any(|server| server["name"] == installed.server_name),
                    "Communication server belongs to the user; preserved"
                );
            }
            Ok(())
        }
        Adapter::Toml { path, value } => {
            let text = read_text(path)?;
            let parsed: toml::Value = toml::from_str(&text)
                .map_err(|_| anyhow::anyhow!("Invalid agent TOML; configuration was preserved"))?;
            let entry = toml::Value::try_from(
                json!({"mcp_servers": {installed.server_name.clone():value}}),
            )?;
            let block = format!("{START}\n{}{END}\n", toml::to_string(&entry)?);
            let present = parsed
                .get("mcp_servers")
                .and_then(|v| v.get(&installed.server_name))
                .is_some();
            if present {
                let existing = parsed
                    .get("mcp_servers")
                    .and_then(|servers| servers.get(&installed.server_name))
                    .map(serde_json::to_value)
                    .transpose()?;
                ensure!(
                    owned
                        && (text.contains(&block)
                            || existing.as_ref().is_some_and(is_warp_communication_entry)),
                    "Communication configuration was changed or belongs to the user; preserved"
                );
            }
            if enable && present || !enable && !present {
                return Ok(());
            }
            let next = if enable {
                format!("{text}\n{block}")
            } else {
                text.replacen(&block, "", 1)
            };
            let _: toml::Value = toml::from_str(&next)?;
            atomic_write(path, next.as_bytes())
        }
        Adapter::YamlList { path, value, .. } | Adapter::Cordis { path, value } => {
            let text = read_text(path)?;
            if !enable && text.trim().is_empty() {
                return Ok(());
            }
            let cordis = matches!(&installed.adapter, Adapter::Cordis { .. });
            let mut root: Value = serde_yaml::from_str(if text.trim().is_empty() {
                if cordis {
                    "[]"
                } else {
                    "{}"
                }
            } else {
                &text
            })
            .map_err(|_| anyhow::anyhow!("Invalid agent YAML; configuration was preserved"))?;
            if cordis {
                let rows = root
                    .as_array_mut()
                    .ok_or_else(|| anyhow::anyhow!("Cordis patch must be a list"))?;
                let expected = json!({"insert":[value]});
                let matches: Vec<_> = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| {
                        row.get("insert")
                            .and_then(Value::as_array)
                            .is_some_and(|entries| {
                                entries.iter().any(|entry| {
                                    entry["id"] == installed.server_name
                                        || entry["config"]["serverName"] == installed.server_name
                                })
                            })
                    })
                    .map(|(index, _)| index)
                    .collect();
                ensure!(
                    matches.len() <= 1,
                    "Duplicate communication entries; preserved"
                );
                if let Some(&index) = matches.first() {
                    let entries = rows[index]["insert"].as_array_mut().ok_or_else(|| {
                        anyhow::anyhow!("Invalid Cordis insert patch; configuration was preserved")
                    })?;
                    let targets: Vec<_> = entries
                        .iter()
                        .enumerate()
                        .filter(|(_, entry)| {
                            entry["id"] == installed.server_name
                                || entry["config"]["serverName"] == installed.server_name
                        })
                        .map(|(index, _)| index)
                        .collect();
                    ensure!(
                        targets.len() == 1
                            && owned
                            && (&entries[targets[0]] == value
                                || is_warp_communication_entry(&entries[targets[0]])),
                        "Communication configuration was changed or belongs to the user; preserved"
                    );
                    if !enable {
                        entries.remove(targets[0]);
                        if entries.is_empty() {
                            rows.remove(index);
                        }
                    }
                } else if enable {
                    rows.push(expected);
                }
            } else {
                let Adapter::YamlList { key, .. } = &installed.adapter else {
                    unreachable!()
                };
                let object = root
                    .as_object_mut()
                    .ok_or_else(|| anyhow::anyhow!("Agent YAML must be an object"))?;
                if !enable && !object.contains_key(key) {
                    return Ok(());
                }
                let rows = object
                    .entry(key.clone())
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .ok_or_else(|| anyhow::anyhow!("MCP configuration must be a list"))?;
                let matches: Vec<_> = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row["name"] == installed.server_name)
                    .map(|(index, _)| index)
                    .collect();
                ensure!(
                    matches.len() <= 1,
                    "Duplicate communication entries; preserved"
                );
                if let Some(&index) = matches.first() {
                    ensure!(
                        owned
                            && (rows[index] == *value || is_warp_communication_entry(&rows[index])),
                        "Communication configuration was changed or belongs to the user; preserved"
                    );
                    if !enable {
                        rows.remove(index);
                    }
                } else if enable {
                    rows.push(value.clone());
                }
            }
            atomic_write(path, serde_yaml::to_string(&root)?.as_bytes())
        }
        Adapter::Codex(path) => {
            if enable || !owned || !remove_legacy_codex {
                return Ok(());
            }
            let text = read_text(path)?;
            if text.trim().is_empty() {
                return Ok(());
            }
            let mut document = text
                .parse::<toml_edit::DocumentMut>()
                .map_err(|_| anyhow::anyhow!("Invalid Codex TOML; configuration was preserved"))?;
            let Some(servers) = document
                .get_mut("mcp_servers")
                .and_then(toml_edit::Item::as_table_mut)
            else {
                return Ok(());
            };
            let Some(server) = servers.get(&installed.server_name) else {
                return Ok(());
            };
            let command = server
                .get("command")
                .and_then(toml_edit::Item::as_str)
                .unwrap_or_default();
            let args = server
                .get("args")
                .and_then(toml_edit::Item::as_array)
                .map(|args| {
                    args.iter()
                        .filter_map(toml_edit::Value::as_str)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let value = json!({"command":command,"args":args});
            ensure!(
                is_warp_communication_entry(&value),
                "Communication configuration was changed or belongs to the user; preserved"
            );
            servers.remove(&installed.server_name);
            atomic_write(path, document.to_string().as_bytes())
        }
        Adapter::Json { path, key, value } | Adapter::Yaml { path, key, value } => {
            let text = match std::fs::read(path) {
                Ok(s) => s,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => b"{}".to_vec(),
                Err(e) => return Err(e.into()),
            };
            let yaml = matches!(installed.adapter, Adapter::Yaml { .. });
            let mut root: Value = if yaml {
                serde_yaml::from_slice(&text).map_err(|_| {
                    anyhow::anyhow!("Invalid agent YAML; configuration was preserved")
                })?
            } else {
                serde_json::from_slice(&text).map_err(|_| {
                    anyhow::anyhow!("Invalid agent JSON; configuration was preserved")
                })?
            };
            let object = root
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("Agent configuration must be an object"))?;
            if !enable && !object.contains_key(key) {
                return Ok(());
            }
            let servers = object
                .entry(key.clone())
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("MCP configuration must be an object"))?;
            if !enable && !servers.contains_key(&installed.server_name) {
                return Ok(());
            }
            if let Some(existing) = servers.get(&installed.server_name) {
                ensure!(
                    owned && (existing == value || is_warp_communication_entry(existing)),
                    "Communication configuration was changed or belongs to the user; preserved"
                );
            }
            if enable {
                servers.insert(installed.server_name.clone(), value.clone());
            } else {
                servers.remove(&installed.server_name);
            }
            let bytes = if yaml {
                serde_yaml::to_string(&root)?.into_bytes()
            } else {
                serde_json::to_vec_pretty(&root)?
            };
            atomic_write(path, &bytes)
        }
        Adapter::Cli {
            add,
            remove,
            get,
            get_all,
        } => {
            let (success, text) = run(&installed.executable, get, &installed.search_paths)?;
            let current = if *get_all {
                ensure!(success, "Could not inspect native MCP configuration");
                listed_entry(&text, &installed.server_name)
            } else if text.trim()
                == format!(
                    "Server \"{}\" not found in user settings.",
                    installed.server_name
                )
            {
                // QoderCN reports this successful lookup of an absent user-scope entry with status zero.
                None
            } else if success {
                Some(text)
            } else {
                let reason = text.to_lowercase();
                ensure!(
                    [
                        "not found",
                        "no mcp server",
                        "no server",
                        "does not exist",
                        "not configured"
                    ]
                    .iter()
                    .any(|missing| reason.contains(missing)),
                    "Could not inspect native MCP configuration"
                );
                None
            };
            if let Some(current) = &current {
                ensure!(
                    owned
                        && (current.contains(&*installed.bridge.to_string_lossy())
                            || is_warp_communication_cli_entry(current)),
                    "Communication server already exists or was modified; preserved"
                );
            }
            if enable && current.is_some() || !enable && current.is_none() {
                return Ok(());
            }
            let (success, text) = run(
                &installed.executable,
                if enable { add } else { remove },
                &installed.search_paths,
            )?;
            ensure!(
                success,
                "Agent rejected communication configuration{}",
                if text.trim().is_empty() {
                    String::new()
                } else {
                    format!(": {}", text.trim())
                }
            );
            Ok(())
        }
    }
}
fn listed_entry(text: &str, server_name: &str) -> Option<String> {
    let mut lines = text.lines().skip_while(|line| {
        !line
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .any(|word| word == server_name)
    });
    let first = lines.next()?;
    let mut entry = first.to_owned();
    // Native list output can put command/args on indented lines, rather than the name row.
    for line in lines {
        if line.trim().is_empty() || !line.starts_with(char::is_whitespace) {
            break;
        }
        entry.push('\n');
        entry.push_str(line);
    }
    Some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observer_is_local_and_never_replaces_custom_extensions() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("mcp.json");
        let extension = home.path().join("extensions/warpai-communication.js");
        let mut entry = Installed {
            active:true, program:"pi".into(), executable:"pi".into(),
            adapter: Adapter::Json {path, key:"mcpServers".into(), value:Value::Null},
            bridge:home.path().join("bridge with spaces"), server_name:SSH_SERVER.into(),
            search_paths:vec![], launch_options:Default::default(),
        };
        configure_observer(&entry,true).unwrap();
        assert!(!extension.exists());
        entry.server_name=LOCAL_SERVER.into();
        configure_observer(&entry,true).unwrap();
        assert!(extension.exists());
        configure_observer(&entry,false).unwrap();
        assert!(!extension.exists());
        std::fs::write(&extension,"custom").unwrap();
        configure_observer(&entry,true).unwrap();
        configure_observer(&entry,false).unwrap();
        assert_eq!(std::fs::read_to_string(extension).unwrap(),"custom");
    }

    #[test]
    fn opencode_guest_uses_one_command_array_with_the_agent_identity() {
        let home = tempfile::tempdir().unwrap();
        let bridge = Path::new("/bin/warpai-companion");
        let adapter = adapter(home.path(), "opencode", Path::new("opencode"), bridge, &[]).unwrap();
        let entry = Installed {
            active: true, program: "opencode".into(), executable: "opencode".into(),
            adapter, bridge: bridge.into(), server_name: SSH_SERVER.into(),
            search_paths: vec![], launch_options: Default::default(),
        };
        let file = home.path().join(".config/opencode/opencode.json");
        configure_native_mcp(&entry, true, false).unwrap();
        let config: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(config["mcp"][SSH_SERVER]["command"], json!([bridge, "mcp", "opencode"]));
        assert!(configure_native_mcp(&entry, true, false).is_err());
        configure_native_mcp(&entry, false, true).unwrap();
        let config: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert!(config["mcp"].get(SSH_SERVER).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn command_code_accepts_its_native_stdio_help_without_probing_a_shell_as_mcp() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let cli = home.path().join("commandcode");
        let bridge = Path::new("/bin/warpai-agent");
        std::fs::write(&cli, r#"#!/bin/sh
case "$*" in
  --help) echo 'Command Code v1.100.3' ;;
  'mcp add --help') echo 'mcp add <name> [url] --scope user --transport stdio' ;;
  'mcp remove --help') echo 'mcp remove <name> --scope user' ;;
  'mcp get --help') echo 'mcp get <name>' ;;
  *) exit 1 ;;
esac
"#).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        for alias in ["commandcode", "cmd"] {
            let Some(Adapter::Cli { add, get, remove, .. }) = cli_adapter(alias, &cli, bridge, &[]) else {
                panic!("missing native adapter");
            };
            assert_eq!(add, ["mcp", "add", "--scope", "user", "--transport", "stdio", SERVER, "--", "/bin/warpai-agent", "mcp"]);
            assert_eq!(get, ["mcp", "get", SERVER]);
            assert_eq!(remove, ["mcp", "remove", "--scope", "user", SERVER]);
        }
        std::fs::write(&cli, "#!/bin/sh\necho 'other cmd'\n").unwrap();
        assert!(cli_adapter("cmd", &cli, bridge, &[]).is_none());
    }

    #[test]
    fn local_and_ssh_native_server_entries_are_independent_and_legacy_name_is_removed() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        std::fs::write(&path, format!(
            "[mcp_servers.{LEGACY_SHARED_SERVER}]\ncommand = '/bin/warpai-agent'\nargs = ['mcp']\n[mcp_servers.user_tool]\ncommand = 'user-tool'\n"
        )).unwrap();
        let installed = |server_name: &str| Installed {
            active: true, program: "codex".into(), executable: "/bin/codex".into(),
            adapter: Adapter::Codex(path.clone()), bridge: "/bin/warpai-agent".into(),
            server_name: server_name.into(), search_paths: vec![], launch_options: Default::default(),
        };
        let local = installed(LOCAL_SERVER);
        let ssh = installed(SSH_SERVER);
        configure_native_mcp(&local, true, false).unwrap();
        configure_native_mcp(&ssh, true, false).unwrap();
        let value: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(value["mcp_servers"].get(LEGACY_SHARED_SERVER).is_none());
        assert!(value["mcp_servers"].get(LOCAL_SERVER).is_some());
        assert!(value["mcp_servers"].get(SSH_SERVER).is_some());
        assert_eq!(value["mcp_servers"]["user_tool"]["command"].as_str(), Some("user-tool"));
        configure_native_mcp(&ssh, false, true).unwrap();
        let value: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(value["mcp_servers"].get(LOCAL_SERVER).is_some());
        assert!(value["mcp_servers"].get(SSH_SERVER).is_none());
    }

    #[test]
    fn collaboration_server_names_are_distinct_for_all_execution_scopes() {
        assert_ne!(LOCAL_SERVER, SSH_SERVER);
        assert_ne!(LOCAL_SERVER, WSL_SERVER);
        assert_ne!(SSH_SERVER, WSL_SERVER);
    }

    #[test]
    fn preferences_migrate_only_known_cli_server_arguments() {
        let make = |server_name: &str| Installed {
            active: false,
            program: "qodercn".into(),
            executable: "/qoder".into(),
            adapter: Adapter::Cli {
                add: vec!["mcp".into(), "add".into(), "--scope".into(), "user".into(),
                    LEGACY_SHARED_SERVER.into(), "--".into(), "/bridge".into(), "mcp".into()],
                remove: vec!["mcp".into(), "remove".into(), LEGACY_SHARED_SERVER.into(),
                    "--scope".into(), "user".into()],
                get: vec!["mcp".into(), "get".into(), LEGACY_SHARED_SERVER.into(),
                    "--scope".into(), "user".into()],
                get_all: false,
            },
            bridge: "/bridge".into(),
            server_name: server_name.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        let mut preferences = Preferences {
            enabled: false,
            selected: BTreeMap::from([
                ("local".into(), make(LOCAL_SERVER)),
                ("ssh".into(), make(SSH_SERVER)),
                ("wsl".into(), make(WSL_SERVER)),
            ]),
            legacy_remote_profiles: vec![],
        };
        assert!(preferences.migrate_server_names());
        for (key, name) in [("local", LOCAL_SERVER), ("ssh", SSH_SERVER), ("wsl", WSL_SERVER)] {
            let Adapter::Cli {
                add, remove, get, ..
            } = &preferences.selected[key].adapter
            else {
                panic!("Expected native CLI adapter")
            };
            assert_eq!(
                add.iter()
                    .find(|arg| SERVER_NAMES.contains(&arg.as_str()))
                    .map(String::as_str),
                Some(name)
            );
            assert_eq!(
                remove
                    .iter()
                    .find(|arg| SERVER_NAMES.contains(&arg.as_str()))
                    .map(String::as_str),
                Some(name)
            );
            assert_eq!(
                get.iter()
                    .find(|arg| SERVER_NAMES.contains(&arg.as_str()))
                    .map(String::as_str),
                Some(name)
            );
            assert!(add.contains(&"--scope".into()));
            assert!(add.contains(&"/bridge".into()));
        }
        assert!(!preferences.migrate_server_names(), "Migration is idempotent");
    }

    #[cfg(unix)]
    #[test]
    fn migrated_qodercn_cli_installs_and_retries_cleanup_by_scope_name() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let cli = directory.path().join("qodercn");
        let state = directory.path().join("entry");
        let calls = directory.path().join("calls");
        std::fs::write(&cli, format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"$2\" in\n  get) name=\"$3\"; if [ -f '{}' ] && [ \"$(cut -d'|' -f1 '{}' )\" = \"$name\" ]; then echo \"$name /old/warpai-agent mcp\"; else echo \"Server \\\"$name\\\" not found in user settings.\"; fi ;;\n  add) name=\"$7\"; printf '%s|/old/warpai-agent mcp\\n' \"$name\" > '{}' ;;\n  remove) name=\"$5\"; if [ -f '{}' ] && [ \"$(cut -d'|' -f1 '{}' )\" = \"$name\" ]; then rm '{}' ; fi ;;\n  *) exit 2 ;;\nesac\n",
            calls.display(), state.display(), state.display(), state.display(), state.display(), state.display(), state.display()
        )).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        let installed = Installed {
            active: true,
            program: "qodercn".into(),
            executable: cli,
            adapter: Adapter::Cli {
                add: vec!["mcp".into(), "add".into(), "--scope".into(), "user".into(),
                    "--transport".into(), "stdio".into(), LEGACY_SHARED_SERVER.into(),
                    "--".into(), "/old/warpai-agent".into(), "mcp".into()],
                remove: vec!["mcp".into(), "remove".into(), "--scope".into(), "user".into(), LEGACY_SHARED_SERVER.into()],
                get: vec!["mcp".into(), "get".into(), LEGACY_SHARED_SERVER.into(), "--scope".into(), "user".into()],
                get_all: false,
            },
            bridge: "/new/warpai-agent".into(),
            server_name: LOCAL_SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        let mut preferences = Preferences {
            enabled: true,
            selected: BTreeMap::from([("qodercn".into(), installed.clone())]),
            legacy_remote_profiles: vec![],
        };
        assert!(preferences.migrate_server_names());
        let migrated = preferences.selected["qodercn"].clone();
        configure(&migrated, true, false).unwrap();
        assert_eq!(std::fs::read_to_string(&state).unwrap(), format!("{LOCAL_SERVER}|/old/warpai-agent mcp\n"));
        configure(&migrated, false, true).unwrap();
        configure(&migrated, false, true).unwrap();
        assert!(!state.exists());
        let calls = std::fs::read_to_string(calls).unwrap();
        assert!(calls.lines().any(|line| line.starts_with(&format!("mcp add --scope user --transport stdio {LOCAL_SERVER} "))));
        assert!(calls.lines().any(|line| line == format!("mcp get {LOCAL_SERVER} --scope user")));
    }
    #[cfg(windows)]
    #[test]
    fn background_configuration_has_no_console() {
        let (success, text) = run(
            &std::env::current_exe().unwrap(),
            &[
                "--exact".into(),
                "setup::tests::background_configuration_console_child".into(),
                "--ignored".into(),
                "--nocapture".into(),
            ],
            &[],
        )
        .unwrap();
        assert!(success, "{text}");
        assert!(text.contains("console-free configuration child"), "{text}");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Invoked only through the background configuration runner"]
    fn background_configuration_console_child() {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetConsoleWindow() -> *mut std::ffi::c_void;
        }
        #[link(name = "user32")]
        extern "system" {
            fn IsWindowVisible(window: *mut std::ffi::c_void) -> i32;
        }
        // CREATE_NO_WINDOW may retain a console code page, so test actual window visibility.
        assert_eq!(unsafe { IsWindowVisible(GetConsoleWindow()) }, 0);
        println!("console-free configuration child");
    }

    #[test]
    fn legacy_remote_profiles_are_read_only_metadata_and_preserve_local_selection() {
        let profile = serde_json::json!({
            "alias": "old-host", "coordinator": Uuid::new_v4(), "device": Uuid::new_v4(),
            "generation": 1, "spaces": [Uuid::new_v4()],
        });
        let selected = BTreeMap::from([(
            "codex".to_owned(),
            Installed {
                active: true,
                program: "codex".into(),
                executable: "/native/codex".into(),
                adapter: Adapter::Codex("/native/config.toml".into()),
                bridge: "/native/warpai-agent".into(),
                server_name: SERVER.into(),
                search_paths: vec![],
                launch_options: Default::default(),
            },
        )]);
        let preferences: Preferences = serde_json::from_value(serde_json::json!({
            "enabled": true, "selected": selected, "remote_profiles": [profile.clone()],
        }))
        .unwrap();
        assert!(preferences.enabled);
        assert_eq!(preferences.legacy_remote_profiles.len(), 1);
        assert!(preferences.legacy_remote_profiles[0].cleanup_pending);
        assert!(preferences.legacy_cleanup_pending());
        let encoded = serde_json::to_value(&preferences).unwrap();
        assert!(encoded.get("remote_profiles").is_none());
        assert_eq!(encoded["legacy_remote_profiles"][0]["alias"], "old-host");
        assert_eq!(
            encoded["selected"],
            serde_json::to_value(&selected).unwrap()
        );
        assert!(preferences.programs().contains("codex"));
        let roundtrip: Preferences = serde_json::from_value(encoded).unwrap();
        assert!(roundtrip.legacy_remote_profiles[0].cleanup_pending);
        let old: Preferences = serde_json::from_value(serde_json::json!({
            "enabled": false, "selected": {},
        }))
        .unwrap();
        assert!(old.legacy_remote_profiles.is_empty());
        assert!(!old.legacy_cleanup_pending());
        for field in ["credential", "invitation", "capability", "private_key"] {
            let mut injected = profile.clone();
            injected[field] = serde_json::json!("synthetic");
            assert!(serde_json::from_value::<LegacyRemoteProfile>(injected).is_err());
        }
    }

    #[test]
    fn legacy_warp_agent_mcp_entries_are_removed_without_touching_other_servers() {
        let directory = tempfile::tempdir().unwrap();
        let bridge = "/old-install/warp-agent";
        let json_path = directory.path().join("mcp.json");
        std::fs::write(
            &json_path,
            serde_json::to_vec(&json!({
                "mcpServers": {
                    SERVER: {"command":bridge,"args":["mcp"],"env":{"OLD":"${OLD}"}},
                    "user-server": {"command":"user-tool","args":[]}
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let installed = Installed {
            active: false,
            program: "cursor-agent".into(),
            executable: PathBuf::from("cursor-agent"),
            adapter: Adapter::Json {
                path: json_path.clone(),
                key: "mcpServers".into(),
                value: json!({"command":"/current/warpai-agent","args":["mcp"]}),
            },
            bridge: PathBuf::from("/current/warpai-agent"),
            server_name: SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        configure(&installed, false, true).unwrap();
        let parsed: Value = serde_json::from_slice(&std::fs::read(&json_path).unwrap()).unwrap();
        assert!(parsed["mcpServers"].get(SERVER).is_none());
        assert_eq!(parsed["mcpServers"]["user-server"]["command"], "user-tool");

        let dsh_path = directory.path().join("cordis.patch.yml");
        std::fs::write(
            &dsh_path,
            format!(
                "- insert:\n    - id: {SERVER}\n      name: '@deepseek-ai/dsh-mcp-client'\n      config:\n        serverName: {SERVER}\n        transport: stdio\n        command: {bridge}\n        args: [mcp]\n    - id: user-plugin\n      name: user-plugin\n"
            ),
        )
        .unwrap();
        let dsh = Installed {
            active: false,
            program: "dsh".into(),
            executable: PathBuf::from("dsh"),
            adapter: Adapter::Cordis {
                path: dsh_path.clone(),
                value: json!({
                    "id": SERVER,
                    "name": "@deepseek-ai/dsh-mcp-client",
                    "config": {"serverName":SERVER,"transport":"stdio","command":"/current/warpai-agent","args":["mcp"]}
                }),
            },
            bridge: PathBuf::from("/current/warpai-agent"),
            server_name: SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        configure(&dsh, false, true).unwrap();
        let remaining: Value =
            serde_yaml::from_str(&std::fs::read_to_string(dsh_path).unwrap()).unwrap();
        assert_eq!(remaining[0]["insert"][0]["id"], "user-plugin");

        let codex_path = directory.path().join("config.toml");
        std::fs::write(
            &codex_path,
            format!(
                "# Preserve this comment\nmodel = \"existing\"\n\n[mcp_servers.{SERVER}]\ncommand = \"{bridge}\"\nargs = [\"mcp\"]\n\n[mcp_servers.user-server]\ncommand = \"user-tool\"\n"
            ),
        )
        .unwrap();
        let codex = Installed {
            active: false,
            program: "codex".into(),
            executable: PathBuf::from("codex"),
            adapter: Adapter::Codex(codex_path.clone()),
            bridge: PathBuf::from("/current/warpai-agent"),
            server_name: SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        configure(&codex, false, true).unwrap();
        assert!(std::fs::read_to_string(&codex_path)
            .unwrap()
            .contains(SERVER));
        uninstall(&codex).unwrap();
        let remaining = std::fs::read_to_string(&codex_path).unwrap();
        assert!(remaining.contains("# Preserve this comment"));
        assert!(remaining.contains("model = \"existing\""));
        assert!(remaining.contains("user-server"));
        assert!(!remaining.contains(SERVER));
    }

    #[cfg(unix)]
    #[test]
    fn qodercn_discovery_and_native_scope_contract_use_the_shell_path() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let entry = home.path().join(".qoder-cn/entry");
        let interpreters = home.path().join("interpreters");
        std::fs::create_dir_all(&entry).unwrap();
        std::fs::create_dir_all(&interpreters).unwrap();
        let cli = entry.join("qodercn");
        std::fs::write(&cli, "#!/usr/bin/env warp-test-interpreter\n").unwrap();
        let alias = entry.join("qoder-cn");
        std::fs::write(&alias, "#!/usr/bin/env warp-test-interpreter\n").unwrap();
        let interpreter = interpreters.join("warp-test-interpreter");
        std::fs::write(&interpreter, "#!/bin/sh\necho 'Usage: mcp add <name> <commandOrUrl> [args...] --scope user --transport stdio; mcp remove <name> --scope; mcp get <name> --scope'\n").unwrap();
        for path in [&cli, &alias, &interpreter] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let paths = vec![interpreters, entry.clone()];
        assert_eq!(
            executable("qodercn", &paths, home.path()),
            Some(cli.clone())
        );
        assert_eq!(
            executable("qoder-cn", &paths, home.path()),
            Some(alias.clone())
        );
        assert!(
            cli_adapter("qodercn", &cli, Path::new("/bridge"), &[]).is_none(),
            "An absent interpreter must report unavailable"
        );
        let configured =
            adapter(home.path(), "qodercn", &cli, Path::new("/bridge"), &paths).unwrap();
        let Adapter::Cli {
            add,
            get,
            remove,
            get_all,
        } = configured
        else {
            panic!("QoderCN must use its native MCP command")
        };
        assert_eq!(
            add,
            [
                "mcp",
                "add",
                "--scope",
                "user",
                "--transport",
                "stdio",
                SERVER,
                "--",
                "/bridge",
                "mcp"
            ]
        );
        assert_eq!(get, ["mcp", "get", SERVER, "--scope", "user"]);
        assert_eq!(remove, ["mcp", "remove", "--scope", "user", SERVER]);
        assert!(!get_all);
        assert_eq!(
            executable_with_environment("qodercn", &paths[..1], home.path(), []),
            Some(cli),
            "Vendor entry fallback must work without a login-shell PATH"
        );
        let qoder = entry.join("qoder");
        std::fs::write(&qoder, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&qoder, std::fs::Permissions::from_mode(0o700)).unwrap();
        let available = discover(
            vec![
                ("qoder".into(), "qoder".into()),
                ("qodercn".into(), "qodercn".into()),
            ],
            Path::new("/bridge"),
            paths,
        );
        assert_eq!(available.len(), 2);
        assert!(available[0].installed.is_none());
        let selected = available[1].installed.clone().unwrap();
        assert_eq!(selected.program, "qodercn");
        let preferences = Preferences {
            enabled: true,
            selected: BTreeMap::from([("qodercn".into(), selected)]),
            legacy_remote_profiles: vec![],
        };
        assert!(preferences.programs().contains("qodercn"));
        assert!(!preferences.programs().contains("qoder"));
    }
    #[cfg(unix)]
    #[test]
    fn every_managed_alias_has_native_setup_and_vibe_keeps_bindings_in_memory() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let cli = home.path().join("native-agent");
        std::fs::write(&cli, "#!/bin/sh\necho 'Command Code v1.100.3'\necho 'pi mcp <command>'\necho 'Usage: mcp add <name> <command>; mcp remove <name>; mcp get <name>'\n").unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        let aliases: Vec<_> = include_str!("../../../app/src/terminal/cli_agent.rs")
            .lines()
            .filter(|line| line.contains("=> &[\""))
            .flat_map(|line| line.split('"').skip(1).step_by(2))
            .collect();
        assert!(aliases.contains(&"dsh-tui") && aliases.contains(&"traecli"));
        for command in aliases {
            assert!(
                adapter(home.path(), command, &cli, Path::new("/bridge"), &[]).is_some(),
                "Missing native setup for {command}"
            );
        }
        let Adapter::Json { value, .. } =
            adapter(home.path(), "cursor-agent", &cli, Path::new("/bridge"), &[]).unwrap()
        else {
            panic!("Cursor must use native JSON configuration")
        };
        for name in [
            "WARP_AGENT_ENDPOINT",
            "WARP_AGENT_CAPABILITY",
            "WARP_TERMINAL_SESSION_UUID",
        ] {
            assert_eq!(value["env"][name], format!("${{env:{name}}}"));
        }
        let path = home.path().join("vibe.toml");
        let original = format!("# user settings\n[[mcp_servers]]\nname = 'user-server'\ntransport = 'stdio'\ncommand = 'user-command'\n[[mcp_servers]]\nname = '{LEGACY_SHARED_SERVER}'\ntransport = 'stdio'\ncommand = '/bin/warpai-agent'\nargs = ['mcp']\n");
        std::fs::write(&path, &original).unwrap();
        let installed = Installed {
            active: true,
            program: "vibe".into(),
            executable: cli,
            adapter: Adapter::Vibe(path.clone()),
            bridge: PathBuf::from("/bridge"),
            server_name: SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        configure(&installed, true, false).unwrap();
        let configured: toml::Value =
            toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let configured_servers = configured["mcp_servers"].as_array().unwrap();
        assert!(!configured_servers
            .iter()
            .any(|server| server["name"].as_str() == Some(LEGACY_SHARED_SERVER)));
        assert!(configured_servers
            .iter()
            .any(|server| server["name"].as_str() == Some("user-server")));
        let mut env = std::collections::HashMap::from([
            ("WARP_AGENT_ENDPOINT".into(), "test-endpoint".into()),
            ("WARP_AGENT_CAPABILITY".into(), "test-binding".into()),
            ("WARP_TERMINAL_SESSION_UUID".into(), "test-terminal".into()),
        ]);
        vibe_environment(&installed, &mut env, None).unwrap();
        let servers: Value = serde_json::from_str(
            env[std::ffi::OsStr::new("VIBE_MCP_SERVERS")]
                .to_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(servers[0]["name"], "user-server");
        assert_eq!(servers[1]["env"]["WARP_AGENT_CAPABILITY"], "test-binding");
        assert!(vibe_environment(&installed, &mut env, None).is_err());
        configure(&installed, false, true).unwrap();
        let remaining: toml::Value = toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(remaining["mcp_servers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|server| server["name"].as_str() == Some("user-server")));
        assert!(!remaining["mcp_servers"].as_array().unwrap().iter().any(|server| server["name"].as_str() == Some(LEGACY_SHARED_SERVER)));
    }
    #[test]
    fn codex_session_override_is_valid_and_contains_only_binding_names() {
        let bridge = Path::new("/application with spaces/O'Neil/warpai-agent");
        let prefix = codex_session_prefix(bridge);
        assert_eq!(&prefix[..2], &["--no-daemon", "-c"]);
        let config: toml::Value = toml::from_str(&prefix[2]).unwrap();
        let server = &config["mcp_servers"][SERVER];
        assert_eq!(server["command"].as_str(), bridge.to_str());
        assert_eq!(server["args"][0].as_str(), Some("mcp"));
        assert_eq!(server["args"][1].as_str(), Some("--native-directory"));
        assert_eq!(server["enabled"].as_bool(), Some(true));
        assert_eq!(server["env_vars"].as_array().unwrap().len(), 3);
        assert!(server.get("env").is_none());
        assert!(server.get("cwd").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn codex_capabilities_are_reprobed_after_package_manager_update() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let command = directory.path().join("codex");
        let version_one = directory.path().join("version-one");
        let version_two = directory.path().join("version-two");
        for (path, extra) in [(&version_one, "--model"), (&version_two, "--effort")] {
            std::fs::write(path, format!("#!/bin/sh\nprintf '%s\\n' '  --no-daemon  Isolated' '  -c, --config <KEY>  Override' '  {extra} <VALUE>  Version option'\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::os::unix::fs::symlink(&version_one, &command).unwrap();
        let paths = [directory.path().to_owned()];
        let (_, first) = codex_session_options(&paths, Path::new("/bridge")).unwrap();
        assert!(first.0.contains_key("--model"));
        std::fs::remove_file(&command).unwrap();
        std::os::unix::fs::symlink(&version_two, &command).unwrap();
        let (_, second) = codex_session_options(&paths, Path::new("/bridge")).unwrap();
        assert!(second.0.contains_key("--effort"));
        assert!(!second.0.contains_key("--model"));
        assert!(command.is_symlink());
    }

    #[test]
    fn codex_setup_never_reads_or_writes_user_configuration() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let installed = Installed {
            active: true,
            program: "codex".into(),
            executable: "codex".into(),
            adapter: Adapter::Codex(path.clone()),
            bridge: "/bridge".into(),
            server_name: SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        for enable in [true, false] {
            configure(&installed, enable, false).unwrap();
            assert!(!path.exists());
        }
        // Invalid TOML also stays untouched: this path must not read vendor configuration.
        let original = b"user configuration [ invalid TOML";
        std::fs::write(&path, original).unwrap();
        for enable in [true, false] {
            configure(&installed, enable, true).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }

        let legacy = format!(
            "[mcp_servers.{SERVER}]\ncommand = \"/old-install/warp-agent\"\nargs = [\"mcp\"]\n"
        );
        std::fs::write(&path, &legacy).unwrap();
        configure(&installed, false, true).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), legacy);
    }
    #[test]
    fn managed_configuration_is_reversible_and_preserves_user_settings() {
        let directory = tempfile::tempdir().unwrap();
        for adapter in [
            Adapter::Toml {
                path: directory.path().join("grok.toml"),
                value: json!({"command":"/bridge", "args":["mcp"]}),
            },
            Adapter::YamlList {
                path: directory.path().join("trae.yaml"),
                key: "mcp_servers".into(),
                value: json!({"name":SERVER,"command":"/bridge","args":["mcp"],"type":"stdio"}),
            },
            Adapter::Cordis {
                path: directory.path().join("cordis.patch.yml"),
                value: json!({"id":SERVER,"name":"@deepseek-ai/dsh-mcp-client","config":{"serverName":SERVER,"transport":"stdio","command":"/bridge","args":["mcp"]}}),
            },
            Adapter::Yaml {
                path: directory.path().join("hermes.yaml"),
                key: "mcp_servers".into(),
                value: json!({"command":"/bridge", "args":["mcp"]}),
            },
            Adapter::Json {
                path: directory.path().join("config.json"),
                key: "mcpServers".into(),
                value: json!({"command":"/bridge", "args":["mcp"]}),
            },
        ] {
            let path = match &adapter {
                Adapter::Codex(p) => p,
                Adapter::Json { path, .. }
                | Adapter::Yaml { path, .. }
                | Adapter::Toml { path, .. }
                | Adapter::YamlList { path, .. }
                | Adapter::Cordis { path, .. } => path,
                _ => unreachable!(),
            };
            let original = match adapter {
                Adapter::Codex(_) | Adapter::Toml { .. } => "# user comment\nmodel = \"existing\"\n",
                Adapter::Cordis { .. } => "- insert:\n    - id: user-server\n      name: existing\n",
                _ => "{\"theme\":\"existing\",\"mcpServers\":{\"user-server\":{\"command\":\"user\"}}}",
            };
            std::fs::write(path, original).unwrap();
            let installed = Installed {
                active: true,
                program: "test".into(),
                executable: PathBuf::from("test"),
                adapter: adapter.clone(),
                bridge: PathBuf::from("/bridge"),
                server_name: SERVER.into(),
                search_paths: vec![],
                launch_options: Default::default(),
            };
            configure(&installed, true, false).unwrap();
            configure(&installed, true, true).unwrap();
            assert!(configure(&installed, true, false).is_err());
            let original = std::fs::read_to_string(path).unwrap();
            let changed = original.replace("/bridge", "/user-bridge");
            std::fs::write(path, &changed).unwrap();
            assert!(configure(&installed, false, true).is_err());
            assert_eq!(std::fs::read_to_string(path).unwrap(), changed);
            std::fs::write(path, original).unwrap();
            let mut preferences = Preferences::default();
            preferences
                .selected
                .insert("test".into(), installed.clone());
            assert!(preferences.programs().is_empty());
            preferences.enabled = true;
            assert!(preferences.programs().contains("test"));
            preferences.selected.get_mut("test").unwrap().active = false;
            let restored: Preferences =
                serde_json::from_slice(&serde_json::to_vec(&preferences).unwrap()).unwrap();
            assert!(
                restored.programs().is_empty(),
                "Pending cleanup must never restore authorization"
            );
            configure(&installed, false, true).unwrap();
            configure(&installed, false, true).unwrap();
            let remaining = std::fs::read_to_string(path).unwrap();
            assert!(remaining.contains("existing"));
            assert!(!remaining.contains(SERVER));
            if matches!(adapter, Adapter::Codex(_) | Adapter::Toml { .. }) {
                assert!(remaining.contains("# user comment"));
                assert!(!remaining.contains("env_vars"));
            } else {
                assert!(remaining.contains("user-server"));
            }
        }
    }
    #[cfg(unix)]
    #[test]
    fn native_cli_setup_checks_ownership_and_is_reversible() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let cli = directory.path().join("native-agent");
        std::fs::write(
            &cli,
            r#"#!/bin/sh
entry="$(dirname "$0")/entry"
if [ "$3" = "--help" ]; then
    echo "Usage: mcp $2 <name> <command> [args...]"
    exit 0
fi
case "$2" in
    get) if [ -f "$entry" ] && [ "$(head -n1 "$entry")" = "$3" ]; then tail -n +2 "$entry"; else echo 'server not found' >&2; exit 1; fi ;;
    add) printf '%s\n%s mcp' "$3" "$5" > "$entry" ;;
    remove) if [ -f "$entry" ] && [ "$(head -n1 "$entry")" = "$3" ]; then rm -f "$entry"; fi ;;
    *) exit 2 ;;
esac
"#,
        )
        .unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            discover(
                vec![("custom".into(), "native-agent".into())],
                Path::new("/bridge"),
                vec![directory.path().to_owned()]
            )
            .len(),
            1
        );
        let adapter = adapter(
            directory.path(),
            "native-agent",
            &cli,
            Path::new("/bridge"),
            &[],
        )
        .unwrap();
        let installed = Installed {
            active: true,
            program: "custom".into(),
            executable: cli,
            adapter,
            bridge: PathBuf::from("/bridge"),
            server_name: SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        configure(&installed, true, false).unwrap();
        configure(&installed, true, true).unwrap();
        assert!(configure(&installed, true, false).is_err());
        std::fs::write(directory.path().join("entry"), format!("{SERVER}\n/user-command mcp")).unwrap();
        assert!(configure(&installed, false, true).is_err());
        std::fs::write(directory.path().join("entry"), format!("{SERVER}\n/bridge mcp")).unwrap();
        configure(&installed, false, true).unwrap();
        assert!(!directory.path().join("entry").exists());
        let source = std::fs::read_to_string(&installed.executable).unwrap();
        std::fs::write(
            &installed.executable,
            source.replace(
                "echo 'server not found' >&2; exit 1",
                "echo \"Server \\\"$3\\\" not found in user settings.\"; exit 0",
            ),
        )
        .unwrap();
        configure(&installed, false, false).unwrap();
        configure(&installed, true, false).unwrap();
        assert!(configure(&installed, true, false).is_err());
        configure(&installed, false, true).unwrap();
        assert!(!directory.path().join("entry").exists());
        let foreign = format!(
            "{SERVER}\nServer \"{SERVER}\" not found in user settings.\n/user-command mcp"
        );
        std::fs::write(directory.path().join("entry"), &foreign).unwrap();
        assert!(configure(&installed, true, false).is_err());
        assert_eq!(
            std::fs::read_to_string(directory.path().join("entry")).unwrap(),
            foreign
        );

        std::fs::remove_file(directory.path().join("entry")).unwrap();
        configure(&installed, false, true).unwrap();
        std::fs::write(
            directory.path().join("entry"),
            format!("{SERVER}\n/old-install/warp-agent mcp"),
        )
        .unwrap();
        configure(&installed, false, true).unwrap();
        assert!(!directory.path().join("entry").exists());
        std::fs::write(
            &installed.executable,
            source.replace(
                "add) printf '%s\\n%s mcp' \"$3\" \"$5\" > \"$entry\" ;;",
                "add) echo 'native validation rejected entry' >&2; exit 17 ;;",
            ),
        )
        .unwrap();
        let error = configure(&installed, true, false).unwrap_err();
        assert!(error
            .to_string()
            .contains("native validation rejected entry"));
    }
}

#[cfg(all(test, feature = "wsl_companion", target_os = "linux"))]
mod guest_tests {
    use super::*;

    #[test]
    fn guest_root_migration_updates_only_the_exact_owned_mcp_entry() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let old = "/home/guest/.config/.warpai/wsl/bin/warpai-wsl-companion";
        let bridge = "/home/guest/.config/warpai/wsl/bin/warpai-wsl-companion";
        let original = format!("# User settings\n[mcp_servers.{SERVER}]\ncommand = '{old}'\nargs = ['mcp', 'grok']\n[mcp_servers.user_tool]\ncommand = 'user-tool'\n");
        std::fs::write(&path, &original).unwrap();
        let installed = Installed {
            active: true,
            program: "grok".into(),
            executable: "/bin/sh".into(),
            adapter: Adapter::Toml {
                path: path.clone(),
                value: json!({"command":bridge,"args":["mcp","grok"]}),
            },
            bridge: bridge.into(),
            server_name: SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        assert!(configure_guest(&installed, true, false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        configure_guest(&installed, true, true).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let value: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(
            value["mcp_servers"][SERVER]["command"].as_str(),
            Some(bridge)
        );
        assert_eq!(
            value["mcp_servers"]["user_tool"]["command"].as_str(),
            Some("user-tool")
        );
        assert!(text.contains("# User settings"));
        std::fs::write(&path, original.replace("'grok'", "'user-edited'")).unwrap();
        let changed = std::fs::read_to_string(&path).unwrap();
        assert!(configure_guest(&installed, true, true).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
    }

    #[test]
    fn guest_codex_configuration_is_persistent_scoped_and_reversible() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let original = "# User settings\nmodel = \"fixture\"\n[mcp_servers.user_tool]\ncommand = \"user-tool\"\n";
        std::fs::write(&path, original).unwrap();
        let installed = Installed {
            active: true,
            program: "codex".into(),
            executable: "/bin/sh".into(),
            adapter: Adapter::Codex(path.clone()),
            bridge: "/home/guest/.config/warpai/wsl/bin/warpai-wsl-companion".into(),
            server_name: SERVER.into(),
            search_paths: vec![],
            launch_options: Default::default(),
        };
        configure_guest(&installed, true, false).unwrap();
        let bytes = std::fs::read_to_string(&path).unwrap();
        let value: toml::Value = toml::from_str(&bytes).unwrap();
        let server = &value["mcp_servers"][SERVER];
        assert_eq!(
            server["args"].as_array().unwrap(),
            &[
                toml::Value::String("mcp".into()),
                toml::Value::String("codex".into())
            ]
        );
        assert!(server.get("env").is_none());
        assert!(bytes.contains("# User settings"));
        assert!(configure_guest(&installed, true, false).is_err());
        configure_guest(&installed, true, true).unwrap();
        configure_guest(&installed, false, true).unwrap();
        let value: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(value["mcp_servers"].get(SERVER).is_none());
        assert_eq!(
            value["mcp_servers"]["user_tool"]["command"].as_str(),
            Some("user-tool")
        );
        assert_eq!(value["model"].as_str(), Some("fixture"));
    }
}
