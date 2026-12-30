use super::*;
use crate::terminal::cli_agent::CLIAgent;
use crate::terminal::cli_agent_sessions::claude_journal::HookRun;
use anyhow::{ensure, Context, Result};
use regex::Regex;
use std::env;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::sync::LazyLock;

const RUN: &str = "WARPAI_JOURNAL_RUN";
const LIMIT: u64 = 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Turn {
    session_id: String,
    turn_id: String,
    user: String,
    assistant: String,
}

#[derive(Serialize, Deserialize)]
struct Launch {
    generation: String,
    provider: String,
    project: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Day {
    journal: Journal,
    published: BTreeMap<String, [u8; 32]>,
}

fn directory(parent: &Path, name: &str) -> Result<PathBuf> {
    let path = parent.join(name);
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if let Err(e) = builder.create(&path) {
        ensure!(
            e.kind() == io::ErrorKind::AlreadyExists && path.symlink_metadata()?.is_dir(),
            "Invalid journal directory"
        );
    }
    #[cfg(unix)]
    if matches!(name, "library" | ".journal") {
        use std::os::unix::fs::MetadataExt;
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.uid() == dirs::home_dir().context("Missing home")?.metadata()?.uid()
                && meta.mode() & 0o077 == 0,
            "Journal directory must be private"
        );
    }
    Ok(path)
}

fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut file = NamedTempFile::new_in(path.parent().context("Invalid destination")?)?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    ensure!(path.symlink_metadata()?.is_file(), "Invalid journal state");
    serde_json::from_reader(File::open(path)?).context("Invalid journal state")
}

fn sensitive(text: &str) -> bool {
    // Hook subprocesses run before desktop secret settings are initialized.
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?ix)
        -----BEGIN[^-]*PRIVATE\sKEY----- | \bbearer\s+\S+ |
        \b(sk-[\w-]{16,}|ghp_\w{20,}|github_pat_\w{20,}|xox[baprs]-[\w-]{10,}) |
        \b[\w-]*(api[_-]?key|token|password|passwd|secret|authorization|cookie)["']?\s*[:=]\s*\S |
        \bhttps?://[^/\s:@]+:[^@\s/]+@
    "#,
        )
        .unwrap()
    });
    PRIVATE.is_match(text)
}

fn clean_prompt(text: &str) -> String {
    static CONTEXT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)\A# AGENTS\.md instructions.*?</INSTRUCTIONS>\s*|<environment_context>.*?</environment_context>\s*|<system-reminder>.*?</system-reminder>\s*|<ADDITIONAL_METADATA>.*?</ADDITIONAL_METADATA>\s*|<USER_SETTINGS_CHANGE>.*?</USER_SETTINGS_CHANGE>\s*").unwrap()
    });
    let text = CONTEXT.replace_all(text, "");
    let text = text.trim();
    if text.starts_with("PONYTAIL MODE ACTIVE") || text.starts_with("Current runtime context.") {
        return String::new();
    }
    let text = text
        .strip_prefix("<USER_REQUEST>")
        .and_then(|t| t.strip_suffix("</USER_REQUEST>"))
        .unwrap_or(text);
    if sensitive(text) {
        "Sensitive content omitted.".into()
    } else {
        text.to_owned()
    }
}

