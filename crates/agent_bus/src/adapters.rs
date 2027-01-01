pub const PROGRAMS: &[&[&str]] = &[
    &["claude"],
    &["gemini"],
    &["codex"],
    &["amp"],
    &["droid"],
    &["opencode"],
    &["copilot"],
    &["pi"],
    &["omp"],
    &["auggie"],
    &["agent", "cursor-agent"],
    &["goose"],
    &["hermes", "hermes-agent"],
    &["vibe", "vibe-acp"],
    &["agy"],
    &["grok"],
    &["dsh", "dsh-tui"],
    #[cfg(windows)]
    &["commandcode"],
    #[cfg(not(windows))]
    &["commandcode", "cmd"],
    &["qoder", "qodercli", "qoder-cli"],
    &["qoder-cn", "qodercn", "qoderclicn"],
    &["trae", "traecn", "trae-cli", "traecn-cli", "traecli"],
];

pub fn canonical(value: &str) -> Option<&'static str> {
    PROGRAMS
        .iter()
        .find(|names| names.iter().any(|n| n.eq_ignore_ascii_case(value)))
        .map(|names| names[0])
}

pub fn launch_plugin(value: &str) -> bool {
    matches!(
        canonical(value),
        Some("claude" | "pi" | "omp" | "auggie" | "copilot" | "dsh" | "qoder" | "qoder-cn")
    )
}

pub fn native_observer(value: &str) -> bool {
    canonical(value) == Some("pi")
}
