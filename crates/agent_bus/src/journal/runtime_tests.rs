use super::*;

fn turn(id: &str) -> Turn {
    Turn {
        session_id: "session".into(),
        turn_id: id.into(),
        user: "<environment_context>hidden</environment_context><USER_REQUEST>hello</USER_REQUEST>"
            .into(),
        assistant: "response".into(),
    }
}

#[test]
fn registry_turns_recover_and_deduplicate_across_dates() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let state = directory(root, ".journal")?;
    let at = super::super::tests::pair("turn").at;
    let mut count = 0;
    for aliases in PROGRAMS {
        let launch = Launch {
            generation: "fixture".into(),
            provider: aliases[0].into(),
            project: "project".into(),
        };
        enqueue(&state, &launch, turn("1"), at)?;
        reconcile(root, &state)?;
        enqueue(&state, &launch, turn("1"), at + chrono::Duration::days(1))?;
        enqueue(&state, &launch, turn("2"), at)?;
        reconcile(root, &state)?;
        let file = root.join(format!("Journal/2026/12/{}_2026-12-28.md", launch.provider));
        let body = fs::read_to_string(file)?;
        assert_eq!(body.matches("**User**").count(), 2);
        assert!(body.contains("hello"));
        assert!(!body.contains("hidden"));
        count += 1;
    }
    let diary = fs::read_to_string(root.join("Diary/2026/12/2026-12-28.md"))?;
    let briefs: Vec<serde_json::Value> = load(&state.join("diary-brief/2026-12-28.json"))?;
    assert_eq!(briefs.len(), count);
    assert_eq!(briefs[0]["first_user"], "hello");
    assert_eq!(diary.matches("2 turns").count(), count);
    assert!(diary.contains("../../../Journal/2026/12/codex_2026-12-28.md#"));
    assert!(!root.join("Diary/2026/12/2026-12-29.md").exists());
    Ok(())
}

#[test]
fn rejects_extra_fields_and_preserves_edits_and_pending_work() -> Result<()> {
    assert!(serde_json::from_str::<Turn>(
        r#"{"session_id":"s","turn_id":"t","user":"q","assistant":"a","tool":"excluded"}"#
    )
    .is_err());
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let state = directory(root, ".journal")?;
    let at = super::super::tests::pair("turn").at;
    let launch = Launch {
        generation: "fixture".into(),
        provider: "codex".into(),
        project: "project".into(),
    };
    let mut input = turn("1");
    input.assistant = "authorization: <synthetic>".into();
    enqueue(&state, &launch, input, at)?;
    let inbox = state.join("sanitized-inbox");
    let pending = fs::read_dir(&inbox)?.next().unwrap()?.path();
    assert!(!fs::read_to_string(pending)?.contains("synthetic"));
    reconcile(root, &state)?;
    let path = root.join("Journal/2026/12/codex_2026-12-28.md");
    let original = fs::read(&path)?;
    fs::write(&path, "manual edit")?;
    enqueue(&state, &launch, turn("2"), at)?;
    assert!(reconcile(root, &state).is_err());
    assert_eq!(fs::read_to_string(&path)?, "manual edit");
    assert_eq!(fs::read_dir(&inbox)?.count(), 1);
    fs::write(&path, original)?;
    reconcile(root, &state)?;
    assert_eq!(fs::read_dir(inbox)?.count(), 0);
    Ok(())
}

#[test]
fn retries_interrupted_publication_before_new_turns() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let state = directory(root, ".journal")?;
    let at = super::super::tests::pair("turn").at;
    let launch = Launch {
        generation: "fixture".into(),
        provider: "codex".into(),
        project: "project".into(),
    };
    enqueue(&state, &launch, turn("first"), at)?;
    // Fail after publishing the source but before writing the diary.
    fs::write(root.join("Diary"), "conflict")?;
    assert!(reconcile(root, &state).is_err());
    assert!(state.join("publishing").exists());
    enqueue(&state, &launch, turn("second"), at)?;
    fs::remove_file(root.join("Diary"))?;
    reconcile(root, &state)?;
    let diary = fs::read_to_string(root.join("Diary/2026/12/2026-12-28.md"))?;
    assert!(diary.contains("2 turns"));
    assert!(!state.join("publishing").exists());
    Ok(())
}