fn lock(state: &Path) -> Result<File> {
    let path = state.join("writer.lock");
    ensure!(!path.is_symlink(), "Invalid writer lock");
    let file = File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

// The inbox contains only redacted projections. A receipt survives time zone changes and resumes.
fn enqueue(state: &Path, launch: &Launch, input: Turn, at: DateTime<FixedOffset>) -> Result<()> {
    let mut journal = Journal::default();
    journal.consent(Some(1));
    ensure!(
        journal.record(
            Completed {
                generation: 1,
                account: "local",
                project: &launch.project,
                provider: &launch.provider,
                profile: "default",
                session: &input.session_id,
                turn: &input.turn_id,
                at,
                user: &clean_prompt(&input.user),
                assistant: &input.assistant,
            },
            sensitive
        ),
        "Invalid completed turn"
    );
    let id = key(&[
        &launch.project,
        &launch.provider,
        &input.session_id,
        &input.turn_id,
    ]);
    let pending = directory(state, "sanitized-inbox")?.join(&id);
    if !directory(state, "processed")?.join(id).try_exists()? && !pending.try_exists()? {
        save(&pending, &journal)?;
    }
    Ok(())
}

fn publish_turn(root: &Path, state: &Path, path: &Path) -> Result<()> {
    let id = path.file_name().context("Missing turn ID")?;
    let receipt = directory(state, "processed")?.join(id);
    if receipt.try_exists()? {
        fs::remove_file(path)?;
        return Ok(());
    }
    let incoming: Journal = load(path)?;
    let (date, sources) = incoming
        .days
        .into_iter()
        .next()
        .context("Empty inbox item")?;
    let checkpoint = state.join(format!("{date}.json"));
    let mut day: Day = if checkpoint.try_exists()? {
        load(&checkpoint)?
    } else {
        Day::default()
    };
    let target = day.journal.days.entry(date).or_default();
    for (provider, sessions) in sources {
        ensure!(
            enum_iterator::all::<CLIAgent>()
                .any(|a| a != CLIAgent::Unknown && a.command_prefix() == provider),
            "Invalid provider"
        );
        let dest = target.entry(provider).or_default();
        for (id, session) in sessions {
            if let Some(existing) = dest.get_mut(&id) {
                existing.turns.extend(session.turns);
            } else {
                dest.insert(id, session);
            }
        }
    }
    let mut briefs = Vec::new();
    let excerpt = |s: &str| s.chars().take(400).collect::<String>();
    for (provider, sessions) in target.iter() {
        for (id, session) in sessions {
            let mut pairs: Vec<_> = session.turns.values().collect();
            pairs.sort_by_key(|p| p.at);
            let first = pairs.first().context("Empty session")?;
            let last = pairs.last().context("Empty session")?;
            briefs.push(serde_json::json!({
                "session_id": id, "source": provider,
                "first_user": excerpt(&first.user),
                "last_user": if pairs.len() > 1 { excerpt(&last.user) } else { String::new() },
                "last_assistant": excerpt(&last.assistant)
            }));
        }
    }
    let mut files = day.journal.render(date, &["unverified sessions"]);
    let diary = files.remove("Daily.md").context("Missing diary")?;
    let month = |tree: &str| -> Result<PathBuf> {
        let year = directory(&directory(root, tree)?, &date.format("%Y").to_string())?;
        directory(&year, &date.format("%m").to_string())
    };
    let journal = month("Journal")?;
    for (name, body) in files {
        let provider = name.strip_suffix(".md").context("Invalid journal name")?;
        ensure!(
            !provider.is_empty()
                && provider
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "Invalid journal name"
        );
        let dest = journal.join(format!("{provider}_{date}.md"));
        let hash = publish(&dest, day.published.get(&name).copied(), &body)?;
        day.published.insert(name, hash);
    }
    let hash = publish(
        &month("Diary")?.join(format!("{date}.md")),
        day.published.get("Daily.md").copied(),
        &diary,
    )?;
    day.published.insert("Daily.md".into(), hash);
    save(
        &directory(state, "diary-brief")?.join(format!("{date}.json")),
        &briefs,
    )?;
    save(&checkpoint, &day)?;
    save(&receipt, &date)?;
    fs::remove_file(path)?;
    Ok(())
}

fn reconcile(root: &Path, state: &Path) -> Result<()> {
    let mut pending = fs::read_dir(directory(state, "sanitized-inbox")?)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    // Replay a partially published turn before merging any later arrival.
    let marker = state.join("publishing");
    let first: String = if marker.try_exists()? {
        load(&marker)?
    } else {
        String::new()
    };
    pending.sort_by_key(|p| p.file_name() != Some(first.as_ref()));
    for path in pending {
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            save(
                &marker,
                &path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .context("Invalid turn ID")?,
            )?;
            publish_turn(root, state, &path)?;
            fs::remove_file(&marker)?;
        }
    }
    Ok(())
}

