//! Opt-in real Windows-to-WSL acceptance against a disposable Linux fixture.
#![cfg(windows)]
use uuid::Uuid;
use remote_protocol::proto::*;
use warp_agent_bus::{ssh_files::{RemoteFiles, SshConnection}, ssh_remote::{HostClient, RemoteShell, SshProfile}};

#[tokio::test]
#[ignore = "requires a provisioned disposable WSL guest"]
async fn real_wsl_workspace_preserves_files_conflicts_git_and_guest_authority() {
    let distribution = std::env::var("WARP_TEST_WSL_DISTRIBUTION").expect("Controlled WSL distribution");
    let user = std::env::var("WARP_TEST_WSL_USER").expect("Controlled WSL user");
    let root = std::env::var("WARP_TEST_WSL_ROOT").expect("Controlled Linux project");
    let companion = std::env::var("WARP_TEST_WSL_COMPANION").expect("Source-matched Linux Companion");
    let profile = SshProfile { target: "wsl".into(), config_file: None,
        remote_root: root.clone(), companion_path: companion, remote_shell: RemoteShell::Posix };
    let connection = SshConnection::Wsl { distribution: distribution.clone(), user: user.clone() };
    let files = RemoteFiles::connect(profile.clone(), connection.clone()).await.unwrap();
    assert!(files.identity.contains(&connection.scope_key()));
    let snapshot = files.list(&root, 1).await.unwrap();
    assert!(!snapshot.entries.is_empty());
    let mut other_profile = profile.clone();
    other_profile.remote_root = "/home/warpai-other/project".into();
    other_profile.companion_path = "/home/warpai-other/.config/warpai/wsl/bin/warpai-wsl-companion".into();
    let mut other_account = HostClient::connect_wsl(&other_profile, &distribution, "warpai-other").await.unwrap();
    let original_account = connection.connect(&profile).await.unwrap();
    assert_ne!(other_account.account_id, original_account.account_id);
    assert_ne!(other_account.root_identity, original_account.root_identity);
    other_account.disconnect();
    let path = format!("{root}/binary.dat");
    let (local, hash) = files.download(&path).await.unwrap();
    assert_eq!(std::fs::read(local).unwrap(), b"original\0bytes\xff");
    let (base, _) = files.download_base(&path, "HEAD").await.unwrap();
    assert_eq!(std::fs::read(base).unwrap(), b"original\0bytes\xff");
    let bytes = (0..150_000).map(|index| (index % 256) as u8).collect::<Vec<_>>();
    let updated = files.save(&path, &bytes, &hash).await.unwrap();
    let (local, observed) = files.download(&path).await.unwrap();
    assert_eq!(observed, updated);
    assert_eq!(std::fs::read(local).unwrap(), bytes);
    assert_eq!(files.save(&path, b"stale", &hash).await.unwrap_err(), warp_agent_bus::ssh_remote::ConnectionError::Conflict);
    assert!(files.download(&format!("{root}/../outside")).await.is_err());
    files.control(ProjectFilesRequest { action: ProjectFileAction::ProjectGitStatus as i32, ..Default::default() }).await.unwrap();
    let mut client = connection.connect(&profile).await.unwrap();
    assert!(client.account_id.starts_with("uid:"));
    let boot = client.fence().unwrap().service_boot_id.clone();
    drop(client);
    client = connection.connect(&profile).await.unwrap();
    assert_eq!(client.fence().unwrap().service_boot_id, boot);
    // A separate control attachment must not own or terminate the Agent's PTY.
    let state = client.terminal_launch(TerminalLaunch {
        fence: client.fence().cloned(), session_id: uuid::Uuid::new_v4().to_string(),
        executable: "/bin/sh".into(), arguments: vec!["-c".into(), "printf 'LAUNCH_CWD=%s\\n' \"$PWD\"; exec /bin/cat".into()], columns: 80, rows: 24, agent_program: None, working_directory: Some("/home/warpai-test".into()),
        guarded: false, label: None, session_kind: None,
    }).await.unwrap();
    let mut other = connection.connect(&profile).await.unwrap();
    assert_eq!(other.fence().unwrap().service_boot_id, boot);
    let second = other.terminal_launch(TerminalLaunch {
        fence: other.fence().cloned(), session_id: uuid::Uuid::new_v4().to_string(),
        executable: "/bin/cat".into(), columns: 80, rows: 24,
        working_directory: Some(root.clone()), ..Default::default()
    }).await.unwrap();
    assert_ne!(state.session_id, second.session_id);
    assert_ne!(state.run_id, second.run_id);
    other.terminal_control(TerminalControl { fence: other.fence().cloned(), session_id: second.session_id.clone(),
        run_id: second.run_id.clone(), action: TerminalAction::TerminalInput as i32,
        input: b"Second WSL terminal input\n".to_vec(), input_sequence: 1, ..Default::default() }).await.unwrap();
    client.terminal_control(TerminalControl { fence: client.fence().cloned(), session_id: state.session_id.clone(),
        run_id: state.run_id.clone(), action: TerminalAction::TerminalInput as i32, input: b"WSL owned input\n".to_vec(),
        input_sequence: 1, ..Default::default() }).await.unwrap();
    let mut seen = false;
    for _ in 0..50 {
        let reply = client.terminal_control(TerminalControl { fence: client.fence().cloned(), session_id: state.session_id.clone(),
            run_id: state.run_id.clone(), action: TerminalAction::TerminalRead as i32, ..Default::default() }).await.unwrap();
        assert!(!String::from_utf8_lossy(&reply.output).contains("Second WSL terminal input"));
        if String::from_utf8_lossy(&reply.output).contains("WSL owned input")
            && String::from_utf8_lossy(&reply.output).contains("LAUNCH_CWD=/home/warpai-test") { seen = true; break; }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(seen);
    client.terminal_control(TerminalControl { fence: client.fence().cloned(), session_id: state.session_id,
        run_id: state.run_id, action: TerminalAction::TerminalStop as i32, ..Default::default() }).await.unwrap();
    let mut second_seen = false;
    for _ in 0..50 {
        let reply = other.terminal_control(TerminalControl { fence: other.fence().cloned(), session_id: second.session_id.clone(),
            run_id: second.run_id.clone(), action: TerminalAction::TerminalRead as i32, ..Default::default() }).await.unwrap();
        assert!(!String::from_utf8_lossy(&reply.output).contains("WSL owned input"));
        if String::from_utf8_lossy(&reply.output).contains("Second WSL terminal input") { second_seen = true; break; }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(second_seen, "Closing one terminal must leave another in the same WSL account running");
    other.terminal_control(TerminalControl { fence: other.fence().cloned(), session_id: second.session_id,
        run_id: second.run_id, action: TerminalAction::TerminalStop as i32, ..Default::default() }).await.unwrap();
    drop(other);
    // Ordinary Linux Agent in its shell, never Companion TerminalLaunch or Agent wrapper.
    // Preserve only the owned fixture's output so startup failures identify the failed guard.
    let native_log = tempfile::NamedTempFile::new().unwrap();
    let mut native = tokio::process::Command::new("wsl.exe")
        .args(["--distribution", &distribution, "--user", &user, "--exec", "python3",
            "/home/warpai-test/native-agent-fixture.py", "--terminal", &profile.companion_path, &root])
        .stdin(std::process::Stdio::piped()).stdout(native_log.as_file().try_clone().unwrap())
        .stderr(native_log.as_file().try_clone().unwrap()).kill_on_drop(true).spawn().unwrap();
    let metadata_path = format!("{root}/native-session.json");
    let mut metadata = None;
    for _ in 0..100 {
        if let Ok((path, _)) = files.download(&metadata_path).await {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).unwrap()) {
                metadata = Some(value); break;
            }
        }
        if native.try_wait().unwrap().is_some() { break; }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let metadata = metadata.unwrap_or_else(|| {
        use std::io::Read;
        let mut output = Vec::new();
        native_log.reopen().unwrap().take(16384).read_to_end(&mut output).unwrap();
        panic!("Ordinary guest MCP must register: {}", String::from_utf8_lossy(&output));
    });
    let shell_pid = metadata["shell_pid"].as_u64().unwrap() as u32;
    use warp_agent_bus::{companion::TaskCommand, transport::PanelQuery, ControllerOperation,
        wsl_setup::{NativeAction, NativeRequest, NativeState}};
    let observe = |draft, blocked, epoch, submitted, cancelled| TaskCommand::GuestNative(NativeRequest {
        shell_pid, action: NativeAction::Observe { draft, blocked, input_epoch: epoch,
            submitted, cancelled, native_ready: None, screen_run: None, screen_activity: None },
    });
    let native_command = |action| TaskCommand::GuestNative(NativeRequest { shell_pid, action });
    let state = client.project_tasks(&observe(false, false, 0, false, false), 1).await.unwrap();
    let run = state["value"]["run"].as_str().expect("Native process-owned run").to_owned();
    let panel = TaskCommand::Panel(PanelQuery { worktree: true, ..Default::default() });
    let mut observer = connection.connect(&profile).await.unwrap();
    let before = observer.project_tasks(&panel, 1).await.unwrap();
    let candidate = before["value"]["candidates"].as_array().unwrap().iter()
        .find(|candidate| candidate["run"].as_str() == Some(run.as_str())).expect("Live native guest candidate");
    let agent_id = candidate["agent"]["id"].as_str().unwrap().to_owned();
    let selected = observer.project_tasks(&TaskCommand::Controller(ControllerOperation::WorktreeCoordinator {
        root: root.clone(), agent: agent_id.clone(), run: run.clone(), request_id: uuid::Uuid::new_v4().to_string(),
    }), 2).await.unwrap();
    assert!(selected.get("error").is_none(), "{selected}");
    assert_eq!(observer.project_tasks(&panel, 3).await.unwrap()["value"]["coordinator_online"], true);
    drop(observer);
    let mut observer = connection.connect(&profile).await.unwrap();
    let refreshed = observer.project_tasks(&panel, 4).await.unwrap();
    assert_eq!(refreshed["value"]["coordinator_online"], true);
    let scope = refreshed["value"]["collaboration_scope"].as_str().unwrap().to_owned();
    let published = observer.project_tasks(&TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
        warp_agent_bus::Operation::ContextPublish { resource_id:None, expected_revision:None,
            title:"Shared WSL analysis".into(), content:warp_agent_bus::context::ContextContent::Analysis {
                summary:"Reusable WSL findings".into(), findings:vec![] }, source_revision:None, request_id:uuid::Uuid::new_v4().to_string() }
    )) }, 5).await.unwrap();
    assert!(published.get("error").is_none(), "{published}");
    let reference:warp_agent_bus::context::ContextRef = serde_json::from_value(published["value"]["reference"].clone()).unwrap();
    let remembered = observer.project_tasks(&TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
        warp_agent_bus::Operation::ProjectMemoryUpdate { key:"wsl-contract".into(), reference:Some(reference.clone()),
            source_task:None, task_revision:None, expected_version:0, request_id:Uuid::new_v4().to_string() }
    )) }, 5).await.unwrap();
    assert!(remembered.get("error").is_none(), "{remembered}");
    let bootstrap = client.project_tasks(&TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
        warp_agent_bus::Operation::ProjectBootstrap { cursor:None, limit:None }
    )) }, 5).await.unwrap();
    assert_eq!(bootstrap["value"]["memory"][0]["current"]["resource"]["reference"], serde_json::to_value(&reference).unwrap());
    let fetched = client.project_tasks(&TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
        warp_agent_bus::Operation::ContextGet { handoff_part: None, reference:reference.clone() }
    )) }, 5).await.unwrap();
    assert_eq!(fetched["value"]["content"]["summary"], "Reusable WSL findings");
    use warp_agent_bus::{memory_library::{MemoryScope, MemoryTarget}, Operation};
    let manage = |operation| TaskCommand::Scoped {
        scope: scope.clone(), command: Box::new(TaskCommand::Operator(operation)),
    };
    let added = observer.project_tasks(&manage(Operation::MemoryAdd {
        scope: MemoryScope::Project, key: "managed-note".into(),
        title: "WSL memory".into(), body: "Project-only fixture.".into(),
    }), 12).await.unwrap();
    let digest = added["value"]["digest"].as_str().unwrap().to_owned();
    let list = manage(Operation::MemoryList { scope: MemoryScope::Project, cursor: None });
    let memories = observer.project_tasks(&list, 13).await.unwrap();
    assert!(memories["value"]["entries"].as_array().unwrap().iter()
        .any(|entry| entry["key"] == "managed-note"));
    let removed = observer.project_tasks(&manage(Operation::MemoryDelete {
        scope: MemoryScope::Project, key: "managed-note".into(),
        target: MemoryTarget::Curated { digest },
    }), 14).await.unwrap();
    assert_eq!(removed["value"]["deleted"], true);
    let memories = observer.project_tasks(&list, 15).await.unwrap();
    assert!(!memories["value"]["entries"].as_array().unwrap().iter()
        .any(|entry| entry["key"] == "managed-note"));

    let mut foreign = HostClient::connect_wsl(&other_profile, &distribution, "warpai-other").await.unwrap();
    let denied = foreign.project_tasks(&TaskCommand::Operator(warp_agent_bus::Operation::ContextGet { handoff_part: None, reference:reference.clone() }), 5).await.unwrap();
    assert_eq!(denied["error"]["code"], "not_found");
    assert!(denied.get("value").is_none());
    let isolated = foreign.project_tasks(&TaskCommand::Panel(PanelQuery::default()), 6).await.unwrap();
    assert!(isolated.get("error").is_none(), "A missing foreign reference must not disconnect the workspace");
    foreign.disconnect();

    let message = observer.project_tasks(&TaskCommand::Scoped { scope: scope.clone(), command: Box::new(TaskCommand::Operator(
        warp_agent_bus::Operation::AgentSend { content: Some(warp_agent_bus::context::Instruction { objective:"Native fixture work".into(), context_refs:vec![reference] }), expects_result: true, to: agent_id.clone(), body: "Native fixture work".into(), subject: None,
            thread_id: None, reply_to: None, task_id: None, request_id: uuid::Uuid::new_v4().to_string() }
    )) }, 5).await.unwrap();
    assert!(message.get("error").is_none(), "{message}");
    assert!(client.project_tasks(&observe(true, true, 1, false, false), 6).await.unwrap()["value"]["wake"].is_null());
    client.project_tasks(&observe(true, false, 2, false, false), 7).await.unwrap();
    async fn next_wake(client: &mut HostClient, command: &TaskCommand) -> warp_agent_bus::transport::Wake {
        for generation in 8..108 {
            let value = client.project_tasks(command, generation).await.unwrap();
            let state: NativeState = serde_json::from_value(value["value"].clone()).unwrap();
            if let Some(wake) = state.wake { return wake; }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        panic!("Ready native Agent must receive queued work")
    }
    let wake = next_wake(&mut client, &observe(true, false, 2, false, false)).await;
    assert_eq!(client.project_tasks(&native_command(NativeAction::Claim { wake: wake.clone() }), 109).await.unwrap()["value"]["valid"], true);
    // Manual editing and cancellation invalidate an already claimed delayed Enter.
    client.project_tasks(&observe(true, false, 3, false, true), 110).await.unwrap();
    assert_eq!(client.project_tasks(&native_command(NativeAction::Validate { wake: wake.clone() }), 111).await.unwrap()["value"]["valid"], false);
    client.project_tasks(&native_command(NativeAction::Finish { wake, submitted: false }), 112).await.unwrap();
    client.project_tasks(&observe(false, false, 4, true, false), 113).await.unwrap();
    use tokio::io::AsyncWriteExt;
    native.stdin.as_mut().unwrap().write_all(b"OWNED_READY\n").await.unwrap();
    let wake = next_wake(&mut client, &observe(false, false, 4, false, false)).await;
    assert_eq!(client.project_tasks(&native_command(NativeAction::Claim { wake: wake.clone() }), 114).await.unwrap()["value"]["valid"], true);
    assert_eq!(client.project_tasks(&native_command(NativeAction::Validate { wake: wake.clone() }), 115).await.unwrap()["value"]["valid"], true);
    native.stdin.as_mut().unwrap().write_all(format!("Warpai peer work is waiting (message {}). Call warp_agent_inbox.\n", wake.message_id).as_bytes()).await.unwrap();
    client.project_tasks(&native_command(NativeAction::Finish { wake, submitted: true }), 116).await.unwrap();
    let mut delivered = false;
    let mut answered = false;
    for _ in 0..100 {
        if !answered {
            let questions = observer.project_tasks(&TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
                warp_agent_bus::Operation::AgentQuestions { task_id:None, cursor:None, limit:None }
            )) }, 117).await.unwrap();
            if let Some(question) = questions["value"]["questions"].as_array().unwrap().iter()
                .find(|question| question["reply_to"] == message["value"]["id"]) {
                let answer = TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
                    warp_agent_bus::Operation::AgentAnswer { question_id:question["id"].as_str().unwrap().into(),
                        answer:"Validate guest correlation and return the result".into(), request_id:uuid::Uuid::new_v4().to_string() }
                )) };
                let result = observer.project_tasks(&answer, 118).await.unwrap();
                assert_eq!(result["value"]["to"], question["from"]);
                assert_eq!(observer.project_tasks(&answer, 119).await.unwrap(), result);
                answered = true;
            }
        }
        let (path, _) = files.download(&metadata_path).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        if value["wakes"] == 1 { delivered = true; break; }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(delivered, "Ordinary Linux Agent must consume and acknowledge peer work through MCP");
    assert!(answered, "WSL questions and idempotent answers must traverse the guest Store");
    let thread = observer.project_tasks(&TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
        warp_agent_bus::Operation::ThreadGet { thread_id:message["value"]["id"].as_str().unwrap().into(), cursor:None, limit:None }
    )) }, 120).await.unwrap();
    assert!(thread["value"]["messages"].as_array().unwrap().iter().any(|result|
        result["kind"] == "result_succeeded" && result["reply_to"] == message["value"]["id"]));
    let mode = |worktree| TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Controller(ControllerOperation::WorktreeMode {
        worktree, request_id:Uuid::new_v4().to_string(),
    })) };
    let switched = observer.project_tasks(&mode(false), 121).await.unwrap();
    assert!(switched.get("error").is_none(), "{switched}");
    let assigned = observer.project_tasks(&TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
        warp_agent_bus::Operation::TaskAssign { to:agent_id.clone(), description:"Verify owned WSL handoff".into(),
            acceptance:"Read the exact submitted snapshot".into(), context_refs:vec![], reviewer:None,
            dependencies:vec![], start_deadline:None, execution_timeout_seconds:None, review_timeout_seconds:None,
            request_id:Uuid::new_v4().to_string() }
    )) }, 122).await.unwrap();
    assert!(assigned.get("error").is_none(), "{assigned}");
    let handoff_task = assigned["value"]["id"].as_str().unwrap();
    native.stdin.as_mut().unwrap().write_all(format!("OWNED_HANDOFF {handoff_task}\n").as_bytes()).await.unwrap();
    let mut handoff_ref = None;
    for _ in 0..100 {
        let (path, _) = files.download(&metadata_path).await.unwrap();
        let value:serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        if value["handoff_ref"].is_object() {
            handoff_ref = Some(serde_json::from_value(value["handoff_ref"].clone()).unwrap()); break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let handoff_ref = handoff_ref.expect("Native WSL task must create a pinned handoff");
    let brief = observer.project_tasks(&TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
        warp_agent_bus::Operation::ContextGet { reference:handoff_ref, handoff_part:None }
    )) }, 123).await.unwrap();
    assert_eq!(brief["value"]["content"]["snapshot"]["task_id"], handoff_task);
    assert_eq!(brief["value"]["content"]["snapshot"]["binding"]["run"], run);
    assert_eq!(brief["value"]["content"]["snapshot"]["agent_report"]["unresolved_issues"]["status"], "not_applicable");
    let switched = observer.project_tasks(&mode(true), 124).await.unwrap();
    assert!(switched.get("error").is_none(), "{switched}");
    drop(native.stdin.take());
    tokio::time::timeout(std::time::Duration::from_secs(10), native.wait()).await.unwrap().unwrap();
    let mut cleared = false;
    for generation in 117..167 {
        if observer.project_tasks(&panel, generation).await.unwrap()["value"]["coordinator_online"] == false {
            cleared = true; break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(cleared, "Only actual native Agent exit clears Coordinator liveness");
    files.disconnect();
    files.reconnect().await.unwrap();
    assert_eq!(files.current_hash(&path).await.unwrap(), updated);
    assert_eq!(files.download(&path).await.unwrap().1, updated);
    let mut invalid = profile;
    invalid.companion_path = "/nonexistent-owned-warpai-companion".into();
    assert!(HostClient::connect_wsl(&invalid, &distribution, &user).await.is_err());
}

#[tokio::test]
#[ignore = "requires a provisioned disposable WSL guest"]
async fn windows_mounted_directory_supports_files_and_project_attachment() {
    let distribution = std::env::var("WARP_TEST_WSL_DISTRIBUTION").unwrap();
    let user = std::env::var("WARP_TEST_WSL_USER").unwrap();
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("owned.txt"), b"Windows mounted fixture").unwrap();
    let output = tokio::process::Command::new("wsl.exe")
        .args(["--distribution", &distribution, "--user", &user, "--exec", "wslpath", "-u"])
        .arg(directory.path()).output().await.unwrap();
    assert!(output.status.success());
    let root = String::from_utf8(output.stdout).unwrap().trim().to_owned();
    assert!(root.starts_with("/mnt/"), "Fixture must exercise a Windows-mounted directory");
    let profile = SshProfile { target: "wsl".into(), config_file: None,
        remote_root: root.clone(), companion_path: std::env::var("WARP_TEST_WSL_COMPANION").unwrap(),
        remote_shell: RemoteShell::Posix };
    let connection = SshConnection::Wsl { distribution, user };
    let files = RemoteFiles::connect(profile.clone(), connection.clone()).await.unwrap();
    assert!(!files.list(&root, 1).await.unwrap().entries.is_empty());
    let path = format!("{root}/owned.txt");
    let (downloaded, hash) = files.download(&path).await.unwrap();
    assert_eq!(std::fs::read(downloaded).unwrap(), b"Windows mounted fixture");
    files.save(&path, b"Updated through WSL", &hash).await.unwrap();
    assert_eq!(std::fs::read(directory.path().join("owned.txt")).unwrap(), b"Updated through WSL");
    let mut client = connection.connect(&profile).await.unwrap();
    let identity = client.root_identity.clone();
    let panel = client.project_tasks(&warp_agent_bus::companion::TaskCommand::Panel(warp_agent_bus::transport::PanelQuery::default()), 1).await.unwrap();
    assert!(panel.get("error").is_none(), "Project panel must open on the mounted directory");
    client.disconnect();
    let mut reconnected = connection.connect(&profile).await.unwrap();
    assert_eq!(reconnected.root_identity, identity);
    reconnected.disconnect();
    let mut startup = profile;
    startup.remote_root = "/mnt/c/Users/".into();
    let files = RemoteFiles::connect(startup.clone(), connection.clone()).await
        .expect("Default Windows Users root must attach without cd ~");
    files.list(&files.canonical_root, 2).await.expect("Default Users root must list without cd ~");
    let mut client = connection.connect(&startup).await.expect("Default Users project must attach");
    let panel = client.project_tasks(&warp_agent_bus::companion::TaskCommand::Panel(warp_agent_bus::transport::PanelQuery::default()), 2).await.unwrap();
    assert!(panel.get("error").is_none(), "Default Users communication workspace must be available: {panel}");
    client.disconnect();
}


