use super::*;

#[derive(Deserialize)]
struct Event {
    #[serde(alias = "conversation_id")]
    session_id: String,
    generation_id: Option<String>,
    agent_id: Option<String>,
    agent_type: Option<String>,
    #[serde(flatten)]
    event: Kind,
}

#[derive(Deserialize)]
#[serde(tag = "hook_event_name")]
enum Kind {
    #[serde(alias = "BeforeAgent", alias = "beforeSubmitPrompt")]
    UserPromptSubmit {
        prompt: String,
    },
    Stop {
        stop_hook_active: bool,
        last_assistant_message: String,
    },
    QueryEnd {
        reason: String,
    },
    AfterAgent {
        prompt: String,
        prompt_response: String,
        stop_hook_active: bool,
    },
    #[serde(rename = "afterAgentResponse")]
    Response {
        text: String,
    },
    #[serde(rename = "stop")]
    Finished {
        status: String,
    },
}

fn clean_answer(text: String) -> String {
    if sensitive(&text) {
        "Sensitive content omitted.".into()
    } else {
        text
    }
}

// Stop can still be rejected by another Qoder hook. Wait for QueryEnd before committing.
pub(super) fn accept(provider: &str, run: &Path, bytes: &[u8]) -> Result<Option<(Turn, PathBuf)>> {
    let event: Event = serde_json::from_slice(bytes)?;
    if event.agent_id.is_some() || event.agent_type.is_some() || event.session_id.trim().is_empty()
    {
        return Ok(None);
    }
    let generation = event.generation_id.as_deref().unwrap_or_default();
    ensure!(
        provider != "agent" || !generation.trim().is_empty(),
        "Missing generation"
    );
    let path = run.join(key(&[provider, &event.session_id, generation]));
    if let Kind::UserPromptSubmit { prompt } = event.event {
        let turn = Turn {
            session_id: key(&[&event.session_id]),
            turn_id: if generation.is_empty() {
                uuid::Uuid::new_v4().to_string()
            } else {
                key(&[generation])
            },
            user: clean_prompt(&prompt),
            assistant: String::new(),
        };
        save(&path, &turn)?;
        return Ok(None);
    }
    if !path.try_exists()? {
        return Ok(None);
    }
    let mut turn: Turn = load(&path)?;
    let complete = match (provider, event.event) {
        (
            "qoder" | "qoder-cn",
            Kind::Stop {
                stop_hook_active: false,
                last_assistant_message,
            },
        ) => {
            turn.assistant = clean_answer(last_assistant_message);
            save(&path, &turn)?;
            return Ok(None);
        }
        ("qoder" | "qoder-cn", Kind::QueryEnd { reason }) => reason == "end_turn",
        ("agent", Kind::Response { text }) => {
            turn.assistant = clean_answer(text);
            save(&path, &turn)?;
            return Ok(None);
        }
        ("agent", Kind::Finished { status }) => status == "completed",
        (
            "gemini",
            Kind::AfterAgent {
                prompt,
                prompt_response,
                stop_hook_active: false,
            },
        ) => {
            turn.assistant = clean_answer(prompt_response);
            clean_prompt(&prompt) == turn.user
        }
        _ => false,
    };
    if complete && !turn.assistant.trim().is_empty() && !turn.user.is_empty() {
        return Ok(Some((turn, path)));
    }
    fs::remove_file(path)?;
    Ok(None)
}
