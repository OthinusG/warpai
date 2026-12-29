use super::*;

fn file_attachment(root: &Path, state: &Path) -> (Companion, ManagedFence) {
    let mut companion = Companion::new(state).unwrap();
    let managed_response::Result::Initialized(init) = result(companion.handle(request(
        managed_request::Operation::Initialize(ManagedInitialize {
            protocol_major: PROTOCOL_MAJOR,
        }),
    ))) else {
        panic!("Initialize")
    };
    let managed_response::Result::ProjectOpened(opened) = result(companion.handle(request(
        managed_request::Operation::ProjectOpen(ProjectOpen {
            fence: init.fence,
            root: root.to_str().unwrap().into(),
        }),
    ))) else {
        panic!("Project open")
    };
    (companion, opened.fence.unwrap())
}

#[test]
fn project_files_stage_content_and_refuse_changed_original_or_wrong_upload() {
    use sha2::{Digest, Sha256};
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("notes.md"), b"original").unwrap();
    let (mut companion, fence) = file_attachment(root.path(), &state.path().join("private"));
    let query = |action, path: &str| ProjectFilesRequest {
        fence: Some(fence.clone()),
        query_generation: 4,
        action: action as i32,
        path: path.into(),
        ..Default::default()
    };
    let managed_response::Result::ProjectFiles(read) = result(companion.handle(request(
        managed_request::Operation::ProjectFiles(query(
            ProjectFileAction::ProjectFilePrepareRead,
            "notes.md",
        )),
    ))) else {
        panic!("Read snapshot")
    };
    assert_eq!(std::fs::read(&read.transfer_path).unwrap(), b"original");
    assert_eq!(read.sha256, format!("{:x}", Sha256::digest(b"original")));
    let mut prepare = query(ProjectFileAction::ProjectFilePrepareWrite, "notes.md");
    prepare.expected_hash = read.sha256;
    let managed_response::Result::ProjectFiles(write) =
        result(companion.handle(request(managed_request::Operation::ProjectFiles(prepare))))
    else {
        panic!("Write staging")
    };
    std::fs::write(&write.transfer_path, b"edited").unwrap();
    let mut commit = query(ProjectFileAction::ProjectFileCommitWrite, "notes.md");
    commit.transfer_id = write.transfer_id;
    commit.expected_hash = format!("{:x}", Sha256::digest(b"wrong-upload"));
    assert!(
        matches!(result(companion.handle(request(managed_request::Operation::ProjectFiles(commit.clone())))), managed_response::Result::Error(ManagedError { code }) if code == ManagedErrorCode::ManagedConflict as i32)
    );
    assert_eq!(
        std::fs::read(root.path().join("notes.md")).unwrap(),
        b"original"
    );
    std::fs::write(root.path().join("notes.md"), b"external edit").unwrap();
    commit.expected_hash = format!("{:x}", Sha256::digest(b"edited"));
    assert!(
        matches!(result(companion.handle(request(managed_request::Operation::ProjectFiles(commit.clone())))), managed_response::Result::Error(ManagedError { code }) if code == ManagedErrorCode::ManagedConflict as i32)
    );
    std::fs::write(root.path().join("notes.md"), b"original").unwrap();
    assert!(matches!(
        result(companion.handle(request(managed_request::Operation::ProjectFiles(commit)))),
        managed_response::Result::ProjectFiles(_)
    ));
    assert_eq!(
        std::fs::read(root.path().join("notes.md")).unwrap(),
        b"edited"
    );
    assert!(!Path::new(&write.transfer_path).exists());
    drop(companion);
    assert!(!Path::new(&read.transfer_path).exists());
}

#[test]
fn project_file_tree_and_mutations_are_root_scoped() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence) = file_attachment(root.path(), &state.path().join("private"));
    let query = |action, path: &str| ProjectFilesRequest {
        fence: Some(fence.clone()),
        action: action as i32,
        path: path.into(),
        ..Default::default()
    };
    for path in ["../outside", "/outside", "a\ncommand"] {
        assert!(matches!(
            result(
                companion.handle(request(managed_request::Operation::ProjectFiles(query(
                    ProjectFileAction::ProjectFileCreate,
                    path
                ))))
            ),
            managed_response::Result::Error(_)
        ));
    }
    assert!(matches!(
        result(
            companion.handle(request(managed_request::Operation::ProjectFiles(query(
                ProjectFileAction::ProjectDirectoryCreate,
                "data 多语言"
            ))))
        ),
        managed_response::Result::ProjectFiles(_)
    ));
    assert!(matches!(
        result(
            companion.handle(request(managed_request::Operation::ProjectFiles(query(
                ProjectFileAction::ProjectFileCreate,
                "data 多语言/a.txt"
            ))))
        ),
        managed_response::Result::ProjectFiles(_)
    ));
    let managed_response::Result::ProjectFiles(list) = result(companion.handle(request(
        managed_request::Operation::ProjectFiles(query(ProjectFileAction::ProjectFileList, "")),
    ))) else {
        panic!("Tree")
    };
    assert_eq!(list.snapshot.unwrap().entries[0].subtree_metadata.len(), 1);
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("escape")).unwrap();
        assert!(matches!(
            result(
                companion.handle(request(managed_request::Operation::ProjectFiles(query(
                    ProjectFileAction::ProjectFileCreate,
                    "escape/a.txt"
                ))))
            ),
            managed_response::Result::Error(_)
        ));
        assert!(!outside.path().join("a.txt").exists());
    }
    assert!(matches!(
        result(
            companion.handle(request(managed_request::Operation::ProjectFiles(query(
                ProjectFileAction::ProjectFileDelete,
                "data 多语言"
            ))))
        ),
        managed_response::Result::ProjectFiles(_)
    ));
    assert!(!root.path().join("data 多语言").exists());
}

fn request(operation: managed_request::Operation) -> ClientMessage {
    ClientMessage {
        request_id: Uuid::new_v4().to_string(),
        message: Some(client_message::Message::Managed(ManagedRequest {
            operation: Some(operation),
        })),
    }
}

fn result(reply: ServerMessage) -> managed_response::Result {
    let Some(server_message::Message::Managed(reply)) = reply.message else {
        panic!("Expected managed reply")
    };
    reply.result.unwrap()
}

#[test]
fn companion_opens_native_project_and_fences_every_attachment() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut companion = Companion::new(&state.path().join("companion-state")).unwrap();
    let init = || {
        request(managed_request::Operation::Initialize(ManagedInitialize {
            protocol_major: PROTOCOL_MAJOR,
        }))
    };
    let managed_response::Result::Initialized(initialized) = result(companion.handle(init()))
    else {
        panic!("Expected handshake")
    };
    assert_eq!(
        initialized.capabilities,
        [
            "project_open",
            "managed_agent",
            #[cfg(feature = "wsl_companion")]
            "managed_launch_cwd",
            "project_tasks",
            "context_resources",
            "structured_task_messages",
            "execution_threads",
            "project_memory", "shared_memory_v1", "shared_memory_v2", "memory_management_v1", "project_supervision", "handoff_briefs_v1", "followup_reconcile",
            "project_mcp",
            #[cfg(not(feature = "wsl_companion"))]
            "native_mcp_setup",
            "project_files",
            #[cfg(feature = "wsl_companion")]
            "project_file_chunks",
            "native_screen_activity",
            "project_git_review",
            "worktree_collaboration",
            "worktree_orchestration",
        ]
    );
    let mut fence = initialized.fence.unwrap();
    assert!(matches!(
        result(companion.handle(init())),
        managed_response::Result::Error(_)
    ));
    let managed_response::Result::ProjectOpened(opened) = result(companion.handle(request(
        managed_request::Operation::ProjectOpen(ProjectOpen {
            fence: Some(fence.clone()),
            root: root.path().to_str().unwrap().into(),
        }),
    ))) else {
        panic!("Expected project")
    };
    assert_eq!(
        Path::new(&opened.canonical_root),
        root.path().canonicalize().unwrap()
    );
    fence = opened.fence.unwrap();
    let legacy = ClientMessage {
        request_id: Uuid::new_v4().to_string(),
        message: Some(client_message::Message::RunCommand(RunCommandRequest {
            command: "must-never-execute".into(),
            ..Default::default()
        })),
    };
    assert!(
        matches!(result(companion.handle(legacy)), managed_response::Result::Error(ManagedError { code })
        if code == i32::from(ManagedErrorCode::ManagedFeatureUnavailable))
    );
    let malformed = ClientMessage {
        request_id: "\u{1b}[untrusted".into(),
        message: None,
    };
    assert!(companion.handle(malformed).request_id.is_empty());
    #[cfg(unix)]
    {
        let renamed = root.path().with_extension("replaced");
        std::fs::rename(root.path(), &renamed).unwrap();
        std::fs::create_dir(root.path()).unwrap();
        assert!(
            matches!(result(companion.handle(request(managed_request::Operation::ProjectTasks(ProjectTasksRequest { fence: Some(fence), query_generation: 1, command_json: serde_json::to_vec(&TaskCommand::Panel(crate::transport::PanelQuery::default())).unwrap() })))), managed_response::Result::Error(ManagedError { code })
            if code == i32::from(ManagedErrorCode::ManagedStaleAttachment))
        );
        std::fs::remove_dir(renamed).unwrap();
    }
}

