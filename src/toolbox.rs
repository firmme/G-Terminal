//! The rarely used server toolbox: a handful of one-off initialisation steps
//! that are sent to the focused SSH session as a shell script.
//!
//! Nothing runs without being ticked, the exact payload is shown before it is
//! sent, and it is written to a temporary file on the remote and executed with
//! `sh` — so the quoting in a prompt or a public key cannot leak into the
//! wrapper that carries it.

use crate::{editing, remote_ui::hint, theme::Palette};
use eframe::egui::{self, RichText};
use g_terminal::config::{RemoteProfile, identity_path};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// The two prompt presets, kept verbatim so what runs is what was asked for.
/// The outer heredoc is quoted, so none of this is expanded on the way out.
const FULL_PROMPT: &str = r##"${debian_chroot:+($debian_chroot)}\[\033[01;33m\][\t]\[\033[00m\]\[\033[01;32m\]\u@\h\[\033[00m\]:\[\033[01;33m\]\#\[\033[00m\] \[\033[01;34m\]\w\[\033[00m\]\$ "##;
const MINIMAL_PROMPT: &str = r##"\[\e[32m\]\u@\h:\[\e[34m\]\w\[\e[0m\]\$ "##;

const DEFAULT_TIMEZONE: &str = "Asia/Shanghai";

/// The file the payload is uploaded to before it runs.
const REMOTE_SCRIPT: &str = "\"$GT_SCRIPT\"";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Prompt {
    Keep,
    Full,
    Minimal,
}

impl Prompt {
    fn text(self) -> Option<&'static str> {
        match self {
            Self::Keep => None,
            Self::Full => Some(FULL_PROMPT),
            Self::Minimal => Some(MINIMAL_PROMPT),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Htop,
    Vim,
    Lrzsz,
    Git,
    Node,
    Nginx,
    Hermes,
    Tailscale,
    Frp,
}

impl Tool {
    const ALL: [Tool; 9] = [
        Tool::Htop,
        Tool::Vim,
        Tool::Lrzsz,
        Tool::Git,
        Tool::Node,
        Tool::Nginx,
        Tool::Hermes,
        Tool::Tailscale,
        Tool::Frp,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Htop => "htop",
            Self::Vim => "vim",
            Self::Lrzsz => "lrzsz",
            Self::Git => "git",
            Self::Node => "node",
            Self::Nginx => "nginx",
            Self::Hermes => "Hermes",
            Self::Tailscale => "tailscale",
            Self::Frp => "frp",
        }
    }

    /// Distribution packages, or empty when the tool needs its own installer.
    fn packages(self) -> &'static str {
        match self {
            Self::Htop => "htop",
            Self::Vim => "vim",
            Self::Lrzsz => "lrzsz",
            Self::Git => "git",
            Self::Node => "nodejs npm",
            Self::Nginx => "nginx",
            Self::Hermes | Self::Tailscale | Self::Frp => "",
        }
    }
}

pub struct Toolbox {
    user: String,
    aliases: bool,
    key_login: bool,
    /// The local public key to install, or why it could not be read.
    key: Result<String, String>,
    key_pending: Option<mpsc::Receiver<Result<String, String>>>,
    prompt: Prompt,
    timezone_on: bool,
    timezone: String,
    ipv6: bool,
    tools: Vec<(Tool, bool)>,
    focus_first: bool,
}

