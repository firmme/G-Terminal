//! Application dialogs.

use super::*;
use crate::icons::Icon;

impl App {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context, action: &mut Option<Action>) {
        self.settings_window(ctx);
        let p = self.palette;
        self.connection_dialog(ctx, action, p);
        self.group_dialog(ctx, p);
        if let Some(mut toolbox) = self.toolbox.take() {
            let target = self.focused_ssh().map(|(_, target)| target);
            let mut open = true;
            let script = match &target {
                Some(target) => toolbox.show(ctx, &mut open, p, target),
                None => {
                    self.error = Some("会话已断开，服务器工具箱不可用".into());
                    None
                }
            };
            if let Some(script) = script {
                open = false;
                let count = script.chars().count();
                let sent = self
                    .tabs
                    .get_mut(self.active)
                    .and_then(|t| t.panes.get_mut(t.focused))
                    .map(|pane| pane.session.write(script.into_bytes()));
                match sent {
                    Some(Ok(())) => self.notify(format!("已发送服务器初始化脚本（{count} 字符）")),
                    Some(Err(e)) => self.error = Some(format!("{e:#}")),
                    None => {}
                }
            }
            if open && target.is_some() {
                self.toolbox = Some(toolbox);
            }
        }
        let picker_focus =
            editing::window_focus(ctx, "serial-picker", self.serial_picker.is_some());
        if self.serial_picker.is_some() {
            let mut open = true;
            let mut connect = false;
            let mut inspect = false;
            let mut cancel = false;
            let mut refresh = false;
            if let Some(picker) = &mut self.serial_picker {
                crate::dialog::Dialog::new("连接串口", Icon::Serial, p)
                    .open(&mut open)
                    .collapsible(false)
                    .resizable(false)
                    .default_width(400.0)
                    .show(ctx, |ui| {
                        let port = crate::dialog::icon_field(
                            ui,
                            Icon::Serial,
                            &format!("端口，如 {} 或 auto", serial::PORT_EXAMPLE),
                            &mut picker.port,
                            false,
                            p,
                        );
                        picker_focus.request(ui, &port);
                        ui.add_space(4.0);
                        crate::dialog::panel(ui, p, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let mut rows =
                                vec![("auto".to_string(), "auto · 自动选择".to_string())];
                            rows.extend(picker.ports.iter().map(|port| {
                                (
                                    port.name.clone(),
                                    if port.bluetooth {
                                        format!("{} · 蓝牙", port.name)
                                    } else {
                                        port.name.clone()
                                    },
                                )
                            }));
                            egui::ScrollArea::vertical()
                                .max_height(200.0)
                                .show(ui, |ui| {
                                    for (name, label) in rows {
                                        let row = ui
                                            .push_id(&name, |ui| {
                                                icons::navigation_row(
                                                    ui,
                                                    Icon::Serial,
                                                    &label,
                                                    picker.port.eq_ignore_ascii_case(&name),
                                                    None,
                                                    p,
                                                )
                                            })
                                            .inner;
                                        if row.clicked() {
                                            picker.port = name.clone();
                                        }
                                        if row.double_clicked() {
                                            picker.port = name;
                                            connect = true;
                                        }
                                    }
                                });
                            if picker.ports.is_empty() {
                                ui.label(hint("未检测到串口设备", p));
                            }
                        });
                        ui.add_space(4.0);
                        crate::dialog::setting_row(ui, Icon::Forward, "波特率", None, p, |ui| {
                            egui::ComboBox::from_id_salt("picker-baud")
                                .width(120.0)
                                .selected_text(picker.baud.to_string())
                                .show_ui(ui, |ui| {
                                    for baud in BAUD_RATES {
                                        ui.selectable_value(
                                            &mut picker.baud,
                                            baud,
                                            baud.to_string(),
                                        );
                                    }
                                });
                        });
                        crate::dialog::footer(ui, |ui| {
                            if crate::dialog::secondary(ui, "取消").clicked() {
                                cancel = true;
                            }
                            if crate::dialog::primary(ui, "连接", p).clicked() {
                                connect = true;
                            }
                            ui.add_space((ui.available_width() - 60.0).max(0.0));
                            if icons::icon_button(ui, Icon::Search, p, icons::Size::Button)
                                .on_hover_text("占用排查：查看哪个程序占着这个端口")
                                .clicked()
                            {
                                inspect = true;
                            }
                            if icons::icon_button(ui, Icon::Refresh, p, icons::Size::Button)
                                .on_hover_text("重新检测串口")
                                .clicked()
                            {
                                refresh = true;
                            }
                        });
                        if !cancel
                            && !egui::Popup::is_any_open(ui.ctx())
                            && !editing::ime_composing(ui.ctx())
                            && ui.input(|i| i.key_pressed(Key::Enter))
                        {
                            connect = true;
                        }
                    });
                if refresh {
                    picker.refresh();
                }
            }
            if cancel {
                open = false;
            }
            if inspect && let Some(picker) = &self.serial_picker {
                *action = Some(Action::FindPortOwner(picker.port.clone()));
            }
            if connect && let Some(picker) = &self.serial_picker {
                *action = Some(Action::New(SessionKind::Serial(SerialProfile {
                    sync_id: String::new(),
                    name: picker.port.clone(),
                    port: picker.port.clone(),
                    baud: picker.baud,
                    group: String::new(),
                    color: String::new(),
                })));
                open = false;
            }
            if !open {
                self.serial_picker = None;
            }
        }
        crate::dialog::Dialog::new("快捷键", Icon::Keyboard, p)
            .open(&mut self.help_open)
            .default_width(620.0)
            .default_height(520.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let copy_paste = if ACCEL == "Cmd" {
                        "Cmd+C / Cmd+V".to_string()
                    } else {
                        accel("Ctrl+Shift+C / Ctrl+Shift+V")
                    };
                    let rows: [(Icon, &str, String); 12] = [
                        (Icon::Plus, "新建标签", accel("Ctrl+Shift+T")),
                        (Icon::ClosePane, "关闭窗格", accel("Ctrl+Shift+W")),
                        (Icon::SplitHorizontal, "左右分屏", accel("Ctrl+Shift+D")),
                        (Icon::SplitVertical, "上下分屏", accel("Ctrl+Shift+E")),
                        (Icon::ChevronRight, "下一个标签", "Ctrl+Tab".to_string()),
                        (Icon::ChevronRight, "下一个窗格", alt_accel("Right")),
                        (Icon::Close, "中断程序", "Ctrl+C".to_string()),
                        (Icon::Disconnect, "断开", alt_accel("C")),
                        (Icon::Reconnect, "重新连接", alt_accel("R")),
                        (Icon::Search, "查找输出", accel("Ctrl+Shift+F")),
                        (Icon::Sidebar, "导航栏", accel("Ctrl+Shift+B")),
                        (Icon::Settings, "偏好设置", accel("Ctrl+,")),
                    ];
                    ui.columns(2, |columns| {
                        for (index, (icon, description, keys)) in rows.iter().enumerate() {
                            key_row(&mut columns[index % 2], Some(*icon), description, keys, p);
                        }
                    });
                    // The long combinations get the full width.
                    key_row(ui, Some(Icon::Copy), "复制 / 粘贴", &copy_paste, p);
                    key_row(
                        ui,
                        Some(Icon::FileText),
                        "字号 放大 / 缩小 / 还原",
                        &accel("Ctrl+Plus / Ctrl+Minus / Ctrl+0"),
                        p,
                    );
                    ui.columns(2, |columns| {
                        key_row(
                            &mut columns[0],
                            Some(Icon::Copy),
                            "中键粘贴",
                            "MiddleClick",
                            p,
                        );
                        key_row(
                            &mut columns[1],
                            Some(Icon::Terminal),
                            "强制选择",
                            "Shift+Drag",
                            p,
                        );
                    });
                    if let Some(pane) = self.tabs.get(self.active).and_then(Tab::focused_pane) {
                        let session = &pane.session;
                        let mut shell = shortcut_shell(&session.kind);
                        ui.add_space(6.0);
                        ui.separator();
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
                            icons::draw(
                                ui.painter(),
                                rect,
                                sidebar::kind_icon(&session.kind),
                                p.accent,
                                1.4,
                            );
                            ui.label(RichText::new(session.kind.label()).strong().color(p.text));
                            if matches!(shell, ShortcutShell::Unknown | ShortcutShell::Ssh) {
                                let id = egui::Id::new(("help-shell", pane.id));
                                let mut selected = ui
                                    .ctx()
                                    .data_mut(|data| data.get_temp::<ShortcutShell>(id))
                                    .unwrap_or(shell);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    egui::ComboBox::from_id_salt(id)
                                        .selected_text(selected.label())
                                        .show_ui(ui, |ui| {
                                            if shell == ShortcutShell::Ssh {
                                                ui.selectable_value(
                                                    &mut selected,
                                                    ShortcutShell::Ssh,
                                                    ShortcutShell::Ssh.label(),
                                                );
                                            }
                                            for candidate in [
                                                ShortcutShell::Unix,
                                                ShortcutShell::PowerShell,
                                                ShortcutShell::Cmd,
                                            ] {
                                                ui.selectable_value(
                                                    &mut selected,
                                                    candidate,
                                                    candidate.label(),
                                                );
                                            }
                                        })
                                        .response
                                        .on_hover_text("远端或当前 Shell");
                                });
                                ui.ctx().data_mut(|data| data.insert_temp(id, selected));
                                shell = selected;
                            }
                        });
                        if shell != ShortcutShell::Unknown {
                            show_shell_shortcuts(ui, shell, p);
                        }
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(hint(concat!("G-Terminal ", env!("CARGO_PKG_VERSION")), p));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.hyperlink_to("GitHub", "https://github.com/firmme/G-Terminal");
                        });
                    });
                });
            });
        if let Some(login) = &mut self.login {
            let mut open = true;
            let ready = login.show(ctx, &mut open, p);
            if let Some(c) = ready {
                self.login = None;
                self.add_connection(c, ctx);
            } else if !open {
                self.login = None;
                if let Some((tab_id, pane_id)) = self.login_target.take() {
                    self.note_error(tab_id, pane_id, "connect cancelled");
                    if let Some((tab, index)) = self.locate(tab_id, pane_id) {
                        let kind = self.tabs[tab].panes[index].session.kind.clone();
                        let terminal = self.tabs[tab].panes[index].session.terminal.clone();
                        self.tabs[tab].panes[index] = Pane::new(
                            pane_id,
                            Session::disconnected_reusing(
                                kind,
                                self.settings.scrollback,
                                Some(terminal),
                            ),
                        );
                    }
                }
            }
        }
        if let Some(files) = &mut self.files {
            files.show(ctx, &mut self.files_open, p);
            if files.busy() {
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        self.update_window(ctx, p);
        if let Some(window) = &mut self.port_owner {
            let outcome = window.show(ctx, p);
            if outcome.reconnect {
                *action = Some(Action::Restart);
            }
            if !outcome.keep_open || outcome.reconnect {
                self.port_owner = None;
            }
        }
    }

    pub(super) fn exit_confirm(&mut self, ctx: &egui::Context) {
        let focus = editing::window_focus(ctx, "exit-confirm", self.confirm_exit);
        if self.confirm_exit {
            let mut open = true;
            let mut keep_tabs_changed = false;
            let (title, message, button) = if self.restart_for_update {
                (
                    "确认重启",
                    "重启更新会断开当前连接，确定要继续吗？",
                    "重启并安装",
                )
            } else {
                ("确认退出", "仍有未断开的连接，确定要退出吗？", "退出")
            };
            crate::dialog::Dialog::new(title, Icon::Warning, self.palette)
                .open(&mut open)
                .default_width(360.0)
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(message);
                    ui.add_space(8.0);
                    keep_tabs_changed = ui
                        .checkbox(&mut self.settings.restore_tabs, "保留当前选项卡")
                        .on_hover_text("下次启动恢复选项卡和分屏，连接保持断开")
                        .changed();
                    ui.add_space(12.0);
                    crate::dialog::footer(ui, |ui| {
                        if crate::dialog::primary(ui, button, self.palette).clicked() {
                            self.confirm_exit = false;
                            self.finish_exit(ctx);
                        }
                        let cancel = crate::dialog::secondary(ui, "取消");
                        focus.request(ui, &cancel);
                        if cancel.clicked() {
                            self.confirm_exit = false;
                            self.restart_for_update = false;
                        }
                    });
                });
            if keep_tabs_changed {
                self.persist();
            }
            if !open {
                self.confirm_exit = false;
                self.restart_for_update = false;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShortcutShell {
    Unknown,
    Ssh,
    Unix,
    PowerShell,
    Cmd,
    Serial,
}

impl ShortcutShell {
    fn label(self) -> &'static str {
        match self {
            Self::Unknown => "选择 Shell",
            Self::Ssh => "SSH（常见 Unix Shell）",
            Self::Unix => "Bash / Zsh / Ksh",
            Self::PowerShell => "PowerShell",
            Self::Cmd => "Windows CMD",
            Self::Serial => "串口",
        }
    }
}

fn shortcut_shell(kind: &SessionKind) -> ShortcutShell {
    match kind {
        SessionKind::Serial(_) => ShortcutShell::Serial,
        SessionKind::Ssh(_) => ShortcutShell::Ssh,
        SessionKind::Sftp(_) => ShortcutShell::Unknown,
        SessionKind::Local(value) => {
            let name = if value == "shell" || value.is_empty() {
                std::env::var("SHELL").unwrap_or_default()
            } else {
                value.clone()
            };
            let name = name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&name)
                .to_ascii_lowercase();
            match name.trim_end_matches(".exe") {
                "powershell" | "pwsh" => ShortcutShell::PowerShell,
                "cmd" => ShortcutShell::Cmd,
                "bash" | "zsh" | "ksh" => ShortcutShell::Unix,
                _ => ShortcutShell::Unknown,
            }
        }
    }
}

