use super::*;

#[test]
fn zsh_session_disables_terminal_echo_before_starting_interactive_shell() {
    let args = arguments_for_session_spawning_command("/bin/zsh", ShellType::Zsh);
    let command = args[1].to_string_lossy();
    assert!(command.starts_with("command -p stty raw; exec -a -zsh '/bin/zsh'"));
    assert!(command.ends_with("-g --no-rcs +o ZLE"));
}

#[test]
fn test_program_invalid_bash() {
    // This test assumes there is no bash binary at /some/weird/path/bash.
    let shell_path = "/some/weird/path/bash".to_owned();
    assert!(supported_shell_path_and_type(&shell_path).is_none());
}

#[test]
fn test_program_invalid_zsh() {
    // This test assumes there is no bash zsh at /some/weird/path/bash.
    let shell_path = "/some/weird/path/zsh".to_owned();
    assert!(supported_shell_path_and_type(&shell_path).is_none());
}

#[test]
fn test_program_unknown_shell() {
    let shell_path = "/some/weird/path/wtfsh".to_owned();
    assert!(supported_shell_path_and_type(&shell_path).is_none());
}

#[test]
fn test_trim_wsl_err_from_output() {
    assert_eq!(
        take_until_utf16_crlf(b"/bin/bash\n".to_vec()),
        b"/bin/bash\n".to_vec()
    );
    assert_eq!(
        take_until_utf16_crlf(b"/bin/bash\n\r\0\n\0W\0A\0R\0N\0I\0N\0G\0".to_vec()),
        b"/bin/bash\n".to_vec()
    );
}

#[test]
fn guarded_wsl_launch_preserves_the_guest_user_without_changing_defaults() {
    let shell = AvailableShell::wsl_for_resume("Custom Linux", "guest").unwrap();
    let Some(ShellStarterSourceOrWslName::WSLName { distro_name, user }) = ShellStarter::init(shell) else {
        panic!("expected WSL launch");
    };
    let args = wsl_arguments_for_session_spawning_command(
        &distro_name, user.as_deref(), "/bin/bash", ShellType::Bash,
    );
    assert_eq!(args[..4], ["--distribution", "Custom Linux", "--user", "guest"]);
    assert_eq!(AvailableShell::new_wsl(distro_name).wsl_user(), None);
    for invalid in ["", "-root", "guest\n", "$user", "a\"b"] {
        assert!(AvailableShell::wsl_for_resume("Ubuntu", invalid).is_none());
        assert!(AvailableShell::wsl_for_resume(invalid, "guest").is_none());
    }
}
