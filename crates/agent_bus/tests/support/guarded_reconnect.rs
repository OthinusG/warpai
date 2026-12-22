//! Native SSH and WSL fixture that exercises the gated private wire.
use remote_protocol::proto::*;
use remote_protocol::protocol::{
    read_message_with_limit, write_message_with_limit, MAX_MANAGED_MESSAGE_SIZE,
};
use tokio::{
    process::Command,
    time::{sleep, timeout, Duration, Instant},
};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use uuid::Uuid;

struct Bridge {
    child: tokio::process::Child,
    input: tokio_util::compat::Compat<tokio::process::ChildStdin>,
    output: tokio_util::compat::Compat<tokio::process::ChildStdout>,
}

impl Bridge {
    fn connect(mut command: Command) -> Self {
        use std::process::Stdio;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("Controlled transport process");
        let input = child.stdin.take().unwrap().compat_write();
        let output = child.stdout.take().unwrap().compat();
        Self {
            child,
            input,
            output,
        }
    }

    async fn call(&mut self, operation: managed_request::Operation) -> managed_response::Result {
        let request_id = Uuid::new_v4().to_string();
        let request = ClientMessage {
            request_id: request_id.clone(),
            message: Some(client_message::Message::Managed(ManagedRequest {
                operation: Some(operation),
            })),
        };
        let reply = timeout(Duration::from_secs(20), async {
            write_message_with_limit(&mut self.input, &request, MAX_MANAGED_MESSAGE_SIZE).await?;
            read_message_with_limit::<ServerMessage>(&mut self.output, MAX_MANAGED_MESSAGE_SIZE)
                .await
        })
        .await
        .expect("SSH request deadline")
        .expect("Controlled guardian reply");
        assert_eq!(reply.request_id, request_id);
        let Some(server_message::Message::Managed(reply)) = reply.message else {
            panic!("Expected managed reply");
        };
        reply.result.unwrap()
    }

    async fn open(&mut self, root: &str) -> (ManagedFence, AccountFence) {
        let managed_response::Result::Initialized(init) = self
            .call(managed_request::Operation::Initialize(ManagedInitialize {
                protocol_major: remote_protocol::managed::PROTOCOL_MAJOR,
            }))
            .await
        else {
            panic!("Guardian handshake required");
        };
        let account = init.account_fence.expect("Guardian account admission");
        assert!(!init
            .capabilities
            .iter()
            .any(|cap| cap == "guarded_remote_sessions_v1"));
        let managed_response::Result::ProjectOpened(opened) = self
            .call(managed_request::Operation::ProjectOpen(ProjectOpen {
                fence: init.fence,
                root: root.into(),
            }))
            .await
        else {
            panic!("Fixture project must open");
        };
        (opened.fence.unwrap(), account)
    }

    async fn terminal(&mut self, request: TerminalControl) -> TerminalState {
        match self
            .call(managed_request::Operation::TerminalControl(request))
            .await
        {
            managed_response::Result::TerminalState(state) => state,
            other => panic!("Expected terminal state, got {other:?}"),
        }
    }
}

#[cfg(windows)]
pub async fn verify_same_guardian(root: &str, first: Command, second: Command) {
    let mut first = Bridge::connect(first);
    let (first_fence, first_owner) = first.open(root).await;
    eprintln!("Guardian fixture: first route admitted; opening second route");
    let mut second = Bridge::connect(second);
    let (second_fence, second_owner) = second.open(root).await;
    assert_eq!(first_owner.guardian_id, second_owner.guardian_id);
    assert_eq!(first_owner.boot_id, second_owner.boot_id);
    assert_ne!(first_fence.service_id, second_fence.service_id);
    assert_ne!(first_fence.project_id, second_fence.project_id);
}

pub async fn verify_guarded_reconnect(
    root: &str,
    bridge_gap: Duration,
    command: impl Fn() -> Command,
    tty_resume: Option<&dyn Fn(&str) -> Command>,
) {
    verify_guarded_command(
        root, bridge_gap, command, tty_resume, "/bin/sh",
        vec!["-c".into(), "printf 'GUARDIAN_PID=%s\\n' \"$$\"; while IFS= read -r l; do printf 'GUARDIAN_ECHO=%s\\n' \"$l\"; done".into()],
    ).await;
}