impl Toolbox {
    pub fn new(profile: &RemoteProfile) -> Self {
        let (key, key_pending) = if profile.agent {
            // Agent profiles must never open any local identity file, even if one
            // remains in the saved profile after switching authentication modes.
            let (sender, receiver) = mpsc::channel();
            let fingerprint = profile.agent_fingerprint.clone();
            g_terminal::remote::runtime().spawn(async move {
                let result = async {
                    let keys = g_terminal::remote::agent::list_keys().await?;
                    let mut key = g_terminal::remote::agent::select_key(&keys, &fingerprint)?;
                    key.set_comment("");
                    Ok::<_, anyhow::Error>(key.to_openssh()?)
                }
                .await
                .map_err(|error| format!("{error:#}"));
                let _ = sender.send(result);
            });
            (Err("正在读取所选 Agent 公钥…".into()), Some(receiver))
        } else {
            (find_public_key(&profile.identity), None)
        };
        Self {
            user: profile.login_user(),
            aliases: false,
            key_login: false,
            key,
            key_pending,
            prompt: Prompt::Keep,
            timezone_on: false,
            timezone: DEFAULT_TIMEZONE.into(),
            ipv6: false,
            tools: Tool::ALL.iter().map(|tool| (*tool, false)).collect(),
            focus_first: true,
            // Nothing ticked yet, so nothing to preview.
        }
    }

    fn selected_tools(&self) -> Vec<Tool> {
        self.tools
            .iter()
            .filter(|(_, checked)| *checked)
            .map(|(tool, _)| *tool)
            .collect()
    }

    /// Whether the timezone field holds something worth sending.
    fn timezone_ok(&self) -> bool {
        valid_timezone(&self.timezone)
    }

    fn anything_selected(&self) -> bool {
        self.aliases
            || (self.key_login && self.key.is_ok())
            || self.prompt != Prompt::Keep
            || (self.timezone_on && self.timezone_ok())
            || self.ipv6
            || !self.selected_tools().is_empty()
    }

    /// The whole payload: a script uploaded to the remote and then run. `sh`
    /// reads it from a file, so the commands are expanded remotely and the
    /// literal pieces (prompt, aliases) stay literal.
    pub fn script(&self) -> String {
        let mut body = String::from("echo '=== G-Terminal 服务器工具箱 ==='\n");
        let mut user_body = String::from(
            "GT_HOME=$(getent passwd \"$(id -un)\" 2>/dev/null | cut -d: -f6)\n\
             if [ -n \"$GT_HOME\" ]; then HOME=$GT_HOME; export HOME; fi\n",
        );
        if self.aliases {
            user_body.push_str(ALIASES);
        }
        if self.key_login
            && let Ok(key) = &self.key
        {
            user_body.push_str(&key_section(key));
        }
        if let Some(prompt) = self.prompt.text() {
            user_body.push_str(&prompt_section(prompt));
        }
        if self.aliases || self.key_login || self.prompt != Prompt::Keep {
            body.push_str(&user_section(&self.user, &user_body));
        }
        let mut system_body = String::new();
        if self.timezone_on && self.timezone_ok() {
            system_body.push_str(&timezone_section(self.timezone.trim()));
        }
        if self.ipv6 {
            system_body.push_str(IPV6);
        }
        let tools = self.selected_tools();
        if !tools.is_empty() {
            system_body.push_str(&tools_section(&tools));
        }
        if !system_body.is_empty() {
            // Elevate only this child process, never change the interactive
            // login shell or the account receiving authorized_keys.
            let quoted = shell_quote(&system_body);
            body.push_str(&format!(
                "if [ \"$(id -u)\" = 0 ]; then sh -c {quoted}\n\
                 elif command -v sudo >/dev/null 2>&1; then sudo -- sh -c {quoted}\n\
                 else echo '系统操作需要 sudo 权限，已跳过；用户配置不受影响'; fi\n"
            ));
        }
        format!(
            "GT_SCRIPT=$(mktemp /tmp/g-terminal-toolbox.XXXXXX) && cat > {REMOTE_SCRIPT} <<'GT_TOOLBOX'\n{body}GT_TOOLBOX\n\
             sh {REMOTE_SCRIPT}\nrm -f {REMOTE_SCRIPT}\n"
        )
    }

