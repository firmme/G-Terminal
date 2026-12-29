//! Local and remote file panes.

use super::*;
use g_terminal::LockExt;

impl Files {
    pub(super) fn entry_color(
        directory: bool,
        symlink: bool,
        executable: bool,
        p: Palette,
    ) -> eframe::egui::Color32 {
        if symlink {
            p.symlink
        } else if directory {
            p.directory
        } else if executable {
            p.executable
        } else {
            p.text
        }
    }
    pub(super) fn perms_string(perms: Option<u32>) -> String {
        perms.map_or_else(String::new, |m| {
            format!(
                "{}{}{}{}{}{}{}{}{}{}",
                if m & 0o400 != 0 { 'r' } else { '-' },
                if m & 0o200 != 0 { 'w' } else { '-' },
                if m & 0o100 != 0 { 'x' } else { '-' },
                if m & 0o040 != 0 { 'r' } else { '-' },
                if m & 0o020 != 0 { 'w' } else { '-' },
                if m & 0o010 != 0 { 'x' } else { '-' },
                if m & 0o004 != 0 { 'r' } else { '-' },
                if m & 0o002 != 0 { 'w' } else { '-' },
                if m & 0o001 != 0 { 'x' } else { '-' },
                if m & 0o1000 != 0 { 't' } else { ' ' },
            )
        })
    }
    pub(super) fn show_local_pane(
        &mut self,
        ui: &mut egui::Ui,
        p: Palette,
        next: &mut Option<String>,
        menu: &mut Option<MenuAction>,
    ) {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let refresh =
                    crate::icons::icon_label_button(ui, crate::icons::Icon::Refresh, "刷新", p);
                let (field_width, quick, up) =
                    path_bar_width(ui.available_width(), ui.spacing().item_spacing.x);
                let edit = editing::field_with(ui, &mut self.local_draft, |edit| {
                    edit.desired_width(field_width)
                });
                if quick {
                    places_button(ui, p, &self.local_places, &self.local_path, next, false);
                }
                if up
                    && crate::icons::icon_button(
                        ui,
                        crate::icons::Icon::FolderUp,
                        p,
                        crate::icons::Size::Button,
                    )
                    .on_hover_text("上一级")
                    .clicked()
                {
                    *next = PathBuf::from(&self.local_path)
                        .parent()
                        .map(|p| p.display().to_string());
                }
                if refresh.clicked()
                    || (edit.lost_focus()
                        && !editing::ime_composing(ui.ctx())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    *next = Some(self.local_draft.clone());
                }
            });
        });
        let local = self.local.clone();
        let local = local.locked();
        if local.loading {
            ui.spinner();
        }
        if let Some(e) = &local.error {
            ui.colored_label(p.danger, e);
        }
        let width = ui.available_width().max(MIN_TABLE_WIDTH);
        let height = list_height(ui);
        egui::ScrollArea::horizontal()
            .id_salt("local-files")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.set_min_width(width);
                let changed = table_header(
                    ui,
                    p,
                    &LOCAL_COLUMNS,
                    &LOCAL_HEADERS,
                    width,
                    &mut self.local_sort,
                );
                let visible = self.local_sort.indices(
                    &local.entries,
                    self.show_hidden,
                    |entry| entry.name.starts_with('.'),
                    |entry| (entry.directory, entry.size, entry.mtime),
                );
                if !local.loading
                    && local.error.is_none()
                    && self.selection_side == Some(Side::Local)
                    && !self.has_modal_dialog()
                    && !ui.ctx().wants_keyboard_input()
                    && !egui::Popup::is_any_open(ui.ctx())
                    && ui
                        .ctx()
                        .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A))
                {
                    self.selected_local
                        .all(visible.iter().map(|&i| local.entries[i].path.clone()));
                }
                file_rows(height, changed)
                    .id_salt("local-file-rows")
                    .show_rows(ui, ROW_HEIGHT, visible.len(), |ui, range| {
                        for &i in &visible[range] {
                            let entry = &local.entries[i];
                            let path = entry.path.clone();
                            let executable =
                                !entry.symlink && entry.perms.is_some_and(|m| m & 0o111 != 0);
                            let mut cells = vec![
                                Cell {
                                    text: format!(
                                        "{}{}",
                                        entry.name,
                                        entry_suffix(entry.directory, entry.symlink)
                                    ),
                                    right: false,
                                    color: Self::entry_color(
                                        entry.directory,
                                        entry.symlink,
                                        executable,
                                        p,
                                    ),
                                    full: None,
                                    icon: Some(file_icon(&entry.name, entry.directory, executable)),
                                    link: entry.symlink,
                                },
                                Cell {
                                    text: if entry.directory {
                                        String::new()
                                    } else {
                                        format_size(entry.size)
                                    },
                                    right: true,
                                    color: p.muted,
                                    full: None,
                                    icon: None,
                                    link: false,
                                },
                            ];
                            #[cfg(unix)]
                            cells.push(Cell {
                                text: Self::perms_string(entry.perms),
                                right: true,
                                color: p.muted,
                                full: None,
                                icon: None,
                                link: false,
                            });
                            cells.push(Cell {
                                text: entry.mtime.map_or_else(String::new, format_time),
                                right: true,
                                color: p.muted,
                                full: entry.mtime.map(format_time_full),
                                icon: None,
                                link: false,
                            });
                            let selected = self.selected_local.contains(&path);
                            let (r, _) = table_row(ui, &cells, &LOCAL_COLUMNS, selected, width);
                            if r.secondary_clicked() {
                                self.selected_local.context(path.clone());
                                self.selection_side = Some(Side::Local);
                            }
                            if r.clicked() {
                                let m = ui.input(|i| i.modifiers);
                                self.selected_local.click(
                                    path.clone(),
                                    m.command,
                                    m.shift,
                                    visible.iter().map(|&i| local.entries[i].path.clone()),
                                );
                                self.selection_side = Some(Side::Local);
                            }
                            if r.double_clicked()
                                && !ui.input(|i| i.modifiers.command || i.modifiers.shift)
                            {
                                if entry.directory {
                                    *next = Some(path.display().to_string());
                                } else {
                                    *menu = Some(MenuAction::OpenLocal(path.clone()));
                                }
                            }
                            r.context_menu(|ui| {
                                if self.selected_local.len() > 1 {
                                    let paths: Vec<_> = visible
                                        .iter()
                                        .map(|&i| &local.entries[i].path)
                                        .filter(|p| self.selected_local.contains(p))
                                        .cloned()
                                        .collect();
                                    let copied = paths
                                        .iter()
                                        .map(|p| p.display().to_string())
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    context_menu(
                                        ui,
                                        menu,
                                        vec![
                                            menu_item(
                                                "批量上传 →",
                                                self.remote_ready(),
                                                MenuAction::UploadMany(paths),
                                            ),
                                            menu_item(
                                                "复制路径",
                                                true,
                                                MenuAction::CopyPath(copied),
                                            ),
                                        ],
                                        p,
                                    );
                                    return;
                                }
                                context_menu(
                                    ui,
                                    menu,
                                    vec![
                                        menu_item(
                                            "打开",
                                            true,
                                            MenuAction::OpenLocal(path.clone()),
                                        ),
                                        menu_item(
                                            "编辑",
                                            !entry.directory,
                                            MenuAction::EditLocal(path.clone()),
                                        ),
                                        separator(),
                                        menu_item("上传 →", true, MenuAction::Upload(path.clone())),
                                        separator(),
                                        menu_item(
                                            "重命名",
                                            true,
                                            MenuAction::RenameLocal(path.clone()),
                                        ),
                                        menu_item(
                                            "删除",
                                            true,
                                            MenuAction::DeleteLocal(path.clone()),
                                        ),
                                        separator(),
                                        menu_item(
                                            "复制路径",
                                            true,
                                            MenuAction::CopyPath(path.display().to_string()),
                                        ),
                                        menu_item(
                                            "属性",
                                            true,
                                            MenuAction::Properties(local_properties(entry, &path)),
                                        ),
                                    ],
                                    p,
                                );
                            });
                        }
                    });
            });
    }
    pub(super) fn show_remote_pane(
        &mut self,
        ui: &mut egui::Ui,
        p: Palette,
        next: &mut Option<String>,
        menu: &mut Option<MenuAction>,
        focus: editing::InitialFocus,
    ) {
        let (path, loading, error, entries) = {
            let state = self.directory.locked();
            (
                state.path.clone(),
                state.loading,
                state.error.clone(),
                state.entries.clone(),
            )
        };
        let places = {
            let home = self.remote_home_listing.locked();
            let root = self
                .remote_root_listing
                .as_ref()
                .map(|state| state.locked());
            let ready = |state: &remote::DirectoryState| {
                !state.loading && state.error.is_none() && !state.path.is_empty()
            };
            remote_places(
                ready(&home).then_some((home.path.as_str(), home.entries.as_ref())),
                root.as_ref()
                    .filter(|state| ready(state))
                    .map(|state| (state.path.as_str(), state.entries.as_ref())),
            )
        };
        let places_loading = self
            .remote_root_listing
            .as_ref()
            .is_some_and(|state| state.locked().loading)
            || self.remote_home_listing.locked().loading;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let refresh =
                    crate::icons::icon_label_button(ui, crate::icons::Icon::Refresh, "刷新", p);
                let (field_width, quick, up) =
                    path_bar_width(ui.available_width(), ui.spacing().item_spacing.x);
                let edit = editing::field_with(ui, &mut self.remote_path, |edit| {
                    edit.desired_width(field_width)
                });
                focus.request(ui, &edit);
                if quick
                    && places_button(ui, p, &places, &path, next, places_loading).clicked()
                    && self
                        .remote_root_listing
                        .as_ref()
                        .is_none_or(|state| state.locked().error.is_some())
                {
                    self.remote_root_listing = Some(remote::list_directory(
                        self.connection.clone(),
                        "/".into(),
                        self.wake.clone(),
                    ));
                }
                if up
                    && crate::icons::icon_button(
                        ui,
                        crate::icons::Icon::FolderUp,
                        p,
                        crate::icons::Size::Button,
                    )
                    .on_hover_text("上一级")
                    .clicked()
                {
                    *next = Some(parent_path(&path));
                }
                if refresh.clicked()
                    || (edit.lost_focus()
                        && !editing::ime_composing(ui.ctx())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    *next = Some(self.remote_path.clone());
                } else if !loading
                    && error.is_none()
                    && !path.is_empty()
                    && !edit.has_focus()
                    && self.remote_path == self.remote_requested
                {
                    self.remote_path.clone_from(&path);
                    self.remote_requested.clone_from(&path);
                }
            });
        });
        if loading {
            ui.spinner();
        }
        if let Some(e) = &error {
            ui.colored_label(p.danger, e);
        }
        let width = ui.available_width().max(MIN_TABLE_WIDTH);
        let height = list_height(ui);
        egui::ScrollArea::horizontal()
            .id_salt("remote-files")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.set_min_width(width);
                let changed = table_header(
                    ui,
                    p,
                    &REMOTE_COLUMNS,
                    &REMOTE_HEADERS,
                    width,
                    &mut self.remote_sort,
                );
                let visible = self.remote_sort.indices(
                    &entries,
                    self.show_hidden,
                    |entry| entry.name.starts_with('.'),
                    |entry| (entry.directory, entry.size, entry.mtime.map(u64::from)),
                );
                if !loading
                    && error.is_none()
                    && self.selection_side == Some(Side::Remote)
                    && !self.has_modal_dialog()
                    && !ui.ctx().wants_keyboard_input()
                    && !egui::Popup::is_any_open(ui.ctx())
                    && ui
                        .ctx()
                        .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A))
                {
                    self.selected_remote
                        .all(visible.iter().map(|&i| entries[i].name.clone()));
                }
                file_rows(height, changed)
                    .id_salt("remote-file-rows")
                    .show_rows(ui, ROW_HEIGHT, visible.len(), |ui, range| {
                        for &i in &visible[range] {
                            let entry = &entries[i];
                            let executable = entry.perms.is_some_and(|m| m & 0o111 != 0);
                            let cells = [
                                Cell {
                                    text: format!(
                                        "{}{}",
                                        entry.name,
                                        entry_suffix(entry.directory, entry.symlink)
                                    ),
                                    right: false,
                                    color: Self::entry_color(
                                        entry.directory,
                                        entry.symlink,
                                        executable,
                                        p,
                                    ),
                                    full: None,
                                    icon: Some(file_icon(&entry.name, entry.directory, executable)),
                                    link: entry.symlink,
                                },
                                Cell {
                                    text: if entry.directory {
                                        String::new()
                                    } else {
                                        format_size(entry.size)
                                    },
                                    right: true,
                                    color: p.muted,
                                    full: None,
                                    icon: None,
                                    link: false,
                                },
                                Cell {
                                    text: Self::perms_string(entry.perms),
                                    right: true,
                                    color: p.muted,
                                    full: None,
                                    icon: None,
                                    link: false,
                                },
                                Cell {
                                    text: entry
                                        .mtime
                                        .map_or_else(String::new, |t| format_time(u64::from(t))),
                                    right: true,
                                    color: p.muted,
                                    full: entry.mtime.map(|t| format_time_full(u64::from(t))),
                                    icon: None,
                                    link: false,
                                },
                            ];
                            let selected = self.selected_remote.contains(&entry.name);
                            let (r, _) = table_row(ui, &cells, &REMOTE_COLUMNS, selected, width);
                            if r.secondary_clicked() {
                                self.selected_remote.context(entry.name.clone());
                                self.selection_side = Some(Side::Remote);
                            }
                            if r.clicked() {
                                let m = ui.input(|i| i.modifiers);
                                self.selected_remote.click(
                                    entry.name.clone(),
                                    m.command,
                                    m.shift,
                                    visible.iter().map(|&i| entries[i].name.clone()),
                                );
                                self.selection_side = Some(Side::Remote);
                            }
                            if r.double_clicked()
                                && !ui.input(|i| i.modifiers.command || i.modifiers.shift)
                            {
                                if entry.directory {
                                    *next = Some(join_path(&path, &entry.name));
                                } else {
                                    *menu = Some(MenuAction::OpenRemote(RemoteTarget {
                                        entry: entry.clone(),
                                        path: join_path(&path, &entry.name),
                                    }));
                                }
                            }
                            r.context_menu(|ui| {
                                let target = || RemoteTarget {
                                    entry: entry.clone(),
                                    path: join_path(&path, &entry.name),
                                };
                                if self.selected_remote.len() > 1 {
                                    let targets: Vec<_> = visible
                                        .iter()
                                        .map(|&i| &entries[i])
                                        .filter(|e| self.selected_remote.contains(&e.name))
                                        .map(|e| RemoteTarget {
                                            entry: e.clone(),
                                            path: join_path(&path, &e.name),
                                        })
                                        .collect();
                                    let copied = targets
                                        .iter()
                                        .map(|t| t.path.as_str())
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    context_menu(
                                        ui,
                                        menu,
                                        vec![
                                            menu_item(
                                                "← 批量下载",
                                                self.local_ready(),
                                                MenuAction::DownloadMany(targets),
                                            ),
                                            menu_item(
                                                "复制路径",
                                                true,
                                                MenuAction::CopyPath(copied),
                                            ),
                                        ],
                                        p,
                                    );
                                    return;
                                }
                                let file = !entry.directory;
                                context_menu(
                                    ui,
                                    menu,
                                    vec![
                                        menu_item("打开", file, MenuAction::OpenRemote(target())),
                                        menu_item("编辑", file, MenuAction::EditRemote(target())),
                                        menu_item("← 下载", true, MenuAction::Download(target())),
                                        separator(),
                                        menu_item(
                                            "重命名",
                                            true,
                                            MenuAction::RenameRemote(target()),
                                        ),
                                        menu_item("删除", true, MenuAction::DeleteRemote(target())),
                                        separator(),
                                        menu_item(
                                            "复制路径",
                                            true,
                                            MenuAction::CopyPath(target().path),
                                        ),
                                        menu_item(
                                            "属性",
                                            true,
                                            MenuAction::Properties(remote_properties(
                                                &target(),
                                                Self::perms_string(entry.perms),
                                            )),
                                        ),
                                    ],
                                    p,
                                );
                            });
                        }
                    });
            });
    }
}
