use super::*;
use std::io::{Seek, SeekFrom};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    conversation_id: String,
    last_user_input: String,
    hook_event_name: String,
    invocation_num: Option<u64>,
    initial_num_steps: Option<u64>,
    termination_reason: Option<String>,
    fully_idle: Option<bool>,
    continuation_active: Option<bool>,
}

#[derive(Serialize, Deserialize)]
struct Cursor {
    user: String,
    step: u64,
    offset: u64,
    birth: std::time::SystemTime,
}

// Ignore transcriptPath. Open only the known local log below the validated conversation UUID.
fn open_log(home: &Path, id: &str) -> Result<File> {
    ensure!(
        uuid::Uuid::parse_str(id)?.to_string() == id,
        "Invalid conversation"
    );
    open_checked(
        home,
        &[
            ".gemini",
            "antigravity-cli",
            "brain",
            id,
            ".system_generated",
            "logs",
            "transcript.jsonl",
        ],
    )
}

pub(super) fn open_checked(home: &Path, parts: &[&str]) -> Result<File> {
    let mut path = home.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        ensure!(
            matches!(Path::new(part).components().next(), Some(std::path::Component::Normal(v)) if v==OsStr::new(part)),
            "Invalid log component"
        );
        path.push(part);
        let meta = path.symlink_metadata()?;
        ensure!(
            if index + 1 == parts.len() {
                meta.is_file()
            } else {
                meta.is_dir()
            },
            "Invalid log path"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(meta.uid() == home.metadata()?.uid(), "Invalid log owner");
        }
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(path)?;
    ensure!(file.metadata()?.is_file(), "Invalid conversation log");
    Ok(file)
}

pub(super) fn accept(home: &Path, run: &Path, bytes: &[u8]) -> Result<Option<(Turn, PathBuf)>> {
    let e: Event = serde_json::from_slice(bytes)?;
    if e.last_user_input.trim().is_empty() {
        return Ok(None);
    }
    let path = run.join(key(&["agy", &e.conversation_id]));
    if e.hook_event_name == "PreInvocation" && e.invocation_num == Some(0) {
        let meta = open_log(home, &e.conversation_id)?.metadata()?;
        save(
            &path,
            &Cursor {
                user: clean_prompt(&e.last_user_input),
                step: e.initial_num_steps.context("Missing step")?,
                offset: meta.len(),
                birth: meta.created()?,
            },
        )?;
        return Ok(None);
    }
    if e.hook_event_name != "Stop"
        || e.fully_idle != Some(true)
        || e.termination_reason.as_deref() != Some("NO_TOOL_CALL")
        || e.continuation_active == Some(true)
        || !path.try_exists()?
    {
        return Ok(None);
    }
    let cursor: Cursor = load(&path)?;
    ensure!(
        cursor.user == clean_prompt(&e.last_user_input),
        "Prompt mismatch"
    );
    let mut log = open_log(home, &e.conversation_id)?;
    let meta = log.metadata()?;
    ensure!(
        meta.created()? == cursor.birth && meta.len() > cursor.offset,
        "Log changed"
    );
    log.seek(SeekFrom::Start(cursor.offset))?;
    let mut suffix = String::new();
    log.take(LIMIT + 1).read_to_string(&mut suffix)?;
    ensure!(
        suffix.len() as u64 <= LIMIT && suffix.ends_with('\n'),
        "Incomplete log"
    );
    let mut answer = None;
    for line in suffix.lines() {
        let item: serde_json::Value = serde_json::from_str(line)?;
        ensure!(item["source"] != "USER_EXPLICIT", "Another prompt started");
        if item["source"] == "MODEL" && item["type"] == "PLANNER_RESPONSE" {
            answer = item["content"].as_str().map(str::to_owned);
        }
    }
    Ok(Some((
        Turn {
            session_id: e.conversation_id,
            turn_id: cursor.step.to_string(),
            user: cursor.user,
            assistant: answer.context("No visible reply")?,
        },
        path,
    )))
}
