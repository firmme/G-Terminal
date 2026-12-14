//! Local Agent management. Only system ssh-add ever reads an imported file.
use super::*;
use russh::keys::ssh_key::{HashAlg, PublicKey};
#[cfg(any(windows, target_os = "macos"))]
use std::path::Path;
use std::sync::mpsc;

struct AgentView {
    keys: Vec<PublicKey>,
    #[cfg(windows)]
    system_service_running: bool,
}

#[derive(Default)]
pub(super) struct SshKeys {
    open: bool,
    view: Option<AgentView>,
    pending: Option<mpsc::Receiver<Result<AgentView, String>>>,
    operation: &'static str,
    error: Option<String>,
    confirm_remove: Option<PublicKey>,
}

impl SshKeys {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    fn run(
        &mut self,
        ctx: &egui::Context,
        operation: &'static str,
        action: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.operation = operation;
        self.error = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = action()
                .and_then(|()| {
                    let keys = g_terminal::remote::runtime()
                        .block_on(g_terminal::remote::agent::list_keys())?;
                    Ok(AgentView {
                        keys,
                        #[cfg(windows)]
                        system_service_running: windows_agent_service_running(),
                    })
                })
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub(super) fn open(&mut self, ctx: &egui::Context) {
        if !self.open {
            self.open = true;
            if self.pending.is_none() {
                self.run(ctx, "正在读取 Agent…", || Ok(()));
            }
        }
    }

    fn render(&mut self, ctx: &egui::Context, p: Palette, use_1password: &mut bool) {
        if let Some(rx) = self.pending.as_ref() {
            match rx.try_recv() {
                Ok(Ok(view)) => {
                    self.view = Some(view);
                    self.pending = None;
                }
                Ok(Err(error)) => {
                    self.view = None;
                    self.error = Some(error);
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.view = None;
                    self.error = Some("SSH Agent 操作未完成，请重试。".into());
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        if !self.open {
            return;
        }
        let mut open = self.open;
        crate::dialog::Dialog::new("SSH 密钥", icons::Icon::Key, p)
            .open(&mut open)
            .collapsible(false)
            .default_width(485.0)
            .show(ctx, |ui| {
                ui.label("仅管理本机 SSH Agent，不会修改服务器或删除私钥文件。");
                #[cfg(windows)]
                ui.label("Windows 使用当前系统 Agent 端点。要换成 1Password，请在 1Password 中按提示启用；这里不会切换或停止任何服务。");
                #[cfg(target_os = "macos")]
                ui.add_enabled_ui(self.pending.is_none() && self.confirm_remove.is_none(), |ui| {
                    let previous = *use_1password;
                    ui.horizontal(|ui| {
                        ui.label("Agent 来源");
                        ui.selectable_value(use_1password, false, "系统 / 当前环境");
                        ui.selectable_value(use_1password, true, "1Password");
                    });
                    if *use_1password != previous {
                        g_terminal::remote::agent::set_macos_1password(*use_1password);
                        self.view = None;
                        self.run(ctx, "正在切换 Agent…", || Ok(()));
                    }
                });
                #[cfg(not(target_os = "macos"))]
                let _ = use_1password;
                #[cfg(windows)]
                let external_agent = self.view.as_ref().is_some_and(|v| !v.system_service_running);
                #[cfg(target_os = "macos")]
                let external_agent = *use_1password;
                #[cfg(not(any(windows, target_os = "macos")))]
                let external_agent = false;
                if external_agent {
                    ui.label("此 Agent 的密钥请在提供方应用中导入或移除；这里可以查看和复制公钥。");
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(if self.pending.is_some() {
                        self.operation
                    } else if let Some(view) = &self.view {
                        if view.keys.is_empty() { "Agent 已连接 · 未加载密钥" }
                        else { "Agent 已连接" }
                    } else {
                        "Agent 不可用"
                    });
                    let available = self.pending.is_none() && self.confirm_remove.is_none();
                    if ui.add_enabled(available, egui::Button::new("刷新")).clicked() {
                        self.run(ctx, "正在读取 Agent…", || Ok(()));
                    }
                    #[cfg(windows)]
                    if ui.add_enabled(available && self.view.is_none(), egui::Button::new("启用 Windows Agent")).clicked() {
                        self.run(ctx, "请确认 Windows 管理员提示…", enable_windows_agent);
                    }
                    #[cfg(any(windows, target_os = "macos"))]
                    if ui.add_enabled(available && self.view.is_some() && !external_agent, egui::Button::new("导入私钥…")).clicked()
                        && let Some(path) = rfd::FileDialog::new().set_title("选择要交给系统 ssh-add 的私钥").pick_file()
                    {
                        self.run(ctx, "请在打开的终端中完成导入…", move || import_key(&path));
                    }
                });
                if let Some(error) = &self.error {
                    ui.add(egui::Label::new(error).wrap());
                }
                ui.separator();
                if let Some(view) = &self.view {
                    let mut remove = None;
                    egui::ScrollArea::vertical().max_height(250.0).show(ui, |ui| {
                        for key in &view.keys {
                            ui.vertical(|ui| {
                                let name = key.comment();
                                ui.add(egui::Label::new(if name.is_empty() { "SSH 密钥" } else { name }).truncate());
                                ui.horizontal_wrapped(|ui| {
                                    ui.monospace(fingerprint(key));
                                    if ui.small_button("复制公钥").clicked()
                                        && let Ok(public) = public_line(key)
                                    {
                                        ctx.copy_text(public);
                                    }
                                    if ui.add_enabled(!external_agent && self.pending.is_none() && self.confirm_remove.is_none(), egui::Button::new("移除").small()).clicked() {
                                        remove = Some(key.clone());
                                    }
                                });
                            });
                        }
                    });
                    if remove.is_some() {
                        self.confirm_remove = remove;
                    }
                }
                if let Some(key) = self.confirm_remove.clone() {
                    ui.separator();
                    ui.label(format!("从本机 Agent 移除 {}？磁盘文件和服务器授权不变。", fingerprint(&key)));
                    ui.horizontal(|ui| {
                        if ui.button("确认移除").clicked() {
                            self.confirm_remove = None;
                            self.run(ctx, "正在移除密钥…", move || {
                                g_terminal::remote::runtime()
                                    .block_on(g_terminal::remote::agent::remove_key(&key))
                            });
                        }
                        if ui.button("取消").clicked() {
                            self.confirm_remove = None;
                        }
                    });
                }
            });
        self.open = open;
        if !open {
            self.confirm_remove = None;
        }
    }
}

impl App {
    pub(super) fn ssh_keys_settings(&mut self, ctx: &egui::Context, p: Palette) {
        #[cfg(target_os = "macos")]
        let mut choice = self.settings.ssh_agent_provider_1p;
        #[cfg(not(target_os = "macos"))]
        let mut choice = false;
        self.ssh_keys.render(ctx, p, &mut choice);
        #[cfg(target_os = "macos")]
        if choice != self.settings.ssh_agent_provider_1p {
            self.settings.ssh_agent_provider_1p = choice;
            self.settings_dirty_at = Some(std::time::Instant::now());
        }
    }
}

fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

fn public_line(key: &PublicKey) -> anyhow::Result<String> {
    let mut key = key.clone();
    key.set_comment("");
    Ok(key.to_openssh()?)
}

#[cfg(windows)]
fn system_program(relative: &str) -> anyhow::Result<std::path::PathBuf> {
    use anyhow::{Context, ensure};
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }
    let mut buffer = [0u16; 1024];
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    ensure!(
        length > 0 && length < buffer.len(),
        "无法定位 Windows 系统目录"
    );
    let path =
        std::path::PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length])).join(relative);
    path.is_file()
        .then_some(path)
        .context("找不到 Windows OpenSSH 或 Windows PowerShell。请确认系统已安装 OpenSSH 客户端。")
}