    /// Draws the window, returning the script to send when 执行 is pressed.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        open: &mut bool,
        p: Palette,
        target: &str,
    ) -> Option<String> {
        if let Some(receiver) = self.key_pending.as_ref() {
            match receiver.try_recv() {
                Ok(result) => {
                    self.key = result;
                    self.key_pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100))
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.key = Err("读取 Agent 公钥未完成，请重新打开工具箱。".into());
                    self.key_pending = None;
                }
            }
        }
        let mut run = false;
        let mut cancel = false;
        let mut copy = false;
        crate::dialog::Dialog::new("服务器工具箱", crate::icons::Icon::Toolbox, p)
            .open(open)
            .collapsible(false)
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.label(RichText::new(format!("目标：{target}")).color(p.accent));
                ui.label(hint(
                    &format!("用户配置目标：{}（连接用户名）", self.user),
                    p,
                ));
                ui.label(hint(
                    "免密登录无需 root；系统操作单独通过 sudo 提权，不切换登录用户。",
                    p,
                ));
                ui.separator();
                egui::CollapsingHeader::new("初始化服务器")
                    .default_open(true)
                    .show(ui, |ui| {
                        let aliases = ui.checkbox(&mut self.aliases, "配置常用命令别名");
                        editing::focus_once(ui, &aliases, &mut self.focus_first);
                        ui.add_enabled_ui(self.key.is_ok(), |ui| {
                            ui.checkbox(&mut self.key_login, "免密登录（为连接用户写入本机公钥）");
                        });
                        if let Err(message) = &self.key {
                            ui.add(egui::Label::new(hint(message, p)).wrap());
                        }
                        ui.horizontal(|ui| {
                            ui.label("命令提示符");
                            ui.selectable_value(&mut self.prompt, Prompt::Keep, "不修改");
                            ui.selectable_value(&mut self.prompt, Prompt::Full, "完整");
                            ui.selectable_value(&mut self.prompt, Prompt::Minimal, "精简");
                        });
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.timezone_on, "设置时区");
                            editing::field_enabled_with(
                                ui,
                                self.timezone_on,
                                &mut self.timezone,
                                |edit| edit.desired_width(160.0),
                            );
                        });
                        ui.checkbox(&mut self.ipv6, "关闭 IPv6");
                    });
                egui::CollapsingHeader::new("安装常用工具")
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (tool, checked) in &mut self.tools {
                                ui.checkbox(checked, tool.label());
                            }
                        });
                    });
                if self.timezone_on && !self.timezone_ok() {
                    ui.colored_label(p.danger, "时区格式不合法，示例：Asia/Shanghai");
                }
                ui.separator();
                egui::CollapsingHeader::new("查看将要执行的命令")
                    .default_open(false)
                    .show(ui, |ui| {
                        egui::ScrollArea::both().max_height(220.0).show(ui, |ui| {
                            ui.monospace(self.script());
                        });
                    });
                ui.label(hint("可复制命令预览进行复核。", p));
                crate::dialog::footer(ui, |ui| {
                    let ready =
                        self.anything_selected() && !(self.timezone_on && !self.timezone_ok());
                    if crate::dialog::secondary(ui, "取消").clicked() {
                        cancel = true;
                    }
                    ui.add_enabled_ui(ready, |ui| {
                        if crate::dialog::primary(ui, "执行", p).clicked() {
                            run = true;
                        }
                    });
                    if crate::dialog::secondary(ui, "复制命令").clicked() {
                        copy = true;
                    }
                });
            });
        if copy {
            ctx.copy_text(self.script());
        }
        if cancel {
            *open = false;
        }
        if run { Some(self.script()) } else { None }
    }
}

/// A timezone path cannot smuggle anything into the script.
fn valid_timezone(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
}

/// Resolve only a .pub file. The server toolbox never opens a private key.
fn find_public_key(identity: &str) -> Result<String, String> {
    let identity = identity.trim();
    if !identity.is_empty() {
        let configured = identity_path(identity);
        let public = if configured
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pub"))
        {
            configured
        } else {
            public_key_path(&configured)
        };
        return read_public_key(&public).ok_or_else(|| {
            format!(
                "未找到可用的配对公钥：{}。请选择公钥 (.pub) 或使用 SSH Agent。",
                public.display()
            )
        });
    }
    if let Some(home) = directories::UserDirs::new().map(|d| d.home_dir().to_path_buf()) {
        for name in ["id_ed25519.pub", "id_ecdsa.pub", "id_rsa.pub"] {
            if let Some(key) = read_public_key(&home.join(".ssh").join(name)) {
                return Ok(key);
            }
        }
    }
    Err("未找到可用的默认 SSH 公钥（~/.ssh/id_ed25519.pub 等）".into())
}

