//! The sessions a pane can start and the shells found on this machine.

use super::*;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum SessionKind {
    Local(String),
    Serial(SerialProfile),
    Ssh(RemoteProfile),
    Sftp(RemoteProfile),
}

impl SessionKind {
    pub fn label(&self) -> String {
        match self {
            Self::Local(shell) => shell_label(shell),
            Self::Serial(p) => p.label(),
            Self::Ssh(p) => p.label(),
            Self::Sftp(p) => format!("SFTP · {}", p.label()),
        }
    }

    pub fn command(&self) -> Result<CommandBuilder> {
        let mut cmd = match self {
            Self::Serial(profile) => bail!("串口会话不通过进程启动：{}", profile.label()),
            Self::Local(shell) => {
                #[cfg(windows)]
                {
                    match shell.as_str() {
                        "powershell" => {
                            let mut c = CommandBuilder::new("powershell.exe");
                            c.arg("-NoLogo");
                            c
                        }
                        "pwsh" => {
                            let mut c = CommandBuilder::new("pwsh.exe");
                            c.arg("-NoLogo");
                            c
                        }
                        "cmd" => CommandBuilder::new("cmd.exe"),
                        "wsl" => CommandBuilder::new("wsl.exe"),
                        _ => bail!("未知 Shell: {shell}"),
                    }
                }
                #[cfg(target_os = "macos")]
                {
                    mac_shell_command(shell)?
                }
                #[cfg(not(any(windows, target_os = "macos")))]
                {
                    // `shell` is an executable path from `local_shells`. The
                    // legacy empty/`shell` value still means "follow $SHELL".
                    let program = match shell.trim() {
                        "" | "shell" => std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()),
                        path => path.to_string(),
                    };
                    CommandBuilder::new(program)
                }
            }
            Self::Ssh(profile) | Self::Sftp(profile) => {
                profile.validate()?;
                let sftp = matches!(self, Self::Sftp(_));
                let mut c = CommandBuilder::new(if sftp { "sftp" } else { "ssh" });
                if !sftp {
                    c.arg("-tt");
                }
                c.arg(if sftp { "-P" } else { "-p" });
                c.arg(profile.port.to_string());
                c.args([
                    "-o",
                    "ServerAliveInterval=30",
                    "-o",
                    "ServerAliveCountMax=3",
                ]);
                if !profile.identity.trim().is_empty() {
                    c.arg("-i");
                    c.arg(crate::config::identity_path(&profile.identity));
                }
                // Arguments are passed directly to OpenSSH, never interpolated into a shell.
                c.arg("--");
                c.arg(profile.destination());
                c
            }
        };
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "G-Terminal");
        if let Some(home) = directories::UserDirs::new().map(|d| PathBuf::from(d.home_dir())) {
            cmd.cwd(home);
        }
        Ok(cmd)
    }
}

#[cfg(unix)]
fn executable(path: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let path = std::path::Path::new(path);
    path.is_absolute()
        && path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(target_os = "macos")]
fn mac_shell(value: &str) -> &str {
    static LOGIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    match value.trim() {
        "" | "shell" => LOGIN.get_or_init(|| {
            // Finder may omit SHELL. portable-pty also checks the account database.
            let shell = CommandBuilder::new_default_prog().get_shell();
            if executable(&shell) {
                shell
            } else {
                "/bin/zsh".into()
            }
        }),
        path => path,
    }
}

#[cfg(target_os = "macos")]
fn mac_shell_command(value: &str) -> Result<CommandBuilder> {
    let program = mac_shell(value);
    if !executable(program) {
        bail!("Shell 不存在或不可执行：{program}。请在设置中重新选择默认 Shell");
    }
    let mut cmd = CommandBuilder::new(program);
    cmd.env("SHELL", program);
    match std::path::Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
    {
        "zsh" | "bash" | "sh" | "dash" | "ksh" | "csh" | "tcsh" | "fish" => cmd.arg("-l"),
        "pwsh" => cmd.arg("-Login"),
        _ => {}
    }
    let path = mac_path(cmd.get_env("PATH"), &["/opt/homebrew", "/usr/local"])?;
    cmd.env("PATH", path);
    Ok(cmd)
}

// GUI launches inherit a minimal PATH. Keep the user's ordering and let
// each login profile override it without evaluating another shell's output.
#[cfg(target_os = "macos")]
fn mac_path(path: Option<&std::ffi::OsStr>, prefixes: &[&str]) -> Result<std::ffi::OsString> {
    let mut dirs: Vec<_> = path
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    if dirs.is_empty() {
        dirs.extend(std::env::split_paths(std::ffi::OsStr::new(
            "/usr/bin:/bin:/usr/sbin:/sbin",
        )));
    }
    for prefix in prefixes {
        if !executable(&format!("{prefix}/bin/brew")) {
            continue;
        }
        for name in ["bin", "sbin"] {
            let dir = PathBuf::from(prefix).join(name);
            if dir.is_dir() && !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    Ok(std::env::join_paths(dirs)?)
}

/// A local shell the UI can offer: the value stored in the session and config,
/// and the name shown for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalShell {
    pub value: String,
    pub label: String,
}

/// The name to show for a shell value. Windows values are short keys
/// (`powershell`, `cmd`, …); Unix values are executable paths, shown by their
/// file name. An empty value or `shell` means "follow `$SHELL`".
pub fn shell_label(value: &str) -> String {
    #[cfg(target_os = "macos")]
    let value = mac_shell(value);
    match value {
        "powershell" => "PowerShell".into(),
        "pwsh" => "PowerShell 7".into(),
        "cmd" => "Command Prompt".into(),
        "wsl" => "WSL".into(),
        "" | "shell" => "Shell".into(),
        path => std::path::Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| path.to_string()),
    }
}