#[cfg(windows)]
fn windows_agent_service_running() -> bool {
    use std::{
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    let result = system_program("WindowsPowerShell\\v1.0\\powershell.exe").and_then(|exe| {
        Ok(Command::new(exe)
            .args(["-NoProfile", "-NonInteractive", "-Command", "if ((Get-Service -Name ssh-agent -ErrorAction SilentlyContinue).Status -eq 'Running') { exit 0 }; exit 1"])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .status()?)
    });
    result.is_ok_and(|status| status.success())
}

#[cfg(windows)]
fn enable_windows_agent() -> anyhow::Result<()> {
    use std::{os::windows::process::CommandExt, process::Command};
    // Both scripts are constants; no file names, secrets or user input go to PowerShell.
    let script = r#"$ErrorActionPreference='Stop'; $p=Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -Verb RunAs -Wait -PassThru -ArgumentList @('-NoProfile','-NonInteractive','-Command','Set-Service -Name ssh-agent -StartupType Automatic -ErrorAction Stop; Start-Service -Name ssh-agent -ErrorAction Stop'); exit $p.ExitCode"#;
    let status = Command::new(system_program("WindowsPowerShell\\v1.0\\powershell.exe")?)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW; UAC still appears independently.
        .status()?;
    anyhow::ensure!(
        status.success(),
        "Agent 未启用。请确认管理员提示，并检查 Windows OpenSSH 客户端已安装。"
    );
    Ok(())
}

#[cfg(windows)]
fn import_key(path: &Path) -> anyhow::Result<()> {
    use std::{os::windows::process::CommandExt, process::Command};
    let status = Command::new(system_program("OpenSSH\\ssh-add.exe")?)
        .arg("--")
        .arg(path)
        .env_remove("SSH_AUTH_SOCK")
        .creation_flags(0x0000_0010) // CREATE_NEW_CONSOLE: standard ssh-add prompt, no PTY interception.
        .status()?;
    anyhow::ensure!(
        status.success(),
        "系统 ssh-add 没有导入密钥。请核对文件和私钥口令。"
    );
    Ok(())
}

#[cfg(target_os = "macos")]
fn shell_quote(value: &std::ffi::OsStr) -> anyhow::Result<String> {
    use anyhow::Context;
    let value = value.to_str().context("此路径无法交给系统终端。")?;
    Ok(format!("'{}'", value.replace('\'', "'\"'\"'")))
}

#[cfg(target_os = "macos")]
fn import_key(path: &Path) -> anyhow::Result<()> {
    use std::{
        io::Write,
        os::unix::fs::OpenOptionsExt,
        process::Command,
        time::{Duration, Instant},
    };
    // An owner-only directory contains a launcher with paths (no key material)
    // and the exit-status file. Terminal, not G-Terminal, handles the passphrase.
    use std::os::unix::fs::PermissionsExt;
    let scratch = tempfile::Builder::new()
        .prefix("gterminal-ssh-add-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let launcher = scratch.path().join("导入 SSH 密钥.command");
    let outcome = scratch.path().join("status");
    let mut launch = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o700)
        .open(&launcher)?;
    writeln!(launch, "#!/bin/sh")?;
    let socket =
        g_terminal::remote::runtime().block_on(g_terminal::remote::agent::agent_socket_path())?;
    writeln!(
        launch,
        "export SSH_AUTH_SOCK={}",
        shell_quote(socket.as_os_str())?
    )?;
    writeln!(
        launch,
        "/usr/bin/ssh-add -- {}\nresult=$?\nprintf '%s\\n' \"$result\" > {}\nexit \"$result\"",
        shell_quote(path.as_os_str())?,
        shell_quote(outcome.as_os_str())?
    )?;
    drop(launch);
    let opened = Command::new("/usr/bin/open")
        .args(["-a", "Terminal"])
        .arg(&launcher)
        .status()?;
    anyhow::ensure!(opened.success(), "无法打开 macOS 系统终端。");
    let stop = Instant::now() + Duration::from_secs(300);
    while Instant::now() < stop {
        if let Ok(value) = std::fs::read_to_string(&outcome)
            && let Ok(status) = value.trim().parse::<i32>()
        {
            anyhow::ensure!(
                status == 0,
                "系统 ssh-add 没有导入密钥。请核对文件和私钥口令。"
            );
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    anyhow::bail!("等待系统终端超时；导入完成后可点击刷新。")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_contains_only_canonical_public_key() {
        use russh::keys::ssh_key::{Algorithm, PrivateKey, rand_core::OsRng};
        let mut key = PrivateKey::random(&mut OsRng, Algorithm::Ed25519).unwrap();
        key.set_comment("don't copy the comment");
        let line = public_line(key.public_key()).unwrap();
        assert!(line.starts_with("ssh-ed25519 "));
        assert!(!line.contains("comment"));
        let parsed = PublicKey::from_openssh(&line).unwrap();
        assert_eq!(fingerprint(&parsed), fingerprint(key.public_key()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn terminal_launcher_quotes_arguments_literally() {
        let value = "a '$HOME; 你好";
        let quoted = shell_quote(std::ffi::OsStr::new(value)).unwrap();
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("printf '%s' {quoted}"))
            .output()
            .unwrap();
        assert_eq!(output.stdout, value.as_bytes());
    }
}