#[test]
fn ssh_route_hides_wsl_capabilities_and_rejects_guest_binding() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut companion = Companion::new(&state.path().join("remote-data")).unwrap();
    companion.route = Some(Route::Ssh);
    companion.account_guardian = Some(Uuid::new_v4());
    let managed_response::Result::Initialized(initialized) = result(companion.handle(request(
        managed_request::Operation::Initialize(ManagedInitialize {
            protocol_major: PROTOCOL_MAJOR,
        }),
    ))) else {
        panic!("Expected handshake")
    };
    assert!(!initialized
        .capabilities
        .iter()
        .any(|cap| cap == "managed_launch_cwd" || cap == "project_file_chunks"));
    let managed_response::Result::ProjectOpened(opened) = result(companion.handle(request(
        managed_request::Operation::ProjectOpen(ProjectOpen {
            fence: initialized.fence,
            root: root.path().to_str().unwrap().into(),
        }),
    ))) else {
        panic!("Expected project")
    };
    let fence = opened.fence.unwrap();
    let bind = |fence| {
        request(managed_request::Operation::GuestMcpBind(GuestMcpBind {
            fence: Some(fence),
            agent_pid: std::process::id(),
            program: "codex".into(),
        }))
    };
    assert!(matches!(
        result(companion.handle(bind(fence.clone()))),
        managed_response::Result::Error(ManagedError { code })
            if code == i32::from(ManagedErrorCode::ManagedFeatureUnavailable)
    ));
    companion.account_guardian = None;
    assert!(matches!(
        result(companion.handle(bind(fence))),
        managed_response::Result::Error(ManagedError { code })
            if code == i32::from(ManagedErrorCode::ManagedPermissionDenied)
    ));
}

#[test]
fn project_tasks_require_current_native_project_before_any_store_access() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let directory = state.path().join("remote-data");
    let mut companion = Companion::new(&directory).unwrap();
    let managed_response::Result::Initialized(initialized) = result(companion.handle(request(
        managed_request::Operation::Initialize(ManagedInitialize {
            protocol_major: PROTOCOL_MAJOR,
        }),
    ))) else {
        panic!("Handshake required")
    };
    let managed_response::Result::ProjectOpened(opened) = result(companion.handle(request(
        managed_request::Operation::ProjectOpen(ProjectOpen {
            fence: initialized.fence,
            root: root.path().to_str().unwrap().into(),
        }),
    ))) else {
        panic!("Project required")
    };
    let fence = opened.fence.unwrap();
    let mut stale = fence.clone();
    stale.connection_id = Uuid::new_v4().to_string();
    let command_json =
        serde_json::to_vec(&TaskCommand::Panel(crate::transport::PanelQuery::default())).unwrap();
    let mut query = ProjectTasksRequest {
        fence: Some(stale),
        query_generation: 9,
        command_json,
    };
    assert!(
        matches!(result(companion.handle(request(managed_request::Operation::ProjectTasks(query.clone())))), managed_response::Result::Error(ManagedError { code }) if code == ManagedErrorCode::ManagedStaleAttachment as i32)
    );
    assert!(!directory.join("projects").exists());
    query.fence = Some(fence);
    assert!(matches!(
        result(
            companion.handle(request(managed_request::Operation::ProjectTasks(
                query.clone()
            )))
        ),
        managed_response::Result::ProjectTasks(_)
    ));
    let selected = root.path().join("selected");
    std::fs::create_dir(&selected).unwrap();
    let managed_response::Result::ProjectOpened(next) = result(companion.handle(request(
        managed_request::Operation::ProjectOpen(ProjectOpen {
            fence: Some(ManagedFence {
                project_id: String::new(),
                ..companion.fence.clone()
            }),
            root: selected.to_str().unwrap().into(),
        }),
    ))) else {
        panic!("New project required")
    };
    std::fs::rename(&selected, root.path().join("moved")).unwrap();
    std::fs::create_dir(&selected).unwrap();
    query.fence = next.fence;
    assert!(
        matches!(result(companion.handle(request(managed_request::Operation::ProjectTasks(query)))), managed_response::Result::Error(ManagedError { code }) if code == ManagedErrorCode::ManagedStaleAttachment as i32)
    );
}