#[test]
fn codex_turn_id_pairs_only_top_level_events() {
    let mut run = HookRun::default();
    let submit = br#"{"session_id":"s","turn_id":"1","hook_event_name":"UserPromptSubmit","prompt":"question"}"#;
    let nested = br#"{"session_id":"s","turn_id":"1","hook_event_name":"Stop","agent_id":"child","last_assistant_message":"ignore","stop_hook_active":false}"#;
    let stop = br#"{"session_id":"s","turn_id":"1","hook_event_name":"Stop","last_assistant_message":"answer","stop_hook_active":false}"#;
    assert!(run.accept("s", submit).is_none());
    assert!(run.accept("s", nested).is_none());
    assert_eq!(
        run.accept("s", stop),
        Some(("1".into(), "question".into(), "answer".into()))
    );
}

#[test]
fn qoder_commits_only_after_successful_query_end() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let send = |event: serde_json::Value| {
        staged::accept("qoder", dir.path(), &serde_json::to_vec(&event)?)
    };
    let submit =
        serde_json::json!({"session_id":"s","hook_event_name":"UserPromptSubmit","prompt":"hello"});
    let stop = serde_json::json!({"session_id":"s","hook_event_name":"Stop","stop_hook_active":false,"last_assistant_message":"reply"});
    let end =
        serde_json::json!({"session_id":"s","hook_event_name":"QueryEnd","reason":"end_turn"});
    assert!(send(submit.clone())?.is_none());
    assert!(send(stop.clone())?.is_none());
    assert!(send(
        serde_json::json!({"session_id":"s","hook_event_name":"QueryEnd","reason":"abort"})
    )?
    .is_none());
    assert!(send(end.clone())?.is_none());
    assert!(send(submit)?.is_none());
    assert!(send(stop)?.is_none());
    let (turn, path) = send(end.clone())?.unwrap();
    assert_eq!(turn.user, "hello");
    assert_eq!(turn.assistant, "reply");
    assert_eq!(send(end.clone())?.unwrap().0.turn_id, turn.turn_id);
    fs::remove_file(path)?;
    assert!(send(end)?.is_none());
    Ok(())
}

#[test]
fn revocation_fences_a_live_run_across_reenable() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let state = directory(root, ".journal")?;
    change_consent(&state, true)?;
    let name = "run-test";
    let run = directory(&state, name)?;
    let active = File::create(run.join("active"))?;
    active.lock()?;
    let launch = Launch {
        generation: current_generation(&state).unwrap(),
        provider: "codex".into(),
        project: "fixture".into(),
    };
    save(&run.join("launch"), &launch)?;
    let submit = br#"{"session_id":"s","turn_id":"a","hook_event_name":"UserPromptSubmit","prompt":"hello"}"#;
    hook(root, &state, name, submit)?;
    assert!(run.join(key(&["a"])).exists());
    change_consent(&state, false)?;
    assert!(!run.join(key(&["a"])).exists());
    change_consent(&state, true)?;
    assert_ne!(current_generation(&state), Some(launch.generation));
    hook(root, &state, name, submit)?;
    assert!(!run.join(key(&["a"])).exists());
    drop(active);
    assert!(hook(root, &state, name, submit).is_err());
    Ok(())
}

#[test]
fn cursor_and_gemini_require_a_matching_completion() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let send = |provider, event: serde_json::Value| {
        staged::accept(provider, temp.path(), &serde_json::to_vec(&event)?)
    };
    send(
        "agent",
        serde_json::json!({"conversation_id":"s","generation_id":"1","hook_event_name":"beforeSubmitPrompt","prompt":"hello"}),
    )?;
    send(
        "agent",
        serde_json::json!({"conversation_id":"s","generation_id":"1","hook_event_name":"afterAgentResponse","text":"reply"}),
    )?;
    for id in ["2", "1"] {
        let result = send(
            "agent",
            serde_json::json!({"conversation_id":"s","generation_id":id,"hook_event_name":"stop","status":"completed"}),
        )?;
        assert_eq!(result.is_some(), id == "1");
    }
    for prompt in ["other", "hello"] {
        send(
            "gemini",
            serde_json::json!({"session_id":"s","hook_event_name":"BeforeAgent","prompt":"hello"}),
        )?;
        let result = send(
            "gemini",
            serde_json::json!({"session_id":"s","hook_event_name":"AfterAgent","prompt":prompt,"prompt_response":"answer","stop_hook_active":false}),
        )?;
        assert_eq!(result.is_some(), prompt == "hello");
    }
    Ok(())
}