pub async fn verify_guarded_command(
    root: &str,
    bridge_gap: Duration,
    command: impl Fn() -> Command,
    tty_resume: Option<&dyn Fn(&str) -> Command>,
    executable: &str,
    arguments: Vec<String>,
) {
    let mut first = Bridge::connect(command());
    let (fence, _) = first.open(root).await;
    let session_id = Uuid::new_v4().to_string();
    let managed_response::Result::TerminalState(launched) = first.call(
        managed_request::Operation::TerminalLaunch(TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: session_id.clone(),
            executable: executable.into(),
            arguments,
            columns: 80,
            rows: 24,
            guarded: true,
            session_kind: Some(TerminalSessionKind::Command as i32),
            ..Default::default()
        })
    ).await else {
        panic!("Guarded native launch required");
    };
    let request =
        |fence: &ManagedFence, state: &TerminalState, action: TerminalAction| TerminalControl {
            fence: Some(fence.clone()),
            session_id: session_id.clone(),
            run_id: state.run_id.clone(),
            action: action as i32,
            attachment_id: state.attachment_id.clone(),
            attachment_generation: state.attachment_generation,
            ..Default::default()
        };
    let deadline = Instant::now() + Duration::from_secs(10);
    let pid = loop {
        let state = first
            .terminal(request(&fence, &launched, TerminalAction::TerminalRead))
            .await;
        let output = String::from_utf8_lossy(&state.output);
        if let Some(pid) = output.lines().find_map(|line| {
            let (_, pid) = line.split_once("GUARDIAN_PID=")?;
            let end = pid.find(|character: char| !character.is_ascii_digit()).unwrap_or(pid.len());
            pid[..end]
                .parse::<u32>()
                .ok()
        }) {
            break pid;
        }
        assert!(Instant::now() < deadline);
        sleep(Duration::from_millis(20)).await;
    };
    first.child.kill().await.unwrap();
    drop(first);
    sleep(bridge_gap).await;
    if let Some(resume) = tty_resume {
        verify_cli_tty(resume(&session_id), pid).await;
    }

    let mut second = Bridge::connect(command());
    let (rejoined, _) = second.open(root).await;
    assert_eq!(rejoined.service_id, fence.service_id);
    assert_eq!(rejoined.service_boot_id, fence.service_boot_id);
    assert_eq!(rejoined.project_id, fence.project_id);
    assert_ne!(rejoined.connection_id, fence.connection_id);
    let mut attach = request(&rejoined, &launched, TerminalAction::TerminalAttach);
    attach.attachment_id.clear();
    attach.attachment_generation = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    let attached = loop {
        match second
            .call(managed_request::Operation::TerminalControl(attach.clone()))
            .await
        {
            managed_response::Result::TerminalState(state) => break state,
            managed_response::Result::Error(error)
                if error.code == ManagedErrorCode::ManagedConflict as i32
                    && Instant::now() < deadline =>
            {
                sleep(Duration::from_millis(20)).await
            }
            other => panic!("The original run must accept a new writer: {other:?}"),
        }
    };
    assert_eq!(attached.run_id, launched.run_id);
    assert!(attached.attachment_generation > launched.attachment_generation);
    let mut resize = request(&rejoined, &attached, TerminalAction::TerminalResize);
    resize.columns = 100;
    resize.rows = 30;
    resize.resize_sequence = 1;
    assert_eq!(
        second
            .terminal(resize.clone())
            .await
            .accepted_resize_sequence,
        1
    );
    assert_eq!(
        second
            .terminal(resize.clone())
            .await
            .accepted_resize_sequence,
        1
    );
    resize.columns = 101;
    let conflict = second
        .call(managed_request::Operation::TerminalControl(resize))
        .await;
    assert!(matches!(conflict, managed_response::Result::Error(error)
        if error.code == ManagedErrorCode::ManagedConflict as i32));

    let stale = second
        .call(managed_request::Operation::TerminalControl(request(
            &rejoined,
            &launched,
            TerminalAction::TerminalRead,
        )))
        .await;
    assert!(matches!(stale, managed_response::Result::Error(error)
        if error.code == ManagedErrorCode::ManagedStaleAttachment as i32));

    let mut input = request(&rejoined, &attached, TerminalAction::TerminalInput);
    input.input_sequence = 1;
    input.input = b"after-reconnect\r".to_vec();
    second.terminal(input).await;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let state = second
            .terminal(request(&rejoined, &attached, TerminalAction::TerminalRead))
            .await;
        let output = String::from_utf8_lossy(&state.output);
        if output.contains("GUARDIAN_ECHO=after-reconnect") {
            assert!(output.contains(&format!("GUARDIAN_PID={pid}")));
            break;
        }
        assert!(Instant::now() < deadline);
        sleep(Duration::from_millis(20)).await;
    }
    let stopped = second
        .terminal(request(&rejoined, &attached, TerminalAction::TerminalStop))
        .await;
    assert!(stopped.stop_requested);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let state = second
            .terminal(request(&rejoined, &attached, TerminalAction::TerminalRead))
            .await;
        if state.output_closed && state.processes_active == Some(false) {
            assert!(state.exit_code.is_some());
            break;
        }
        assert!(Instant::now() < deadline);
        sleep(Duration::from_millis(20)).await;
    }
}