#[cfg(unix)]
#[test]
fn guarded_run_survives_connection_loss_behind_one_writer_attachment() {
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence) = file_attachment(root.path(), &state.path().join("private"));
    companion.account_guardian = Some(Uuid::parse_str(&fence.service_id).unwrap());
    let mut next = fence.clone();
    next.connection_id = Uuid::new_v4().to_string();
    let label_only = TerminalLaunch {
        fence: Some(fence.clone()),
        session_id: Uuid::new_v4().to_string(),
        executable: "/bin/sh".into(),
        arguments: Vec::new(),
        columns: 80,
        rows: 24,
        agent_program: None,
        working_directory: None,
        guarded: false,
        label: Some("legacy-label".into()),
        session_kind: None,
    };
    assert!(matches!(
        result(companion.handle(request(managed_request::Operation::TerminalLaunch(
            label_only
        )))),
        managed_response::Result::Error(ManagedError { code })
            if code == ManagedErrorCode::ManagedInvalidInput as i32
    ));
    let launch = TerminalLaunch {
        fence: Some(fence.clone()),
        session_id: Uuid::new_v4().to_string(),
        executable: "/bin/sh".into(),
        arguments: vec![
            "-c".into(),
            "while IFS= read -r line; do printf 'ECHO=%s\\n' \"$line\"; done".into(),
        ],
        columns: 80,
        rows: 24,
        agent_program: None,
        working_directory: None,
        guarded: true,
        label: Some("guarded-test".into()),
        session_kind: Some(TerminalSessionKind::Shell as i32),
    };
    let managed_response::Result::TerminalState(launched) = result(companion.handle(request(
        managed_request::Operation::TerminalLaunch(launch.clone()),
    ))) else {
        panic!("Guarded launch required")
    };
    let mut changed_kind = launch;
    changed_kind.session_kind = Some(TerminalSessionKind::Command as i32);
    assert!(matches!(
        result(companion.handle(request(managed_request::Operation::TerminalLaunch(
            changed_kind
        )))),
        managed_response::Result::Error(ManagedError { code })
            if code == ManagedErrorCode::ManagedConflict as i32
    ));
    assert_eq!(launched.guarded, Some(true));
    assert_eq!(launched.label.as_deref(), Some("guarded-test"));
    assert!(launched.input_receipt.is_none());
    let generation = launched.attachment_generation;
    let attachment = launched.attachment_id.clone();
    let control = |fence: &ManagedFence, action: TerminalAction| TerminalControl {
        fence: Some(fence.clone()),
        session_id: launched.session_id.clone(),
        run_id: launched.run_id.clone(),
        action: action as i32,
        attachment_id: attachment.clone(),
        attachment_generation: generation,
        ..Default::default()
    };
    let read = |companion: &mut Companion, fence: &ManagedFence, offset: u64| {
        let control = TerminalControl {
            output_offset: offset,
            ..control(fence, TerminalAction::TerminalRead)
        };
        companion.terminals.control(control, fence, true).unwrap()
    };
    let read_until = |companion: &mut Companion, fence: &ManagedFence, needle: &str, mut offset: u64| {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen = String::new();
        while Instant::now() < deadline {
            let reply = read(companion, fence, offset);
            seen.push_str(&String::from_utf8_lossy(&reply.output));
            offset = reply.output_offset + reply.output.len() as u64;
            if seen.contains(needle) {
                return offset;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("Missing {needle:?} in {seen:?}")
    };

    companion.terminals.disconnect(&fence.connection_id);
    // The dropped connection cannot operate the retained run, and the run stays alive.
    let mut input = control(&fence, TerminalAction::TerminalInput);
    input.input = b"stale\n".to_vec();
    input.input_sequence = 1;
    assert!(matches!(
        companion.terminals.control(input, &fence, true),
        Err(ManagedErrorCode::ManagedStaleAttachment)
    ));
    // A detached run has no writer, so exact-tuple resume is admitted; takeovers are
    // only fenced against a live writer (covered after detach below).
    let attached = companion
        .terminals
        .control(control(&next, TerminalAction::TerminalAttach), &next, true)
        .unwrap();
    assert_eq!(attached.guarded, Some(true));
    assert_eq!(attached.attachment_generation, generation);
    assert_eq!(attached.attachment_id, attachment);
    let mut first = control(&next, TerminalAction::TerminalInput);
    first.input = b"hello\n".to_vec();
    first.input_sequence = 1;
    let first = companion.terminals.control(first, &next, true).unwrap();
    let first_receipt = first.input_receipt.clone().expect("Accepted input needs a receipt");
    assert_eq!(first_receipt.input_sequence, 1);
    assert_eq!(first_receipt.attachment_generation, generation);
    assert!(Uuid::parse_str(&first_receipt.receipt_id).is_ok());
    let mut duplicate = control(&next, TerminalAction::TerminalInput);
    duplicate.input = b"hello\n".to_vec();
    duplicate.input_sequence = 1;
    let duplicate = companion.terminals.control(duplicate, &next, true).unwrap();
    assert_eq!(
        duplicate.input_receipt.map(|receipt| receipt.receipt_id),
        Some(first_receipt.receipt_id.clone())
    );
    let mut conflicting = control(&next, TerminalAction::TerminalInput);
    conflicting.input = b"other\n".to_vec();
    conflicting.input_sequence = 1;
    assert!(matches!(
        companion.terminals.control(conflicting, &next, true),
        Err(ManagedErrorCode::ManagedInputConflict)
    ));
    let mut skipped = control(&next, TerminalAction::TerminalInput);
    skipped.input = b"skipped\n".to_vec();
    skipped.input_sequence = 3;
    assert!(matches!(
        companion.terminals.control(skipped, &next, true),
        Err(ManagedErrorCode::ManagedInputConflict)
    ));
    let offset = read_until(&mut companion, &next, "ECHO=hello", 0);
    assert!(companion
        .terminals
        .control(control(&next, TerminalAction::TerminalDetach), &next, true)
        .is_ok());
    assert!(matches!(
        companion.terminals.control(
            TerminalControl {
                output_offset: offset,
                ..control(&next, TerminalAction::TerminalRead)
            },
            &next,
            true,
        ),
        Err(ManagedErrorCode::ManagedStaleAttachment)
    ));
    // A fresh client restarts the writer epoch only through a fenced takeover.
    let mut takeover = control(&next, TerminalAction::TerminalAttach);
    takeover.attachment_id = String::new();
    takeover.attachment_generation = generation;
    takeover.takeover = true;
    let adopted = companion.terminals.control(takeover, &next, true).unwrap();
    assert_eq!(adopted.attachment_generation, generation + 1);
    assert_ne!(adopted.attachment_id, attachment);
    let mut stale_takeover = control(&next, TerminalAction::TerminalAttach);
    stale_takeover.attachment_id = String::new();
    stale_takeover.attachment_generation = generation;
    stale_takeover.takeover = true;
    assert!(matches!(
        companion.terminals.control(stale_takeover, &next, true),
        Err(ManagedErrorCode::ManagedStaleAttachment)
    ));
    // The superseded tuple cannot control through the adopted connection.
    let mut stale_input = control(&next, TerminalAction::TerminalInput);
    stale_input.input = b"stale\n".to_vec();
    stale_input.input_sequence = 2;
    assert!(matches!(
        companion.terminals.control(stale_input, &next, true),
        Err(ManagedErrorCode::ManagedStaleAttachment)
    ));
    let mut second = TerminalControl {
        attachment_id: adopted.attachment_id.clone(),
        attachment_generation: adopted.attachment_generation,
        ..control(&next, TerminalAction::TerminalInput)
    };
    second.input = b"again\n".to_vec();
    second.input_sequence = 1;
    let second = companion.terminals.control(second, &next, true).unwrap();
    let second_receipt = second.input_receipt.expect("Adopted input needs a receipt");
    assert_eq!(second_receipt.input_sequence, 1);
    assert_eq!(
        second_receipt.attachment_generation,
        adopted.attachment_generation
    );
    assert_ne!(second_receipt.receipt_id, first_receipt.receipt_id);
    let read_adopted = |companion: &mut Companion, fence: &ManagedFence, offset: u64| {
        let control = TerminalControl {
            output_offset: offset,
            ..TerminalControl {
                fence: Some(fence.clone()),
                session_id: launched.session_id.clone(),
                run_id: launched.run_id.clone(),
                action: TerminalAction::TerminalRead as i32,
                attachment_id: adopted.attachment_id.clone(),
                attachment_generation: adopted.attachment_generation,
                ..Default::default()
            }
        };
        companion.terminals.control(control, fence, true).unwrap()
    };
    let read_until_adopted = |companion: &mut Companion, fence: &ManagedFence, needle: &str, mut offset: u64| {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen = String::new();
        while Instant::now() < deadline {
            let reply = read_adopted(companion, fence, offset);
            seen.push_str(&String::from_utf8_lossy(&reply.output));
            offset = reply.output_offset + reply.output.len() as u64;
            if seen.contains(needle) {
                return offset;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("Missing {needle:?} in {seen:?}")
    };
    let offset = read_until_adopted(&mut companion, &next, "ECHO=again", offset);
    // Stop stays writer-bound until an authenticated operator path exists.
    let mut stop = control(&next, TerminalAction::TerminalStop);
    stop.attachment_id = adopted.attachment_id.clone();
    stop.attachment_generation = adopted.attachment_generation;
    assert!(companion.terminals.control(stop, &next, true).is_ok());
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut exited = None;
    let mut polled = offset;
    while Instant::now() < deadline {
        let reply = read_adopted(&mut companion, &next, polled);
        polled = reply.output_offset + reply.output.len() as u64;
        if reply.output_closed && reply.processes_active == Some(false) {
            exited = Some(reply);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let exited = exited.expect("Guarded run must exit after stop");
    assert!(exited.exit_code.is_some());
    let mut release = control(&next, TerminalAction::TerminalRelease);
    release.attachment_id = adopted.attachment_id.clone();
    release.attachment_generation = adopted.attachment_generation;
    assert!(companion.terminals.control(release, &next, true).is_ok());
}

#[cfg(unix)]
#[test]
fn guarded_session_lifecycle_is_recorded_in_the_catalog() {
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence) = file_attachment(root.path(), &state.path().join("private"));
    let catalog_path = state.path().join("guardian/catalog.sqlite3");
    std::fs::create_dir_all(catalog_path.parent().unwrap()).unwrap();
    let catalog = std::sync::Arc::new(std::sync::Mutex::new(
        guardian_catalog::Catalog::open(&catalog_path).unwrap(),
    ));
    companion.catalog = Some(catalog.clone());
    companion.account_guardian = Some(Uuid::parse_str(&fence.service_id).unwrap());
    companion.route = Some(Route::Ssh);
    let managed_response::Result::TerminalState(launched) = result(companion.handle(request(
        managed_request::Operation::TerminalLaunch(TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::new_v4().to_string(),
            executable: "/bin/sh".into(),
            arguments: vec!["-c".into(), "sleep 0.2".into()],
            columns: 80,
            rows: 24,
            agent_program: None,
            working_directory: None,
            guarded: true,
            label: Some("catalog-test".into()),
            session_kind: Some(TerminalSessionKind::Shell as i32),
        }),
    ))) else {
        panic!("Guarded launch required")
    };
    {
        let rows = catalog.lock().unwrap().list().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].session_id, launched.session_id);
        assert_eq!(rows[0].run_id, launched.run_id);
        assert_eq!(rows[0].kind, "shell");
        assert_eq!(rows[0].policy, "guarded");
        assert_eq!(rows[0].label.as_deref(), Some("catalog-test"));
        assert_eq!(rows[0].state, guardian_catalog::State::Live);
    }
    let account = AccountFence {
        guardian_id: fence.service_id.clone(),
        boot_id: fence.service_boot_id.clone(),
        connection_id: fence.connection_id.clone(),
    };
    let managed_response::Result::AccountCatalogPage(page) = result(companion.handle(request(
        managed_request::Operation::AccountCatalogList(AccountCatalogList {
            fence: Some(account.clone()),
            filter: Some(AccountCatalogFilter {
                scope_id: String::new(),
                project_id: fence.project_id.clone(),
            }),
            limit: 16,
            cursor: String::new(),
        }),
    ))) else {
        panic!("Account catalog page required")
    };
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].session_id, launched.session_id);
    assert_eq!(page.rows[0].run_id, launched.run_id);
    assert_eq!(page.rows[0].label.as_deref(), Some("catalog-test"));
    assert_eq!(page.rows[0].state, "live");
    assert_eq!(page.total, 1);
    assert_eq!(page.revision, catalog.lock().unwrap().revision());
    assert!(page.next.is_none());
    assert!(matches!(
        result(companion.handle(request(managed_request::Operation::AccountCatalogInspect(
            AccountCatalogInspect {
                fence: Some(account.clone()),
                session_id: launched.session_id.clone(),
                run_id: launched.run_id.clone(),
                ..Default::default()
            },
        )))),
        managed_response::Result::AccountCatalogRow(_)
    ));
    let mut stale_account = account;
    stale_account.boot_id = Uuid::new_v4().to_string();
    assert!(matches!(
        result(companion.handle(request(managed_request::Operation::AccountCatalogList(
            AccountCatalogList {
                fence: Some(stale_account),
                filter: None,
                limit: 16,
                cursor: String::new(),
            },
        )))),
        managed_response::Result::Error(ManagedError { code })
            if code == ManagedErrorCode::ManagedStaleAttachment as i32
    ));
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        guardian_catalog::sync_ended(&companion.terminals, &catalog);
        if catalog.lock().unwrap().list().unwrap()[0].state == guardian_catalog::State::Ended {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let rows = catalog.lock().unwrap().list().unwrap();
    assert_eq!(rows[0].state, guardian_catalog::State::Ended);
    assert_eq!(rows[0].exit_status, Some(0));
}