fn public_key_path(private_path: &Path) -> PathBuf {
    let mut path = private_path.as_os_str().to_os_string();
    path.push(".pub");
    path.into()
}

/// One line, and safe to drop inside single quotes in the remote script.
fn read_public_key(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let key = text.lines().next()?.trim().to_string();
    let looks_like_key = key.starts_with("ssh-") || key.starts_with("ecdsa-");
    (looks_like_key && !key.contains('\'')).then_some(key)
}

// ---- script sections -------------------------------------------------------

const ALIASES: &str = "\
cat >> \"$HOME/.bashrc\" <<'GT_ALIAS'

# G-Terminal 工具箱：常用别名
alias ll='ls -alF'
alias la='ls -A'
alias l='ls -CF'
alias ..='cd ..'
alias ...='cd ../..'
alias g='grep --color=auto'
alias ports='ss -tulnp 2>/dev/null || netstat -tulnp'
alias dfh='df -h'
alias duh='du -sh'
alias freeh='free -h'
GT_ALIAS
echo '已写入常用别名到 ~/.bashrc'
";

fn key_section(key: &str) -> String {
    format!(
        "(set -e\n\
         umask 077\n\
         mkdir -p \"$HOME/.ssh\"\n\
         chmod 700 \"$HOME/.ssh\"\n\
         touch \"$HOME/.ssh/authorized_keys\"\n\
         grep -qxF -- '{key}' \"$HOME/.ssh/authorized_keys\" 2>/dev/null || printf '%s\\n' '{key}' >> \"$HOME/.ssh/authorized_keys\"\n\
         chmod 600 \"$HOME/.ssh/authorized_keys\"\n\
         printf '已为 %s 配置公钥：%s/.ssh/authorized_keys\\n' \"$(id -un)\" \"$HOME\"\n\
         ) || echo '公钥配置失败，请检查目录所有权和写入权限'\n"
    )
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn user_section(user: &str, script: &str) -> String {
    let user = shell_quote(user);
    let script = shell_quote(script);
    format!(
        "GT_USER={user}\n\
         if [ \"$(id -un)\" = \"$GT_USER\" ]; then sh -c {script}\n\
         elif [ \"$(id -u)\" = 0 ]; then\n\
         \x20 if command -v runuser >/dev/null 2>&1; then runuser -u \"$GT_USER\" -- sh -c {script}\n\
         \x20 else su -s /bin/sh -c {script} -- \"$GT_USER\"; fi\n\
         else echo '当前终端用户与连接用户名不一致，请退出 su/sudo 后重试用户配置'; fi\n"
    )
}

fn prompt_section(prompt: &str) -> String {
    format!(
        "sed -i '/# G-Terminal 工具箱：命令提示符$/,+1d' \"$HOME/.bashrc\" 2>/dev/null\n\
         cat >> \"$HOME/.bashrc\" <<'GT_PROMPT'\n\n\
         # G-Terminal 工具箱：命令提示符\n\
         PS1='{prompt}'\n\
         GT_PROMPT\n\
         echo '已更新命令提示符（重新登录或 source ~/.bashrc 后生效）'\n"
    )
}

fn timezone_section(timezone: &str) -> String {
    format!(
        "if command -v timedatectl >/dev/null 2>&1; then\n\
         \x20 timedatectl set-timezone {timezone} && echo '时区已设为 {timezone}'\n\
         else\n\
         \x20 ln -sf \"/usr/share/zoneinfo/{timezone}\" /etc/localtime && echo '{timezone}' > /etc/timezone && echo '时区已设为 {timezone}'\n\
         fi\n"
    )
}

const IPV6: &str = "\
if ! grep -q 'G-Terminal 工具箱：关闭 IPv6' /etc/sysctl.conf 2>/dev/null; then
cat >> /etc/sysctl.conf <<'GT_SYSCTL'

# G-Terminal 工具箱：关闭 IPv6
net.ipv6.conf.all.disable_ipv6 = 1
net.ipv6.conf.default.disable_ipv6 = 1
net.ipv6.conf.lo.disable_ipv6 = 1
GT_SYSCTL
fi
sysctl -p >/dev/null 2>&1 && echo 'IPv6 已关闭'
";

fn tools_section(tools: &[Tool]) -> String {
    let mut out = String::from(
        "\necho '开始安装常用工具…'\n\
         if command -v apt-get >/dev/null 2>&1; then\n\
         \x20 apt-get update -qq >/dev/null 2>&1\n\
         \x20 PM='apt-get install -y'\n\
         elif command -v dnf >/dev/null 2>&1; then PM='dnf install -y'\n\
         elif command -v yum >/dev/null 2>&1; then PM='yum install -y'\n\
         elif command -v apk >/dev/null 2>&1; then PM='apk add'\n\
         elif command -v pacman >/dev/null 2>&1; then PM='pacman -S --noconfirm'\n\
         else PM=''; fi\n\
         install_pkgs() {\n\
         \x20 [ -n \"$PM\" ] || { echo \"未识别包管理器，跳过: $*\"; return 0; }\n\
         \x20 $PM \"$@\"\n\
         }\n",
    );
    for tool in tools {
        match tool {
            Tool::Tailscale => out.push_str(
                "if command -v tailscale >/dev/null 2>&1; then echo 'tailscale 已安装'; \
                 else curl -fsSL https://tailscale.com/install.sh | sh; fi\n",
            ),
            Tool::Frp => out.push_str(
                "ARCH=amd64; case \"$(uname -m)\" in aarch64|arm64) ARCH=arm64;; armv7l) ARCH=arm;; esac\n\
                 VER=$(curl -fsSL https://api.github.com/repos/fatedier/frp/releases/latest 2>/dev/null \
                 | sed -n 's/.*\"tag_name\": *\"\\([^\"]*\\)\".*/\\1/p' | head -n 1)\n\
                 if [ -n \"$VER\" ]; then\n\
                 \x20 curl -fL \"https://github.com/fatedier/frp/releases/download/$VER/frp_${VER#v}_linux_$ARCH.tar.gz\" -o /tmp/frp.tgz \\\n\
                 \x20   && tar -xzf /tmp/frp.tgz -C /tmp \\\n\
                 \x20   && install -m 755 /tmp/frp_*/frpc /usr/local/bin/frpc \\\n\
                 \x20   && install -m 755 /tmp/frp_*/frp /usr/local/bin/frp \\\n\
                 \x20   && echo 'frp 已安装到 /usr/local/bin' && rm -rf /tmp/frp.tgz /tmp/frp_*\n\
                 else echo 'frp：无法获取最新版本号'; fi\n",
            ),
            Tool::Hermes => out.push_str(
                "if command -v npm >/dev/null 2>&1; then npm install -g hermes-engine; \
                 else echo 'Hermes：需要先安装 node 与 npm'; fi\n",
            ),
            other => out.push_str(&format!(
                "install_pkgs {}\n",
                other.packages()
            )),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toolbox() -> Toolbox {
        Toolbox {
            user: "deploy".into(),
            focus_first: true,
            aliases: false,
            key_login: false,
            key: Ok("ssh-ed25519 AAAA test@host".into()),
            key_pending: None,
            prompt: Prompt::Keep,
            timezone_on: false,
            timezone: DEFAULT_TIMEZONE.into(),
            ipv6: false,
            tools: Tool::ALL.iter().map(|tool| (*tool, false)).collect(),
        }
    }

    #[test]
    fn nothing_ticked_produces_no_commands() {
        let toolbox = toolbox();
        assert!(!toolbox.anything_selected());
        let script = toolbox.script();
        assert!(script.contains("mktemp /tmp/g-terminal-toolbox.XXXXXX"));
        assert!(!script.contains("alias ll="));
        assert!(!script.contains("PS1="));
        assert!(!script.contains("install_pkgs"));
    }

    #[test]
    fn every_section_lands_in_the_payload() {
        let mut toolbox = toolbox();
        toolbox.aliases = true;
        toolbox.key_login = true;
        toolbox.prompt = Prompt::Minimal;
        toolbox.timezone_on = true;
        toolbox.ipv6 = true;
        toolbox.tools.iter_mut().for_each(|(_, on)| *on = true);
        let script = toolbox.script();
        assert!(script.contains(&"alias ll='ls -alF'".replace('\'', "'\\''")));
        assert!(script.contains("ssh-ed25519 AAAA test@host"));
        assert!(script.contains(&"PS1='\\[\\e[32m\\]\\u@\\h:".replace('\'', "'\\''")));
        assert!(script.contains("timedatectl set-timezone Asia/Shanghai"));
        assert!(script.contains("disable_ipv6"));
        for package in ["htop", "vim", "lrzsz", "git", "nodejs npm", "nginx"] {
            assert!(
                script.contains(&format!("install_pkgs {package}")),
                "missing {package}"
            );
        }
        assert!(script.contains("tailscale.com/install.sh"));
        assert!(script.contains("fatedier/frp"));
        // The prompt's own characters are not expanded by the wrapper.
        assert!(script.contains("GT_TOOLBOX\n") && script.contains("GT_PROMPT"));
    }

    #[test]
    fn an_unusable_timezone_is_refused() {
        let mut toolbox = toolbox();
        toolbox.timezone_on = true;
        toolbox.timezone = "Asia/Shanghai; rm -rf /".into();
        assert!(!toolbox.timezone_ok());
        assert!(!toolbox.script().contains("timedatectl"));
    }

    #[test]
    fn the_full_prompt_is_carried_verbatim() {
        let mut toolbox = toolbox();
        toolbox.prompt = Prompt::Full;
        let script = toolbox.script();
        assert!(script.contains(FULL_PROMPT), "{script}");
    }

    /// The window has to lay out without panicking, and nothing is returned
    /// until 执行 is pressed.
    #[test]
    fn the_window_renders_and_runs_nothing_on_its_own() {
        let ctx = egui::Context::default();
        let mut toolbox = toolbox();
        toolbox.aliases = true;
        let mut open = true;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                ..Default::default()
            },
            |ctx| {
                assert!(
                    toolbox
                        .show(ctx, &mut open, Palette::new(false), "root@host:22")
                        .is_none()
                );
            },
        );
        assert!(!output.shapes.is_empty(), "the window drew nothing");
        assert!(open);
    }

    #[test]
    fn a_key_with_a_quote_is_not_used() {
        let dir = std::env::temp_dir().join("g-term-toolbox-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.pub");
        std::fs::write(&path, "ssh-ed25519 AAAA it's-broken\n").unwrap();
        assert_eq!(read_public_key(&path), None);
        let good = dir.join("good.pub");
        std::fs::write(&good, "ssh-ed25519 AAAAC3Nza user@host\n").unwrap();
        assert_eq!(
            read_public_key(&good).as_deref(),
            Some("ssh-ed25519 AAAAC3Nza user@host")
        );
    }

    #[test]
    fn key_only_never_requests_root_and_targets_connection_user() {
        let mut toolbox = toolbox();
        toolbox.key_login = true;
        let script = toolbox.script();
        assert!(script.contains("GT_USER='deploy'"));
        assert!(script.contains("runuser -u \"$GT_USER\" -- sh -c"));
        assert!(!script.contains("sudo --"));
        assert!(!script.contains("sudo -i"));
        assert!(script.contains("authorized_keys"));
        assert!(script.contains("umask 077"));
    }

    #[test]
    fn system_tools_elevate_child_only_and_explicit_key_has_no_fallback() {
        let mut toolbox = toolbox();
        toolbox.timezone_on = true;
        let script = toolbox.script();
        assert!(script.contains("sudo -- sh -c"));
        assert!(!script.contains("sudo -i"));
        let message = find_public_key("/nonexistent/g-terminal-explicit-key").unwrap_err();
        assert!(message.contains("未找到可用的配对公钥"));
        assert!(message.contains("g-terminal-explicit-key"));
    }

    #[test]
    fn toolbox_uses_only_public_sidecar_and_refuses_private_file_content() {
        let folder =
            std::env::temp_dir().join(format!("gterminal-toolbox-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("oracle.key");
        let public = public_key_path(&path);
        // Deliberately put a public-looking line at the private path. It must
        // not be read even when a suitable sidecar does not exist.
        std::fs::write(&path, "ssh-ed25519 AAAA wrong@host").unwrap();
        assert!(find_public_key(&path.to_string_lossy()).is_err());
        std::fs::write(&public, "ssh-ed25519 AAAA correct@host").unwrap();
        assert_eq!(
            find_public_key(&path.to_string_lossy()).unwrap(),
            "ssh-ed25519 AAAA correct@host"
        );
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            find_public_key(&public.to_string_lossy()).unwrap(),
            "ssh-ed25519 AAAA correct@host"
        );
        std::fs::remove_file(public).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn key_install_runs_as_connection_user_even_from_a_root_shell() {
        let bash = if cfg!(windows) {
            "C:/Program Files/Git/bin/bash.exe"
        } else {
            "/bin/bash"
        };
        if !Path::new(bash).is_file() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("gterminal-toolbox-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let mocks = [
            (
                "id",
                "#!/bin/sh\ncase \"$1\" in -un) echo \"${GT_RUN_AS:-root}\";; -u) if [ \"${GT_RUN_AS:-root}\" = root ]; then echo 0; else echo 1000; fi;; esac\n",
            ),
            (
                "getent",
                "#!/bin/sh\nprintf 'deploy:x:1000:1000::%s:/bin/sh\\n' \"$GT_TEST_HOME\"\n",
            ),
            (
                "runuser",
                "#!/bin/sh\n[ \"$1\" = -u ] && [ \"$2\" = deploy ] && [ \"$3\" = -- ] || exit 90\nshift 3\nexec env GT_RUN_AS=deploy \"$@\"\n",
            ),
            (
                "sudo",
                "#!/bin/sh\necho 'unexpected elevation' >&2\nexit 91\n",
            ),
        ];
        for (name, content) in mocks {
            let path = dir.join("bin").join(name);
            std::fs::write(&path, content).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        let mut toolbox = toolbox();
        toolbox.key_login = true;
        std::fs::write(dir.join("payload.sh"), toolbox.script()).unwrap();
        for login_user in ["root", "deploy"] {
            let output = std::process::Command::new(bash).args(["--noprofile", "--norc", "-c",
                "if command -v cygpath >/dev/null 2>&1; then GT_TEST_DIR=$(cygpath -u \"$GT_TEST_DIR\"); fi; export GT_TEST_HOME=\"$GT_TEST_DIR/home\"; export PATH=\"$GT_TEST_DIR/bin:$PATH\"; sh \"$GT_TEST_DIR/payload.sh\""])
                .env("GT_TEST_DIR", &dir).env("GT_RUN_AS", login_user).output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(stdout.contains("已为 deploy 配置公钥"), "{stdout}");
        }
        let installed = std::fs::read_to_string(dir.join("home/.ssh/authorized_keys")).unwrap();
        assert_eq!(installed.lines().count(), 1, "install must be idempotent");
        assert_eq!(installed.trim(), "ssh-ed25519 AAAA test@host");
        // Only remove the unique directory created by this test.
        assert!(dir.starts_with(std::env::temp_dir()));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