#[test]
fn antigravity_reads_only_new_visible_content_and_rejects_path_escape() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    let run = directory(home, "run-test")?;
    let id = uuid::Uuid::new_v4().to_string();
    let logs = home
        .join(".gemini/antigravity-cli/brain")
        .join(&id)
        .join(".system_generated/logs");
    fs::create_dir_all(&logs)?;
    let path = logs.join("transcript.jsonl");
    fs::write(&path, "unparseable history\n")?;
    let start = |session: &str| {
        serde_json::json!({
            "conversationId":session,"lastUserInput":"question","hookEventName":"PreInvocation",
            "invocationNum":0,"initialNumSteps":12,"transcriptPath":"ignored"
        })
        .to_string()
    };
    assert!(antigravity::accept(home, &run, start("../").as_bytes()).is_err());
    antigravity::accept(home, &run, start(&id).as_bytes())?;
    let mut file = File::options().append(true).open(&path)?;
    writeln!(
        file,
        "{}",
        serde_json::json!({"source":"MODEL","type":"THOUGHT","content":"excluded"})
    )?;
    writeln!(
        file,
        "{}",
        serde_json::json!({"source":"MODEL","type":"PLANNER_RESPONSE","content":"answer"})
    )?;
    let stop = |idle| {
        serde_json::json!({
            "conversationId":id,"lastUserInput":"question","hookEventName":"Stop",
            "terminationReason":"NO_TOOL_CALL","fullyIdle":idle,"continuationActive":false
        })
        .to_string()
    };
    assert!(antigravity::accept(home, &run, stop(false).as_bytes())?.is_none());
    let (turn, _) = antigravity::accept(home, &run, stop(true).as_bytes())?.unwrap();
    assert_eq!(turn.assistant, "answer");
    assert_eq!(turn.turn_id, "12");
    Ok(())
}

#[test]
fn guest_route_consent_and_outputs_are_independent() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let local = temp.path();
    let ssh = directory(local, "ssh")?;
    let wsl = directory(local, "wsl")?;
    let ssh_state = directory(&ssh, ".journal")?;
    let wsl_state = directory(&wsl, ".journal")?;
    change_consent(&ssh_state, true)?;
    assert!(current_generation(&wsl_state).is_none());
    assert!(current_generation(&local.join(".journal")).is_none());
    change_consent(&wsl_state, true)?;
    assert_ne!(
        current_generation(&ssh_state),
        current_generation(&wsl_state)
    );
    for (root, state) in [(&ssh, &ssh_state), (&wsl, &wsl_state)] {
        let launch = Launch {
            generation: current_generation(state).unwrap(),
            provider: "codex".into(),
            project: "workspace".into(),
        };
        enqueue(
            state,
            &launch,
            turn("same"),
            super::super::tests::pair("t").at,
        )?;
        reconcile(root, state)?;
        assert!(root.join("Journal/2026/12/codex_2026-12-28.md").is_file());
    }
    change_consent(&ssh_state, false)?;
    assert!(current_generation(&wsl_state).is_some());
    Ok(())
}

#[test]
fn paired_hooks_keep_only_the_current_root_reply() -> Result<()> {
    use serde_json::json;
    let dir = tempfile::tempdir()?;
    let run = dir.path();
    for (provider, start, stop) in [
        (
            "goose",
            json!({"event":"UserPromptSubmit","session_id":"s","message":"question"}),
            json!({"event":"Stop","session_id":"s","last_assistant_message":"answer"}),
        ),
        (
            "trae",
            json!({"hook_event_name":"UserPromptSubmit","session_id":"s","prompt":"question"}),
            json!({"hook_event_name":"Stop","session_id":"s","stop_hook_active":false,"last_assistant_message":"answer"}),
        ),
        (
            "grok",
            json!({"hookEventName":"UserPromptSubmit","sessionId":"s","prompt":"question"}),
            json!({"hookEventName":"Stop","sessionId":"s","stopHookActive":false,"lastAssistantMessage":"answer"}),
        ),
        (
            "vibe",
            json!({"hook_event_name":"pre_agent","session_id":"s","turn_id":"1","prompt":"question"}),
            json!({"hook_event_name":"post_agent","session_id":"s","turn_id":"1","response_text":"answer"}),
        ),
    ] {
        let accept =
            |v: &serde_json::Value| direct::accept(provider, run, v.to_string().as_bytes());
        assert!(accept(&stop)?.is_none());
        assert!(accept(&start)?.is_none());
        let mut child = stop.clone();
        child["parent_session_id"] = json!("root");
        assert!(accept(&child)?.is_none());
        let mut other = stop.clone();
        other[if provider == "grok" {
            "sessionId"
        } else {
            "session_id"
        }] = json!("other");
        assert!(accept(&other)?.is_none());
        let (pair, path) = accept(&stop)?.unwrap();
        assert_eq!(
            (pair.user.as_str(), pair.assistant.as_str()),
            ("question", "answer")
        );
        fs::remove_file(path.unwrap())?;
        assert!(accept(&stop)?.is_none());
    }
    Ok(())
}