/// A shortcut: what it does on the left, its keys drawn as keycaps on the
/// right. `keys` is written `Ctrl+Shift+T`, alternatives separated by ` / `.
fn key_row(ui: &mut egui::Ui, icon: Option<Icon>, description: &str, keys: &str, p: Palette) {
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(width, 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, 28.0));
            if let Some(icon) = icon {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
                icons::draw(ui.painter(), rect, icon, p.muted, 1.3);
            }
            ui.label(RichText::new(description).color(p.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                // Laid out right to left, so the pieces go in reverse.
                let alternatives: Vec<&str> = keys.split(" / ").collect();
                for (index, alternative) in alternatives.iter().rev().enumerate() {
                    if index > 0 {
                        ui.label(RichText::new("/").size(12.0).color(p.muted));
                    }
                    for key in alternative.split('+').rev() {
                        keycap(ui, key, p);
                    }
                }
            });
        },
    );
}

/// One key, drawn as a small raised cap.
fn keycap(ui: &mut egui::Ui, key: &str, p: Palette) {
    let label = match key {
        "MiddleClick" => "中键",
        "Drag" => "拖动",
        "Plus" => "+",
        "Minus" => "−",
        "Right" => "→",
        "Left" => "←",
        "Up" => "↑",
        "Down" => "↓",
        other => other,
    };
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), egui::FontId::monospace(11.5), p.text);
    let size = egui::vec2((galley.size().x + 10.0).max(20.0), 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect.translate(egui::vec2(0.0, 1.5)), 4, p.line);
    ui.painter().rect_filled(rect, 4, p.raised);
    ui.painter().rect_stroke(
        rect,
        4,
        egui::Stroke::new(1.0_f32, p.line),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, p.text);
}