/// The local shells offered in the UI, in display order. Probed once: reading
/// `/etc/shells` and stat-ing candidates on every frame would be wasteful.
pub fn local_shells() -> &'static [LocalShell] {
    static SHELLS: std::sync::OnceLock<Vec<LocalShell>> = std::sync::OnceLock::new();
    SHELLS.get_or_init(enumerate_local_shells)
}

/// Windows ships a fixed set of shells; the keys match `SessionKind::command`.
#[cfg(windows)]
pub(super) fn enumerate_local_shells() -> Vec<LocalShell> {
    [
        ("powershell", "PowerShell"),
        ("pwsh", "PowerShell 7"),
        ("cmd", "CMD"),
        ("wsl", "WSL"),
    ]
    .into_iter()
    .map(|(value, label)| LocalShell {
        value: value.into(),
        label: label.into(),
    })
    .collect()
}

/// On Unix the shells are whatever the machine actually has. `/etc/shells` is
/// the system's own list of valid login shells; `$SHELL` and a few common
/// package-manager locations are added in case they are not listed there.
#[cfg(not(windows))]
pub(super) fn enumerate_local_shells() -> Vec<LocalShell> {
    fn push(paths: &mut Vec<String>, path: &str) {
        let path = path.trim();
        if path.is_empty() || paths.iter().any(|existing| existing.as_str() == path) {
            return;
        }
        #[cfg(unix)]
        let available = executable(path);
        #[cfg(not(unix))]
        let available = std::path::Path::new(path).is_file();
        if available {
            paths.push(path.to_string());
        }
    }

    let mut paths = Vec::new();
    #[cfg(target_os = "macos")]
    push(&mut paths, mac_shell("shell"));
    #[cfg(not(target_os = "macos"))]
    if let Ok(shell) = std::env::var("SHELL") {
        push(&mut paths, &shell);
    }
    if let Ok(contents) = std::fs::read_to_string("/etc/shells") {
        for line in contents.lines() {
            push(&mut paths, line.split('#').next().unwrap_or_default());
        }
    }
    for candidate in [
        "/bin/sh",
        "/bin/bash",
        "/bin/zsh",
        "/usr/bin/fish",
        "/usr/local/bin/fish",
        "/opt/homebrew/bin/fish",
        "/opt/homebrew/bin/bash",
        "/opt/homebrew/bin/zsh",
        "/usr/local/bin/bash",
        "/usr/local/bin/zsh",
        "/opt/homebrew/bin/pwsh",
        "/usr/local/bin/pwsh",
    ] {
        push(&mut paths, candidate);
    }

    // Two paths can share a name (`/bin/bash` and `/opt/homebrew/bin/bash`).
    // Keep the first, so the list stays unambiguous; the earlier sources
    // (`$SHELL`, `/etc/shells`) win.
    let mut shells: Vec<LocalShell> = Vec::new();
    for path in paths {
        let label = shell_label(&path);
        if shells.iter().any(|shell| shell.label == label) {
            continue;
        }
        shells.push(LocalShell { value: path, label });
    }
    shells
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn macos_shells_start_as_login_shells() {
        for name in ["zsh", "bash", "sh", "dash", "csh", "tcsh", "ksh"] {
            let path = format!("/bin/{name}");
            if !executable(&path) {
                continue;
            }
            let cmd = SessionKind::Local(path.clone()).command().unwrap();
            assert_eq!(cmd.get_argv(), &[OsStr::new(&path), OsStr::new("-l")]);
            assert_eq!(cmd.get_env("SHELL"), Some(OsStr::new(&path)));
        }
        for path in ["./zsh", "/bin", "/bin/missing-shell", "/bin/zsh -c echo"] {
            assert!(mac_shell_command(path).is_err());
        }
    }

    #[test]
    fn brew_path_requires_an_executable_and_preserves_search_order() {
        let temp = tempfile::tempdir().unwrap();
        let prefix = temp.path().to_str().unwrap();
        let bin = temp.path().join("bin");
        let sbin = temp.path().join("sbin");
        std::fs::create_dir(&bin).unwrap();
        std::fs::create_dir(&sbin).unwrap();
        let brew = bin.join("brew");
        std::fs::write(&brew, b"").unwrap();
        let base = mac_path(None, &[prefix]).unwrap();
        assert_eq!(base, "/usr/bin:/bin:/usr/sbin:/sbin");
        std::fs::remove_file(&brew).unwrap();
        std::os::unix::fs::symlink("/bin/sh", &brew).unwrap();
        let path = mac_path(Some(&base), &[prefix]).unwrap();
        let mut expected: Vec<_> = std::env::split_paths(&base).collect();
        expected.extend([bin, sbin]);
        assert_eq!(std::env::split_paths(&path).collect::<Vec<_>>(), expected);
        assert_eq!(mac_path(Some(&path), &[prefix]).unwrap(), path);
    }
}