async fn verify_cli_tty(mut command: Command, pid: u32) {
    use std::process::Stdio;
    use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

    async fn expect_marker(output: &mut (impl AsyncRead + Unpin), expected: &str) -> Vec<u8> {
        timeout(Duration::from_secs(10), async {
            let mut text = Vec::new();
            let mut buffer = [0; 256];
            loop {
                let count = output.read(&mut buffer).await.unwrap();
                assert_ne!(count, 0, "Missing {expected}");
                text.extend_from_slice(&buffer[..count]);
                let observed = String::from_utf8_lossy(&text);
                assert!(!observed.contains("GUARDIAN_CLI_TTY_ERROR="), "Native TTY cleanup failed");
                if observed.contains(expected) { return text; }
                if text.len() > 8192 { text.drain(..4096); }
            }
        }).await.unwrap_or_else(|_| panic!("TTY deadline waiting for {expected}"))
    }

    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped())
        .kill_on_drop(true).spawn().expect("Owned SSH TTY");
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let attached = expect_marker(&mut output, &format!("GUARDIAN_PID={pid}")).await;
    assert!(attached.windows(b"\x1b]9278;g;1\x07".len()).any(|part| part == b"\x1b]9278;g;1\x07"));
    input.write_all(b"through-cli\r").await.unwrap();
    expect_marker(&mut output, "GUARDIAN_ECHO=through-cli").await;
    let signal = warp_agent_bus::companion_ctl::DETACH_INPUT;
    input.write_all(&signal[..3]).await.unwrap();
    sleep(Duration::from_millis(100)).await;
    input.write_all(&signal[3..]).await.unwrap();
    let detached = expect_marker(&mut output, "GUARDIAN_CLI_TTY_RESTORED").await;
    assert!(detached.windows(b"\x1b]9278;g;0\x07".len()).any(|part| part == b"\x1b]9278;g;0\x07"));
    assert!(timeout(Duration::from_secs(10), child.wait()).await.unwrap().unwrap().success());
}

