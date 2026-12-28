use std::collections::HashMap;
use std::sync::Arc;

use warpui::{
    elements::Empty, platform::WindowStyle, App, AppContext, Element, Entity, ModelHandle,
    TypedActionView, View, ViewContext,
};

use super::command_executor::testing::TestCommandExecutor;
use super::{BootstrapSessionType, Session, SessionId, SessionInfo, Sessions, SessionsEvent};

#[test]
fn terminal_ssh_session_tab_icon_requires_native_transport() {
    let local = Session::test();
    assert!(!local.is_ssh());
    let mut remote = Session::test_remote();
    assert!(!remote.is_ssh(), "remote metadata alone does not establish SSH");
    remote.inherit_ssh_arguments("ssh -p 2222 user@fixture", Some(&local));
    assert!(remote.is_ssh());
    let mut subshell = Session::test_remote();
    subshell.inherit_ssh_arguments("bash", Some(&remote));
    assert!(subshell.is_ssh(), "a shell inside SSH retains its transport");
    let mut legacy = Session::test_remote();
    legacy.info.is_legacy_ssh_session = super::IsLegacySSHSession::Yes {
        socket_path: std::path::PathBuf::from("/tmp/owned-ssh-icon-fixture"),
    };
    assert!(legacy.is_ssh());
    legacy.info.is_legacy_ssh_session = super::IsLegacySSHSession::No;
    assert!(!legacy.is_ssh(), "leaving SSH removes the default badge");
}

#[test]
fn terminal_ssh_session_preserves_transport_without_adopting_nested_hosts() {
    let local = Session::test();
    let mut remote = Session::test_remote();
    remote.inherit_ssh_arguments("ssh -p 2222 user@host", Some(&local));
    assert_eq!(remote.ssh_arguments().unwrap(), ["-p", "2222", "user@host"]);
    let mut subshell = Session::test_remote();
    subshell.inherit_ssh_arguments("bash", Some(&remote));
    assert_eq!(subshell.ssh_arguments(), remote.ssh_arguments());
    let mut nested = Session::test_remote();
    nested.inherit_ssh_arguments("ssh other-host", Some(&remote));
    assert!(nested.ssh_arguments().is_none());
    assert!(!format!("{remote:?}").contains("user@host"));
}

#[test]
fn terminal_ssh_session_uses_remote_os_for_native_directory_paths() {
    let mut remote = Session::test_remote();
    remote.info.shell = crate::terminal::shell::Shell::new(
        crate::terminal::shell::ShellType::PowerShell, None, None, Default::default(), None);
    remote.info.host_info.os_category = Some("Windows".into());
    assert_eq!(remote.path_separators().main, '\\');
    assert!(matches!(
        remote.convert_directory_to_typed_path_buf(r"C:\Users\dev\project".into()),
        typed_path::TypedPathBuf::Windows(_)
    ));
    remote.info.host_info.os_category = Some("Linux".into());
    assert_eq!(remote.path_separators().main, '/');
    assert!(matches!(
        remote.convert_directory_to_typed_path_buf("/home/dev/project".into()),
        typed_path::TypedPathBuf::Unix(_)
    ));
}

struct TestView {
    events: Vec<SessionsEvent>,
}

impl Entity for TestView {
    type Event = usize;
}

impl View for TestView {
    fn render<'a>(&self, _: &AppContext) -> Box<dyn Element> {
        Empty::new().finish()
    }

    fn ui_name() -> &'static str {
        "TestView"
    }
}

impl TypedActionView for TestView {
    type Action = ();
}

impl TestView {
    fn new(model: ModelHandle<Sessions>, ctx: &mut ViewContext<Self>) -> Self {
        ctx.subscribe_to_model(&model, |me, _, event, _| {
            me.events.push(event.to_owned());
        });
        Self { events: Vec::new() }
    }
}

#[test]
fn test_set_env_var_emits_event() {
    App::test((), |mut app| async move {
        let model_handle = app.add_model(|_| Sessions::new_for_test());
        let session_id: SessionId = 0.into();
        let (_, view_handle) = app.add_window(WindowStyle::NotStealFocus, |ctx| {
            TestView::new(model_handle.clone(), ctx)
        });
        view_handle.read(&app, |view, _ctx| {
            assert!(view.events.is_empty());
        });
        model_handle.update(&mut app, |sessions, ctx| {
            let new_vars = HashMap::from_iter([("foo".to_string(), "bar".to_string())]);
            sessions.set_env_vars_for_session(session_id, new_vars, ctx)
        });

        view_handle.read(&app, |view, _ctx| {
            assert_eq!(view.events.len(), 1);
            let expected_session_id = session_id;
            let event = view.events.first().expect("checked length already");
            if let SessionsEvent::EnvironmentVariablesUpdated { session_id } = event {
                assert_eq!(*session_id, expected_session_id);
            } else {
                assert!(matches!(
                    event,
                    SessionsEvent::EnvironmentVariablesUpdated { .. }
                ));
            }
        });
    });
}