#[cfg(unix)]
#[test]
fn guarded_attach_survives_catalog_write_failure_and_reconciles() {
    use std::time::{Duration, Instant};

    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence) = file_attachment(root.path(), &state.path().join("private"));
    let catalog = std::sync::Arc::new(std::sync::Mutex::new(
        guardian_catalog::Catalog::open(&state.path().join("catalog.sqlite3")).unwrap(),
    ));
    companion.catalog = Some(catalog.clone());
    companion.account_guardian = Some(Uuid::parse_str(&fence.service_id).unwrap());
    companion.route = Some(Route::Ssh);
    let managed_response::Result::TerminalState(launched) = result(companion.handle(request(
        managed_request::Operation::TerminalLaunch(TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::new_v4().to_string(),
            executable: "/bin/sh".into(),
            arguments: vec!["-c".into(), "printf '%s\\n' \"$$\"; exec sleep 30".into()],
            columns: 80,
            rows: 24,
            guarded: true,
            session_kind: Some(TerminalSessionKind::Command as i32),
            ..Default::default()
        }),
    ))) else {
        panic!("Guarded launch required");
    };
    let control = |action, attachment_id, attachment_generation| request(
        managed_request::Operation::TerminalControl(TerminalControl {
            fence: Some(fence.clone()),
            session_id: launched.session_id.clone(),
            run_id: launched.run_id.clone(),
            action: action as i32,
            attachment_id,
            attachment_generation,
            ..Default::default()
        }),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let pid = loop {
        let managed_response::Result::TerminalState(state) = result(companion.handle(control(
            TerminalAction::TerminalRead,
            launched.attachment_id.clone(),
            launched.attachment_generation,
        ))) else {
            panic!("Guarded read required");
        };
        if let Ok(pid) = String::from_utf8_lossy(&state.output).trim().parse::<u32>() {
            break pid;
        }
        assert!(Instant::now() < deadline, "Owned PTY did not report its PID");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(companion.terminals.current_guarded_session(pid).is_some_and(|run| {
        run.session_id == launched.session_id
            && run.run_id == launched.run_id
            && run.workload_id == Some(launched.session_id.clone())
            && run.workload_generation == 1
            && run.retained == Some(true)
            && run.writer_attached == Some(true)
    }));
    assert!(companion.terminals.current_guarded_session(std::process::id()).is_none());
    assert!(matches!(
        result(companion.handle(control(
            TerminalAction::TerminalDetach,
            launched.attachment_id.clone(),
            launched.attachment_generation,
        ))),
        managed_response::Result::TerminalState(_)
    ));
    catalog.lock().unwrap().set_query_only(true);
    let managed_response::Result::TerminalState(attached) = result(companion.handle(control(
        TerminalAction::TerminalAttach, String::new(), 0,
    ))) else {
        panic!("Native attach must return the writer even when SQLite is read-only");
    };
    assert!(attached.attachment_generation > launched.attachment_generation);
    let mut resize = TerminalControl {
        fence: Some(fence.clone()),
        session_id: attached.session_id.clone(),
        run_id: attached.run_id.clone(),
        attachment_id: attached.attachment_id.clone(),
        attachment_generation: attached.attachment_generation,
        action: TerminalAction::TerminalResize as i32,
        columns: 100,
        rows: 28,
        resize_sequence: 1,
        ..Default::default()
    };
    for _ in 0..2 {
        let managed_response::Result::TerminalState(reply) = result(companion.handle(request(
            managed_request::Operation::TerminalControl(resize.clone()),
        ))) else {
            panic!("Idempotent resize must return an accepted sequence");
        };
        assert_eq!(reply.accepted_resize_sequence, 1);
    }
    resize.columns = 101;
    assert!(matches!(
        result(companion.handle(request(managed_request::Operation::TerminalControl(resize.clone())))),
        managed_response::Result::Error(error) if error.code == ManagedErrorCode::ManagedConflict as i32
    ));
    resize.resize_sequence = 2;
    resize.attachment_generation = launched.attachment_generation;
    assert!(matches!(
        result(companion.handle(request(managed_request::Operation::TerminalControl(resize)))),
        managed_response::Result::Error(error) if error.code == ManagedErrorCode::ManagedStaleAttachment as i32
    ));

    assert!(matches!(
        result(companion.handle(control(
            TerminalAction::TerminalRead,
            attached.attachment_id,
            attached.attachment_generation,
        ))),
        managed_response::Result::TerminalState(_)
    ));
    assert_eq!(
        catalog.lock().unwrap().list().unwrap()[0].attachment_generation,
        launched.attachment_generation,
    );
    let pending = companion.terminals.pending_attachments();
    assert_eq!(pending.len(), 1);
    catalog.lock().unwrap().set_query_only(false);
    guardian_catalog::sync_attachment(&companion.terminals, &catalog, &pending[0]);
    let published = catalog.lock().unwrap().list().unwrap().remove(0);
    assert_eq!(published.attachment_generation, attached.attachment_generation);
    assert!(companion.terminals.pending_attachments().is_empty());
    guardian_catalog::sync_attachment(&companion.terminals, &catalog, &pending[0]);
    assert_eq!(catalog.lock().unwrap().list().unwrap()[0].mru_seq, published.mru_seq);
}

#[cfg(unix)]
#[test]
fn legacy_stop_requires_the_owning_connection() {
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence) = file_attachment(root.path(), &state.path().join("private"));
    let managed_response::Result::TerminalState(launched) = result(companion.handle(request(
        managed_request::Operation::TerminalLaunch(TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::new_v4().to_string(),
            executable: "/bin/sh".into(),
            arguments: vec![
                "-c".into(),
                "trap 'exit 0' TERM; while :; do sleep 1; done".into(),
            ],
            columns: 80,
            rows: 24,
            agent_program: None,
            working_directory: None,
            guarded: false,
            label: None,
            session_kind: None,
        }),
    ))) else {
        panic!("Legacy launch required")
    };
    assert_eq!(launched.guarded, Some(false));
    assert!(launched.attachment_id.is_empty());
    assert_eq!(launched.attachment_generation, 0);
    assert!(launched.input_receipt.is_none());
    let stop = |fence: &ManagedFence| TerminalControl {
        fence: Some(fence.clone()),
        session_id: launched.session_id.clone(),
        run_id: launched.run_id.clone(),
        action: TerminalAction::TerminalStop as i32,
        ..Default::default()
    };
    let mut other = fence.clone();
    other.connection_id = Uuid::new_v4().to_string();
    assert!(matches!(
        companion.terminals.control(stop(&other), &other, false),
        Err(ManagedErrorCode::ManagedStaleAttachment)
    ));
    assert!(companion.terminals.control(stop(&fence), &fence, false).is_ok());
    let read = |companion: &mut Companion, fence: &ManagedFence, offset: u64| {
        companion
            .terminals
            .control(
                TerminalControl {
                    fence: Some(fence.clone()),
                    session_id: launched.session_id.clone(),
                    run_id: launched.run_id.clone(),
                    action: TerminalAction::TerminalRead as i32,
                    output_offset: offset,
                    ..Default::default()
                },
                fence,
                false,
            )
            .unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut offset = 0;
    while Instant::now() < deadline {
        let reply = read(&mut companion, &fence, offset);
        offset = reply.output_offset + reply.output.len() as u64;
        if reply.output_closed && reply.processes_active == Some(false) {
            assert!(companion
                .terminals
                .control(
                    TerminalControl {
                        fence: Some(fence.clone()),
                        session_id: launched.session_id.clone(),
                        run_id: launched.run_id.clone(),
                        action: TerminalAction::TerminalRelease as i32,
                        ..Default::default()
                    },
                    &fence,
                    false,
                )
                .is_ok());
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("Legacy run did not exit after stop");
}

#[cfg(unix)]
fn guarded_workload_companion(
    root: &Path,
    state: &Path,
) -> (Companion, ManagedFence, AccountFence) {
    let catalog_path = state.join("guardian/catalog.sqlite3");
    std::fs::create_dir_all(catalog_path.parent().unwrap()).unwrap();
    let catalog = std::sync::Arc::new(std::sync::Mutex::new(
        guardian_catalog::Catalog::open(&catalog_path).unwrap(),
    ));
    let (mut companion, fence) = file_attachment(root, &state.join("private"));
    companion.catalog = Some(catalog);
    companion.account_guardian = Some(Uuid::parse_str(&fence.service_id).unwrap());
    companion.account_operator = true;
    companion.route = Some(Route::Ssh);
    let account = AccountFence {
        guardian_id: fence.service_id.clone(),
        boot_id: fence.service_boot_id.clone(),
        connection_id: fence.connection_id.clone(),
    };
    (companion, fence, account)
}

#[cfg(unix)]
fn catalog_rows(
    companion: &mut Companion,
    account: &AccountFence,
    project_id: &str,
) -> Vec<AccountCatalogRow> {
    let reply = companion.handle(request(
        managed_request::Operation::AccountCatalogList(AccountCatalogList {
            fence: Some(account.clone()),
            filter: Some(AccountCatalogFilter {
                scope_id: String::new(),
                project_id: project_id.to_owned(),
            }),
            limit: 32,
            cursor: String::new(),
        }),
    ));
    let managed_response::Result::AccountCatalogPage(page) = result(reply) else {
        panic!("Expected account catalog page")
    };
    page.rows
}

#[cfg(unix)]
fn wait_rows(
    companion: &mut Companion,
    account: &AccountFence,
    project_id: &str,
    stage: &str,
    expected: impl Fn(&[AccountCatalogRow]) -> bool,
) -> Vec<AccountCatalogRow> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let rows = catalog_rows(companion, account, project_id);
        if expected(&rows) {
            return rows;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Timed out waiting for workload rows during {stage}; last rows: {rows:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(unix)]
fn terminal_call(
    companion: &mut Companion,
    control: TerminalControl,
) -> Result<TerminalState, i32> {
    match result(companion.handle(request(
        managed_request::Operation::TerminalControl(control),
    ))) {
        managed_response::Result::TerminalState(state) => Ok(state),
        managed_response::Result::Error(error) => Err(error.code),
        _ => panic!("Expected terminal state"),
    }
}

#[cfg(unix)]
fn terminal_control(
    fence: &ManagedFence,
    session_id: &str,
    run_id: &str,
    action: TerminalAction,
    attachment_id: &str,
    attachment_generation: u64,
) -> TerminalControl {
    TerminalControl {
        fence: Some(fence.clone()),
        session_id: session_id.to_owned(),
        run_id: run_id.to_owned(),
        action: action as i32,
        attachment_id: attachment_id.to_owned(),
        attachment_generation,
        ..Default::default()
    }
}

#[cfg(unix)]
fn send_terminal_input(
    companion: &mut Companion,
    fence: &ManagedFence,
    session_id: &str,
    run_id: &str,
    attachment_id: &str,
    attachment_generation: u64,
    sequence: u64,
    bytes: &[u8],
) -> TerminalState {
    let mut control = terminal_control(
        fence,
        session_id,
        run_id,
        TerminalAction::TerminalInput,
        attachment_id,
        attachment_generation,
    );
    control.input = bytes.to_vec();
    control.input_sequence = sequence;
    terminal_call(companion, control).expect("Terminal input must be accepted")
}

#[cfg(unix)]
fn read_terminal_until(
    companion: &mut Companion,
    fence: &ManagedFence,
    session_id: &str,
    run_id: &str,
    attachment_id: &str,
    attachment_generation: u64,
    offset: &mut u64,
    needle: &str,
) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut seen = String::new();
    loop {
        let mut control = terminal_control(
            fence,
            session_id,
            run_id,
            TerminalAction::TerminalRead,
            attachment_id,
            attachment_generation,
        );
        control.output_offset = *offset;
        let state = terminal_call(companion, control).unwrap_or_else(|code| {
            panic!("Terminal read failed with code {code}")
        });
        seen.push_str(&String::from_utf8_lossy(&state.output));
        *offset = state.output_offset + state.output.len() as u64;
        if seen.contains(needle) {
            return seen;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Timed out waiting for {needle:?} in {seen:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(unix)]
fn error_code(reply: ServerMessage) -> i32 {
    match result(reply) {
        managed_response::Result::Error(error) => error.code,
        _ => panic!("Expected managed error"),
    }
}

#[cfg(unix)]
fn workload_inspect(account: &AccountFence, row: &AccountCatalogRow) -> AccountCatalogInspect {
    AccountCatalogInspect {
        fence: Some(account.clone()),
        session_id: row.session_id.clone(),
        run_id: row.run_id.clone(),
        workload_id: row.workload_id.clone(),
        workload_generation: row.workload_generation,
    }
}

#[cfg(unix)]
fn workload_retention_request(
    fence: &ManagedFence,
    row: &AccountCatalogRow,
    keep: Option<bool>,
) -> AgentRetention {
    AgentRetention {
        fence: Some(fence.clone()),
        keep,
        explicit_run: Some(CurrentGuardedSession {
            session_id: row.session_id.clone(),
            run_id: row.run_id.clone(),
            workload_id: row.workload_id.clone(),
            workload_generation: row.workload_generation,
            writer_generation: row.attachment_generation,
            ..Default::default()
        }),
        writer_generation: row.attachment_generation,
        workload_id: row.workload_id.clone(),
        workload_generation: row.workload_generation,
        ..Default::default()
    }
}

#[cfg(unix)]
fn workload_rename_request(
    account: &AccountFence,
    row: &AccountCatalogRow,
    label: &str,
) -> AccountTaskRename {
    AccountTaskRename {
        target: Some(workload_inspect(account, row)),
        label: label.to_owned(),
    }
}

#[cfg(unix)]
fn workload_stop_request(
    account: &AccountFence,
    project_id: &str,
    row: &AccountCatalogRow,
) -> AccountStop {
    AccountStop {
        fence: Some(account.clone()),
        target: Some(AccountStopTarget {
            session_id: row.session_id.clone(),
            run_id: row.run_id.clone(),
            workload_id: row.workload_id.clone(),
            workload_generation: row.workload_generation,
            writer_generation: row.attachment_generation,
        }),
        project_id: project_id.to_owned(),
    }
}

#[cfg(unix)]
#[test]
fn hosted_shell_projects_foreground_workloads_and_rejects_stale_successors() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence, account) = guarded_workload_companion(root.path(), state.path());
    let managed_response::Result::TerminalState(launched) = result(companion.handle(request(
        managed_request::Operation::TerminalLaunch(TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::new_v4().to_string(),
            executable: "/bin/sh".into(),
            arguments: vec![
                "-c".into(),
                "export TERM_PROGRAM=WarpTerminal; set -m; while IFS= read -r command; do case \"$command\" in bg) /bin/sleep 30 & echo $! > bgpid ;; \"/bin/sleep 30\") /bin/sleep 30 ;; *) /bin/sh -c \"$command\" ;; esac; done".into(),
            ],
            columns: 80,
            rows: 24,
            guarded: true,
            session_kind: Some(TerminalSessionKind::ForegroundShell as i32),
            ..Default::default()
        }),
    ))) else {
        panic!("Foreground shell launch required")
    };
    assert!(
        catalog_rows(&mut companion, &account, &fence.project_id).is_empty(),
        "An idle foreground shell must not create a workload row"
    );
    let attachment_id = launched.attachment_id.clone();
    let attachment_generation = launched.attachment_generation;
    let mut sequence = 0;

    sequence += 1;
    let input = send_terminal_input(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &attachment_id,
        attachment_generation,
        sequence,
        b"bg\n",
    );
    assert_eq!(input.accepted_input_sequence, sequence);
    let bgpid = root.path().join("bgpid");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !bgpid.exists() {
        assert!(std::time::Instant::now() < deadline, "Background job did not start");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        catalog_rows(&mut companion, &account, &fence.project_id).is_empty(),
        "A shell background job must not be projected as a workload"
    );

    sequence += 1;
    send_terminal_input(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &attachment_id,
        attachment_generation,
        sequence,
        b"/bin/sleep 40 | /bin/sleep 50\n",
    );
    let rows = wait_rows(&mut companion, &account, &fence.project_id, "initial foreground job", |rows| rows.len() == 1);
    let first = rows[0].clone();
    assert_eq!(first.session_id, launched.session_id);
    assert_eq!(first.run_id, launched.run_id);
    assert_eq!(first.policy, "guarded");
    assert_eq!(first.kind, "shell");
    assert_eq!(first.state, "live");
    let first_id = first.workload_id.clone().expect("Hosted workload ID");
    assert!(Uuid::parse_str(&first_id).is_ok_and(|id| !id.is_nil()));
    assert_ne!(first_id, launched.session_id);
    assert_eq!(first.workload_generation, 1);
    assert_eq!(first.retained, Some(false));
    assert_eq!(first.writer_attached, Some(true));
    assert_eq!(first.logs_available, Some(false));
    assert_eq!(first.label, None);
    assert_eq!(first.agent_alias, None);
    assert!(first.program.as_deref().is_some_and(|program| !program.is_empty()));

    let legacy_stop = companion.handle(request(managed_request::Operation::AccountStop(
        AccountStop {
            fence: Some(account.clone()),
            target: Some(AccountStopTarget {
                session_id: first.session_id.clone(),
                run_id: first.run_id.clone(),
                ..Default::default()
            }),
            project_id: fence.project_id.clone(),
        },
    )));
    assert_eq!(
        error_code(legacy_stop),
        ManagedErrorCode::ManagedStaleAttachment as i32,
        "A session-only stop must not target a hosted shell's current job"
    );

    let managed_response::Result::AccountCatalogRow(renamed) = result(companion.handle(request(
        managed_request::Operation::AccountTaskRename(workload_rename_request(
            &account,
            &first,
            "sleep",
        )),
    ))) else {
        panic!("Workload rename required")
    };
    assert_eq!(renamed.label.as_deref(), Some("sleep"));
    assert_eq!(renamed.workload_id.as_deref(), Some(first_id.as_str()));
    let legacy_alias = companion.handle(request(managed_request::Operation::AgentRetention(
        AgentRetention {
            fence: Some(fence.clone()),
            name: "sleep".into(),
            ..Default::default()
        },
    )));
    assert_eq!(
        error_code(legacy_alias),
        ManagedErrorCode::ManagedNotFound as i32,
        "A display label must never resolve as a broker alias"
    );

    let managed_response::Result::ResolvedAgent(kept) = result(companion.handle(request(
        managed_request::Operation::AgentRetention(workload_retention_request(
            &fence,
            &first,
            Some(true),
        )),
    ))) else {
        panic!("Workload keep required")
    };
    assert_eq!(kept.session_id, launched.session_id);
    assert_eq!(kept.run_id, launched.run_id);
    assert_eq!(kept.workload_id.as_deref(), Some(first_id.as_str()));
    assert_eq!(kept.workload_generation, 1);
    assert_eq!(kept.retained, Some(true));
    assert_eq!(kept.writer_attached, Some(true));
    let rows = catalog_rows(&mut companion, &account, &fence.project_id);
    assert_eq!(rows.len(), 1);
    let kept_row = rows[0].clone();
    assert_eq!(kept_row.workload_id.as_deref(), Some(first_id.as_str()));
    assert_eq!(kept_row.workload_generation, 1);
    assert_eq!(kept_row.retained, Some(true));
    assert_eq!(kept_row.writer_attached, Some(true));
    assert_eq!(kept_row.label.as_deref(), Some("sleep"));

    let managed_response::Result::ResolvedAgent(repeated_keep) = result(companion.handle(request(
        managed_request::Operation::AgentRetention(workload_retention_request(
            &fence,
            &kept_row,
            Some(true),
        )),
    ))) else {
        panic!("Idempotent keep required")
    };
    assert_eq!(repeated_keep.workload_id, kept.workload_id);
    assert_eq!(repeated_keep.workload_generation, kept.workload_generation);
    assert_eq!(repeated_keep.retained, Some(true));

    let managed_response::Result::ResolvedAgent(unkept) = result(companion.handle(request(
        managed_request::Operation::AgentRetention(workload_retention_request(
            &fence,
            &kept_row,
            Some(false),
        )),
    ))) else {
        panic!("Workload unkeep required")
    };
    assert_eq!(unkept.workload_id, kept.workload_id);
    assert_eq!(unkept.workload_generation, kept.workload_generation);
    assert_eq!(unkept.retained, Some(false));
    let rows = catalog_rows(&mut companion, &account, &fence.project_id);
    assert_eq!(rows.len(), 1);
    let unkept_row = rows[0].clone();
    assert_eq!(unkept_row.retained, Some(false));
    assert_eq!(unkept_row.workload_id, kept.workload_id);
    assert_eq!(unkept_row.workload_generation, kept.workload_generation);
    assert_eq!(unkept_row.label.as_deref(), Some("sleep"));

    assert_eq!(
        error_code(companion.handle(request(
            managed_request::Operation::AccountTaskOutput(workload_inspect(
                &account,
                &unkept_row,
            ))
        ))),
        ManagedErrorCode::ManagedFeatureUnavailable as i32,
        "Hosted shell output must not expose a shared terminal buffer"
    );

    let managed_response::Result::AccountStopReceipts(receipts) = result(companion.handle(
        request(managed_request::Operation::AccountStop(workload_stop_request(
            &account,
            &fence.project_id,
            &unkept_row,
        ))),
    )) else {
        panic!("Canonical workload stop required")
    };
    assert_eq!(receipts.receipts.len(), 1);
    let receipt = &receipts.receipts[0];
    assert_eq!(receipt.session_id, launched.session_id);
    assert_eq!(receipt.run_id, launched.run_id);
    assert_eq!(receipt.workload_id.as_deref(), Some(first_id.as_str()));
    assert_eq!(receipt.workload_generation, 1);
    assert_eq!(receipt.outcome, AccountStopOutcome::Requested as i32);
    assert_eq!(receipts.status, AccountStopStatus::Partial as i32);
    wait_rows(&mut companion, &account, &fence.project_id, "workload exit", |rows| rows.is_empty());

    let mut offset = 0;
    sequence += 1;
    send_terminal_input(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &attachment_id,
        attachment_generation,
        sequence,
        b"echo AFTER_$((40+2))\n",
    );
    read_terminal_until(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &attachment_id,
        attachment_generation,
        &mut offset,
        "AFTER_42",
    );
    sequence += 1;
    send_terminal_input(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &attachment_id,
        attachment_generation,
        sequence,
        b"kill -0 $(cat bgpid) && echo SIBLING_$((6*7))\n",
    );
    read_terminal_until(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &attachment_id,
        attachment_generation,
        &mut offset,
        "SIBLING_42",
    );
    sequence += 1;
    send_terminal_input(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &attachment_id,
        attachment_generation,
        sequence,
        b"kill $(cat bgpid) 2>/dev/null || true\n",
    );

    sequence += 1;
    send_terminal_input(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &attachment_id,
        attachment_generation,
        sequence,
        b"/bin/sleep 30\n",
    );
    let rows = wait_rows(&mut companion, &account, &fence.project_id, "successor foreground job", |rows| {
        rows.len() == 1
            && rows[0].workload_id.as_deref() != Some(first_id.as_str())
            && rows[0].program.as_deref().is_some_and(|program| program.ends_with("sleep"))
    });
    let successor = rows[0].clone();
    let successor_id = successor.workload_id.clone().expect("Successor workload ID");
    assert_ne!(successor_id, first_id);
    assert_eq!(successor.session_id, launched.session_id);
    assert!(successor.workload_generation > first.workload_generation);
    assert_eq!(successor.retained, Some(false));
    assert_eq!(successor.label, None);
    assert_eq!(successor.agent_alias, None);
    assert_eq!(successor.writer_attached, Some(true));

    assert_eq!(
        error_code(companion.handle(request(
            managed_request::Operation::AgentRetention(workload_retention_request(
                &fence,
                &first,
                Some(true),
            ))
        ))),
        ManagedErrorCode::ManagedStaleAttachment as i32
    );
    assert_eq!(
        error_code(companion.handle(request(
            managed_request::Operation::AccountTaskRename(workload_rename_request(
                &account,
                &first,
                "stale",
            ))
        ))),
        ManagedErrorCode::ManagedStaleAttachment as i32
    );
    assert_eq!(
        error_code(companion.handle(request(
            managed_request::Operation::AccountTaskOutput(workload_inspect(&account, &first))
        ))),
        ManagedErrorCode::ManagedStaleAttachment as i32
    );
    assert_eq!(
        error_code(companion.handle(request(
            managed_request::Operation::AccountCatalogInspect(workload_inspect(&account, &first))
        ))),
        ManagedErrorCode::ManagedStaleAttachment as i32
    );
    assert_eq!(
        error_code(companion.handle(request(managed_request::Operation::AccountStop(
            workload_stop_request(&account, &fence.project_id, &first)
        )))),
        ManagedErrorCode::ManagedStaleAttachment as i32
    );
    let rows = catalog_rows(&mut companion, &account, &fence.project_id);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].workload_id.as_deref(), Some(successor_id.as_str()));
    assert_eq!(rows[0].workload_generation, successor.workload_generation);
    assert_eq!(rows[0].retained, Some(false));
    assert_eq!(rows[0].label, None);

    let managed_response::Result::AccountStopReceipts(receipts) = result(companion.handle(
        request(managed_request::Operation::AccountStop(workload_stop_request(
            &account,
            &fence.project_id,
            &rows[0],
        ))),
    )) else {
        panic!("Successor stop required")
    };
    assert_eq!(receipts.receipts.len(), 1);
    assert_eq!(
        receipts.receipts[0].workload_id.as_deref(),
        Some(successor_id.as_str())
    );
    assert_eq!(
        receipts.receipts[0].workload_generation,
        successor.workload_generation
    );
    wait_rows(&mut companion, &account, &fence.project_id, "workload exit", |rows| rows.is_empty());
    companion.terminals.disconnect(&fence.connection_id);
}

