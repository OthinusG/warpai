//! Requires a disposable CI account with a source-matched Companion and explicit guest consent.
use remote_protocol::proto::{TerminalAction, TerminalControl, TerminalLaunch};
use std::env::var;
use warp_agent_bus::ssh_remote::{HostClient, RemoteShell, SshProfile};

#[tokio::test]
#[ignore = "requires the controlled SSH or WSL guest"]
async fn bound_agent_publishes_on_the_guest() {
    let route = var("WARP_TEST_JOURNAL_ROUTE").unwrap();
    let mut client = match route.as_str() {
        "ssh" => HostClient::connect(&SshProfile {
            target: "warpai-test".into(),
            config_file: Some(var("WARP_TEST_SSH_CONFIG").unwrap().into()),
            remote_root: var("WARP_TEST_REMOTE_ROOT").unwrap(),
            companion_path: var("WARP_TEST_COMPANION_PATH").unwrap(),
            remote_shell: RemoteShell::Posix,
        })
        .await
        .unwrap(),
        #[cfg(windows)]
        "wsl" => HostClient::connect_wsl(
            &SshProfile {
                target: "wsl".into(),
                config_file: None,
                remote_root: var("WARP_TEST_WSL_ROOT").unwrap(),
                companion_path: var("WARP_TEST_WSL_COMPANION").unwrap(),
                remote_shell: RemoteShell::Posix,
            },
            &var("WARP_TEST_WSL_DISTRIBUTION").unwrap(),
            &var("WARP_TEST_WSL_USER").unwrap(),
        )
        .await
        .unwrap(),
        _ => panic!("Unsupported fixture"),
    };
    let state = client
        .terminal_launch(TerminalLaunch {
            fence: client.fence().cloned(),
            session_id: uuid::Uuid::new_v4().to_string(),
            executable: var("WARP_TEST_JOURNAL_AGENT").unwrap(),
            agent_program: Some("claude".into()),
            arguments: vec![route],
            columns: 120,
            rows: 24,
            ..Default::default()
        })
        .await
        .unwrap();
    let request = |action: TerminalAction| TerminalControl {
        fence: state.fence.clone(),
        session_id: state.session_id.clone(),
        run_id: state.run_id.clone(),
        action: action.into(),
        ..Default::default()
    };
    let mut verified = false;
    for _ in 0..200 {
        let reply = client
            .terminal_control(request(TerminalAction::TerminalRead))
            .await
            .unwrap();
        verified |= String::from_utf8_lossy(&reply.output).contains("WARPAI_GUEST_CAPTURE_OK");
        if reply.exit_code.is_some() && reply.output_closed {
            assert_eq!(reply.exit_code, Some(0));
            assert!(verified);
            client
                .terminal_control(request(TerminalAction::TerminalRelease))
                .await
                .unwrap();
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("Guest capture did not finish");
}
