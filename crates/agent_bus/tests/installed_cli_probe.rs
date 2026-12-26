#![cfg(unix)]
use std::{path::Path, process::Command};
use warp_agent_bus::{
    setup,
    transport::{RunningBroker, CAPABILITY, ENDPOINT, TERMINAL},
};

#[test]
#[ignore = "Requires installed Command Code, Pi, OpenCode and Hermes CLIs"]
fn installed_cli_probe() {
    if std::env::var_os("WARPAI_ISOLATED_CLI_TEST").is_none() {
        let home = tempfile::Builder::new()
            .prefix("warpai-cli-test-")
            .tempdir_in("/tmp")
            .unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "installed_cli_probe", "--nocapture"])
            .current_dir(home.path())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", home.path())
            .env("WARPAI_ISOLATED_CLI_TEST", "1")
            .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
            .env("OPENCODE_DISABLE_MODELS_FETCH", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let home = std::env::current_dir().unwrap();
    assert_eq!(home, dirs::home_dir().unwrap().canonicalize().unwrap());
    assert_eq!(
        home.parent().unwrap(),
        Path::new("/tmp").canonicalize().unwrap()
    );
    assert!(home
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("warpai-cli-test-"));
    let bridge = Path::new(env!("CARGO_BIN_EXE_warpai-agent"));
    let owner = RunningBroker::start(&home.join("bus.sqlite")).unwrap();
    for (program, args) in [
        ("pi", &["mcp", "list", "--json"][..]),
        ("opencode", &["mcp", "list"]),
        ("hermes", &["mcp", "test", setup::SERVER]),
        ("commandcode", &["mcp", "get", setup::SERVER]),
    ] {
        let available = setup::discover(vec![(program.into(), program.into())], bridge, vec![]);
        let entry = available[0].installed.as_ref().expect(program);
        setup::configure(entry, true, false).unwrap();
        let capability = owner.broker.prepare(program).unwrap();
        owner
            .broker
            .activate(program, program, home.to_str().unwrap(), false)
            .unwrap();
        let result = Command::new(&entry.executable)
            .args(args)
            .env(ENDPOINT, &owner.broker.endpoint)
            .env(CAPABILITY, capability)
            .env(TERMINAL, program)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        setup::uninstall(entry).unwrap();
        let proof = match program {
            "opencode" => {
                text.contains("connected")
                    && !text.contains("disconnected")
                    && text.contains(setup::SERVER)
            }
            "commandcode" => text.contains("warpai-agent") && text.contains("mcp"),
            _ => text.contains("warp_agent_list"),
        };
        println!(
            "{program}: exit={:?}, verified={proof}",
            result.status.code()
        );
        assert!(result.status.success() && proof);
    }
}
