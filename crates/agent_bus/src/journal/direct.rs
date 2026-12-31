use super::*;
use serde_json::Value;

// Direct hooks expose only visible text. Never persist the event or its history.
pub(super) fn accept(
    provider: &str,
    run: &Path,
    bytes: &[u8],
) -> Result<Option<(Turn, Option<PathBuf>)>> {
    let v: Value = serde_json::from_slice(bytes)?;
    if [
        "agent_id",
        "agent_type",
        "agentId",
        "parent_session_id",
        "parentSessionId",
    ]
    .iter()
    .any(|k| !v[*k].is_null())
    {
        return Ok(None);
    }
    let grok = provider == "grok";
    let field = |name: &str| {
        v[name]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .context("Missing hook field")
    };
    if provider == "hermes" {
        let extra = &v["extra"];
        if field("hook_event_name")? != "post_llm_call"
            || !extra["parent_session_id"].is_null()
            || extra["platform"] != "cli"
        {
            return Ok(None);
        }
        let session = field("session_id")?;
        let (id, user, reply) = (
            &extra["turn_id"],
            &extra["user_message"],
            &extra["assistant_response"],
        );
        let text = |v: &Value| {
            v.as_str()
                .filter(|s| !s.trim().is_empty())
                .map(String::from)
                .context("Missing reply field")
        };
        let turn = Turn {
            session_id: key(&[session]),
            turn_id: key(&[&text(id)?]),
            user: clean_prompt(&text(user)?),
            assistant: text(reply)?,
        };
        return Ok(Some((turn, None)));
    }
    let session = field(if grok { "sessionId" } else { "session_id" })?;
    let event = field(if grok {
        "hookEventName"
    } else if provider == "goose" {
        "event"
    } else {
        "hook_event_name"
    })?;
    let id = if provider == "vibe" {
        field("turn_id")?
    } else {
        ""
    };
    let path = run.join(key(&[provider, session, id]));
    if matches!(
        (provider, event),
        ("vibe", "pre_agent") | ("grok" | "trae" | "goose", "UserPromptSubmit")
    ) {
        if path.try_exists()? {
            fs::remove_file(&path)?;
        }
        let turn = Turn {
            session_id: key(&[session]),
            turn_id: if id.is_empty() {
                uuid::Uuid::new_v4().to_string()
            } else {
                key(&[id])
            },
            user: clean_prompt(field(if provider == "goose" {
                "message"
            } else {
                "prompt"
            })?),
            assistant: String::new(),
        };
        save(&path, &turn)?;
        return Ok(None);
    }
    if !path.try_exists()? {
        return Ok(None);
    }
    let response = match (provider, event) {
        ("goose", "Stop") => "last_assistant_message",
        ("vibe", "post_agent") => "response_text",
        ("grok", "Stop") if v["stopHookActive"] == false => "lastAssistantMessage",
        ("trae", "Stop") if v["stop_hook_active"] == false => "last_assistant_message",
        _ => {
            fs::remove_file(path)?;
            return Ok(None);
        }
    };
    let mut turn: Turn = load(&path)?;
    turn.assistant = field(response)?.into();
    Ok(Some((turn, Some(path))))
}
