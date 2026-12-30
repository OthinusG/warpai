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
    for agent in enum_iterator::all::<CLIAgent>().filter(|a| *a != CLIAgent::Unknown) {
        let launch = Launch {
            generation: "fixture".into(),
            provider: agent.command_prefix().into(),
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
