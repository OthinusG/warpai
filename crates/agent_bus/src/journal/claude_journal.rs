//! One instance per trusted launch. Never feed this parser terminal notifications.
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "hook_event_name")]
enum Hook {
    UserPromptSubmit {
        #[serde(alias = "turn_id")]
        prompt_id: String,
        prompt: String,
    },
    Stop {
        #[serde(alias = "turn_id")]
        prompt_id: String,
        last_assistant_message: String,
        stop_hook_active: bool,
    },
}

#[derive(Deserialize)]
struct Event {
    session_id: String,
    agent_id: Option<String>,
    agent_type: Option<String>,
    #[serde(flatten)]
    hook: Hook,
}

#[derive(Default, Deserialize, serde::Serialize)]
pub(super) struct HookRun {
    pub(super) pending: Option<(String, String)>,
}

impl HookRun {
    pub(super) fn accept(
        &mut self,
        session: &str,
        input: &[u8],
    ) -> Option<(String, String, String)> {
        if session.is_empty() || input.len() > 1024 * 1024 {
            return None;
        }
        let event: Event = serde_json::from_slice(input).ok()?;
        if event.session_id != session || event.agent_id.is_some() || event.agent_type.is_some() {
            return None;
        }
        match event.hook {
            Hook::UserPromptSubmit { prompt_id, prompt } => {
                self.pending = (!prompt_id.is_empty() && !prompt.trim().is_empty())
                    .then_some((prompt_id, prompt));
                None
            }
            Hook::Stop {
                prompt_id,
                last_assistant_message,
                stop_hook_active,
            } => {
                let (id, _) = self.pending.as_ref()?;
                if stop_hook_active || id != &prompt_id || last_assistant_message.trim().is_empty()
                {
                    return None;
                }
                let (id, prompt) = self.pending.take()?;
                Some((id, prompt, last_assistant_message))
            }
        }
    }
}

#[test]
fn pair_only_top_level_completions_from_the_bound_session() {
    let mut run = HookRun::default();
    for id in ["a", "b"] {
        let submit = serde_json::json!({
            "hook_event_name":"UserPromptSubmit", "session_id":"s", "prompt_id":id,
            "prompt":"question", "transcript_path":"../../untrusted"
        });
        let stop = serde_json::json!({
            "hook_event_name":"Stop","session_id":"s","prompt_id":id,
            "last_assistant_message":"reply","stop_hook_active":false,
            "tool_input":"excluded"
        });
        let mut send = |event: &serde_json::Value| run.accept("s", event.to_string().as_bytes());
        assert!(send(&stop).is_none());
        assert!(send(&submit).is_none());
        for (key, value) in [
            ("prompt_id", serde_json::json!("other")),
            ("session_id", serde_json::json!("foreign")),
            ("agent_id", serde_json::json!("nested")),
            ("stop_hook_active", serde_json::json!(true)),
            ("hook_event_name", serde_json::json!("SessionEnd")),
        ] {
            let mut wrong = stop.clone();
            wrong[key] = value;
            assert!(send(&wrong).is_none());
        }
        assert_eq!(
            send(&stop),
            Some((id.into(), "question".into(), "reply".into()))
        );
        assert!(send(&stop).is_none());
    }
}
