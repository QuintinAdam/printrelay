//! OS background service helpers: macOS LaunchAgent, Windows Task Scheduler, Linux systemd user unit.

use serde::{Deserialize, Serialize};
use std::path::Path;
#[cfg(not(windows))]
use std::path::PathBuf;
use std::process::Command;
use thiserror::Error;

pub const MACOS_LAUNCHAGENT_LABEL: &str = "io.printrelay.agent";
pub const WINDOWS_TASK_NAME: &str = "PrintRelayAgent";
pub const LINUX_SYSTEMD_UNIT: &str = "printrelay-agent.service";

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error("service management failed: {0}")]
    Command(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot determine user home directory")]
    NoHomeDir,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub platform: String,
    pub identifier: String,
    pub installed: bool,
    pub running: bool,
    pub details: String,
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Builds a macOS `launchd` LaunchAgent plist for `printrelay-agent serve`.
#[must_use]
pub fn build_launchagent_plist(exe_path: &Path, data_dir: &Path, log_dir: &Path) -> String {
    let exe = xml_escape(&exe_path.to_string_lossy());
    let data = xml_escape(&data_dir.to_string_lossy());
    let stdout_log = xml_escape(
        &log_dir
            .join("printrelay-agent.stdout.log")
            .to_string_lossy(),
    );
    let stderr_log = xml_escape(
        &log_dir
            .join("printrelay-agent.stderr.log")
            .to_string_lossy(),
    );

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{MACOS_LAUNCHAGENT_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe}</string>
    <string>serve</string>
    <string>--data-dir</string>
    <string>{data}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>ProcessType</key>
  <string>Background</string>
  <key>StandardOutPath</key>
  <string>{stdout_log}</string>
  <key>StandardErrorPath</key>
  <string>{stderr_log}</string>
</dict>
</plist>
"#
    )
}

/// Builds a Linux systemd user unit file for `printrelay-agent serve`.
#[must_use]
pub fn build_systemd_user_unit(exe_path: &Path, data_dir: &Path) -> String {
    format!(
        r#"[Unit]
Description=PrintRelay Hardware Agent
After=network-online.target

[Service]
ExecStart="{}" serve --data-dir "{}"
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
"#,
        exe_path.display(),
        data_dir.display()
    )
}

/// Builds Windows `schtasks.exe /Create` arguments for `PrintRelayAgent`.
#[must_use]
pub fn build_windows_task_args(exe_path: &Path, data_dir: &Path) -> Vec<String> {
    let task_run = format!(
        "\"{}\" serve --data-dir \"{}\"",
        exe_path.display(),
        data_dir.display()
    );
    vec![
        "/Create".to_string(),
        "/TN".to_string(),
        WINDOWS_TASK_NAME.to_string(),
        "/TR".to_string(),
        task_run,
        "/SC".to_string(),
        "ONLOGON".to_string(),
        "/RL".to_string(),
        "LIMITED".to_string(),
        "/F".to_string(),
    ]
}

#[cfg(not(windows))]
fn home_dir() -> Result<PathBuf, ServiceError> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or(ServiceError::NoHomeDir)
}

