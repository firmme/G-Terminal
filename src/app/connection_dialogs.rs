//! Forms for saved SSH connections, serial ports and groups.
use super::*;
use crate::icons::Icon;

impl App {
    pub(super) fn connection_dialog(
        &mut self,
        ctx: &egui::Context,
        action: &mut Option<Action>,
        p: Palette,
    ) {
        let mut open = self.remote_open;
        let ssh_focus = editing::window_focus(
            ctx,
            "connection-config-ssh",
            open && self.profile_kind == ProfileKind::Ssh,
        );
        let serial_focus = editing::window_focus(
            ctx,
            "connection-config-serial",
            open && self.profile_kind == ProfileKind::Serial,
        );
        let focus_host = self.remote.host.is_empty();
        let mut save = false;
        let mut connect = false;
        let mut refresh_ports = false;
        let mut cancel_config = false;
        crate::dialog::Dialog::new("连接配置", Icon::Host, p)
            .open(&mut open)
            .collapsible(false)
            .default_width(480.0)
            .show(ctx, |ui| {
                let full = (ui.available_width() - 132.0).max(120.0);
                let half = 130.0;
                ui.horizontal(|ui| {
                    if crate::dialog::tab(
                        ui,
                        Icon::Host,
                        "SSH",
                        self.profile_kind == ProfileKind::Ssh,
                        p,
                    )
                    .clicked()
                    {
                        self.profile_kind = ProfileKind::Ssh;
                    }
                    if crate::dialog::tab(
                        ui,
                        Icon::Serial,
                        "串口",
                        self.profile_kind == ProfileKind::Serial,
                        p,
                    )
                    .clicked()
                    {
                        self.profile_kind = ProfileKind::Serial;
                    }
                });
                ui.separator();
                match self.profile_kind {
                    ProfileKind::Ssh => {
                        crate::dialog::panel(ui, p, |ui| {
                            egui::Grid::new("connection-form")
                                .spacing([12.0, 4.0])
                                .min_col_width(80.0)
                                .show(ui, |ui| {
                                    ui.label("主机 / IP");
                                    let host =
                                        editing::field_with(ui, &mut self.remote.host, |edit| {
                                            edit.hint_text("example.com 或 192.168.1.10")
                                                .desired_width(full)
                                        });
                                    if focus_host {
                                        ssh_focus.request(ui, &host);
                                    }
                                    ui.end_row();
                                    ui.label("端口");
                                    ui.add_sized(
                                        egui::vec2(half, 28.0),
                                        egui::DragValue::new(&mut self.remote.port)
                                            .range(1..=65535),
                                    );
                                    ui.end_row();
                                    ui.label("用户名");
                                    let username =
                                        editing::field_with(ui, &mut self.remote.user, |edit| {
                                            edit.hint_text("留空则连接时输入").desired_width(full)
                                        });
                                    if !focus_host {
                                        ssh_focus.request(ui, &username);
                                    }
                                    ui.end_row();
                                    ui.label("认证方式");
                                    crate::dialog::ssh_auth_field(
                                        ui,
                                        &mut self.remote,
                                        full,
                                        p,
                                        "profile-auth",
                                    );
                                    ui.end_row();
                                });
                        });
                        egui::CollapsingHeader::new("高级设置")
                            .default_open(
                                self.remote.jump.is_some()
                                    || !self.remote.forwards.is_empty()
                                    || self.editing_profile.is_some(),
                            )
                            .id_salt(("ssh-advanced", self.editing_profile))
                            .show(ui, |ui| {
                                egui::Grid::new("ssh-extra-fields")
                                    .spacing([12.0, 4.0])
                                    .min_col_width(80.0)
                                    .show(ui, |ui| {
                                        ui.label("连接名称");
                                        editing::field_with(ui, &mut self.remote.name, |edit| {
                                            edit.hint_text("留空时显示主机名").desired_width(full)
                                        });
                                        ui.end_row();
                                        ui.label("分组");
                                        egui::ComboBox::from_id_salt("profile-group")
                                            .width(full + 16.0)
                                            .selected_text(if self.remote.group.is_empty() {
                                                "默认分组"
                                            } else {
                                                &self.remote.group
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut self.remote.group,
                                                    String::new(),
                                                    "默认分组",
                                                );
                                                for group in &self.settings.groups {
                                                    ui.selectable_value(
                                                        &mut self.remote.group,
                                                        group.clone(),
                                                        group,
                                                    );
                                                }
                                            });
                                        ui.end_row();
                                        ui.label("标签颜色");
                                        ui.horizontal(|ui| {
                                            color_picker(ui, &mut self.remote.color, p);
                                        });
                                        ui.end_row();
                                    });
                                ui.separator();
                                ui.spacing_mut().item_spacing.y = 4.0;
                                let mut enabled = self.remote.jump.is_some();
                                crate::dialog::subheading(ui, Icon::Host, "跳板机", p, |ui| {
                                    if crate::dialog::switch(ui, &mut enabled, p)
                                        .on_hover_text("经由一台跳板机连接（ProxyJump，一级）")
                                        .changed()
                                    {
                                        self.remote.jump = if enabled {
                                            Some(Box::new(RemoteProfile::new_agent_connection()))
                                        } else {
                                            None
                                        };
                                    }
                                });
                                if let Some(j) = &mut self.remote.jump {
                                    egui::Grid::new("jump-form")
                                        .spacing([12.0, 4.0])
                                        .min_col_width(80.0)
                                        .show(ui, |ui| {
                                            ui.label("地址");
                                            ui.horizontal(|ui| {
                                                editing::field_with(ui, &mut j.host, |edit| {
                                                    edit.hint_text("主机")
                                                        .desired_width(full - half - 8.0)
                                                });
                                                ui.add_sized(
                                                    egui::vec2(half - 50.0, 28.0),
                                                    egui::DragValue::new(&mut j.port)
                                                        .range(1..=65535),
                                                )
                                                .on_hover_text("端口");
                                            });
                                            ui.end_row();
                                            ui.label("用户名");
                                            editing::field_with(ui, &mut j.user, |edit| {
                                                edit.desired_width(full)
                                            });
                                            ui.end_row();
                                            ui.label("认证方式");
                                            crate::dialog::ssh_auth_field(
                                                ui,
                                                j,
                                                full,
                                                p,
                                                "jump-auth",
                                            );
                                            ui.end_row();
                                        });
                                }
                                ui.separator();
                                let add = crate::dialog::subheading(
                                    ui,
                                    Icon::Forward,
                                    "本地端口转发",
                                    p,
                                    |ui| {
                                        icons::icon_button(ui, Icon::Plus, p, icons::Size::Row)
                                            .on_hover_text(
                                                "添加转发：本机 127.0.0.1:端口 → 远端地址",
                                            )
                                            .clicked()
                                    },
                                );
                                let mut remove = None;
                                for (i, f) in self.remote.forwards.iter_mut().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            egui::vec2(64.0, 26.0),
                                            egui::DragValue::new(&mut f.bind_port).range(1..=65535),
                                        )
                                        .on_hover_text("本机端口（127.0.0.1）");
                                        let (rect, _) = ui.allocate_exact_size(
                                            egui::vec2(16.0, 16.0),
                                            Sense::hover(),
                                        );
                                        icons::draw(
                                            ui.painter(),
                                            rect,
                                            Icon::ChevronRight,
                                            p.muted,
                                            1.4,
                                        );
                                        editing::field_with(ui, &mut f.target_host, |edit| {
                                            edit.hint_text("目标主机").desired_width(half)
                                        });
                                        ui.add_sized(
                                            egui::vec2(64.0, 26.0),
                                            egui::DragValue::new(&mut f.target_port)
                                                .range(1..=65535),
                                        )
                                        .on_hover_text("目标端口");
                                        if icons::close_button(ui, p, "删除这条转发").clicked()
                                        {
                                            remove = Some(i);
                                        }
                                    });
                                }
                                if let Some(i) = remove {
                                    self.remote.forwards.remove(i);
                                }
                                if add {
                                    self.remote.forwards.push(Forward {
                                        bind_port: 8080,
                                        target_host: "127.0.0.1".into(),
                                        target_port: 80,
                                    });
                                }
                            });
                        if !self.remote.agent {
                            ui.label(hint("密码仅在连接时输入，不保存", p));
                        }
                    }
                    ProfileKind::Serial => {
                        crate::dialog::panel(ui, p, |ui| {
                            egui::Grid::new("serial-form")
                                .spacing([12.0, 6.0])
                                .min_col_width(80.0)
                                .show(ui, |ui| {
                                    ui.label("串口");
                                    let port =
                                        editing::field_with(ui, &mut self.serial.port, |edit| {
                                            edit.desired_width(full).hint_text(format!(
                                                "{} 或 auto",
                                                serial::PORT_EXAMPLE
                                            ))
                                        });
                                    let port = port
                                        .on_hover_text("auto：连接时自动选择一个未占用的普通串口");
                                    serial_focus.request(ui, &port);
                                    ui.end_row();
                                    ui.label("选择端口");
                                    ui.horizontal(|ui| {
                                        egui::ComboBox::from_id_salt("serial-port-pick")
                                            .selected_text("选择端口")
                                            .width(half)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut self.serial.port,
                                                    "auto".to_string(),
                                                    "auto（自动）",
                                                );
                                                for port in &self.serial_ports {
                                                    let label = if port.bluetooth {
                                                        format!("{}（蓝牙）", port.name)
                                                    } else {
                                                        port.name.clone()
                                                    };
                                                    ui.selectable_value(
                                                        &mut self.serial.port,
                                                        port.name.clone(),
                                                        label,
                                                    );
                                                }
                                                if self.serial_ports.is_empty() {
                                                    ui.label(hint("未检测到串口", p));
                                                }
                                            });
                                        if icons::icon_button(
                                            ui,
                                            Icon::Refresh,
                                            p,
                                            icons::Size::Row,
                                        )
                                        .on_hover_text("重新检测串口")
                                        .clicked()
                                        {
                                            refresh_ports = true;
                                        }
                                    });
                                    ui.end_row();
                                    ui.label("波特率");
                                    egui::ComboBox::from_id_salt("serial-baud")
                                        .width(half)
                                        .selected_text(self.serial.baud.to_string())
                                        .show_ui(ui, |ui| {
                                            for baud in BAUD_RATES {
                                                ui.selectable_value(
                                                    &mut self.serial.baud,
                                                    baud,
                                                    baud.to_string(),
                                                );
                                            }
                                        });
                                    ui.end_row();
                                    ui.label("连接名称");
                                    editing::field_with(ui, &mut self.serial.name, |edit| {
                                        edit.desired_width(full)
                                    });
                                    ui.end_row();
                                    ui.label("分组");
                                    egui::ComboBox::from_id_salt("serial-group")
                                        .width(half)
                                        .selected_text(if self.serial.group.is_empty() {
                                            "默认分组"
                                        } else {
                                            &self.serial.group
                                        })
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut self.serial.group,
                                                String::new(),
                                                "默认分组",
                                            );
                                            for group in &self.settings.groups {
                                                ui.selectable_value(
                                                    &mut self.serial.group,
                                                    group.clone(),
                                                    group,
                                                );
                                            }
                                        });
                                    ui.end_row();
                                    ui.label("标签颜色");
                                    ui.horizontal(|ui| {
                                        color_picker(ui, &mut self.serial.color, p);
                                    });
                                    ui.end_row();
                                });
                        });
                    }
                }
                crate::dialog::footer(ui, |ui| {
                    if crate::dialog::secondary(ui, "取消").clicked() {
                        cancel_config = true;
                    }
                    if crate::dialog::primary(ui, "保存并连接", p)
                        .on_hover_text(accel("Ctrl+Enter"))
                        .clicked()
                    {
                        save = true;
                        connect = true;
                    }
                    ui.add_space((ui.available_width() - 80.0).max(0.0));
                    if crate::dialog::secondary(ui, "保存")
                        .on_hover_text("Enter")
                        .clicked()
                    {
                        save = true;
                    }
                });
                if !cancel_config
                    && !egui::Popup::is_any_open(ui.ctx())
                    && !editing::ime_composing(ui.ctx())
                    && ui.input(|i| i.key_pressed(Key::Enter))
                {
                    save = true;
                    connect = ui.input(|i| i.modifiers.command);
                }
            });
        self.remote_open = open && !cancel_config;
        if refresh_ports {
            self.serial_ports = serial::available_ports();
        }
        if save {
            let saved = match self.profile_kind {
                ProfileKind::Ssh => self.remote.validate().map(|()| {
                    if let Some(i) = self.editing_profile {
                        self.settings.profiles[i] = self.remote.clone();
                    } else {
                        self.settings.profiles.push(self.remote.clone());
                    }
                }),
                ProfileKind::Serial => self.serial.validate().map(|()| {
                    if let Some(i) = self.editing_serial {
                        self.settings.serial_profiles[i] = self.serial.clone();
                    } else {
                        self.settings.serial_profiles.push(self.serial.clone());
                    }
                }),
            };
            match saved {
                Ok(()) => {
                    self.remote_open = false;
                    self.persist();
                    if connect {
                        *action = Some(match self.profile_kind {
                            ProfileKind::Ssh => Action::New(SessionKind::Ssh(self.remote.clone())),
                            ProfileKind::Serial => {
                                Action::New(SessionKind::Serial(self.serial.clone()))
                            }
                        });
                    }
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        }
    }

    pub(super) fn group_dialog(&mut self, ctx: &egui::Context, p: Palette) {
        let mut open = self.groups_open;
        let mut modified = false;
        let group_focus = editing::window_focus(ctx, "connection-groups", open);
        crate::dialog::Dialog::new("连接分组", Icon::Folder, p)
            .open(&mut open)
            .default_width(540.0)
            .resizable(false)
            .show(ctx, |ui| {
                let mut add_group = false;
                ui.horizontal(|ui| {
                    ui.allocate_ui(egui::vec2(ui.available_width() - 42.0, 32.0), |ui| {
                        let group = crate::dialog::icon_field(
                            ui,
                            Icon::NewFolder,
                            "新分组名称",
                            &mut self.new_group,
                            false,
                            p,
                        );
                        group_focus.request(ui, &group);
                    });
                    if crate::dialog::primary_icon(ui, Icon::Plus, p)
                        .on_hover_text("添加分组 (Enter)")
                        .clicked()
                    {
                        add_group = true;
                    }
                });
                ui.add_space(4.0);
                if !egui::Popup::is_any_open(ui.ctx())
                    && !editing::ime_composing(ui.ctx())
                    && ui.input(|i| i.key_pressed(Key::Enter))
                {
                    add_group = true;
                }
                if add_group {
                    let name = self.new_group.trim().to_string();
                    if !name.is_empty() && !self.settings.groups.contains(&name) {
                        self.settings.groups.push(name);
                        modified = true;
                        self.new_group.clear();
                    }
                }
                let mut colors: Vec<String> = self
                    .settings
                    .groups
                    .iter()
                    .map(|group| {
                        self.settings
                            .group_colors
                            .get(group)
                            .cloned()
                            .unwrap_or_default()
                    })
                    .collect();
                let mut remove = None;
                let mut rename = None;
                let mut recolor = false;
                for (i, group) in self.settings.groups.iter_mut().enumerate() {
                    let old = group.clone();
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_min_height(34.0);
                            let (rect, _) =
                                ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
                            icons::draw(
                                ui.painter(),
                                rect,
                                Icon::Folder,
                                parse_tag_color(&colors[i]).unwrap_or(p.muted),
                                1.4,
                            );
                            if editing::field_with(ui, group, |edit| edit.desired_width(150.0))
                                .changed()
                            {
                                rename = Some((old.clone(), group.clone()));
                            }
                            if color_picker(ui, &mut colors[i], p) {
                                recolor = true;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icons::icon_button(ui, Icon::Trash, p, icons::Size::Row)
                                    .on_hover_text("删除分组（其中的连接移到默认分组）")
                                    .clicked()
                                {
                                    remove = Some(i);
                                }
                            });
                        });
                    });
                }
                if recolor {
                    for (group, color) in self.settings.groups.iter().zip(colors.iter()) {
                        if color.is_empty() {
                            self.settings.group_colors.remove(group);
                        } else {
                            self.settings
                                .group_colors
                                .insert(group.clone(), color.clone());
                        }
                    }
                    modified = true;
                }
                if let Some((old, new)) = rename {
                    for p in &mut self.settings.profiles {
                        if p.group == old {
                            p.group = new.clone();
                        }
                    }
                    for p in &mut self.settings.serial_profiles {
                        if p.group == old {
                            p.group = new.clone();
                        }
                    }
                    if let Some(color) = self.settings.group_colors.remove(&old) {
                        self.settings.group_colors.insert(new.clone(), color);
                    }
                    modified = true;
                }
                if let Some(i) = remove {
                    let group = self.settings.groups.remove(i);
                    self.settings.group_colors.remove(&group);
                    for p in &mut self.settings.profiles {
                        if p.group == group {
                            p.group.clear();
                        }
                    }
                    for p in &mut self.settings.serial_profiles {
                        if p.group == group {
                            p.group.clear();
                        }
                    }
                    modified = true;
                }
                if self.settings.groups.is_empty() {
                    ui.label(hint("还没有分组", p));
                }
                ui.add_space(4.0);
                ui.label(hint("连接自身的颜色优先于分组颜色", p));
            });
        self.groups_open = open;
        if modified {
            self.persist();
        }
    }
}