#[cfg(unix)]
fn launch_hosted_shell_for_retirement(
    companion: &mut Companion,
    fence: &ManagedFence,
    root: &Path,
    script: &str,
) -> TerminalState {
    let managed_response::Result::TerminalState(launched) = result(companion.handle(request(
        managed_request::Operation::TerminalLaunch(TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::new_v4().to_string(),
            executable: "/bin/sh".into(),
            arguments: vec!["-c".into(), script.into()],
            columns: 80,
            rows: 24,
            guarded: true,
            session_kind: Some(TerminalSessionKind::ForegroundShell as i32),
            ..Default::default()
        }),
    ))) else {
        panic!("Foreground shell launch required")
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !root.join("hostpid").exists() {
        assert!(std::time::Instant::now() < deadline, "Hosted shell did not start");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    launched
}

#[cfg(unix)]
fn wait_inactive_host(companion: &mut Companion, stage: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while companion.terminals.active() {
        assert!(
            std::time::Instant::now() < deadline,
            "Hosted shell did not retire after {stage}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(unix)]
#[test]
fn disconnected_idle_hosted_shell_retires_after_grace() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence, account) = guarded_workload_companion(root.path(), state.path());
    launch_hosted_shell_for_retirement(
        &mut companion,
        &fence,
        root.path(),
        "trap '' TERM; printf '%s\\n' $$ > hostpid; while IFS= read -r line; do :; done",
    );
    assert!(catalog_rows(&mut companion, &account, &fence.project_id).is_empty());
    assert!(companion.terminals.active());
    companion.terminals.disconnect(&fence.connection_id);
    assert!(catalog_rows(&mut companion, &account, &fence.project_id).is_empty());
    wait_inactive_host(&mut companion, "writer disconnect");
}

#[cfg(target_os = "linux")]
#[test]
fn retained_host_detach_returns_shell_directory() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("nested project");
    std::fs::create_dir(&project).unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence, account) = guarded_workload_companion(root.path(), state.path());
    let host = launch_hosted_shell_for_retirement(
        &mut companion,
        &fence,
        root.path(),
        "echo $$ > hostpid; cd 'nested project' || exit; set -m; /bin/sleep 30; exit",
    );
    let rows = wait_rows(&mut companion, &account, &fence.project_id, "hosted job", |rows| {
        rows.len() == 1
    });
    result(companion.handle(request(managed_request::Operation::AgentRetention(
        workload_retention_request(&fence, &rows[0], Some(true)),
    ))));
    let detached = terminal_call(
        &mut companion,
        terminal_control(
            &fence, &host.session_id, &host.run_id, TerminalAction::TerminalDetach,
            &host.attachment_id, host.attachment_generation,
        ),
    ).unwrap();
    assert_eq!(detached.detached_shell_directory.as_deref(), project.canonicalize().unwrap().to_str());
    assert_eq!(detached.retained, Some(true));
}