#[cfg(unix)]
pub async fn verify_detached_agent_delivery(
    root: &str, executable: &str, command: impl Fn() -> Command,
    retention: impl Fn(&str, &str, &str) -> Command,
) {
    use warp_agent_bus::Operation;

    fn control(fence: &ManagedFence, run: &TerminalState, action: TerminalAction) -> TerminalControl {
        TerminalControl {
            fence: Some(fence.clone()),
            session_id: run.session_id.clone(),
            run_id: run.run_id.clone(),
            action: action as i32,
            attachment_id: run.attachment_id.clone(),
            attachment_generation: run.attachment_generation,
            ..Default::default()
        }
    }

    async fn output(bridge: &mut Bridge, fence: &ManagedFence, run: &TerminalState, marker: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = bridge.terminal(control(fence, run, TerminalAction::TerminalRead)).await;
            let output = String::from_utf8_lossy(&state.output);
            if output.contains(marker) { return output.into_owned(); }
            assert!(Instant::now() < deadline, "Native Agent never emitted {marker}");
            sleep(Duration::from_millis(20)).await;
        }
    }

    async fn launch(bridge: &mut Bridge, fence: &ManagedFence, executable: &str, kind: TerminalSessionKind) -> TerminalState {
        let result = bridge.call(managed_request::Operation::TerminalLaunch(TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::new_v4().to_string(),
            executable: executable.into(),
            arguments: ["--exact", "managed_agent_child", "--ignored", "--nocapture"].map(str::to_owned).to_vec(),
            columns: 1000,
            rows: 24,
            guarded: true,
            agent_program: Some("fixture".into()),
            session_kind: Some(kind as i32),
            ..Default::default()
        })).await;
        let managed_response::Result::TerminalState(run) = result else {
            panic!("Guarded Agent launch failed: {result:?}");
        };
        output(bridge, fence, &run, &format!("MCP_NATIVE_RUN={}", run.run_id)).await;
        let mut resize = TerminalControl {
            columns: 1000,
            rows: 1000,
            resize_sequence: 1,
            ..control(fence, &run, TerminalAction::TerminalResize)
        };
        let oversized = bridge.call(managed_request::Operation::TerminalControl(resize.clone())).await;
        assert!(matches!(oversized, managed_response::Result::Error(error)
            if error.code == ManagedErrorCode::ManagedCapacityExceeded as i32));
        resize.rows = 24;
        let resized = bridge.terminal(resize).await;
        assert_eq!(resized.accepted_resize_sequence, 1);
        resized
    }

    async fn operation(bridge: &mut Bridge, fence: &ManagedFence, run: &mut TerminalState, sequence: u64, operation: Operation) -> serde_json::Value {
        *run = bridge.terminal(TerminalControl {
            input: format!("{}\r", serde_json::to_string(&operation).unwrap()).into_bytes(),
            input_sequence: run.accepted_input_sequence + 1,
            ..control(fence, run, TerminalAction::TerminalInput)
        }).await;
        let marker = format!("FIXTURE_RESULT_{sequence}=");
        let output = output(bridge, fence, run, &marker).await;
        serde_json::from_str(output.split_once(&marker).unwrap().1.lines().next().unwrap()).unwrap()
    }

    async fn attach(bridge: &mut Bridge, fence: &ManagedFence, run: &TerminalState) -> TerminalState {
        let attached = bridge.terminal(TerminalControl {
            attachment_id: String::new(),
            attachment_generation: 0,
            ..control(fence, run, TerminalAction::TerminalAttach)
        }).await;
        assert_eq!(attached.run_id, run.run_id);
        attached
    }

    let root = tempfile::tempdir_in(root).unwrap();
    // Keep CLI project discovery inside this fixture even when the SSH parent is a checkout.
    for args in [
        &["init", "--initial-branch=main"][..],
        &["commit", "--allow-empty", "-m", "SSH retention fixture"],
    ] {
        let status = std::process::Command::new(warp_agent_bus::installation::git_executable().unwrap())
            .args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                "-c", "commit.gpgsign=false", "-c", "core.hooksPath="])
            .args(args).current_dir(root.path()).status().unwrap();
        assert!(status.success(), "SSH retention fixture requires a valid checkout");
    }
    let canonical = root.path().canonicalize().unwrap();
    let path = canonical.to_str().unwrap();
    assert_eq!(warp_agent_bus::project_root(root.path()).unwrap(), path);
    let mut sender = Bridge::connect(command());
    let (sender_fence, account) = sender.open(path).await;
    let mut sender_run = launch(&mut sender, &sender_fence, executable, TerminalSessionKind::Agent).await;
    let mut receiver = Bridge::connect(command());
    let (receiver_fence, _) = receiver.open(path).await;
    let mut receiver_run = launch(&mut receiver, &receiver_fence, executable, TerminalSessionKind::ForegroundAgent).await;
    let ready = operation(&mut receiver, &receiver_fence, &mut receiver_run, 1, Operation::AgentReady).await;
    assert_eq!(ready["ready"], true);

    let name = format!("fixture-{}", receiver_run.session_id);
    let wrong = tempfile::tempdir_in(path).unwrap();
    std::fs::create_dir(wrong.path().join(".git")).unwrap();
    // The caller's checkout must not constrain an account-wide exact name.
    let other = wrong.path().to_str().unwrap();
    assert!(retention(other, "keep", &name).output().await.unwrap().status.success());
    assert!(retention(other, "unkeep", &name).output().await.unwrap().status.success());
    assert!(!retention(path, "keep", "fixture-00000000").output().await.unwrap().status.success());
    let mut first = retention(path, "keep", &name);
    let mut second = retention(other, "keep", &name);
    let (one, two) = tokio::join!(first.output(), second.output());
    for output in [one.unwrap(), two.unwrap()] {
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("may close"));
    }
    receiver.child.kill().await.unwrap();
    drop(receiver);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let result = sender.call(managed_request::Operation::AccountCatalogInspect(AccountCatalogInspect {
            fence: Some(account.clone()),
            session_id: receiver_run.session_id.clone(),
            run_id: receiver_run.run_id.clone(),
            ..Default::default()
        })).await;
        let managed_response::Result::AccountCatalogRow(row) = result else {
            panic!("Guarded Agent catalog inspect failed: {result:?}");
        };
        assert_eq!(row.state, "live");
        if row.writer_attached == Some(false) { break; }
        assert!(Instant::now() < deadline, "Receiver bridge did not release its writer");
        sleep(Duration::from_millis(20)).await;
    }

    assert!(!retention(path, "unkeep", &name).output().await.unwrap().status.success());
    let sent = operation(&mut sender, &sender_fence, &mut sender_run, 1, Operation::AgentSend {
        to: format!("fixture-{}", receiver_run.session_id),
        body: "Remote fixture message".into(),
        content: None,
        expects_result: false,
        subject: None,
        thread_id: None,
        reply_to: None,
        task_id: None,
        request_id: Uuid::new_v4().to_string(),
    }).await;
    let id = Uuid::parse_str(sent["id"].as_str().unwrap()).unwrap();
    let receipt = root.path().join(format!("agent-wake-{}-{id}", receiver_run.session_id));
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::fs::read_to_string(&receipt).as_deref().ok() != Some(receiver_run.run_id.as_str()) {
        assert!(Instant::now() < deadline, "The original Agent did not consume the wake while detached");
        sleep(Duration::from_millis(20)).await;
    }

    let mut receiver = Bridge::connect(command());
    let (rejoined, _) = receiver.open(path).await;
    assert_eq!(rejoined.service_boot_id, receiver_fence.service_boot_id);
    assert_ne!(rejoined.connection_id, receiver_fence.connection_id);
    let mut attached = attach(&mut receiver, &rejoined, &receiver_run).await;
    assert!(retention(path, "unkeep", &name).output().await.unwrap().status.success());
    assert!(retention(path, "keep", &name).output().await.unwrap().status.success());
    let retained = output(&mut receiver, &rejoined, &attached, "PEER_NOTIFICATION_RECEIVED").await;
    assert_eq!(retained.matches("PEER_NOTIFICATION_RECEIVED").count(), 1);
    let inbox = operation(&mut receiver, &rejoined, &mut attached, 2, Operation::AgentInbox { cursor: None, limit: None }).await;
    assert!(inbox["messages"].as_array().unwrap().iter().any(|message| message["id"] == id.to_string()));

    operation(&mut receiver, &rejoined, &mut attached, 3, Operation::AgentAck { message_id: id.to_string() }).await;
    let ready = operation(&mut receiver, &rejoined, &mut attached, 4, Operation::AgentReady).await;
    assert_eq!(ready["ready"], true);
    receiver.terminal(control(&rejoined, &attached, TerminalAction::TerminalDetach)).await;
    receiver.child.kill().await.unwrap();
    drop(receiver);

    let assigned = operation(&mut sender, &sender_fence, &mut sender_run, 2, Operation::TaskAssign {
        to: format!("fixture-{}", receiver_run.session_id),
        description: "Owned detached task fixture".into(),
        acceptance: "Commit a task receipt before any bridge is reopened".into(),
        context_refs: vec![], reviewer: None, dependencies: vec![], start_deadline: None,
        execution_timeout_seconds: None, review_timeout_seconds: None, request_id: Uuid::new_v4().to_string(),
    }).await;
    let task = Uuid::parse_str(assigned["id"].as_str().unwrap()).unwrap();
    assert_eq!(assigned["state"], "queued");
    sender.terminal(control(&sender_fence, &sender_run, TerminalAction::TerminalDetach)).await;
    sender.child.kill().await.unwrap();
    drop(sender);
    std::fs::write(root.path().join("owned-bridges-closed"), b"").unwrap();
    let receipt = root.path().join(format!("agent-task-{}-{task}", receiver_run.session_id));
    let deadline = Instant::now() + Duration::from_secs(10);
    let receipt: serde_json::Value = loop {
        if let Some(receipt) = std::fs::read(&receipt).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()) {
            break receipt;
        }
        assert!(Instant::now() < deadline, "The original Agent did not submit the tracked task with both bridges closed");
        sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(receipt["run"], receiver_run.run_id);
    let attempt = Uuid::parse_str(receipt["attempt"].as_str().unwrap()).unwrap();

    let mut sender = Bridge::connect(command());
    let (sender_fence, _) = sender.open(path).await;
    let mut sender_run = attach(&mut sender, &sender_fence, &sender_run).await;
    let submitted = operation(&mut sender, &sender_fence, &mut sender_run, 3, Operation::TaskGet { task_id: task.to_string() }).await;
    assert_eq!(submitted["state"], "submitted");
    assert_eq!(submitted["attempt_id"], attempt.to_string());
    let mut receiver = Bridge::connect(command());
    let (rejoined, _) = receiver.open(path).await;
    let attached = attach(&mut receiver, &rejoined, &attached).await;
    for (bridge, fence, run) in [(&mut sender, &sender_fence, &sender_run), (&mut receiver, &rejoined, &attached)] {
        assert!(bridge.terminal(control(fence, run, TerminalAction::TerminalStop)).await.stop_requested);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = bridge.terminal(control(fence, run, TerminalAction::TerminalRead)).await;
            if state.output_closed && state.processes_active == Some(false) {
                assert!(state.exit_code.is_some());
                break;
            }
            assert!(Instant::now() < deadline, "Guarded Agent must exit and drain before the next account test");
            sleep(Duration::from_millis(20)).await;
        }
    }
}

