//! Per-user logon autostart through Windows Task Scheduler.
//!
//! Uses the built-in schtasks.exe command so no administrator rights or COM
//! task-service boilerplate is required. The task has a normal (limited) token
//! and starts the daemon in its interactive user session.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const TASK_NAME: &str = "FLighter";

/// Command line stored in the scheduled task (including quotes around the exe).
#[must_use]
pub fn task_command_line(exe: &Path) -> String {
    format!("\"{}\" --background", exe.display())
}

fn run_schtasks(args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("schtasks.exe")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("cannot start schtasks.exe: {error}"))
}

fn command_error(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let message = if stderr.trim().is_empty() {
        stdout.trim().to_string()
    } else {
        stderr.trim().to_string()
    };
    if message.is_empty() {
        format!("schtasks failed with exit code {:?}", output.status.code())
    } else {
        message
    }
}

/// Query whether the FLighter logon task currently exists.
pub fn is_enabled() -> Result<bool, String> {
    let output = run_schtasks(&["/Query", "/TN", TASK_NAME])?;
    Ok(output.status.success())
}

/// Enable or disable FLighter's per-user logon task.
///
/// The caller is the daemon; enabling registers the current executable path.
pub fn set_enabled(enabled: bool, daemon_exe: &Path) -> Result<(), String> {
    if enabled {
        let command = task_command_line(daemon_exe);
        let output = run_schtasks(&[
            "/Create", "/TN", TASK_NAME, "/TR", &command, "/SC", "ONLOGON", "/RL", "LIMITED",
            "/DELAY", "0000:05", "/F",
        ])?;
        if output.status.success() {
            Ok(())
        } else {
            Err(command_error(&output))
        }
    } else {
        if !is_enabled()? {
            return Ok(());
        }
        let output = run_schtasks(&["/Delete", "/TN", TASK_NAME, "/F"])?;
        if output.status.success() {
            Ok(())
        } else {
            Err(command_error(&output))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_command_quotes_executable_and_uses_background_flag() {
        let command = task_command_line(Path::new(r"C:Program FilesFLighterlighter-daemon.exe"));
        assert_eq!(
            command,
            r#""C:Program FilesFLighterlighter-daemon.exe" --background"#
        );
    }
}