#[cfg(unix)]
#[test]
fn disconnected_unretained_hosted_workload_stops_and_retires_host() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence, account) = guarded_workload_companion(root.path(), state.path());
    launch_hosted_shell_for_retirement(
        &mut companion,
        &fence,
        root.path(),
        "trap '' TERM; printf '%s\\n' $$ > hostpid; set -m; /bin/sh -c \"trap '' TERM; exec /bin/sleep 30\"",
    );
    let rows = wait_rows(&mut companion, &account, &fence.project_id, "hosted foreground job", |rows| {
        rows.len() == 1
    });
    assert_eq!(rows[0].retained, Some(false));
    companion.terminals.disconnect(&fence.connection_id);
    wait_rows(
        &mut companion,
        &account,
        &fence.project_id,
        "disconnected unretained workload exit",
        |rows| rows.is_empty(),
    );
    wait_inactive_host(&mut companion, "writer disconnect");
}

#[cfg(unix)]
#[test]
fn explicit_workload_retains_resumes_detached_unkeep_and_logs() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence, account) = guarded_workload_companion(root.path(), state.path());
    let managed_response::Result::TerminalState(launched) = result(companion.handle(request(
        managed_request::Operation::TerminalLaunch(TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::new_v4().to_string(),
            executable: "/bin/sh".into(),
            arguments: vec![
                "-c".into(),
                "printf 'EXPLICIT_MARKER\\n'; IFS= read -r line; printf 'GOT=%s\\n' \"$line\"; exec /bin/sleep 30".into(),
            ],
            columns: 80,
            rows: 24,
            guarded: true,
            session_kind: Some(TerminalSessionKind::Command as i32),
            ..Default::default()
        }),
    ))) else {
        panic!("Explicit guarded launch required")
    };
    assert_eq!(
        launched.workload_id.as_deref(),
        Some(launched.session_id.as_str())
    );
    assert_eq!(launched.workload_generation, 1);
    assert_eq!(launched.retained, Some(true));
    assert!(!launched.attachment_id.is_empty());

    let mut sequence = 0;
    sequence += 1;
    send_terminal_input(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &launched.attachment_id,
        launched.attachment_generation,
        sequence,
        b"hello\n",
    );
    let mut offset = 0;
    let seen = read_terminal_until(
        &mut companion,
        &fence,
        &launched.session_id,
        &launched.run_id,
        &launched.attachment_id,
        launched.attachment_generation,
        &mut offset,
        "GOT=hello",
    );
    assert!(seen.contains("EXPLICIT_MARKER"));
    let rows = catalog_rows(&mut companion, &account, &fence.project_id);
    assert_eq!(rows.len(), 1);
    let row = rows[0].clone();
    assert_eq!(row.session_id, launched.session_id);
    assert_eq!(row.run_id, launched.run_id);
    assert_eq!(row.kind, "command");
    assert_eq!(row.policy, "guarded");
    assert_eq!(row.state, "live");
    assert_eq!(row.program.as_deref(), Some("sh"));
    assert_eq!(row.label, None);
    assert_eq!(row.workload_id.as_deref(), Some(launched.session_id.as_str()));
    assert_eq!(row.workload_generation, 1);
    assert_eq!(row.retained, Some(true));
    assert_eq!(row.writer_attached, Some(true));
    assert_eq!(row.logs_available, Some(true));
    assert_eq!(row.attachment_generation, launched.attachment_generation);

    let managed_response::Result::AccountTaskOutput(logs) = result(companion.handle(request(
        managed_request::Operation::AccountTaskOutput(workload_inspect(&account, &row)),
    ))) else {
        panic!("Explicit run logs required")
    };
    let text = String::from_utf8_lossy(&logs.output);
    assert!(text.contains("EXPLICIT_MARKER"));
    assert!(text.contains("GOT=hello"));

    let managed_response::Result::AccountCatalogRow(renamed) = result(companion.handle(request(
        managed_request::Operation::AccountTaskRename(workload_rename_request(
            &account,
            &row,
            "Renamed explicit",
        )),
    ))) else {
        panic!("Explicit rename required")
    };
    assert_eq!(renamed.label.as_deref(), Some("Renamed explicit"));
    assert_eq!(renamed.workload_id.as_deref(), Some(launched.session_id.as_str()));
    assert_eq!(renamed.workload_generation, 1);
    let rows = catalog_rows(&mut companion, &account, &fence.project_id);
    let row = rows[0].clone();
    assert_eq!(row.label.as_deref(), Some("Renamed explicit"));

    let managed_response::Result::ResolvedAgent(kept) = result(companion.handle(request(
        managed_request::Operation::AgentRetention(workload_retention_request(
            &fence,
            &row,
            Some(true),
        )),
    ))) else {
        panic!("Explicit keep required")
    };
    assert_eq!(kept.workload_id.as_deref(), Some(launched.session_id.as_str()));
    assert_eq!(kept.workload_generation, 1);
    assert_eq!(kept.retained, Some(true));
    let managed_response::Result::ResolvedAgent(repeated_keep) = result(companion.handle(
        request(managed_request::Operation::AgentRetention(
            workload_retention_request(&fence, &row, Some(true)),
        )),
    )) else {
        panic!("Explicit repeated keep required")
    };
    assert_eq!(repeated_keep.workload_id, kept.workload_id);
    assert_eq!(repeated_keep.workload_generation, kept.workload_generation);

    let detached = terminal_call(
        &mut companion,
        terminal_control(
            &fence,
            &launched.session_id,
            &launched.run_id,
            TerminalAction::TerminalDetach,
            &launched.attachment_id,
            launched.attachment_generation,
        ),
    )
    .expect("Detach must succeed");
    assert_eq!(detached.processes_active, Some(true));
    let rows = catalog_rows(&mut companion, &account, &fence.project_id);
    assert_eq!(rows.len(), 1);
    let detached_row = rows[0].clone();
    assert_eq!(detached_row.writer_attached, Some(false));
    assert_eq!(detached_row.retained, Some(true));
    assert_eq!(detached_row.workload_id, kept.workload_id);
    assert_eq!(detached_row.workload_generation, 1);
    assert_eq!(detached_row.label.as_deref(), Some("Renamed explicit"));
    assert_eq!(detached_row.logs_available, Some(true));

    assert_eq!(
        error_code(companion.handle(request(
            managed_request::Operation::AgentRetention(workload_retention_request(
                &fence,
                &detached_row,
                Some(false),
            ))
        ))),
        ManagedErrorCode::ManagedConflict as i32,
        "Detached retained work must be resumed before unkeep"
    );
    let rows = catalog_rows(&mut companion, &account, &fence.project_id);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].retained, Some(true));
    assert_eq!(rows[0].writer_attached, Some(false));

    let mut resume = terminal_control(
        &fence,
        &launched.session_id,
        &launched.run_id,
        TerminalAction::TerminalAttach,
        "",
        0,
    );
    resume.workload_id = detached_row.workload_id.clone();
    resume.workload_generation = detached_row.workload_generation;
    let attached = terminal_call(&mut companion, resume).expect("Resume attach must succeed");
    assert_eq!(
        attached.workload_id.as_deref(),
        Some(launched.session_id.as_str())
    );
    assert_eq!(attached.workload_generation, 1);
    assert_eq!(attached.retained, Some(true));
    assert_eq!(attached.processes_active, Some(true));
    assert!(attached.attachment_generation > launched.attachment_generation);
    assert_ne!(attached.attachment_id, launched.attachment_id);
    let rows = catalog_rows(&mut companion, &account, &fence.project_id);
    assert_eq!(rows.len(), 1);
    let resumed = rows[0].clone();
    assert_eq!(resumed.writer_attached, Some(true));
    assert_eq!(resumed.retained, Some(true));
    assert_eq!(resumed.workload_id.as_deref(), Some(launched.session_id.as_str()));
    assert_eq!(resumed.workload_generation, 1);
    assert_eq!(resumed.attachment_generation, attached.attachment_generation);
    let mut read = terminal_control(
        &fence,
        &launched.session_id,
        &launched.run_id,
        TerminalAction::TerminalRead,
        &attached.attachment_id,
        attached.attachment_generation,
    );
    read.output_offset = 0;
    let state = terminal_call(&mut companion, read).expect("Resumed read must succeed");
    assert!(String::from_utf8_lossy(&state.output).contains("EXPLICIT_MARKER"));

    let managed_response::Result::ResolvedAgent(unkept) = result(companion.handle(request(
        managed_request::Operation::AgentRetention(workload_retention_request(
            &fence,
            &resumed,
            Some(false),
        )),
    ))) else {
        panic!("Attached explicit unkeep required")
    };
    assert_eq!(unkept.workload_id.as_deref(), Some(launched.session_id.as_str()));
    assert_eq!(unkept.workload_generation, 1);
    assert_eq!(unkept.retained, Some(false));
    assert_eq!(unkept.writer_attached, Some(true));

    companion.terminals.disconnect(&fence.connection_id);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if catalog_rows(&mut companion, &account, &fence.project_id).is_empty() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Unretained explicit workload must stop and disappear on disconnect"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(unix)]