#[cfg(unix)]
pub async fn verify_cli_stop_survives_caller(root: &str, helper: &str, command: Command) {
    let mut bridge = Bridge::connect(command);
    let (fence, _) = bridge.open(root).await;
    let mut runs = Vec::new();
    let mut session = *Uuid::new_v4().as_bytes();
    for (order, script) in [
        "IFS= read -r trigger; exec \"$1\" ctl stop",
        "while IFS= read -r line; do :; done",
    ].into_iter().enumerate() {
        // The registry dispatches in ID order; terminate the caller first.
        session[15] = order as u8;
        let result = bridge.call(managed_request::Operation::TerminalLaunch(TerminalLaunch {
            fence: Some(fence.clone()),
            session_id: Uuid::from_bytes(session).to_string(),
            executable: "/bin/sh".into(),
            arguments: vec!["-c".into(), script.into(), "warpai-fixture".into(), helper.into()],
            columns: 80,
            rows: 24,
            guarded: true,
            session_kind: Some(TerminalSessionKind::Command as i32),
            ..Default::default()
        })).await;
        let managed_response::Result::TerminalState(state) = result else {
            panic!("Stop fixture launch failed: {result:?}");
        };
        assert_eq!(state.processes_active, Some(true));
        runs.push(state);
    }
    let request = |state: &TerminalState, action: TerminalAction| TerminalControl {
        fence: Some(fence.clone()),
        session_id: state.session_id.clone(),
        run_id: state.run_id.clone(),
        action: action as i32,
        attachment_id: state.attachment_id.clone(),
        attachment_generation: state.attachment_generation,
        ..Default::default()
    };
    bridge.terminal(TerminalControl {
        input: b"stop\r".to_vec(),
        input_sequence: 1,
        ..request(&runs[0], TerminalAction::TerminalInput)
    }).await;
    let deadline = Instant::now() + Duration::from_secs(10);
    for run in runs {
        loop {
            let state = bridge.terminal(request(&run, TerminalAction::TerminalRead)).await;
            if state.output_closed && state.processes_active == Some(false) {
                assert!(state.exit_code.is_some());
                break;
            }
            assert!(Instant::now() < deadline, "CLI stop must finish both captured runs");
            sleep(Duration::from_millis(20)).await;
        }
    }
}

