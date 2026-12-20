//! Executed only against an explicitly provisioned isolated CI SSH fixture.
use warp_agent_bus::companion::TaskCommand;
use remote_protocol::proto::{TerminalAction, TerminalControl, TerminalLaunch, TerminalState};
use uuid::Uuid;
use warp_agent_bus::ssh_remote::{HostClient, RemoteShell, SshProfile};

#[tokio::test]
#[ignore = "requires the controlled OpenSSH fixture"]
async fn controlled_ssh_uses_project_communication_fences() {
    let config = std::env::var_os("WARP_TEST_SSH_CONFIG").expect("Controlled SSH config");
    let root = std::env::var("WARP_TEST_REMOTE_ROOT").expect("Remote fixture root");
    let companion = std::env::var("WARP_TEST_COMPANION_PATH").expect("Owned companion path");
    let profile = SshProfile {
        target: "warpai-test".into(),
        config_file: Some(config.into()),
        remote_root: root,
        companion_path: companion,
        remote_shell: RemoteShell::Posix,
    };
    let mut first = HostClient::connect(&profile)
        .await
        .expect("Verified SSH companion");
    assert!(std::path::Path::new(&first.canonical_root).is_absolute());
    let mut second = HostClient::connect(&profile).await.unwrap();
    let one = first.fence().unwrap();
    let two = second.fence().unwrap();
    assert_ne!(one.connection_id, two.connection_id);
    assert_eq!(one.service_boot_id, two.service_boot_id);
    assert_eq!(one.service_id, two.service_id);
    assert_eq!(one.project_id, two.project_id);
    assert_eq!(first.account_id, second.account_id);
    assert_eq!(first.root_identity, second.root_identity);
    let query = warp_agent_bus::companion::TaskCommand::Panel(
        warp_agent_bus::transport::PanelQuery::default(),
    );
    let tasks = first.project_tasks(&query, 3).await.unwrap();
    assert_eq!(
        tasks["value"]["project"].as_str(),
        first.fence().map(|f| f.project_id.as_str())
    );
    assert!(tasks["value"]["tasks"].is_array());
    let second_tasks = second.project_tasks(&query, 4).await.unwrap();
    assert_eq!(tasks["value"]["tasks"], second_tasks["value"]["tasks"]);
    assert_eq!(
        first
            .project_tasks(
                &warp_agent_bus::companion::TaskCommand::Operator(
                    warp_agent_bus::Operation::AgentRegister {
                        name: "not-a-gui-operation".into()
                    }
                ),
                5
            )
            .await
            .unwrap_err(),
        warp_agent_bus::ssh_remote::ConnectionError::FeatureUnavailable
    );
    controlled_agent_terminal(&profile).await;
    controlled_two_agents(&profile, &profile, false).await;
    controlled_worktree_team(&profile).await;
    // The alias resolves through a controlled config, not local project canonicalization.
    let mut missing = profile.clone();
    missing.remote_root.push_str("/missing-root");
    assert!(HostClient::connect(&missing).await.is_err());
}

async fn controlled_agent_terminal(profile: &SshProfile) {
    let mut owner = HostClient::connect(profile).await.unwrap();
    assert!(owner.capabilities().iter().any(|c| c == "managed_agent"));
    let launch = TerminalLaunch { fence: owner.fence().cloned(), session_id: Uuid::new_v4().to_string(),
        executable: "/bin/sh".into(), arguments: vec!["-c".into(),
            "printf 'REMOTE_ROOT=%s\\n' \"$PWD\"; while IFS= read -r input; do printf 'RECEIVED=%s\\n' \"$input\"; done".into()],
        columns: 80, rows: 24, agent_program: None, working_directory: None, guarded: false, label: None, session_kind: None };
    let state = owner.terminal_launch(launch.clone()).await.unwrap();
    assert_eq!(
        owner.terminal_launch(launch).await.unwrap().run_id,
        state.run_id
    );
    let expected_root = format!("REMOTE_ROOT={}", owner.canonical_root);
    terminal_output(&mut owner, &state, &expected_root).await;
    let mut next = owner;
    let attached = state;
    let mut input = terminal_command(&next, &attached, TerminalAction::TerminalInput);
    input.input = "Remote Unicode 多语言;$(not-a-command)\r"
        .as_bytes()
        .to_vec();
    input.input_sequence = 1;
    next.terminal_control(input.clone()).await.unwrap();
    let retry = next.terminal_control(input.clone()).await.unwrap();
    assert_eq!(retry.accepted_input_sequence, 1);
    input.input.push(b'!');
    assert_eq!(
        next.terminal_control(input).await.unwrap_err(),
        warp_agent_bus::ssh_remote::ConnectionError::Conflict
    );
    terminal_output(
        &mut next,
        &attached,
        "RECEIVED=Remote Unicode 多语言;$(not-a-command)",
    )
    .await;
    let stopped = next
        .terminal_control(terminal_command(
            &next,
            &attached,
            TerminalAction::TerminalStop,
        ))
        .await
        .unwrap();
    assert!(stopped.stop_requested);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let status = next
            .terminal_control(terminal_command(
                &next,
                &attached,
                TerminalAction::TerminalRead,
            ))
            .await
            .unwrap();
        if status.exit_code.is_some() && status.output_closed {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Remote Stop not observed"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    next.terminal_control(terminal_command(
        &next,
        &attached,
        TerminalAction::TerminalRelease,
    ))
    .await
    .unwrap();
    next.disconnect();
}

