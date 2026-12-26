//! Route-aware staged restoration of guarded workloads.
use uuid::Uuid;

use crate::terminal::model::session::command_executor::shell_quote_arg;
use crate::terminal::shell::ShellType;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ResumeRoute {
    Local,
    Ssh {
        ssh_arguments: Vec<String>,
        hostname: String,
        user: String,
    },
    #[cfg(windows)]
    Wsl {
        distribution: String,
        user: String,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct GuardedResumePlan {
    pub workload_id: Uuid,
    pub root: String,
    pub route: ResumeRoute,
}

pub(crate) fn valid_root(root: &str) -> bool {
    // The remote filesystem can differ from the desktop's.
    let drive = matches!(root.as_bytes(), [b'A'..=b'Z' | b'a'..=b'z', b':', b'/' | b'\\', ..]);
    let unc = root.strip_prefix(r"\\").is_some_and(|path| {
        path.split_once('\\').is_some_and(|(host, share)| !host.is_empty() && !share.is_empty())
    });
    (root.starts_with('/') || drive || unc)
        && root.len() <= 4096
        && !root.chars().any(char::is_control)
}

fn quote_arg(value: &str, shell: ShellType) -> String {
    if shell == ShellType::Fish {
        shell_quote_arg(&value.replace('\\', "\\\\"), shell)
    } else {
        shell_quote_arg(value, shell)
    }
}

pub(crate) fn ssh_command(arguments: &[String], shell: ShellType) -> Option<String> {
    if arguments.is_empty()
        || arguments.len() > 128
        || arguments
            .iter()
            .any(|argument| argument.is_empty() || argument.len() > 4096 || argument.chars().any(char::is_control))
    {
        return None;
    }
    let command = format!(
        "ssh {}",
        arguments
            .iter()
            .map(|argument| quote_arg(argument, shell))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let parsed = crate::terminal::ssh::util::companion_ssh_arguments(&command, shell.into())?;
    (parsed == arguments).then_some(command)
}

#[cfg(any(windows, test))]
pub(crate) fn wsl_command(distribution: &str, user: &str, shell: ShellType) -> Option<String> {
    let safe = |value: &str| {
        !value.is_empty()
            && value.len() <= 256
            && !value.chars().any(char::is_control)
            && !value.contains('\'')
    };
    if !safe(distribution) || !safe(user) {
        return None;
    }
    let command = format!(
        "wsl --distribution {} --user {}",
        quote_arg(distribution, shell),
        quote_arg(user, shell)
    );
    if !super::warpify::settings::WarpifySettings::is_interactive_wsl_command(&command) {
        return None;
    }
    let words = shlex::split(&command)?;
    if words.len() != 5
        || !words[0].eq_ignore_ascii_case("wsl")
        || words[1] != "--distribution"
        || words[2] != distribution
        || words[3] != "--user"
        || words[4] != user
    {
        return None;
    }
    Some(command)
}

pub(crate) fn cd_command(root: &str, shell: ShellType) -> Option<String> {
    if !valid_root(root) || (shell != ShellType::PowerShell && !root.starts_with('/')) {
        return None;
    }
    let quoted = quote_arg(root, shell);
    Some(match shell {
        ShellType::PowerShell => format!("Set-Location -LiteralPath {quoted}"),
        _ => format!("cd {quoted}"),
    })
}

pub(crate) fn resume_command(workload_id: Uuid, shell: ShellType) -> String {
    format!("warpai resume --id {}", quote_arg(&workload_id.to_string(), shell))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_command_round_trips_original_arguments() {
        let arguments = vec![
            "-p".into(),
            "2222".into(),
            "user@fixture".into(),
        ];
        let command = ssh_command(&arguments, ShellType::Zsh).unwrap();
        assert_eq!(command, "ssh '-p' '2222' 'user@fixture'");
        assert!(ssh_command(&["user@host".into(), "bash".into()], ShellType::Bash).is_none());
        assert!(ssh_command(&["-T".into(), "user@host".into()], ShellType::Bash).is_none());
    }

    #[test]
    fn ssh_config_route_round_trips_quoted_source_command() {
        let source = crate::terminal::ssh::util::companion_ssh_arguments(
            "ssh -F \"/tmp/warpai fixture/client.conf\" warpai-test",
            ShellType::Zsh.into(),
        )
        .unwrap();
        assert_eq!(
            source,
            ["-F", "/tmp/warpai fixture/client.conf", "warpai-test"]
        );
        let command = ssh_command(&source, ShellType::Zsh).unwrap();
        let inherited = crate::terminal::ssh::util::companion_ssh_arguments(
            &command,
            ShellType::Zsh.into(),
        )
        .unwrap();
        assert_eq!(inherited, source);
    }

    #[test]
    fn wsl_resume_matches_interactive_preexec_validation() {
        use crate::terminal::warpify::settings::WarpifySettings;
        let shell = ShellType::PowerShell;
        let command = wsl_command("Custom Linux", "guest", shell).unwrap();
        assert!(WarpifySettings::is_interactive_wsl_command(&format!("{command}\r\n")));
        assert!(wsl_command("Ubuntu", "-root", shell).is_none());
        assert!(wsl_command("Ubuntu", "$user", shell).is_none());
    }

    #[test]
    fn cd_and_resume_commands_quote_shell_arguments() {
        let id = Uuid::new_v4();
        assert_eq!(
            cd_command("/home/user/a b's", ShellType::Zsh).unwrap(),
            "cd '/home/user/a b'\"'\"'s'"
        );
        assert_eq!(
            cd_command("C:\\Users\\a b", ShellType::PowerShell).unwrap(),
            "Set-Location -LiteralPath 'C:\\Users\\a b'"
        );
        assert_eq!(resume_command(id, ShellType::Bash), format!("warpai resume --id '{id}'"));
        assert!(valid_root(r"\\server\share"));
        assert!(!valid_root(r"C:relative"));
        assert!(cd_command("relative", ShellType::Bash).is_none());
        assert!(cd_command(r"C:\project", ShellType::Bash).is_none());
        assert!(cd_command("/bad\npath", ShellType::Bash).is_none());
    }
}