fn hook(root: &Path, state: &Path, bytes: &[u8]) -> Result<()> {
    let name = env::var(RUN)?;
    ensure!(
        name.starts_with("run-") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "Invalid journal run"
    );
    let run = state.join(name);
    ensure!(run.symlink_metadata()?.is_dir(), "Invalid journal run");
    let active = File::open(run.join("active"))?;
    ensure!(
        matches!(active.try_lock(), Err(fs::TryLockError::WouldBlock)),
        "Inactive journal run"
    );
    let launch: Launch = load(&run.join("launch"))?;
    if generation().as_deref() != Some(&launch.generation) {
        return Ok(());
    }
    let native = matches!(launch.provider.as_str(), "claude" | "codex");
    let turn = if native {
        #[derive(Deserialize)]
        struct Identity {
            session_id: String,
            prompt_id: Option<String>,
            turn_id: Option<String>,
            agent_id: Option<String>,
            agent_type: Option<String>,
        }
        let identity: Identity = serde_json::from_slice(bytes)?;
        if identity.agent_id.is_some() || identity.agent_type.is_some() {
            return Ok(());
        }
        let id = if launch.provider == "claude" {
            identity.prompt_id
        } else {
            identity.turn_id
        };
        let id = id
            .filter(|s| !s.trim().is_empty() && s.len() <= 1024)
            .context("Missing turn ID")?;
        ensure!(!sensitive(&id), "Invalid turn ID");
        let session_id = identity.session_id;
        ensure!(!session_id.trim().is_empty(), "Missing session");
        let binding = run.join("session");
        let session = key(&[&session_id]);
        if binding.try_exists()? {
            ensure!(load::<String>(&binding)? == session, "Session changed");
        } else {
            save(&binding, &session)?;
        }
        let path = run.join(key(&[&id]));
        let mut parser: HookRun = if path.try_exists()? {
            load(&path)?
        } else {
            HookRun::default()
        };
        let Some((turn_id, user, assistant)) = parser.accept(&session_id, bytes) else {
            if let Some((_, prompt)) = &mut parser.pending {
                *prompt = clean_prompt(prompt);
            }
            if parser.pending.is_some() {
                save(&path, &parser)?;
            }
            return Ok(());
        };
        Turn {
            session_id,
            turn_id,
            user,
            assistant,
        }
    } else {
        serde_json::from_slice(bytes)?
    };
    let prompt = native.then(|| run.join(key(&[&turn.turn_id])));
    enqueue(state, &launch, turn, chrono::Local::now().fixed_offset())?;
    if let Some(prompt) = prompt {
        fs::remove_file(prompt)?;
    }
    reconcile(root, state)
}

