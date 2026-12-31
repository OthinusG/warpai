use super::*;
use serde_json::Value;
use std::io::{Seek, SeekFrom};

#[derive(Serialize, Deserialize)]
struct Cursor {
    offset: u64,
    birth: std::time::SystemTime,
    prompt: Option<String>,
    message: Option<String>,
}

fn open(home: &Path, provider: &str, session: &str, event: &Value) -> Result<File> {
    ensure!(
        !session.is_empty()
            && session.len() <= 128
            && session
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "Invalid session"
    );
    if provider == "copilot" {
        return antigravity::open_checked(
            home,
            &[".copilot", "session-state", session, "events.jsonl"],
        );
    }
    let (root, folder) = match provider {
        "droid" => (".factory", "sessions"),
        "commandcode" => (".commandcode", "projects"),
        _ => anyhow::bail!("Unknown source"),
    };
    // A hook can select one project component, never the root or session filename.
    let path = Path::new(
        event["transcript_path"]
            .as_str()
            .context("Missing transcript")?,
    );
    let slug = path
        .parent()
        .and_then(Path::file_name)
        .and_then(OsStr::to_str)
        .context("Missing project")?;
    let file = format!("{session}.jsonl");
    ensure!(
        home.join(root).join(folder).join(slug).join(&file) == path,
        "Unexpected transcript"
    );
    antigravity::open_checked(home, &[root, folder, slug, &file])
}

fn visible(content: &Value) -> Option<String> {
    if let Some(s) = content.as_str() {
        return Some(s.to_owned());
    }
    let parts = content.as_array()?;
    if parts.iter().any(|p| {
        matches!(
            p["type"].as_str(),
            Some("tool_use" | "tool_result" | "tool-call" | "tool-result")
        )
    }) {
        return None;
    }
    let text = parts
        .iter()
        .filter(|p| p["type"] == "text")
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    (!text.trim().is_empty()).then_some(text)
}

fn parse(
    provider: &str,
    session: &str,
    suffix: &str,
    mut user: Option<String>,
) -> Result<(String, String)> {
    let mut seen = false;
    let mut answer = None;
    for line in suffix.lines() {
        let row: Value = serde_json::from_str(line)?;
        ensure!(
            row["sessionId"].as_str().is_none_or(|id| id == session)
                && row["session_id"].as_str().is_none_or(|id| id == session),
            "Session changed"
        );
        if !row["parentToolCallId"].is_null()
            || !row["parent_tool_use_id"].is_null()
            || !row["data"]["parentToolCallId"].is_null()
            || !row["agent_id"].is_null()
        {
            continue;
        }
        let (role, msg) = if provider == "copilot" {
            match row["type"].as_str() {
                Some("user.message") => ("user", &row["data"]),
                Some("assistant.message") => ("assistant", &row["data"]),
                Some("session.error" | "abort") => anyhow::bail!("Incomplete turn"),
                _ => continue,
            }
        } else {
            let msg = if row["type"] == "message" {
                &row["message"]
            } else {
                &row
            };
            (msg["role"].as_str().unwrap_or_default(), msg)
        };
        if role == "user" {
            let Some(prompt) = visible(&msg["content"]) else {
                continue;
            };
            let prompt = clean_prompt(&prompt);
            ensure!(
                !seen && answer.is_none() && user.as_ref().is_none_or(|s| s == &prompt),
                "Ambiguous prompt"
            );
            seen = true;
            user = Some(prompt);
        } else if role == "assistant" {
            answer = if msg["toolRequests"]
                .as_array()
                .is_some_and(|t| !t.is_empty())
                || !msg["error"].is_null()
                || matches!(
                    msg["stopReason"].as_str(),
                    Some("aborted" | "error" | "toolUse" | "length")
                ) {
                None
            } else {
                visible(&msg["content"])
            };
        }
    }
    Ok((
        user.context("Missing question")?,
        answer.context("Missing final reply")?,
    ))
}

pub(super) fn accept(
    home: &Path,
    provider: &str,
    run: &Path,
    bytes: &[u8],
) -> Result<Option<(Turn, PathBuf)>> {
    let v: Value = serde_json::from_slice(bytes)?;
    if !v["agent_id"].is_null() || !v["agent_type"].is_null() || !v["parentToolCallId"].is_null() {
        return Ok(None);
    }
    let copilot = provider == "copilot";
    let session = v[if copilot { "sessionId" } else { "session_id" }]
        .as_str()
        .context("Missing session")?;
    let path = run.join(key(&[provider, session]));
    let event = v["hook_event_name"].as_str();
    let start = match provider {
        "copilot" => v["prompt"].is_string() && v["stopReason"].is_null(),
        "commandcode" => event == Some("SessionStart"),
        _ => event == Some("UserPromptSubmit"),
    };
    if start && path.try_exists()? {
        fs::remove_file(&path)?;
    }
    let mut file = open(home, provider, session, &v)?;
    let meta = file.metadata()?;
    let message = v["message_id"].as_str().map(|id| key(&[id]));
    if start {
        let prompt = if provider == "commandcode" {
            None
        } else {
            Some(clean_prompt(
                v["prompt"].as_str().context("Missing prompt")?,
            ))
        };
        save(
            &path,
            &Cursor {
                offset: meta.len(),
                birth: meta.created()?,
                prompt,
                message,
            },
        )?;
        return Ok(None);
    }
    if !path.try_exists()?
        || (if copilot {
            v["stopReason"] != "end_turn"
        } else {
            event != Some("Stop")
        })
    {
        return Ok(None);
    }
    let mut cursor: Cursor = load(&path)?;
    ensure!(
        meta.created()? == cursor.birth && meta.len() >= cursor.offset && cursor.message == message,
        "Log changed"
    );
    let len = meta.len() - cursor.offset;
    if len == 0 {
        return Ok(None);
    }
    ensure!(len <= LIMIT, "Oversized turn");
    file.seek(SeekFrom::Start(cursor.offset))?;
    let mut suffix = String::new();
    file.take(len).read_to_string(&mut suffix)?;
    ensure!(
        suffix.len() as u64 == len && suffix.ends_with('\n'),
        "Incomplete turn"
    );
    let (user, assistant) = parse(provider, session, &suffix, cursor.prompt.take())?;
    let turn = Turn {
        session_id: key(&[session]),
        turn_id: message.unwrap_or_else(|| key(&[session, &meta.len().to_string()])),
        user,
        assistant,
    };
    if provider == "commandcode" {
        // SessionStart fires once. Advance only after the queue accepts this turn.
        cursor.offset = meta.len();
        save(&path.with_extension("next"), &cursor)?;
    }
    Ok(Some((turn, path)))
}