#[path = "support/guarded_reconnect.rs"]
mod guarded_reconnect;

#[tokio::test]
#[ignore = "requires a provisioned disposable WSL guest"]
async fn real_wsl_guardian_retains_exact_run_with_all_bridges_closed() {
    let distribution = std::env::var("WARP_TEST_WSL_DISTRIBUTION").expect("Controlled WSL distribution");
    let user = std::env::var("WARP_TEST_WSL_USER").expect("Controlled WSL user");
    let root = std::env::var("WARP_TEST_WSL_ROOT").expect("Controlled Linux project");
    let companion = std::env::var("WARP_TEST_WSL_COMPANION").expect("Source-matched Linux Companion");
    let data_path = format!("XDG_DATA_HOME=/tmp/warpai-guardian-test-{}", Uuid::new_v4());
    let guest_command = |user: &str, image: &str, route: &str, data: &str| {
        let mut command = tokio::process::Command::new("wsl.exe");
        command.args([
            "--distribution", &distribution, "--user", user,
            "--exec", "/usr/bin/env", data, image, "--guardian-stdio", route,
        ]);
        command
    };
    eprintln!("Guardian fixture: SSH first, then WSL");
    guarded_reconnect::verify_same_guardian(
        &root,
        guest_command(&user, "/home/warpai-test/.config/warpai/bin/warpai-companion", "ssh", &data_path),
        guest_command(&user, &companion, "wsl", &data_path),
    ).await;
    let cli = |arguments: &[String], _: bool| {
        let mut command = tokio::process::Command::new("wsl.exe");
        command.args([
            "--distribution", &distribution, "--user", &user,
            "--exec", "/usr/bin/env", &data_path, "/bin/sh", "-c",
            "cd \"$1\" || exit; shift; exec \"$@\"", "warpai-guardian-test",
            &root, &companion, "ctl",
        ]).args(arguments);
        command
    };
    guarded_reconnect::verify_cli_launch_and_resume(
        cli, "/bin/sh",
        vec!["-c".into(), "printf 'GUARDIAN_PID=%s\\nSTARTED\\n' \"$$\"; while IFS= read -r line; do printf 'GUARDIAN_ECHO=%s\\n' \"$line\"; done".into()],
        std::time::Duration::from_secs(12),
    ).await;
    eprintln!("Guardian fixture: WSL reconnect after both bridges close");
    guarded_reconnect::verify_guarded_reconnect(
        &root,
        std::time::Duration::from_secs(12),
        || guest_command(&user, &companion, "wsl", &data_path),
        None,
    ).await;

    let other_data = format!("XDG_DATA_HOME=/tmp/warpai-guardian-test-{}", Uuid::new_v4());
    eprintln!("Guardian fixture: WSL first, then SSH in another account");
    guarded_reconnect::verify_same_guardian(
        "/home/warpai-other/project",
        guest_command("warpai-other", "/home/warpai-other/.config/warpai/wsl/bin/warpai-wsl-companion", "wsl", &other_data),
        guest_command("warpai-other", "/home/warpai-other/.config/warpai/bin/warpai-companion", "ssh", &other_data),
    ).await;
}