fn hook_settings() -> Result<serde_json::Value> {
    let exe = env::current_exe()?;
    let exe = exe.to_str().context("Unsupported executable path")?;
    #[cfg(unix)]
    let command = format!("{} journal hook", shell_words::quote(exe));
    #[cfg(windows)]
    let command = format!(r#""{exe}" journal hook"#);
    let hooks = serde_json::json!([{"hooks":[{"type":"command","command":command}]}]);
    Ok(serde_json::json!({"hooks":{"UserPromptSubmit":hooks, "Stop":hooks}}))
}

pub(crate) fn library() -> Result<PathBuf> {
    let home = dirs::home_dir().context("Missing home directory")?;
    let config = directory(&directory(&home, ".config")?, "warpai")?;
    directory(&config, "library")
}

pub(crate) fn generation() -> Option<String> {
    let path = dirs::home_dir()?.join(".config/warpai/library/.journal/enabled");
    let id: String = load(&path).ok()?;
    uuid::Uuid::parse_str(&id).ok().map(|id| id.to_string())
}

pub(crate) fn set_enabled(enabled: bool) -> Result<()> {
    let state = directory(&library()?, ".journal")?;
    let _writer = lock(&state)?;
    let path = state.join("enabled");
    if enabled {
        save(&path, &uuid::Uuid::new_v4().to_string())?;
    } else {
        fs::remove_file(&path)?;
        let inbox = directory(&state, "sanitized-inbox")?;
        for entry in fs::read_dir(inbox)? {
            let entry = entry?;
            let name = entry.file_name();
            if name
                .to_str()
                .is_some_and(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                fs::remove_file(entry.path())?;
            }
        }
    }
    Ok(())
}

pub(crate) fn run() -> Result<()> {
    let mut args = env::args_os().skip(2);
    let action = args
        .next()
        .context("Use journal run <agent> [args...] or journal retry")?;
    if action == "codex-hooks" {
        println!("{}", serde_json::to_string_pretty(&hook_settings()?)?);
        return Ok(());
    }
    if action == "hook" && (env::var_os(RUN).is_none() || generation().is_none()) {
        return Ok(());
    }
    ensure!(
        action == "retry" || action == "hook" || action == "run" || action == "launch",
        "Unknown journal action"
    );
    if action == "run" || action == "launch" {
        ensure!(
            env::var("WARP_IS_LOCAL_SHELL_SESSION").as_deref() == Ok("1")
                && env::var_os("WARP_IS_SSH").is_none(),
            "Launch from a local Warpai terminal"
        );
    }
    let generation = generation().context("Enable Agent Journal in Settings first")?;
    if action == "launch" {
        ensure!(
            args.next().as_deref() == Some(std::ffi::OsStr::new(&generation)),
            "Journal consent changed"
        );
    }
    let root = library()?;
    let state = directory(&root, ".journal")?;
    if action == "hook" {
        let mut bytes = Vec::new();
        io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= LIMIT, "Oversized journal event");
        let _writer = lock(&state)?;
        return hook(&root, &state, &bytes).map_err(|_| anyhow::anyhow!("Journal hook failed"));
    }
    {
        let _writer = lock(&state)?;
        ensure!(
            self::generation().as_ref() == Some(&generation),
            "Journal consent changed"
        );
        reconcile(&root, &state)?;
    }
    if action == "retry" {
        return Ok(());
    }

    let program = args.next().context("Missing agent")?;
    let agent = enum_iterator::all::<CLIAgent>()
        .find(|a| {
            a.command_prefixes()
                .contains(&program.to_str().unwrap_or_default())
        })
        .context("Unrecognized agent")?;
    let project = env::current_dir()?;
    let launch = Launch {
        generation,
        provider: agent.command_prefix().into(),
        project: project
            .to_str()
            .context("Unsupported project path")?
            .to_owned(),
    };
    ensure!(!sensitive(&launch.project), "Sensitive project path");
    let run = tempfile::Builder::new().prefix("run-").tempdir_in(&state)?;
    let active = File::create(run.path().join("active"))?;
    active.lock()?;
    save(&run.path().join("launch"), &launch)?;
    let mut child = Command::new(program);
    child
        .env(RUN, run.path().file_name().context("Missing launch name")?)
        .env("WARPAI_JOURNAL_BIN", env::current_exe()?);
    if agent == CLIAgent::Claude {
        let args: Vec<_> = args.collect();
        ensure!(
            !args
                .iter()
                .any(|arg| arg.to_string_lossy().starts_with("--settings")),
            "Cannot override existing Claude settings"
        );
        let settings = hook_settings()?;
        child.arg("--settings").arg(settings.to_string()).args(args);
    } else if agent == CLIAgent::Codex {
        eprintln!(
            "Requires trusted UserPromptSubmit and Stop hooks from warpai journal codex-hooks."
        );
        child.args(args);
    } else {
        eprintln!("Recording requires an agent adapter that invokes the Warpai journal hook.");
        child.args(args);
    }
    eprintln!("Journal stores visible turns as local plaintext in ~/.config/warpai/library.");
    let status = child.status()?;
    drop(active);
    run.close()?;
    ensure!(status.success(), "Agent exited with {status}");
    Ok(())
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