/// A task launched through the user command survives its originating SSH/WSL bridge.
pub async fn verify_cli_launch_and_resume(
    command: impl Fn(&[String], bool) -> Command,
    executable: &str,
    arguments: Vec<String>,
    delay: Duration,
) {
    use std::process::Stdio;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn wait_for(output: &mut tokio::process::ChildStdout, pattern: &str) -> String {
        timeout(Duration::from_secs(10), async {
            let mut collected = Vec::new();
            let mut buffer = [0u8; 512];
            loop {
                let count = output.read(&mut buffer).await.unwrap();
                assert_ne!(count, 0, "Missing CLI receipt {pattern}");
                collected.extend_from_slice(&buffer[..count]);
                let text = String::from_utf8_lossy(&collected);
                if text.contains(pattern) { return text.into_owned(); }
                assert!(collected.len() <= 32 * 1024, "Fixture output must stay bounded");
            }
        }).await.unwrap()
    }

    let label = format!("cli-task-{}", Uuid::new_v4().simple());
    let mut launch = vec!["run".into(), executable.into()];
    launch.extend(arguments);
    launch.extend(["--name".into(), label.clone()]);
    let mut original = command(&launch, true).stdin(Stdio::piped()).stdout(Stdio::piped())
        .kill_on_drop(true).spawn().unwrap();
    let output = wait_for(original.stdout.as_mut().unwrap(), "STARTED").await;
    let pid = output.split_once("GUARDIAN_PID=").and_then(|(_, tail)| {
        let end = tail.find(|character: char| !character.is_ascii_digit())?;
        tail[..end].parse::<u32>().ok()
    }).expect("Original native task PID");
    assert!(pid > 1);
    original.kill().await.unwrap();
    drop(original);
    sleep(delay).await;

    let all = timeout(Duration::from_secs(10), command(&["list".into()], false).output())
        .await.unwrap().unwrap();
    assert!(all.status.success());
    let list = String::from_utf8_lossy(&all.stdout);
    let id = list.lines().find(|line| line.contains(&label) && line.contains(" live "))
        .and_then(|line| line.split_whitespace().next()).expect("Short ID for the live CLI task");
    let list = command(&["list".into(), "--json".into()], false).output().await.unwrap();
    assert!(list.status.success());
    let rows: Vec<warp_agent_bus::companion_ctl::GuardedProcess> =
        serde_json::from_slice(&list.stdout).unwrap();
    assert!(rows.iter().any(|row| row.id.starts_with(id)
        && row.name.as_deref() == Some(label.as_str())
        && row.program.as_deref().is_some_and(|program| !program.is_empty())));

    let args = ["resume".into(), label.clone()];
    let mut resumed = command(&args, true).stdin(Stdio::piped()).stdout(Stdio::piped())
        .kill_on_drop(true).spawn().unwrap();
    let mut output = resumed.stdout.take().unwrap();
    wait_for(&mut output, &format!("GUARDIAN_PID={pid}")).await;
    let duplicate = timeout(Duration::from_secs(10), command(&args, false).output())
        .await.unwrap().unwrap();
    assert_eq!(duplicate.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("owned by another writer"));
    let mut input = resumed.stdin.take().unwrap();
    input.write_all(b"after-cli-run\r").await.unwrap();
    wait_for(&mut output, "GUARDIAN_ECHO=after-cli-run").await;
    let logs = ["logs".into(), "--id".into(), id.into()];
    let captured = timeout(Duration::from_secs(10), command(&logs, false).output()).await.unwrap().unwrap();
    assert!(captured.status.success());
    assert!(String::from_utf8_lossy(&captured.stdout).contains("GUARDIAN_ECHO=after-cli-run"));
    let renamed = format!("{label}-renamed");
    let rename = ["rename".into(), "--id".into(), id.into(), renamed.clone()];
    let result = timeout(Duration::from_secs(10), command(&rename, false).output()).await.unwrap().unwrap();
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains(&renamed));
    let signal = warp_agent_bus::companion_ctl::DETACH_INPUT;
    input.write_all(&signal[..3]).await.unwrap();
    sleep(Duration::from_millis(80)).await;
    input.write_all(&signal[3..]).await.unwrap();
    assert!(timeout(Duration::from_secs(10), resumed.wait()).await.unwrap().unwrap().success());

    let args = ["resume".into(), renamed.clone()];
    let mut resumed_again = command(&args, true).stdin(Stdio::piped()).stdout(Stdio::piped())
        .kill_on_drop(true).spawn().unwrap();
    let output = resumed_again.stdout.as_mut().unwrap();
    wait_for(output, &format!("GUARDIAN_PID={pid}")).await;
    let input = resumed_again.stdin.as_mut().unwrap();
    input.write_all(b"after-cli-detach\r").await.unwrap();
    wait_for(output, "GUARDIAN_ECHO=after-cli-detach").await;
    input.write_all(signal).await.unwrap();
    assert!(timeout(Duration::from_secs(10), resumed_again.wait()).await.unwrap().unwrap().success());

    let args = ["stop".into(), renamed.clone()];
    let stopped = timeout(Duration::from_secs(10), command(&args, false).output())
        .await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&stopped.stdout).contains(" run="));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let list = command(&["list".into()], false).output().await.unwrap();
        assert!(list.status.success());
        if !String::from_utf8_lossy(&list.stdout).lines().any(|line| line.starts_with(id)) { break; }
        assert!(Instant::now() < deadline, "Native CLI stop must be observed");
        sleep(Duration::from_millis(50)).await;
    }
    let captured = timeout(Duration::from_secs(10), command(&logs, false).output()).await.unwrap().unwrap();
    assert!(!captured.status.success(), "Exited runs must leave task management");

    launch.push("--background".into());
    let started = timeout(Duration::from_secs(10), command(&launch, false).output()).await.unwrap().unwrap();
    assert!(started.status.success());
    let started = String::from_utf8_lossy(&started.stdout);
    let background_id = started.trim().strip_prefix("Started task ").expect("Background launch receipt");
    assert!(Uuid::parse_str(background_id).is_ok());
    let args = ["list".into(), "--id".into(), background_id.into()];
    let background = timeout(Duration::from_secs(10), command(&args, false).output()).await.unwrap().unwrap();
    assert!(background.status.success());
    assert!(String::from_utf8_lossy(&background.stdout).lines().any(|line| {
        line.starts_with(background_id) && line.contains(" live ") && line.contains(" free ")
    }));
    let unkeep = ["unkeep".into(), "--id".into(), background_id.into()];
    let denied = timeout(Duration::from_secs(10), command(&unkeep, false).output()).await.unwrap().unwrap();
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("Resume the task"));
    let args = ["stop".into(), "--id".into(), background_id.into()];
    let stopped = timeout(Duration::from_secs(10), command(&args, false).output()).await.unwrap().unwrap();
    let receipt = String::from_utf8_lossy(&stopped.stdout);
    assert!(receipt.contains(background_id) && (receipt.contains(" requested") || receipt.contains(" observed")));
    let args = ["list".into(), "--id".into(), background_id.into()];
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let list = command(&args, false).output().await.unwrap();
        assert!(list.status.success());
        if !String::from_utf8_lossy(&list.stdout).lines().any(|line| line.starts_with(background_id)) { break; }
        assert!(Instant::now() < deadline, "Background task exit must be observed");
        sleep(Duration::from_millis(50)).await;
    }

    launch.pop();
    let mut foreground = command(&launch, true).stdin(Stdio::piped()).stdout(Stdio::piped())
        .kill_on_drop(true).spawn().unwrap();
    wait_for(foreground.stdout.as_mut().unwrap(), "STARTED").await;
    let list = command(&["list".into(), "--json".into()], false).output().await.unwrap();
    let rows: Vec<warp_agent_bus::companion_ctl::GuardedProcess> = serde_json::from_slice(&list.stdout).unwrap();
    let run = rows.iter().find(|row| row.state == "live" && row.name.as_ref() == Some(&label)).unwrap();
    for args in [vec!["unkeep".into(), label.clone()], vec!["unkeep".into(), "--id".into(), run.id.clone()]] {
        let result = timeout(Duration::from_secs(10), command(&args, false).output()).await.unwrap().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        assert!(String::from_utf8_lossy(&result.stdout).contains(&run.id));
    }
    foreground.stdin.as_mut().unwrap().write_all(b"after-unkeep\r").await.unwrap();
    wait_for(foreground.stdout.as_mut().unwrap(), "GUARDIAN_ECHO=after-unkeep").await;
    foreground.stdin.as_mut().unwrap().write_all(signal).await.unwrap();
    timeout(Duration::from_secs(10), foreground.wait()).await.unwrap().unwrap();
    let args = ["list".into(), "--id".into(), run.id.clone()];
    timeout(Duration::from_secs(10), async {
        loop {
            let list = command(&args, false).output().await.unwrap();
            assert!(list.status.success());
            if !String::from_utf8_lossy(&list.stdout).lines().any(|line| line.starts_with(&run.id)) { break; }
            sleep(Duration::from_millis(100)).await;
        }
    }).await.expect("Unkept run must stop on detach");

}