fn terminal_command(
    client: &HostClient,
    state: &TerminalState,
    action: TerminalAction,
) -> TerminalControl {
    TerminalControl {
        fence: client.fence().cloned(),
        session_id: state.session_id.clone(),
        run_id: state.run_id.clone(),
        action: action.into(),
        ..TerminalControl::default()
    }
}

async fn terminal_output(
    client: &mut HostClient,
    state: &TerminalState,
    expected: &str,
) -> TerminalState {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let result = client
            .terminal_control(terminal_command(
                client,
                state,
                TerminalAction::TerminalRead,
            ))
            .await
            .unwrap();
        if String::from_utf8_lossy(&result.output).contains(expected) {
            return result;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Missing remote terminal output"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

async fn controlled_worktree_team(profile: &SshProfile) {
    use warp_agent_bus::{companion::TaskCommand, ControllerOperation};
    // The provisioned loopback fixture deliberately shares this runner's filesystem.
    let owned = tempfile::tempdir_in(&profile.remote_root).unwrap();
    let main = owned.path().join("main checkout");
    let linked = owned.path().join("feature checkout");
    let unjoined = owned.path().join("unjoined");
    std::fs::create_dir(&main).unwrap();
    let git = |arguments: &[&str]| {
        let result = std::process::Command::new(warp_agent_bus::installation::git_executable().unwrap())
            .args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false", "-c", "core.hooksPath="])
            .args(arguments).current_dir(&main).output().unwrap();
        assert!(result.status.success(), "Controlled SSH Git fixture command succeeds");
    };
    git(&["init", "--initial-branch=main"]);
    std::fs::write(main.join("source.txt"), "base").unwrap();
    git(&["add", "source.txt"]);
    git(&["commit", "-m", "SSH worktree fixture"]);
    git(&["worktree", "add", "-b", "feature", linked.to_str().unwrap()]);
    git(&["worktree", "add", "-b", "unjoined", unjoined.to_str().unwrap()]);
    let mut first = profile.clone();
    first.remote_root = main.to_str().unwrap().into();
    let mut second = profile.clone();
    second.remote_root = linked.to_str().unwrap().into();
    for selected in [&first, &second] {
        let mut client = HostClient::connect(selected).await.unwrap();
        let joined = client.project_tasks(&TaskCommand::Controller(ControllerOperation::WorktreeJoin {
            root: client.canonical_root.clone(), request_id: Uuid::new_v4().to_string(),
        }), 1).await.unwrap();
        assert!(joined.get("value").is_some());
        client.disconnect();
    }
    controlled_two_agents(&first, &second, true).await;
}

async fn controlled_two_agents(profile: &SshProfile, receiver_profile: &SshProfile, worktree_team: bool) {
    use warp_agent_bus::Operation;
    let fixture =
        std::env::var("WARP_TEST_AGENT_FIXTURE").expect("Owned native Agent fixture executable");
    let mut one = HostClient::connect(profile).await.unwrap();
    let mut two = HostClient::connect(receiver_profile).await.unwrap();
    async fn launch(client: &mut HostClient, executable: &str) -> TerminalState {
        let state = client
            .terminal_launch(TerminalLaunch {
                fence: client.fence().cloned(),
                session_id: Uuid::new_v4().to_string(),
                executable: executable.into(),
                arguments: ["--exact", "managed_agent_child", "--ignored", "--nocapture"]
                    .map(str::to_owned)
                    .to_vec(),
                columns: 1000,
                rows: 24,
                agent_program: Some("fixture".into()), working_directory: None,
                guarded: false,
                label: None,
                session_kind: None,
            })
            .await
            .unwrap();
        terminal_output(client, &state, &format!("MCP_NATIVE_RUN={}", state.run_id)).await;
        state
    }
    let mut first = launch(&mut one, &fixture).await;
    let mut second = launch(&mut two, &fixture).await;
    if worktree_team {
        use warp_agent_bus::{ControllerOperation, companion::TaskCommand, transport::PanelQuery};
        let query = TaskCommand::Panel(PanelQuery { worktree:true, ..Default::default() });
        let panel = one.project_tasks(&query, 8).await.unwrap();
        let find = |name: &str| panel["value"]["candidates"].as_array().unwrap().iter()
            .find(|candidate| candidate["agent"]["name"].as_str() == Some(name)).unwrap().clone();
        let lead = find(&format!("fixture-{}", first.session_id));
        let worker = find(&format!("fixture-{}", second.session_id));
        assert!(one.project_tasks(&TaskCommand::Controller(ControllerOperation::WorktreeCoordinator {
            root:lead["root"].as_str().unwrap().into(), agent:lead["agent"]["id"].as_str().unwrap().into(),
            run:lead["run"].as_str().unwrap().into(), request_id:Uuid::new_v4().to_string(),
        }), 9).await.unwrap().get("value").is_some());
        assert!(one.project_tasks(&TaskCommand::Controller(ControllerOperation::WorktreeWorker {
            root:worker["root"].as_str().unwrap().into(), agent:worker["agent"]["id"].as_str().unwrap().into(),
            run:worker["run"].as_str().unwrap().into(), request_id:Uuid::new_v4().to_string(),
        }), 9).await.unwrap().get("value").is_some());
    }
    let panel = one.project_tasks(&warp_agent_bus::companion::TaskCommand::Panel(warp_agent_bus::transport::PanelQuery::default()), 10).await.unwrap();
    let scope = panel["value"]["collaboration_scope"].as_str().unwrap_or(panel["value"]["project"].as_str().unwrap()).to_owned();
    let published = one.project_tasks(&warp_agent_bus::companion::TaskCommand::Scoped { scope:scope.clone(),
        command:Box::new(warp_agent_bus::companion::TaskCommand::Operator(Operation::ContextPublish {
            resource_id:None, expected_revision:None, title:"Shared SSH analysis".into(),
            content:warp_agent_bus::context::ContextContent::Analysis { summary:"Reusable SSH findings".into(), findings:vec![] },
            source_revision:None, request_id:Uuid::new_v4().to_string() })) }, 11).await.unwrap();
    assert!(published.get("error").is_none(), "{published}");
    let reference:warp_agent_bus::context::ContextRef = serde_json::from_value(published["value"]["reference"].clone()).unwrap();
    let remembered = one.project_tasks(&TaskCommand::Scoped { scope:scope.clone(), command:Box::new(TaskCommand::Operator(
        Operation::ProjectMemoryUpdate { key:"ssh-contract".into(), reference:Some(reference.clone()),
            source_task:None, task_revision:None, expected_version:0, request_id:Uuid::new_v4().to_string() }
    )) }, 11).await.unwrap();
    assert!(remembered.get("error").is_none(), "{remembered}");
    let bootstrap = ssh_fixture_operation(&mut two, &mut second,
        Operation::ProjectBootstrap { cursor:None, limit:None }).await;
    assert_eq!(bootstrap["memory_reference"], serde_json::to_value(&reference).unwrap());
    let retrieved = ssh_fixture_operation(&mut two, &mut second, Operation::ContextGet { handoff_part: None, reference:reference.clone() }).await;
    assert_eq!(retrieved["context_summary"], "Reusable SSH findings");
    use warp_agent_bus::memory_library::{MemoryScope, MemoryTarget};
    let manage = |operation| TaskCommand::Scoped {
        scope: scope.clone(), command: Box::new(TaskCommand::Operator(operation)),
    };
    let added = one.project_tasks(&manage(Operation::MemoryAdd {
        scope: MemoryScope::Project, key: "managed-note".into(),
        title: "SSH memory".into(), body: "Project-only fixture.".into(),
    }), 12).await.unwrap();
    let digest = added["value"]["digest"].as_str().unwrap().to_owned();
    let list = manage(Operation::MemoryList { scope: MemoryScope::Project, cursor: None });
    let memories = one.project_tasks(&list, 13).await.unwrap();
    assert!(memories["value"]["entries"].as_array().unwrap().iter()
        .any(|entry| entry["key"] == "managed-note"));
    let removed = one.project_tasks(&manage(Operation::MemoryDelete {
        scope: MemoryScope::Project, key: "managed-note".into(),
        target: MemoryTarget::Curated { digest },
    }), 14).await.unwrap();
    assert_eq!(removed["value"]["deleted"], true);
    let memories = one.project_tasks(&list, 15).await.unwrap();
    assert!(!memories["value"]["entries"].as_array().unwrap().iter()
        .any(|entry| entry["key"] == "managed-note"));

    let receiver = format!("fixture-{}", second.session_id);
    let instruction = ssh_fixture_operation(
        &mut one,
        &mut first,
        Operation::AgentSend { content: Some(warp_agent_bus::context::Instruction { objective:"Remote fixture message".into(), context_refs:vec![reference] }), expects_result: true,
            to: receiver.clone(),
            body: "Remote fixture message".into(),
            subject: None,
            thread_id: None,
            reply_to: None,
            task_id: None,
            request_id: Uuid::new_v4().to_string(),
        },
    )
    .await;
    assert_eq!(
        ssh_fixture_operation(
            &mut two,
            &mut second,
            Operation::AgentInbox {
                cursor: None,
                limit: None,
            }
        )
        .await["has_message"],
        true
    );
    let ask = Operation::AgentAsk { task_id:None, reply_to:Some(instruction["id"].as_str().unwrap().into()),
        question:"Confirm the expected remote fixture behavior".into(), request_id:Uuid::new_v4().to_string() };
    let question = ssh_fixture_operation(&mut two, &mut second, ask.clone()).await;
    assert_eq!(ssh_fixture_operation(&mut two, &mut second, ask).await["id"], question["id"]);
    let answer = Operation::AgentAnswer { question_id:question["id"].as_str().unwrap().into(),
        answer:"Validate correlation and return the result".into(), request_id:Uuid::new_v4().to_string() };
    let decision = ssh_fixture_operation(&mut one, &mut first, answer.clone()).await;
    assert_eq!(decision["to"], instruction["to"]);
    assert_eq!(ssh_fixture_operation(&mut one, &mut first, answer).await["id"], decision["id"]);
    ssh_fixture_operation(&mut two, &mut second,
        Operation::AgentAck { message_id:decision["id"].as_str().unwrap().into() }).await;
    let returned = ssh_fixture_operation(
        &mut two, &mut second,
        Operation::AgentReply { handoff_ref: None,
            reply_to: instruction["id"].as_str().unwrap().into(),
            body: "Remote work finished; fixture checks passed".into(),
            outcome: warp_agent_bus::ReplyOutcome::Succeeded,
            request_id: Uuid::new_v4().to_string(),
        },
    ).await;
    assert_eq!(returned["kind"], "result_succeeded");
    assert_eq!(returned["reply_to"], instruction["id"]);
    let collected = ssh_fixture_operation(&mut one, &mut first,
        Operation::AgentInbox { cursor: None, limit: None }).await;
    assert!(collected["messages"].as_array().unwrap().iter().any(|m| m["id"] == returned["id"]));
    ssh_fixture_operation(&mut one, &mut first,
        Operation::AgentAck { message_id: returned["id"].as_str().unwrap().into() }).await;
    let assigned = ssh_fixture_operation(
        &mut one,
        &mut first,
        Operation::TaskAssign { context_refs: vec![],
            to: receiver,
            description: "SSH fixture work".into(),
            acceptance: "Message and review pass".into(),
            reviewer: None,
            dependencies: vec![],
            start_deadline: None,
            execution_timeout_seconds: None,
            review_timeout_seconds: None,
            request_id: Uuid::new_v4().to_string(),
        },
    )
    .await;
    let task = assigned["id"].as_str().unwrap().to_owned();
    let started = ssh_fixture_operation(
        &mut two,
        &mut second,
        Operation::TaskStart {
            task_id: task.clone(),
            revision: 1,
            expected_version: None,
            request_id: Uuid::new_v4().to_string(),
        },
    )
    .await;
    assert_eq!(started["state"], "running");
    let execution = ssh_fixture_operation(&mut two, &mut second,
        Operation::ExecutionThreadGet { task_id:task.clone() }).await;
    assert_eq!(execution["thread_id"], task);
    assert_eq!(execution["binding_terminal"], second.session_id);
    let submitted = ssh_fixture_operation(
        &mut two,
        &mut second,
        Operation::TaskSubmit { handoff: None,
            task_id: task.clone(),
            revision: 1,
            result: "Done".into(),
            evidence: "Actual SSH processes pass".into(),
            expected_version: None,
            attempt_id: Some(started["attempt_id"].as_str().unwrap().into()),
            request_id: Uuid::new_v4().to_string(),
            evidence_ids: vec![],
        },
    )
    .await;
    assert_eq!(submitted["state"], "submitted");
    let pin:warp_agent_bus::context::ContextRef = serde_json::from_value(submitted["handoff_ref"].clone()).unwrap();
    let handoff = ssh_fixture_operation(&mut one, &mut first,
        Operation::ContextGet { reference:pin.clone(), handoff_part:None }).await;
    assert_eq!(handoff["handoff_snapshot"]["task_id"], task);
    assert_eq!(handoff["handoff_snapshot"]["attempt_id"], started["attempt_id"]);
    assert_eq!(handoff["handoff_snapshot"]["binding"]["terminal"], second.session_id);

    assert_eq!(
        ssh_fixture_operation(
            &mut one,
            &mut first,
            Operation::TaskReview {
                task_id: task.clone(),
                revision: 1,
                accepted: true,
                feedback: "Verified".into(),
                expected_version: None,
                request_id: Uuid::new_v4().to_string(),
            }
        )
        .await["state"],
        "accepted"
    );
    if !worktree_team {
        let consumer = format!("fixture-{}", first.session_id);
        let assigned = ssh_fixture_operation(&mut two, &mut second, Operation::TaskAssign {
            to:consumer, description:"Continue from the reviewed handoff".into(), acceptance:"Preserve its exact source version".into(),
            context_refs:vec![pin.clone()], reviewer:None, dependencies:vec![], start_deadline:None,
            execution_timeout_seconds:None, review_timeout_seconds:None, request_id:Uuid::new_v4().to_string(),
        }).await;
        let next = assigned["id"].as_str().unwrap().to_owned();
        assert_eq!(assigned["context_refs"][0], serde_json::to_value(&pin).unwrap());
        let status = ssh_fixture_operation(&mut one, &mut first, Operation::ContextGet {
            reference:pin.clone(), handoff_part:Some(warp_agent_bus::handoff::HandoffPart::Status),
        }).await;
        assert_eq!(status["handoff_source"]["state"], "accepted");
        assert_eq!(ssh_fixture_operation(&mut one, &mut first, Operation::TaskGet { task_id:next.clone() }).await["state"], "queued");
        ssh_fixture_operation(&mut one, &mut first, Operation::TaskStart { task_id:next.clone(), revision:1,
            expected_version:None, request_id:Uuid::new_v4().to_string() }).await;
        let continued = ssh_fixture_operation(&mut one, &mut first, Operation::TaskSubmit { handoff:None,
            task_id:next.clone(), revision:1, result:"Continued through the existing task rules".into(),
            evidence:"Owned SSH MCP handoff accepted".into(), expected_version:None, attempt_id:None,
            evidence_ids:vec![], request_id:Uuid::new_v4().to_string(),
        }).await;
        assert_eq!(continued["state"], "submitted");
        assert_ne!(continued["handoff_ref"]["id"], submitted["handoff_ref"]["id"]);
        ssh_fixture_operation(&mut two, &mut second, Operation::TaskReview { task_id:next, revision:1,
            accepted:true, feedback:"Continuation verified".into(), expected_version:None, request_id:Uuid::new_v4().to_string() }).await;
    }
    let query = warp_agent_bus::companion::TaskCommand::Panel(
        warp_agent_bus::transport::PanelQuery { worktree:worktree_team, ..Default::default() },
    );
    let panel = one.project_tasks(&query, 10).await.unwrap();
    assert!(panel["value"]["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["id"] == task && entry["state"] == "accepted"));
    if worktree_team {
        let receiver_panel = two.project_tasks(&query, 10).await.unwrap();
        assert_eq!(panel["value"]["collaboration_scope"], receiver_panel["value"]["collaboration_scope"]);
        assert_ne!(one.fence().unwrap().project_id, two.fence().unwrap().project_id);
        assert_eq!(panel["value"]["worktree_branch"], "main");
        assert_eq!(receiver_panel["value"]["worktree_branch"], "feature");
        assert_eq!(receiver_panel["value"]["worktree_root"], two.canonical_root);
    }
    let mut other_profile = profile.clone();
    if worktree_team {
        other_profile.remote_root = std::path::Path::new(&profile.remote_root).parent().unwrap().join("unjoined").to_str().unwrap().into();
    } else { other_profile.remote_root.push_str("/isolated"); }
    std::fs::create_dir_all(&other_profile.remote_root).unwrap();
    let mut other = HostClient::connect(&other_profile).await.unwrap();
    let other_panel = other.project_tasks(&warp_agent_bus::companion::TaskCommand::Panel(warp_agent_bus::transport::PanelQuery::default()), 11).await.unwrap();
    if worktree_team {
        assert_eq!(other_panel["value"]["collaboration_scope"], panel["value"]["collaboration_scope"]);
        assert!(other_panel["value"]["tasks"].as_array().unwrap().iter().any(|entry| entry["id"] == task));
    } else {
        assert!(other_panel["value"]["tasks"].as_array().unwrap().is_empty());
    }
    assert!(other
        .terminal_control(terminal_command(
            &other,
            &first,
            TerminalAction::TerminalRead
        ))
        .await
        .is_err());
    other.disconnect();
    one.disconnect();
    two.disconnect();
}

async fn ssh_fixture_operation(
    client: &mut HostClient,
    state: &mut TerminalState,
    operation: warp_agent_bus::Operation,
) -> serde_json::Value {
    let mut input = terminal_command(client, state, TerminalAction::TerminalInput);
    input.input_sequence = state.accepted_input_sequence + 1;
    input.input = format!("{}\r", serde_json::to_string(&operation).unwrap()).into_bytes();
    *state = client.terminal_control(input).await.unwrap();
    let marker = format!("FIXTURE_RESULT_{}=", state.accepted_input_sequence);
    let output = terminal_output(client, state, &marker).await;
    let output = String::from_utf8_lossy(&output.output);
    serde_json::from_str(
        output
            .split(&marker)
            .nth(1)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .trim(),
    )
    .unwrap()
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "requires the controlled OpenSSH fixture"]
async fn established_terminal_socket_probes_and_fences_the_companion() {
    use std::process::Stdio;
    use warp_agent_bus::ssh_remote::ConnectionError;
    let config = std::env::var_os("WARP_TEST_SSH_CONFIG").expect("Controlled SSH config");
    let root = std::env::var("WARP_TEST_REMOTE_ROOT").expect("Remote fixture root");
    let companion = std::env::var("WARP_TEST_COMPANION_PATH").expect("Owned companion path");
    // OpenSSH appends a temporary suffix; macOS Unix sockets have a 104-byte limit.
    let directory = tempfile::Builder::new()
        .prefix("warpai-ssh-")
        .tempdir_in("/tmp")
        .unwrap();
    let socket = directory.path().join("ssh-control");
    let mut master = tokio::process::Command::new("ssh")
        .arg("-F")
        .arg(&config)
        .arg("-M")
        .arg("-S")
        .arg(&socket)
        .args([
            "-N",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "warpai-test",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !socket.exists() {
            assert!(
                master.try_wait().unwrap().is_none(),
                "Controlled SSH master exited"
            );
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    let profile = SshProfile {
        target: "observed-remote-host".into(),
        config_file: Some(config.into()),
        remote_root: root,
        companion_path: companion,
        remote_shell: RemoteShell::Posix,
    };
    let client = HostClient::connect_session(&profile, &socket, None)
        .await
        .unwrap();
    let config_path = profile.config_file.as_ref().unwrap();
    let native_arguments = vec![
        "-p".into(),
        "22222".into(),
        "-i".into(),
        config_path
            .parent()
            .unwrap()
            .join("client")
            .to_str()
            .unwrap()
            .into(),
        "-o".into(),
        format!(
            "UserKnownHostsFile={}",
            config_path.parent().unwrap().join("known_hosts").display()
        ),
        "127.0.0.1".into(),
    ];
    let native = HostClient::connect_arguments(&profile, &native_arguments)
        .await
        .unwrap();
    assert_eq!(native.account_id, client.account_id);
    assert_eq!(
        native.fence().unwrap().project_id,
        client.fence().unwrap().project_id
    );
    drop(native);
    use warp_agent_bus::ssh_files::{RemoteFiles, SshConnection};
    let selected_files = RemoteFiles::connect(
        profile.clone(),
        SshConnection::Multiplexed {
            socket: socket.clone(),
            wsl: None,
        },
    )
    .await
    .unwrap();
    controlled_remote_files(&selected_files).await;
    let native_files = RemoteFiles::connect(
        profile.clone(),
        SshConnection::Native {
            arguments: vec![
                "-F".into(),
                config_path.to_str().unwrap().into(),
                "warpai-test".into(),
            ],
            session: Uuid::new_v4().to_string(),
        },
    )
    .await
    .unwrap();
    controlled_remote_files(&native_files).await;
    let account = client.account_id.clone();
    assert!(!account.is_empty());
    let mut missing = profile.clone();
    missing.companion_path.push_str("-missing");
    assert_eq!(
        HostClient::connect_session(&missing, &socket, None)
            .await
            .err(),
        Some(ConnectionError::CompanionUnavailable)
    );
    drop(client);
    master.kill().await.unwrap();
    master.wait().await.unwrap();
    assert!(selected_files
        .list(&selected_files.canonical_root, 99)
        .await
        .is_err());
    assert!(
        !selected_files.connected(),
        "Closed master disables retained file attachment"
    );
    assert!(
        HostClient::connect_session(&profile, &socket, None)
            .await
            .is_err(),
        "Closed terminal must not reconnect to another host"
    );
}

async fn controlled_remote_files(files: &warp_agent_bus::ssh_files::RemoteFiles) {
    use remote_protocol::proto::{ProjectFileAction, ProjectFilesRequest};
    use warp_agent_bus::ssh_remote::ConnectionError;
    let directory = format!("file-check-{}", Uuid::new_v4());
    let name = format!(
        "{directory}/{}",
        if cfg!(windows) {
            "literal ' [1] 多语言.md"
        } else {
            "literal ' [1]*? 多语言.md"
        }
    );
    let control = |action, path: &str| ProjectFilesRequest {
        action: action as i32,
        path: path.into(),
        ..Default::default()
    };
    files
        .control(control(
            ProjectFileAction::ProjectDirectoryCreate,
            &directory,
        ))
        .await
        .unwrap();
    files
        .control(control(ProjectFileAction::ProjectFileCreate, &name))
        .await
        .unwrap();
    let absolute = format!("{}/{name}", files.canonical_root.trim_end_matches('/'));
    let (cached, original_hash) = files.download(&absolute).await.unwrap();
    assert_eq!(std::fs::read(&cached).unwrap(), b"");
    let bytes = b"# SSH SFTP\r\n\0binary\xff";
    let hash = files.save(&absolute, bytes, &original_hash).await.unwrap();
    let (cached, observed_hash) = files.download(&absolute).await.unwrap();
    assert_eq!(std::fs::read(&cached).unwrap(), bytes);
    assert_eq!(hash, observed_hash);
    assert_eq!(
        files
            .document_link(&absolute, "./linked image.svg")
            .unwrap(),
        format!(
            "{}/{directory}/linked image.svg",
            files.canonical_root.trim_end_matches('/')
        )
    );
    assert!(files
        .document_link(&absolute, "../../../outside.md")
        .is_err());
    assert_eq!(
        files
            .document_link(&absolute, "linked%20image.svg#figure")
            .unwrap(),
        files.document_link(&absolute, "linked image.svg").unwrap()
    );
    assert!(files.document_link(&absolute, "%00.md").is_err());
    assert!(files
        .document_link(&absolute, "%2e%2e/%2e%2e/%2e%2e/outside")
        .is_err());

    files.disconnect();
    assert_eq!(
        files.download(&absolute).await.unwrap_err(),
        ConnectionError::ConnectionLost
    );
    files.reconnect().await.unwrap();
    assert_eq!(files.current_hash(&absolute).await.unwrap(), hash);
    assert_eq!(
        std::fs::read(files.download(&absolute).await.unwrap().0).unwrap(),
        bytes
    );

    assert_eq!(
        files
            .save(&absolute, b"must not overwrite", &original_hash)
            .await
            .unwrap_err(),
        ConnectionError::Conflict
    );
    assert_eq!(
        std::fs::read(files.download(&absolute).await.unwrap().0).unwrap(),
        bytes
    );
    let snapshot = files
        .list(&format!("{}/{directory}", files.canonical_root), 77)
        .await
        .unwrap();
    assert_eq!(snapshot.entries[0].subtree_metadata.len(), 1);
    assert!(files
        .download(&format!("{}/../outside", files.canonical_root))
        .await
        .is_err());
    files
        .control(control(ProjectFileAction::ProjectFileDelete, &directory))
        .await
        .unwrap();
    assert_eq!(
        files.download(&absolute).await.unwrap_err(),
        ConnectionError::NotFound
    );
}

#[tokio::test]
#[ignore = "requires the controlled OpenSSH fixture"]
async fn native_ssh_file_tools_save_conflict_preview_resources_and_reconnect() {
    use warp_agent_bus::ssh_files::{RemoteFiles, SshConnection};
    let config = std::env::var("WARP_TEST_SSH_CONFIG").expect("Controlled SSH config");
    let profile = SshProfile {
        target: "warpai-test".into(),
        config_file: None,
        remote_root: std::env::var("WARP_TEST_REMOTE_ROOT").unwrap(),
        companion_path: std::env::var("WARP_TEST_COMPANION_PATH").unwrap(),
        remote_shell: if cfg!(windows) {
            RemoteShell::PowerShell
        } else {
            RemoteShell::Posix
        },
    };
    let connection = SshConnection::Native {
        arguments: vec!["-F".into(), config, "warpai-test".into()],
        session: "owned-native-file-fixture".into(),
    };
    let files = RemoteFiles::connect(profile.clone(), connection.clone())
        .await
        .unwrap();
    let shared = RemoteFiles::connect(profile.clone(), connection.clone())
        .await
        .unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&files, &shared),
        "Explorer and Review reuse the same attachment"
    );
    if let Ok(repository) = files.repository().await {
        assert_eq!(repository.identity, files.identity);
        let directory = format!("nested-cwd-{}", Uuid::new_v4());
        files
            .control(remote_protocol::proto::ProjectFilesRequest {
                action: remote_protocol::proto::ProjectFileAction::ProjectDirectoryCreate as i32,
                path: directory.clone(),
                ..Default::default()
            })
            .await
            .unwrap();
        let mut nested_profile = profile;
        nested_profile.remote_root =
            format!("{}/{directory}", files.canonical_root.trim_end_matches('/'));
        let nested = RemoteFiles::connect(nested_profile, connection)
            .await
            .unwrap();
        let parent = nested.repository().await.unwrap();
        assert_eq!(parent.identity, files.identity);
        assert_eq!(parent.canonical_root, files.canonical_root);
    }
    controlled_remote_files(&files).await;
}

#[tokio::test]
#[ignore = "requires the controlled OpenSSH fixture"]
async fn native_ssh_file_tools_master_revokes_existing_clients_but_not_native_ssh() {
    const CHILD: &str = "WARPAI_TEST_SSH_MASTER_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "native_ssh_file_tools_master_revokes_existing_clients_but_not_native_ssh", "--ignored", "--nocapture"])
            .env(CHILD, "yes").status().await.unwrap();
        assert!(status.success(), "Isolated SSH master policy acceptance failed");
        return;
    }
    use warp_agent_bus::{companion::TaskCommand, ssh_files::{set_ssh_enabled, RemoteFiles, SshConnection}};
    use remote_protocol::proto::{ProjectFileAction, ProjectFilesRequest};
    let config = std::env::var("WARP_TEST_SSH_CONFIG").unwrap();
    let profile = SshProfile {
        target: "warpai-test".into(), config_file: None,
        remote_root: std::env::var("WARP_TEST_REMOTE_ROOT").unwrap(),
        companion_path: std::env::var("WARP_TEST_COMPANION_PATH").unwrap(),
        remote_shell: if cfg!(windows) { RemoteShell::PowerShell } else { RemoteShell::Posix },
    };
    let connection = SshConnection::Native {
        arguments: vec!["-F".into(), config.clone(), "warpai-test".into()], session: "owned-master-policy".into(),
    };
    let mut tasks = connection.connect(&profile).await.unwrap();
    let files = RemoteFiles::connect(profile.clone(), connection.clone()).await.unwrap();
    let relative = format!("master-policy-{}.txt", Uuid::new_v4());
    let absolute = format!("{}/{}", files.canonical_root.trim_end_matches('/'), relative);
    files.control(ProjectFilesRequest { action: ProjectFileAction::ProjectFileCreate as i32,
        path: relative.clone(), ..Default::default() }).await.unwrap();
    let (_, hash) = files.download(&absolute).await.unwrap();
    set_ssh_enabled(false);
    assert!(!files.connected());
    assert!(files.download(&absolute).await.is_err());
    assert!(files.save(&absolute, b"must not write while off", &hash).await.is_err());
    assert!(files.reconnect().await.is_err());
    assert!(RemoteFiles::connect(profile.clone(), connection.clone()).await.is_err());
    assert!(tasks.project_tasks(&TaskCommand::Panel(Default::default()), 1).await.is_err());
    let native = tokio::process::Command::new("ssh")
        .args(["-F", &config, "warpai-test", "echo WARPAI_SSH_NATIVE_IO_OK"])
        .output().await.unwrap();
    assert!(native.status.success());
    assert!(String::from_utf8_lossy(&native.stdout).contains("WARPAI_SSH_NATIVE_IO_OK"));
    set_ssh_enabled(true);
    assert!(!files.connected(), "Re-enabling cannot silently restore a revoked attachment");
    assert!(files.download(&absolute).await.is_err());
    files.reconnect().await.unwrap();
    let (cache, observed) = files.download(&absolute).await.unwrap();
    assert_eq!(hash, observed);
    assert!(std::fs::read(cache).unwrap().is_empty());
    files.control(ProjectFilesRequest { action: ProjectFileAction::ProjectFileDelete as i32,
        path: relative, ..Default::default() }).await.unwrap();
}
#[path = "support/guarded_reconnect.rs"]
mod guarded_reconnect;

#[cfg(unix)]
#[tokio::test]
#[ignore = "requires a disposable Unix OpenSSH fixture"]
async fn controlled_ssh_guardian_retains_exact_run_across_bridge_exit() {
    fn quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    let config = std::env::var_os("WARP_TEST_SSH_CONFIG").expect("Controlled SSH config");
    let root = std::env::var("WARP_TEST_REMOTE_ROOT").expect("Remote fixture root");
    let helper = std::env::var("WARP_TEST_COMPANION_PATH").expect("Owned companion path");
    let state = tempfile::tempdir().unwrap();
    let invocation = format!("env {} {}", quote(&format!("XDG_DATA_HOME={}", state.path().display())), quote(&helper));
    let remote_command = format!(
        "exec {invocation} --guardian-stdio ssh",
    );
    let tty_resume = |session_id: &str| {
        let run = format!(
            "before=$(stty -g) || exit 10; {invocation} ctl resume --id {}; result=$?; if [ \"$result\" -ne 0 ]; then printf 'GUARDIAN_CLI_TTY_ERROR=exit_%s\\n' \"$result\"; exit \"$result\"; fi; after=$(stty -g) || exit 11; if [ \"$after\" != \"$before\" ]; then printf '%s\\n' GUARDIAN_CLI_TTY_ERROR=mode_mismatch; exit 12; fi; printf '%s\\n' GUARDIAN_CLI_TTY_RESTORED",
            quote(session_id),
        );
        let mut command = tokio::process::Command::new("ssh");
        command.arg("-F").arg(&config)
            .args(["-tt", "-o", "BatchMode=yes", "--", "warpai-test", &run]);
        command
    };
    let bridge = || {
        let mut command = tokio::process::Command::new("ssh");
        command.arg("-F").arg(&config)
            .args(["-T", "-o", "BatchMode=yes", "--", "warpai-test", &remote_command]);
        command
    };
    let cli = |args: &[String], tty: bool| {
        let arguments = args.iter().map(|argument| quote(argument)).collect::<Vec<_>>().join(" ");
        let run = format!("cd {} && exec {invocation} ctl {arguments}", quote(&root));
        let mut command = tokio::process::Command::new("ssh");
        command.arg("-F").arg(&config)
            .args([if tty { "-tt" } else { "-T" }, "-o", "BatchMode=yes", "--", "warpai-test", &run]);
        command
    };
    guarded_reconnect::verify_cli_launch_and_resume(
        cli, "/bin/sh",
        vec!["-c".into(), "printf 'GUARDIAN_PID=%s\\nSTARTED\\n' \"$$\"; while IFS= read -r line; do printf 'GUARDIAN_ECHO=%s\\n' \"$line\"; done".into()],
        std::time::Duration::from_secs(12),
    ).await;
    guarded_reconnect::verify_guarded_reconnect(
        &root, std::time::Duration::from_secs(12), bridge, Some(&tty_resume),
    ).await;
    let agent = std::env::var("WARP_TEST_AGENT_FIXTURE").expect("Owned native Agent fixture executable");
    let retention = |directory: &str, action: &str, name: &str| {
        let run = format!("cd {} && exec {invocation} ctl {} {}", quote(directory), quote(action), quote(name));
        let mut command = tokio::process::Command::new("ssh");
        command.arg("-F").arg(&config).args(["-T", "-o", "BatchMode=yes", "--", "warpai-test", &run]);
        command
    };
    guarded_reconnect::verify_detached_agent_delivery(&root, &agent, bridge, retention).await;
    guarded_reconnect::verify_cli_stop_survives_caller(&root, &helper, bridge()).await;
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "requires a disposable Windows OpenSSH fixture"]
async fn controlled_windows_ssh_guardian_retains_exact_conpty() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let config = std::env::var_os("WARP_TEST_SSH_CONFIG").expect("Controlled SSH config");
    let root = std::env::var("WARP_TEST_REMOTE_ROOT").expect("Remote fixture root");
    let helper = std::env::var("WARP_TEST_COMPANION_PATH").expect("Owned companion path");
    let powershell = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let encode = |script: &str| STANDARD.encode(
        script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()
    );
    let ssh = |terminal: &str, script: &str| {
        let remote = format!(
            "powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -EncodedCommand {}", encode(script)
        );
        let mut command = tokio::process::Command::new("ssh");
        command.arg("-F").arg(&config)
            .args([terminal, "-o", "BatchMode=yes", "--", "warpai-test", &remote]);
        command
    };
    let helper = helper.replace('\'', "''");
    let bridge = || ssh("-T", &format!("& '{helper}' --guardian-stdio ssh; exit $LASTEXITCODE"));
    let bootstrap = include_str!("../../../app/assets/bundled/bootstrap/pwsh.ps1")
        .split_once("#region Warpai session control").unwrap().1
        .split_once("#endregion").unwrap().0;
    let bootstrap_file = std::path::Path::new(&root).parent().unwrap().join("warpai-control.ps1");
    std::fs::write(&bootstrap_file, bootstrap).unwrap();
    let resume = |session_id: &str| ssh("-tt", &format!(
        "$before = [Console]::TreatControlCAsInput; & '{helper}' ctl resume --id '{session_id}'; \
         if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}; \
         if ([Console]::TreatControlCAsInput -ne $before) {{ exit 12 }}; \
         [Console]::WriteLine('GUARDIAN_CLI_TTY_RESTORED')"
    ));
    let cli = |args: &[String], tty: bool| {
        let literal = |value: &str| format!("'{}'", value.replace('\'', "''"));
        let arguments = args.iter().map(|argument| literal(argument)).collect::<Vec<_>>().join(" ");
        let invoke = if tty {
            let source = literal(bootstrap_file.to_str().unwrap());
            format!(". {source}; if (-not (Get-Command warpai -CommandType Function -ErrorAction SilentlyContinue)) {{ exit 13 }}; warpai {arguments}")
        } else {
            format!("& '{helper}' ctl {arguments}")
        };
        ssh(if tty { "-tt" } else { "-T" }, &format!(
            "Set-Location -LiteralPath {}; {invoke}; exit $LASTEXITCODE",
            literal(&root),
        ))
    };
    let run_arguments = vec![
        "-NoLogo".into(), "-NoProfile".into(), "-EncodedCommand".into(),
        encode("$ErrorActionPreference='Stop'; [Console]::WriteLine('GUARDIAN_PID=' + $PID); [Console]::WriteLine('STARTED'); while ($null -ne ($line = [Console]::ReadLine())) { [Console]::WriteLine('GUARDIAN_ECHO=' + $line) }"),
    ];
    guarded_reconnect::verify_cli_launch_and_resume(
        cli, powershell.to_str().unwrap(), run_arguments.clone(), std::time::Duration::from_secs(12),
    ).await;
    guarded_reconnect::verify_guarded_command(
        &root, std::time::Duration::from_secs(12), bridge, Some(&resume),
        powershell.to_str().unwrap(),
        run_arguments,
    ).await;
}