#[test]
fn hermes_accepts_only_cli_replies_without_history() -> Result<()> {
    use serde_json::json;
    let dir = tempfile::tempdir()?;
    let mut event = json!({"hook_event_name":"post_llm_call","session_id":"s","extra":{"platform":"cli","task_id":"t","turn_id":"turn","user_message":"question","assistant_response":"answer","conversation_history":["private"]}});
    let (pair, path) = direct::accept("hermes", dir.path(), &serde_json::to_vec(&event)?)?.unwrap();
    assert!(path.is_none());
    assert_eq!(
        (pair.user.as_str(), pair.assistant.as_str()),
        ("question", "answer")
    );
    event["extra"]["platform"] = json!("subagent");
    assert!(direct::accept("hermes", dir.path(), &serde_json::to_vec(&event)?)?.is_none());
    Ok(())
}

#[test]
fn bounded_sources_ignore_history_nested_replies_and_unrelated_files() -> Result<()> {
    use serde_json::json;
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    for (provider, relative) in [
        ("droid", ".factory/sessions/project/s.jsonl"),
        ("commandcode", ".commandcode/projects/project/s.jsonl"),
        ("copilot", ".copilot/session-state/s/events.jsonl"),
    ] {
        let path = home.join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut log = File::create(&path)?;
        writeln!(log, "invalid historical content")?;
        let start = match provider {
            "copilot" => json!({"sessionId":"s","prompt":"question"}),
            "commandcode" => {
                json!({"hook_event_name":"SessionStart","session_id":"s","transcript_path":path})
            }
            _ => {
                json!({"hook_event_name":"UserPromptSubmit","session_id":"s","message_id":"id","transcript_path":path,"prompt":"question"})
            }
        };
        let mut stop = start.clone();
        if provider == "copilot" {
            stop = json!({"sessionId":"s","stopReason":"end_turn"});
        } else {
            stop["hook_event_name"] = json!("Stop");
        }
        let accept =
            |e: &serde_json::Value| suffix::accept(home, provider, home, e.to_string().as_bytes());
        assert!(accept(&start)?.is_none());
        assert!(accept(&stop)?.is_none());
        if provider == "copilot" {
            writeln!(
                log,
                r#"{{"type":"assistant.message","data":{{"content":"answer"}}}}"#
            )?;
            writeln!(
                log,
                r#"{{"type":"assistant.message","data":{{"parentToolCallId":"child","content":"excluded"}}}}"#
            )?;
        } else {
            writeln!(
                log,
                r#"{{"type":"message","message":{{"role":"user","content":"question"}}}}"#
            )?;
            writeln!(
                log,
                r#"{{"type":"message","message":{{"role":"assistant","content":[{{"type":"thinking","text":"excluded"}},{{"type":"text","text":"answer"}}]}}}}"#
            )?;
            let mut invalid = stop.clone();
            invalid["transcript_path"] = json!(home.join("s.jsonl"));
            assert!(accept(&invalid).is_err());
        }
        let (pair, _) = accept(&stop)?.unwrap();
        assert_eq!(
            (pair.user.as_str(), pair.assistant.as_str()),
            ("question", "answer")
        );
        writeln!(log, r#"{{"sessionId":"different"}}"#)?;
        assert!(accept(&stop).is_err());
    }
    Ok(())
}