#[test]
fn test_set_env_var_emits_no_event_when_no_change() {
    App::test((), |mut app| async move {
        let model_handle = app.add_model(|_| Sessions::new_for_test());
        let session_id: SessionId = 0.into();
        let (_, view_handle) = app.add_window(WindowStyle::NotStealFocus, |ctx| {
            TestView::new(model_handle.clone(), ctx)
        });
        view_handle.read(&app, |view, _ctx| {
            assert!(view.events.is_empty());
        });
        model_handle.update(&mut app, |sessions, ctx| {
            let new_vars = HashMap::from_iter([("foo".to_string(), "bar".to_string())]);
            sessions.set_env_vars_for_session(session_id, new_vars, ctx)
        });

        view_handle.read(&app, |view, _ctx| {
            assert_eq!(view.events.len(), 1);
        });

        model_handle.update(&mut app, |sessions, ctx| {
            let new_vars = HashMap::from_iter([("foo".to_string(), "bar".to_string())]);
            sessions.set_env_vars_for_session(session_id, new_vars, ctx)
        });

        view_handle.read(&app, |view, _ctx| {
            assert_eq!(view.events.len(), 1);
        });
    });
}

#[test]
fn test_malicious_histfile_path_does_not_execute_injected_commands() {
    App::test((), |_app| async move {
        // If escaping is missing, `touch /tmp/warp_injection_test` would execute
        // as a side effect of reading history.
        let marker = "/tmp/warp_injection_test";
        // Clean up in case a previous broken run left the marker.
        let _ = std::fs::remove_file(marker);

        let malicious_histfile = format!("/tmp/x'; touch {marker}; echo '");

        let session_info = SessionInfo::new_for_test()
            .with_session_type(BootstrapSessionType::WarpifiedRemote)
            .with_histfile(Some(malicious_histfile));
        let session = Session::new(session_info, Arc::new(TestCommandExecutor::default()));

        // read_history for a WarpifiedRemote session calls read_history_from_file,
        // which builds `cat '{escaped_path}'` and executes it via TestCommandExecutor
        let _ = session.read_history(false).await;

        assert!(
            !std::path::Path::new(marker).exists(),
            "Injected command executed — escaping regression!"
        );
    });
}

#[cfg(windows)]
#[test]
fn powershell_read_command_embeds_escaped_path_without_args() {
    use std::ffi::{OsStr, OsString};

    use super::powershell_read_all_text_command;

    // The path is embedded directly inside a single-quoted PowerShell literal.
    let raw = r"C:\Users\dev\AppData\Roaming\Microsoft\Windows\PowerShell\PSReadLine\ConsoleHost_history.txt";
    let command = powershell_read_all_text_command(OsStr::new(raw));
    assert_eq!(
        command,
        OsString::from(format!("[System.IO.File]::ReadAllText('{raw}')"))
    );

    // A single quote in the path is doubled so it can't terminate the literal.
    let command = powershell_read_all_text_command(OsStr::new(r"C:\o'brien\history.txt"));
    assert_eq!(
        command,
        OsString::from(r"[System.IO.File]::ReadAllText('C:\o''brien\history.txt')")
    );
}


#[test]
fn terminal_ssh_session_command_overrides_follow_shell_case_rules() {
    use crate::terminal::shell::ShellType;
    for shell in [ShellType::Bash, ShellType::Zsh, ShellType::PowerShell] {
        let info = SessionInfo::new_for_test()
            .with_shell_type(shell)
            .with_aliases(HashMap::from([("CoDeX".into(), "wrapper".into())]))
            .with_abbreviations(HashMap::from([("QoderCN".into(), "wrapper".into())]))
            .with_function_names(["HeRmEs".into()].into_iter().collect());
        let session = Session::new(info, Arc::new(TestCommandExecutor::default()));
        for command in ["CoDeX", "QoderCN", "HeRmEs"] {
            assert!(session.has_command_override(command));
            assert_eq!(session.has_command_override(&command.to_ascii_uppercase()), shell == ShellType::PowerShell);
        }
        assert!(!session.has_command_override("gemini"));
    }
}

#[test]
fn guarded_ssh_binds_one_native_child_and_preserves_conflicting_transport() {
    let mut sessions = Sessions::new_for_test();
    let local = Session::test();
    let source = local.id();
    sessions.sessions.insert(source, Arc::new(local));
    let arguments = vec!["-F".to_owned(), "/tmp/fixture config".into(), "target".into()];
    for (parent, native, allowed) in [
        (Some(source), true, true),
        (Some(99_u64.into()), true, false),
        (Some(source), false, false),
        (None, true, false),
    ] {
        let mut child = Session::test_remote();
        child.info.spawning_session_id = parent;
        if native {
            child.info.is_legacy_ssh_session = super::IsLegacySSHSession::Yes {
                socket_path: "/tmp/owned-test".into(),
            };
        }
        sessions.set_guarded_ssh(Some((source, &arguments)));
        sessions.bind_guarded_ssh(&mut child);
        assert_eq!(child.ssh_arguments(), allowed.then_some(arguments.as_slice()));
        assert!(sessions.guarded_ssh.is_none());
        if allowed {
            child.ssh_arguments = Some(super::SshArguments(vec!["different".into()]));
            sessions.set_guarded_ssh(Some((source, &arguments)));
            sessions.bind_guarded_ssh(&mut child);
            assert_eq!(child.ssh_arguments().unwrap(), ["different"]);
        }
    }
}