#[test]
fn explicit_stop_targets_only_the_requested_workload() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut companion, fence, account) = guarded_workload_companion(root.path(), state.path());
    let launch = |companion: &mut Companion| -> TerminalState {
        let reply = companion.handle(request(managed_request::Operation::TerminalLaunch(
            TerminalLaunch {
                fence: Some(fence.clone()),
                session_id: Uuid::new_v4().to_string(),
                executable: "/bin/sleep".into(),
                arguments: vec!["30".into()],
                columns: 80,
                rows: 24,
                guarded: true,
                session_kind: Some(TerminalSessionKind::Command as i32),
                ..Default::default()
            },
        )));
        let managed_response::Result::TerminalState(state) = result(reply) else {
            panic!("Explicit guarded launch required")
        };
        state
    };
    let first_run = launch(&mut companion);
    let second_run = launch(&mut companion);
    let rows = catalog_rows(&mut companion, &account, &fence.project_id);
    assert_eq!(rows.len(), 2);
    let first = rows
        .iter()
        .find(|row| row.session_id == first_run.session_id)
        .unwrap()
        .clone();
    let second = rows
        .iter()
        .find(|row| row.session_id == second_run.session_id)
        .unwrap()
        .clone();
    assert_eq!(first.workload_id.as_deref(), Some(first_run.session_id.as_str()));
    assert_eq!(second.workload_id.as_deref(), Some(second_run.session_id.as_str()));
    assert_eq!(first.retained, Some(true));
    assert_eq!(second.retained, Some(true));

    let managed_response::Result::AccountStopReceipts(receipts) = result(companion.handle(
        request(managed_request::Operation::AccountStop(workload_stop_request(
            &account,
            &fence.project_id,
            &first,
        ))),
    )) else {
        panic!("Targeted stop required")
    };
    assert_eq!(receipts.receipts.len(), 1);
    assert_eq!(receipts.receipts[0].session_id, first_run.session_id);
    assert_eq!(
        receipts.receipts[0].workload_id.as_deref(),
        Some(first_run.session_id.as_str())
    );
    assert_eq!(receipts.receipts[0].outcome, AccountStopOutcome::Requested as i32);
    assert_eq!(receipts.status, AccountStopStatus::Partial as i32);

    let rows = wait_rows(&mut companion, &account, &fence.project_id, "remaining workload after targeted stop", |rows| {
        rows.len() == 1 && rows[0].session_id == second_run.session_id
    });
    let remaining = rows[0].clone();
    assert_eq!(remaining.workload_id.as_deref(), Some(second_run.session_id.as_str()));
    assert_eq!(remaining.workload_generation, 1);
    assert_eq!(remaining.retained, Some(true));
    assert_eq!(remaining.writer_attached, Some(true));
    assert_eq!(remaining.logs_available, Some(true));

    assert_eq!(
        error_code(companion.handle(request(managed_request::Operation::AccountStop(
            workload_stop_request(&account, &fence.project_id, &first)
        )))),
        ManagedErrorCode::ManagedStaleAttachment as i32
    );
    let mut read = terminal_control(
        &fence,
        &second_run.session_id,
        &second_run.run_id,
        TerminalAction::TerminalRead,
        &second_run.attachment_id,
        second_run.attachment_generation,
    );
    read.output_offset = 0;
    let state = terminal_call(&mut companion, read).expect("Untargeted run read required");
    assert_eq!(state.processes_active, Some(true));
    assert_eq!(state.workload_id.as_deref(), Some(second_run.session_id.as_str()));

    let managed_response::Result::AccountStopReceipts(receipts) = result(companion.handle(
        request(managed_request::Operation::AccountStop(workload_stop_request(
            &account,
            &fence.project_id,
            &remaining,
        ))),
    )) else {
        panic!("Second targeted stop required")
    };
    assert_eq!(receipts.receipts.len(), 1);
    assert_eq!(receipts.receipts[0].session_id, second_run.session_id);
    wait_rows(&mut companion, &account, &fence.project_id, "workload exit", |rows| rows.is_empty());
}