fn shortcut_rows(ui: &mut egui::Ui, rows: &[(&str, &str)], p: Palette) {
    ui.columns(2, |columns| {
        for (index, &(keys, description)) in rows.iter().enumerate() {
            key_row(&mut columns[index % 2], None, description, keys, p);
        }
    });
}

fn shortcut_group(ui: &mut egui::Ui, title: &str, rows: &[(&str, &str)], p: Palette) {
    crate::dialog::group_title(ui, title, p);
    shortcut_rows(ui, rows, p);
}

fn show_shell_shortcuts(ui: &mut egui::Ui, shell: ShortcutShell, p: Palette) {
    match shell {
        ShortcutShell::Unknown => {}
        ShortcutShell::Ssh | ShortcutShell::Unix => {
            ui.label(hint(
                "Emacs / Readline 键位；Vi 模式或自定义键位可能不同。",
                p,
            ));
            shortcut_group(
                ui,
                "光标移动",
                &[
                    ("Ctrl+A / Ctrl+E", "行首 / 行尾"),
                    ("Alt+B / Alt+F", "向左 / 向右跳一个词"),
                ],
                p,
            );
            shortcut_group(
                ui,
                "文本删除",
                &[
                    ("Ctrl+W", "向左删一个词"),
                    ("Alt+D", "向右删一个词"),
                    ("Ctrl+U / Ctrl+K", "删到行首 / 行尾"),
                    ("Ctrl+Y", "粘贴刚才删除的内容"),
                ],
                p,
            );
            shortcut_group(
                ui,
                "控制与辅助",
                &[
                    ("Ctrl+L", "清屏"),
                    ("Ctrl+R", "搜索历史命令"),
                    ("Ctrl+C", "中断进程 / 放弃当前行"),
                ],
                p,
            );
        }
        ShortcutShell::PowerShell => {
            shortcut_group(
                ui,
                "光标移动",
                &[
                    ("Home / Ctrl+A", "跳到行首"),
                    ("End / Ctrl+E", "跳到行尾"),
                    ("Ctrl+Left / Ctrl+Right", "向左 / 向右跳一个词"),
                ],
                p,
            );
            shortcut_group(
                ui,
                "文本编辑",
                &[
                    ("Ctrl+Backspace", "向左删一个词"),
                    ("Ctrl+Delete", "向右删一个词"),
                    ("Esc", "清空整行"),
                    ("Ctrl+Home / Ctrl+End", "删到行首 / 行尾"),
                    ("Shift+Enter", "换行输入"),
                ],
                p,
            );
            shortcut_group(
                ui,
                "历史与补全",
                &[
                    ("Tab", "自动补全"),
                    ("Ctrl+R", "搜索历史命令"),
                    ("Right", "接受灰色预测建议"),
                    ("F8", "匹配上一条历史命令"),
                    ("Ctrl+L", "清屏并保留当前行"),
                    ("Ctrl+C", "中断运行"),
                ],
                p,
            );
        }
        ShortcutShell::Cmd => {
            shortcut_group(
                ui,
                "光标移动与编辑",
                &[
                    ("Home / End", "跳到行首 / 行尾"),
                    ("Ctrl+Left / Ctrl+Right", "向左 / 向右跳一个词"),
                    ("Esc", "清空整行"),
                ],
                p,
            );
            shortcut_group(
                ui,
                "历史命令",
                &[
                    ("Up / Down", "翻看历史命令"),
                    ("F1 / F3", "逐字 / 完整复制上一条命令"),
                    ("F7", "打开历史命令窗口"),
                    ("F8", "根据输入前缀搜索历史"),
                    ("F9", "按编号调用历史命令"),
                    ("Ctrl+C", "中断运行"),
                ],
                p,
            );
        }
        ShortcutShell::Serial => {
            ui.label(hint(
                "编辑行为由串口设备决定，以下为 G-Terminal 自身操作。",
                p,
            ));
            let copy_paste = if ACCEL == "Cmd" {
                "Cmd+C / Cmd+V".to_string()
            } else {
                "Ctrl+Shift+C / Ctrl+Shift+V".to_string()
            };
            let connection = format!("{} / {}", alt_accel("C"), alt_accel("R"));
            shortcut_group(
                ui,
                "G-Terminal 操作",
                &[
                    ("Enter", "发送回车"),
                    (&copy_paste, "复制 / 粘贴终端文本"),
                    ("Shift+PageUp / Shift+PageDown", "滚动终端历史"),
                    (&connection, "断开 / 重连串口"),
                ],
                p,
            );
        }
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;

    #[test]
    fn local_shell_help_follows_the_session_command() {
        assert_eq!(
            shortcut_shell(&SessionKind::Local("pwsh".into())),
            ShortcutShell::PowerShell
        );
        assert_eq!(
            shortcut_shell(&SessionKind::Local("cmd".into())),
            ShortcutShell::Cmd
        );
        assert_eq!(
            shortcut_shell(&SessionKind::Local("/bin/zsh".into())),
            ShortcutShell::Unix
        );
        assert_eq!(
            shortcut_shell(&SessionKind::Local("wsl".into())),
            ShortcutShell::Unknown
        );
    }

    #[test]
    fn ssh_help_has_a_useful_default() {
        assert_eq!(
            shortcut_shell(&SessionKind::Ssh(RemoteProfile::default())),
            ShortcutShell::Ssh
        );
    }
}
