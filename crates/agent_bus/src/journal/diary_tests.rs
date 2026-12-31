use super::*;

#[test]
fn only_authorized_prior_days_publish_once_and_retry_without_losing_the_overview() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let state = directory(root, ".journal")?;
    change_consent(&state, true)?;
    let generation = current_generation(&state).unwrap();
    let launch = Launch {
        generation: generation.clone(),
        provider: "pi".into(),
        project: "excluded-project".into(),
    };
    let at: DateTime<FixedOffset> = "2026-12-01T19:45:00+08:00".parse()?;
    let today = at.date_naive().succ_opt().unwrap();
    for (id, date) in [("first", at), ("second", at + chrono::Duration::days(1))] {
        enqueue(
            &state,
            &launch,
            Turn {
                session_id: "session".into(),
                turn_id: id.into(),
                user: id.into(),
                assistant: "answer".into(),
            },
            date,
        )?;
    }
    reconcile(root, &state)?;
    let diary = root.join("Diary/2026/12/2026-12-01.md");
    let offline = fs::read(&diary)?;
    assert!(generate(root, &state, today, |_, _| unreachable!()).is_err());
    let allow = || {
        save(
            &state.join("diary-grant"),
            &Grant {
                generation: generation.clone(),
                id: uuid::Uuid::new_v4(),
                executable: "fixture".into(),
            },
        )
    };
    allow()?;
    assert!(generate(root, &state, today, |_, _| anyhow::bail!("unavailable")).is_err());
    assert!(generate(root, &state, today, |_, _| {
        configure(&state, false)?;
        Ok("revoked".into())
    })
    .is_err());
    assert_eq!(fs::read(&diary)?, offline);
    allow()?;
    generate(root, &state, today, |_, prompt| {
        assert!(prompt.contains("first"));
        assert!(
            !prompt.contains("second")
                && !prompt.contains("excluded-project")
                && !prompt.contains("session_id")
        );
        Ok("Summary of work".into())
    })?;
    let result = fs::read_to_string(&diary)?;
    assert!(result.contains("Summary of work") && result.contains("pi_2026-12-01.md"));
    generate(root, &state, today, |_, _| unreachable!())?;
    enqueue(
        &state,
        &launch,
        Turn {
            session_id: "session".into(),
            turn_id: "late".into(),
            user: "late question".into(),
            assistant: "late response".into(),
        },
        at + chrono::Duration::minutes(1),
    )?;
    reconcile(root, &state)?;
    generate(root, &state, today, |_, prompt| {
        assert!(prompt.contains("late response"));
        Ok("Revised diary".into())
    })?;
    assert!(fs::read_to_string(&diary)?.contains("Revised diary"));
    fs::write(&diary, "Personal edits")?;
    enqueue(
        &state,
        &launch,
        Turn {
            session_id: "session".into(),
            turn_id: "edit".into(),
            user: "another".into(),
            assistant: "answer".into(),
        },
        at + chrono::Duration::minutes(2),
    )?;
    assert!(reconcile(root, &state).is_err());
    assert_eq!(fs::read_to_string(&diary)?, "Personal edits");
    Ok(())
}

#[cfg(unix)]
#[test]
fn diary_process_uses_stdin_without_tools_history_or_nested_hooks() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let executable = dir.path().join("fixture claude");
    fs::write(
        &executable,
        r#"#!/bin/sh
set -eu
test "$1" = -p
test "$2" = --bare
test "$3" = --tools
test -z "$4"
test "$5" = --strict-mcp-config
test "$6" = --mcp-config
test "$7" = '{"mcpServers":{}}'
test "$8" = --no-session-persistence
test "$9" = --output-format
test "${10}" = text
test "$#" = 10
test -z "${WARPAI_JOURNAL_RUN:-}"
test -z "${WARPAI_JOURNAL_BIN:-}"
test "$(cat)" = "redacted fixture"
printf 'generated entry'
"#,
    )?;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700))?;
    assert_eq!(claude(&executable, "redacted fixture")?, "generated entry");
    assert!(claude(&executable, "unexpected").is_err());
    Ok(())
}
