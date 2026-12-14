//! Preferences navigation and its continuous settings pane.

use super::*;
use crate::icons::Icon;

const SECTIONS: [(Icon, &str); 6] = [
    (Icon::Sun, "外观"),
    (Icon::Terminal, "终端"),
    (Icon::Host, "连接"),
    (Icon::Folder, "文件"),
    (Icon::Power, "启动与退出"),
    (Icon::Cloud, "同步"),
];

impl App {
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        let p = self.palette;
        let mut open = self.settings_open;
        let settings_focus = editing::window_focus(ctx, "settings", open);
        let mut changed = false;
        let auto_hide_before = self.settings.auto_hide_sidebar;
        crate::dialog::Dialog::new("偏好设置", Icon::Settings, p)
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .show(ctx, |ui| {
                ui.set_width((ui.available_width() - 28.0).max(1.0));
                ui.spacing_mut().interact_size.y = 24.0;
                ui.spacing_mut().button_padding.y = 4.0;
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.spacing_mut().slider_width = 110.0;
                let height = (ctx.content_rect().height() * 0.8 - 92.0).clamp(24.0, 465.0);
                let active_id = ui.id().with("settings-section");
                let active = ui
                    .data(|data| data.get_temp::<usize>(active_id))
                    .unwrap_or(0);
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.horizontal_top(|ui| {
                    let mut target = None;
                    let nav_width = (ui.available_width() * 0.25).clamp(86.0, 122.0);
                    let navigation = ui
                        .allocate_ui_with_layout(
                            egui::vec2(nav_width, height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(nav_width);
                                egui::ScrollArea::vertical()
                                    .id_salt("settings-navigation")
                                    .max_height(height)
                                    .show(ui, |ui| {
                                        for (index, (icon, label)) in SECTIONS.iter().enumerate() {
                                            if icons::navigation_row(
                                                ui,
                                                *icon,
                                                label,
                                                active == index,
                                                None,
                                                p,
                                            )
                                            .clicked()
                                            {
                                                target = Some(index);
                                            }
                                        }
                                    });
                            },
                        )
                        .response
                        .rect;
                    ui.painter().vline(
                        navigation.right() + 6.0,
                        navigation.top()..=navigation.top() + height,
                        egui::Stroke::new(1.0_f32, p.line),
                    );
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        let scroll = egui::ScrollArea::vertical()
                            .id_salt("settings-items")
                            .max_height(height)
                            .auto_shrink([false, false])
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                            )
                            .show(ui, |ui| {
                                let start_y = ui.next_widget_position().y;
                                let (edited, starts) =
                                    self.settings_items(ui, settings_focus, target);
                                changed = edited;
                                // Allow every heading to align with the top, including the last one.
                                let last_height = ui.next_widget_position().y - start_y - starts[5];
                                ui.add_space((height - last_height).max(0.0));
                                starts
                            });
                        let active = scroll
                            .inner
                            .iter()
                            .rposition(|start| *start <= scroll.state.offset.y + 2.0)
                            .unwrap_or(0);
                        ui.data_mut(|data| data.insert_temp(active_id, active));
                    });
                });
            });
        self.settings_open = open;
        self.ssh_keys_settings(ctx, p);
        if self.settings.auto_hide_sidebar != auto_hide_before {
            self.sidebar_pinned = !self.settings.auto_hide_sidebar;
        }
        if changed {
            self.palette = Palette::new(self.settings.light_theme);
            self.palette.apply(ctx, self.settings.light_theme);
            self.settings_dirty_at = Some(std::time::Instant::now());
        }
    }

    fn settings_items(
        &mut self,
        ui: &mut egui::Ui,
        settings_focus: editing::InitialFocus,
        target: Option<usize>,
    ) -> (bool, [f32; SECTIONS.len()]) {
        let p = self.palette;
        let ctx = ui.ctx().clone();
        let mut changed = false;
        let mut starts = [0.0; SECTIONS.len()];
        let start_y = ui.next_widget_position().y;
        let mut mark = |ui: &egui::Ui, index: usize| {
            let pos = ui.next_widget_position();
            starts[index] = pos.y - start_y;
            if target == Some(index) {
                ui.scroll_to_rect(Rect::from_min_size(pos, egui::Vec2::ZERO), Some(Align::Min));
            }
        };
        mark(ui, 0);
        crate::dialog::group_title(ui, SECTIONS[0].1, p);
        crate::dialog::setting_row(ui, Icon::Sun, "主题", None, p, |ui| {
            let mut index = usize::from(self.settings.light_theme);
            if crate::dialog::segmented(
                ui,
                &[(Icon::Moon, "深色"), (Icon::Sun, "浅色")],
                &mut index,
                p,
            ) {
                self.settings.light_theme = index == 1;
                changed = true;
            }
        });
        crate::dialog::setting_row(ui, Icon::FileText, "字号", None, p, |ui| {
            let font_size = ui.add(
                egui::Slider::new(&mut self.settings.font_size, 10.0..=28.0).fixed_decimals(0),
            );
            settings_focus.request(ui, &font_size);
            changed |= font_size.changed();
        });
        crate::dialog::setting_row(ui, Icon::Sidebar, "导航栏", None, p, |ui| {
            changed |= crate::dialog::switch(ui, &mut self.settings.sidebar, p).changed();
        });
        let sidebar = self.settings.sidebar;
        ui.add_enabled_ui(sidebar, |ui| {
            crate::dialog::setting_row(
                ui,
                Icon::ChevronLeft,
                "自动隐藏",
                Some("导航栏平时收起，鼠标移到窗口左边缘时展开"),
                p,
                |ui| {
                    changed |= crate::dialog::switch(ui, &mut self.settings.auto_hide_sidebar, p)
                        .changed();
                },
            );
        });
        ui.add_space(10.0);
        mark(ui, 1);
        crate::dialog::group_title(ui, SECTIONS[1].1, p);
        crate::dialog::setting_row(
            ui,
            Icon::History,
            "历史行数",
            Some("每个终端保留的回滚行数"),
            p,
            |ui| {
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.settings.scrollback, 100..=50_000)
                            .logarithmic(true),
                    )
                    .changed();
            },
        );
        crate::dialog::setting_row(
            ui,
            Icon::Copy,
            "选中即复制",
            Some("中键粘贴；按住 Shift 可在程序接管鼠标时强制选择"),
            p,
            |ui| {
                changed |=
                    crate::dialog::switch(ui, &mut self.settings.copy_on_select, p).changed();
            },
        );
        crate::dialog::setting_row(
            ui,
            Icon::Search,
            "搜索选中文字",
            Some("终端右键「搜索」使用的搜索引擎"),
            p,
            |ui| {
                egui::ComboBox::from_id_salt("search-engine")
                    .width(110.0)
                    .selected_text(search_engine_label(&self.settings.search_engine))
                    .show_ui(ui, |ui| {
                        for (key, label, _) in SEARCH_ENGINES {
                            changed |= ui
                                .selectable_value(
                                    &mut self.settings.search_engine,
                                    key.to_string(),
                                    label,
                                )
                                .changed();
                        }
                    });
            },
        );

        ui.add_space(10.0);
        mark(ui, 2);
        crate::dialog::group_title(ui, SECTIONS[2].1, p);
        crate::dialog::setting_row(
            ui,
            sidebar::shell_icon(&self.settings.default_shell),
            "默认 Shell",
            None,
            p,
            |ui| {
                let current = &mut self.settings.default_shell;
                #[cfg(target_os = "macos")]
                let system = format!("系统默认 · {}", shell_label("shell"));
                let selected = shell_label(current);
                #[cfg(target_os = "macos")]
                let selected = if matches!(current.trim(), "" | "shell") {
                    system.clone()
                } else {
                    selected
                };
                egui::ComboBox::from_id_salt("default-shell")
                    .width(130.0)
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        #[cfg(target_os = "macos")]
                        {
                            changed |= ui
                                .selectable_value(current, "shell".into(), system)
                                .changed();
                        }
                        for shell in local_shells() {
                            changed |= ui
                                .selectable_value(current, shell.value.clone(), &shell.label)
                                .changed();
                        }
                    });
            },
        );
        crate::dialog::setting_row(
            ui,
            Icon::Key,
            "SSH 密钥",
            Some("管理本机 SSH Agent 中已加载的密钥"),
            p,
            |ui| {
                if ui.button("管理密钥…").clicked() {
                    self.ssh_keys.open(&ctx);
                }
            },
        );
        crate::dialog::setting_row(
            ui,
            Icon::Serial,
            "串口后台断开",
            Some("标签在后台或窗口失焦超过设定时间后断开串口；切回时重新计时"),
            p,
            |ui| {
                changed |= crate::dialog::switch(
                    ui,
                    &mut self.settings.serial_background_timeout_enabled,
                    p,
                )
                .changed();
                ui.add_enabled_ui(self.settings.serial_background_timeout_enabled, |ui| {
                    changed |= ui
                        .add(
                            egui::DragValue::new(
                                &mut self.settings.serial_background_timeout_minutes,
                            )
                            .range(1..=1440)
                            .suffix(" 分"),
                        )
                        .changed();
                });
            },
        );
        ui.add_space(10.0);
        mark(ui, 3);
        crate::dialog::group_title(ui, SECTIONS[3].1, p);
        crate::dialog::setting_row(
            ui,
            Icon::Folder,
            "隐藏点文件",
            Some("文件窗口默认不显示以 . 开头的文件"),
            p,
            |ui| {
                changed |= crate::dialog::switch(ui, &mut self.settings.hide_dotfiles, p).changed();
            },
        );
        ui.add_space(10.0);
        mark(ui, 4);
        crate::dialog::group_title(ui, SECTIONS[4].1, p);
        crate::dialog::setting_row(
            ui,
            Icon::Restart,
            "恢复上次标签",
            Some("只恢复标签布局，不会自动连接"),
            p,
            |ui| {
                changed |= crate::dialog::switch(ui, &mut self.settings.restore_tabs, p).changed();
            },
        );
        crate::dialog::setting_row(
            ui,
            Icon::Power,
            "退出前确认",
            Some("仍有连接中的会话时，关闭窗口前先确认"),
            p,
            |ui| {
                changed |=
                    crate::dialog::switch(ui, &mut self.settings.confirm_on_exit, p).changed();
            },
        );
        crate::dialog::setting_row(
            ui,
            Icon::Refresh,
            "自动检查更新",
            Some("每次启动时在后台检查更新"),
            p,
            |ui| {
                changed |=
                    crate::dialog::switch(ui, &mut self.settings.auto_check_updates, p).changed();
            },
        );
        ui.add_space(10.0);
        mark(ui, 5);
        self.cloud_sync_settings(ui, &ctx, p);
        ui.separator();
        ui.horizontal(|ui| {
            let path = Settings::path().to_string_lossy().into_owned();
            let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
            icons::draw(ui.painter(), rect, Icon::FileCode, p.muted, 1.3);
            ui.add(egui::Label::new(hint(&path, p)).truncate());
            if icons::icon_button(ui, Icon::Copy, p, icons::Size::Row)
                .on_hover_text("复制配置文件路径")
                .clicked()
            {
                ui.ctx().copy_text(path);
            }
        });
        (changed, starts)
    }
}
