//! End-to-end checks for the public CLI help/version contract.

use std::process::Command;

fn ctl(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_flighterctl"))
        .args(args)
        .output()
        .expect("run flighterctl")
}

#[test]
fn help_exits_zero_and_lists_commands() {
    for flag in ["--help", "-h", "help"] {
        let output = ctl(&[flag]);
        assert!(output.status.success(), "{flag} should exit 0");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("USAGE:"),
            "{flag} should print usage on stdout"
        );
        assert!(stdout.contains("flighterctl state [--json]"));
        assert!(stdout.contains("flighterctl doctor"));
        assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
        assert!(output.stderr.is_empty(), "{flag} should not write stderr");
    }
}

#[test]
fn version_exits_zero_and_prints_only_version() {
    for flag in ["--version", "-V"] {
        let output = ctl(&[flag]);
        assert!(output.status.success(), "{flag} should exit 0");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            stdout.trim(),
            format!("flighterctl {}", env!("CARGO_PKG_VERSION"))
        );
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn missing_command_prints_usage_to_stderr_and_exits_two() {
    let output = ctl(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("USAGE:"));
}