/// Installs the per-user background service for the current OS.
///
/// # Errors
/// Returns [`ServiceError`] on filesystem or service manager command failure.
pub fn install(data_dir: &Path) -> Result<ServiceStatus, ServiceError> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "macos")]
    {
        let home = home_dir()?;
        let plist_path = home
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{MACOS_LAUNCHAGENT_LABEL}.plist"));
        let log_dir = home.join("Library").join("Logs").join("PrintRelay");
        if let Some(parent) = plist_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir_all(&log_dir)?;
        let plist = build_launchagent_plist(&exe, data_dir, &log_dir);
        std::fs::write(&plist_path, plist)?;
        let _ = Command::new("launchctl")
            .args(["unload", "-w"])
            .arg(&plist_path)
            .output();
        let output = Command::new("launchctl")
            .args(["load", "-w"])
            .arg(&plist_path)
            .output()?;
        if !output.status.success() {
            return Err(ServiceError::Command(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        status()
    }
    #[cfg(target_os = "linux")]
    {
        let home = home_dir()?;
        let unit_dir = home.join(".config").join("systemd").join("user");
        std::fs::create_dir_all(&unit_dir)?;
        let unit_path = unit_dir.join(LINUX_SYSTEMD_UNIT);
        std::fs::write(&unit_path, build_systemd_user_unit(&exe, data_dir))?;
        let _ = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .output();
        let output = Command::new("systemctl")
            .args(["--user", "enable", "--now", LINUX_SYSTEMD_UNIT])
            .output()?;
        if !output.status.success() {
            return Err(ServiceError::Command(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        status()
    }
    #[cfg(target_os = "windows")]
    {
        let args = build_windows_task_args(&exe, data_dir);
        let output = Command::new("schtasks.exe").args(&args).output()?;
        if !output.status.success() {
            return Err(ServiceError::Command(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        status()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (exe, data_dir);
        Err(ServiceError::Command("unsupported platform".to_string()))
    }
}

/// Uninstalls the per-user background service for the current OS.
///
/// # Errors
/// Returns [`ServiceError`] on filesystem or command failure.
pub fn uninstall() -> Result<ServiceStatus, ServiceError> {
    #[cfg(target_os = "macos")]
    {
        let home = home_dir()?;
        let plist_path = home
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{MACOS_LAUNCHAGENT_LABEL}.plist"));
        if plist_path.exists() {
            let _ = Command::new("launchctl")
                .args(["unload", "-w"])
                .arg(&plist_path)
                .output();
            std::fs::remove_file(&plist_path)?;
        }
        status()
    }
    #[cfg(target_os = "linux")]
    {
        let home = home_dir()?;
        let unit_path = home
            .join(".config")
            .join("systemd")
            .join("user")
            .join(LINUX_SYSTEMD_UNIT);
        let _ = Command::new("systemctl")
            .args(["--user", "disable", "--now", LINUX_SYSTEMD_UNIT])
            .output();
        if unit_path.exists() {
            std::fs::remove_file(&unit_path)?;
        }
        let _ = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .output();
        status()
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("schtasks.exe")
            .args(["/Delete", "/TN", WINDOWS_TASK_NAME, "/F"])
            .output()?;
        status()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Err(ServiceError::Command("unsupported platform".to_string()))
    }
}

/// Reports whether the per-user background service is installed and running.
///
/// # Errors
/// Returns [`ServiceError`] if the user home directory cannot be resolved.
pub fn status() -> Result<ServiceStatus, ServiceError> {
    #[cfg(target_os = "macos")]
    {
        let home = home_dir()?;
        let plist_path = home
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{MACOS_LAUNCHAGENT_LABEL}.plist"));
        let installed = plist_path.exists();
        let running = Command::new("launchctl")
            .args(["list", MACOS_LAUNCHAGENT_LABEL])
            .output()
            .is_ok_and(|o| o.status.success());
        Ok(ServiceStatus {
            platform: "macos".to_string(),
            identifier: MACOS_LAUNCHAGENT_LABEL.to_string(),
            installed,
            running,
            details: plist_path.to_string_lossy().into_owned(),
        })
    }
    #[cfg(target_os = "linux")]
    {
        let home = home_dir()?;
        let unit_path = home
            .join(".config")
            .join("systemd")
            .join("user")
            .join(LINUX_SYSTEMD_UNIT);
        let installed = unit_path.exists();
        let running = Command::new("systemctl")
            .args(["--user", "is-active", "--quiet", LINUX_SYSTEMD_UNIT])
            .output()
            .is_ok_and(|o| o.status.success());
        Ok(ServiceStatus {
            platform: "linux".to_string(),
            identifier: LINUX_SYSTEMD_UNIT.to_string(),
            installed,
            running,
            details: unit_path.to_string_lossy().into_owned(),
        })
    }
    #[cfg(target_os = "windows")]
    {
        let out = Command::new("schtasks.exe")
            .args(["/Query", "/TN", WINDOWS_TASK_NAME, "/FO", "LIST"])
            .output();
        let installed = out.as_ref().is_ok_and(|o| o.status.success());
        let details = out
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        Ok(ServiceStatus {
            platform: "windows".to_string(),
            identifier: WINDOWS_TASK_NAME.to_string(),
            installed,
            running: details.contains("Running"),
            details,
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Ok(ServiceStatus {
            platform: std::env::consts::OS.to_string(),
            identifier: "printrelay-agent".to_string(),
            installed: false,
            running: false,
            details: "unsupported platform".to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_service_definitions() {
        let plist = build_launchagent_plist(
            Path::new("/usr/local/bin/printrelay-agent"),
            Path::new("/tmp/data"),
            Path::new("/tmp/logs"),
        );
        assert!(plist.contains(MACOS_LAUNCHAGENT_LABEL));
        assert!(plist.contains("printrelay-agent.stdout.log"));

        let unit = build_systemd_user_unit(
            Path::new("/usr/local/bin/printrelay-agent"),
            Path::new("/tmp/data"),
        );
        assert!(unit.contains("ExecStart="));
        assert!(unit.contains("Restart=on-failure"));

        let win = build_windows_task_args(
            Path::new("C:\\Program Files\\PrintRelay\\printrelay-agent.exe"),
            Path::new("C:\\Data"),
        );
        assert!(win.contains(&WINDOWS_TASK_NAME.to_string()));
        assert!(win.contains(&"ONLOGON".to_string()));
    }
}
