//! The prompts the file window raises: overwrite conflicts, delete and rename
//! confirmation, properties and the permission editor.

use super::*;
use g_terminal::LockExt;

impl PermissionEdit {
    fn changes_mode(&self) -> bool {
        match &self.target {
            PermTarget::Local(_) => true,
            PermTarget::Remote(target) => {
                self.mode != (target.entry.perms.unwrap_or(0o644) & 0o7777)
            }
        }
    }
}

/// A checkbox for one permission bit.
pub(super) fn bit_box(ui: &mut egui::Ui, mode: &mut u32, label: &str, mask: u32) -> egui::Response {
    let mut on = *mode & mask != 0;
    let response = ui.checkbox(&mut on, label);
    if response.changed() {
        if on {
            *mode |= mask;
        } else {
            *mode &= !mask;
        }
    }
    response
}

/// The permission editor, drawn inside the 属性 window.
///
/// Returns `(apply, count)`: `count` asks for a recursive walk first, `apply`
/// asks for the change to go ahead. A recursive change always counts first, so the
/// confirmation can say how much it covers.
pub(super) fn permission_editor(
    ui: &mut egui::Ui,
    edit: &mut PermissionEdit,
    p: Palette,
    focus: editing::InitialFocus,
) -> (bool, bool) {
    let mut apply = false;
    let mut count = false;

    egui::Grid::new("permission-bits")
        .num_columns(4)
        .spacing([12.0, 4.0])
        .min_col_width(40.0)
        .show(ui, |ui| {
            ui.label(hint("", p));
            for heading in ["读", "写", "执行"] {
                ui.label(hint(heading, p));
            }
            ui.end_row();
            for (row, (who, read, write, execute)) in [
                ("所有者", 0o400, 0o200, 0o100),
                ("用户组", 0o040, 0o020, 0o010),
                ("其他", 0o004, 0o002, 0o001),
            ]
            .into_iter()
            .enumerate()
            {
                ui.label(hint(who, p));
                for (bit, mask) in [("读", read), ("写", write), ("执行", execute)] {
                    // Scoped, so three boxes labelled 读 in one grid stay distinct.
                    ui.push_id((row, bit), |ui| {
                        let response = bit_box(ui, &mut edit.mode, bit, mask);
                        focus.request(ui, &response);
                    });
                }
                ui.end_row();
            }
        });
    ui.horizontal(|ui| {
        bit_box(ui, &mut edit.mode, "setuid", 0o4000);
        bit_box(ui, &mut edit.mode, "setgid", 0o2000);
        bit_box(ui, &mut edit.mode, "sticky", 0o1000);
    });
    // Shown live, because the checkboxes and the number are the same fact told two
    // ways and seeing both is how you catch a mis-click.
    ui.label(hint(&format!("八进制：{:04o}", edit.mode), p));

    // Ownership is an SFTP-side change: locally it would need root, and the
    // names are resolved against the server for a remote path.
    if !matches!(edit.target, PermTarget::Local(_)) {
        ui.horizontal(|ui| {
            ui.label(hint("所有者", p));
            editing::field_with(ui, &mut edit.owner, |field| {
                field.desired_width(96.0).hint_text("保持原所有者")
            });
            ui.label(hint("用户组", p));
            editing::field_with(ui, &mut edit.group, |field| {
                field.desired_width(96.0).hint_text("保持原用户组")
            });
        });
    }
    let directory = match &edit.target {
        PermTarget::Local(path) => path.is_dir(),
        PermTarget::Remote(target) => target.entry.directory,
    };
    if directory {
        ui.checkbox(&mut edit.recursive, "包括子目录和文件");
    }
    let mut changes = Vec::new();
    if edit.changes_mode() {
        changes.push(format!("权限 {:04o}", edit.mode));
    }
    if !edit.owner.trim().is_empty() {
        changes.push(format!("所有者 {}", edit.owner.trim()));
    }
    if !edit.group.trim().is_empty() {
        changes.push(format!("用户组 {}", edit.group.trim()));
    }
    if changes.is_empty() {
        return (false, false);
    }

    match edit.counted {
        Some(count) => {
            ui.colored_label(
                p.warn,
                format!("将修改 {count} 个条目 · {}", changes.join("、")),
            );
            ui.horizontal(|ui| {
                if ui.button("确认修改").clicked() {
                    apply = true;
                }
                if ui.button("取消").clicked() {
                    edit.counted = None;
                }
            });
        }
        None => {
            if ui.button("应用权限").clicked() {
                if edit.recursive {
                    count = true;
                } else {
                    apply = true;
                }
            }
        }
    }
    (apply, count)
}

impl Files {
    /// Picks up a conflict a running transfer is blocked on.
    pub(super) fn poll_question(&mut self) {
        if let Some(questions) = &mut self.questions {
            while let Ok(question) = questions.try_recv() {
                self.rename = question.name();
                self.question = Some(question);
            }
        }
    }

    /// Draws the overwrite / rename / resume prompt for an incoming file.
    pub fn show_question(&mut self, ctx: &egui::Context, p: Palette) {
        self.poll_question();
        let focus = editing::window_focus(ctx, "zmodem-conflict", self.question.is_some());
        let Some(question) = self.question.clone() else {
            return;
        };
        let mut answer = None;
        let mut open = true;
        crate::dialog::Dialog::new("ZMODEM 文件冲突", crate::icons::Icon::Warning, p)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            // A prompt the transfer is waiting on must never end up behind the
            // file window, which is an ordinary window and can be raised.
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!(
                    "服务器正在发送 {}（{}）",
                    question.name(),
                    format_size(question.total)
                ));
                if let Some(size) = question.existing {
                    ui.colored_label(
                        p.warn,
                        format!("目标位置已有同名文件，{}", format_size(size)),
                    );
                }
                if let Some(size) = question.partial {
                    ui.label(hint(
                        &format!("存在未完成的下载，可续传（已完成 {}）", format_size(size)),
                        p,
                    ));
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if question.can_resume() && ui.button("续传").clicked() {
                        answer = Some(ztransfer::Decision::Resume);
                    }
                    if ui
                        .button("覆盖")
                        .on_hover_text("传输完成后替换同名文件；中途失败不会破坏原文件")
                        .clicked()
                    {
                        answer = Some(ztransfer::Decision::Overwrite);
                    }
                    let rename =
                        editing::field_with(ui, &mut self.rename, |edit| edit.desired_width(150.0));
                    focus.request(ui, &rename);
                    if ui.button("重命名").clicked() {
                        answer = Some(ztransfer::Decision::Rename(self.rename.clone()));
                    }
                    if ui.button("取消传输").clicked() {
                        answer = Some(ztransfer::Decision::Cancel);
                    }
                });
            });
        if !open {
            answer = Some(ztransfer::Decision::Cancel);
        }
        if let Some(answer) = answer
            && let Some(answers) = &self.answers
        {
            let _ = answers.send(answer);
            self.question = None;
        }
    }

    pub(super) fn delete_local(&mut self, path: PathBuf) {
        let state = self.simple("移至回收站", Some(Side::Local));
        let wake = self.wake.clone();
        remote::runtime().spawn_blocking(move || {
            *state.locked() =
                Some(trash(&path).map(|()| format!("已移除 {}", file_name_of(&path))));
            wake();
        });
    }

    pub(super) fn delete_remote(&mut self, target: RemoteTarget, ctx: &egui::Context) {
        let loaded = self.simple("删除远程文件", Some(Side::Remote));
        spawn_delete_remote(self.connection.clone(), target, loaded, ctx);
    }

    /// Walks the tree to count what a recursive change would touch, so the
    /// confirmation can say how much it covers. The walk is the one the change
    /// itself would do, so the number is not an estimate.
    pub(super) fn count_permissions(&mut self, properties: &mut Properties) {
        let Some(edit) = &properties.editable else {
            return;
        };
        let slot: Arc<Mutex<Option<Result<usize, String>>>> = Arc::new(Mutex::new(None));
        let state = slot.clone();
        let wake = self.wake.clone();
        match &edit.target {
            PermTarget::Local(path) => {
                let path = path.clone();
                std::thread::spawn(move || {
                    let result = walk_local(&path)
                        .map(|paths| paths.len())
                        .map_err(|e| format!("{e:#}"));
                    *state.locked() = Some(result);
                    wake();
                });
            }
            PermTarget::Remote(target) => {
                let (connection, path) = (self.connection.clone(), target.path.clone());
                remote::runtime().spawn(async move {
                    let result: anyhow::Result<usize> = async {
                        let sftp = connection.sftp("统计目录").await?;
                        Ok(remote::walk_remote(&sftp, &path).await?.len())
                    }
                    .await;
                    *state.locked() = Some(result.map_err(|e| format!("{e:#}")));
                    wake();
                });
            }
        }
        self.counting = Some(slot);
    }

    /// Picks up a finished count and puts it in front of the user.
    pub(super) fn poll_count(&mut self) {
        let Some(slot) = &self.counting else {
            return;
        };
        let landed = slot.locked().clone();
        let Some(landed) = landed else {
            return;
        };
        self.counting = None;
        let Some(properties) = &mut self.properties else {
            return;
        };
        let Some(edit) = &mut properties.editable else {
            return;
        };
        match landed {
            Ok(count) => edit.counted = Some(count),
            Err(e) => {
                self.error = Some(e);
                edit.counted = None;
            }
        }
    }

    /// Applies the mode, and the ownership if one was given.
    pub(super) fn apply_permissions(&mut self, properties: &Properties) {
        let Some(edit) = &properties.editable else {
            return;
        };
        let change_mode = edit.changes_mode();
        let (mode, recursive) = (edit.mode, edit.recursive);
        let (owner, group) = (edit.owner.clone(), edit.group.clone());
        let side = match &edit.target {
            PermTarget::Local(_) => Side::Local,
            PermTarget::Remote(_) => Side::Remote,
        };
        let (progress, outcome) = self.simple_progress("修改权限", Some(side));
        let wake = self.wake.clone();
        match &edit.target {
            PermTarget::Local(path) => {
                let path = path.clone();
                std::thread::spawn(move || {
                    let result = apply_local_mode(&path, mode, recursive, &progress, &wake);
                    *outcome.locked() = Some(result.map_err(|e| format!("{e:#}")));
                    wake();
                });
            }
            PermTarget::Remote(target) => {
                let path = target.path.clone();
                let connection = self.connection.clone();
                remote::runtime().spawn(async move {
                    let result: anyhow::Result<String> = async {
                        let uid = match owner.trim() {
                            "" => None,
                            name => Some(remote::resolve_uid(&connection, name).await?),
                        };
                        let gid = match group.trim() {
                            "" => None,
                            name => Some(remote::resolve_gid(&connection, name).await?),
                        };
                        let sftp = connection.sftp("修改权限").await?;
                        let paths = if recursive {
                            remote::walk_remote(&sftp, &path).await?
                        } else {
                            vec![path.clone()]
                        };
                        let total = paths.len().max(1);
                        // The walk is breadth-first. Change children before their parents.
                        for (index, target) in paths.iter().rev().enumerate() {
                            let attrs = sftp.symlink_metadata(target.as_str()).await?;
                            anyhow::ensure!(!attrs.is_symlink(), "路径已变为符号链接：{target}");
                            if uid.is_some() || gid.is_some() {
                                // SFTP v3 transmits UID and GID as a pair.
                                let user = uid
                                    .or(attrs.uid)
                                    .ok_or_else(|| anyhow::anyhow!("无法读取 {target} 的所有者"))?;
                                let group = gid
                                    .or(attrs.gid)
                                    .ok_or_else(|| anyhow::anyhow!("无法读取 {target} 的用户组"))?;
                                remote::set_owner(&sftp, target, Some(user), Some(group)).await?;
                            }
                            if change_mode {
                                remote::set_permissions(&sftp, target, mode).await?;
                            }
                            if let Ok(mut state) = progress.lock() {
                                state.done = index as u64 + 1;
                                state.total = total as u64;
                                state.message = "修改中".into();
                            }
                            wake();
                        }
                        Ok(format!("已修改 {} 个条目", paths.len()))
                    }
                    .await;
                    *outcome.locked() = Some(result.map_err(|e| format!("{e:#}")));
                    wake();
                });
            }
        }
    }

    /// The 属性 / 确认删除 / 重命名 / 覆盖冲突 windows.
    pub(super) fn dialogs(&mut self, ctx: &egui::Context, p: Palette) {
        let rename_focus = editing::window_focus(ctx, "file-rename", self.renaming.is_some());
        let delete_focus =
            editing::window_focus(ctx, "file-delete-confirm", self.confirm.is_some());
        let properties_focus =
            editing::window_focus(ctx, "file-properties", self.properties.is_some());
        self.show_conflict(ctx, p);
        // Taken out of `self` rather than cloned, so the permission editor can
        // write back what the user typed, and put back unless the window closed.
        if let Some(mut properties) = self.properties.take() {
            let mut open = true;
            let mut apply = false;
            let mut count = false;
            crate::dialog::Dialog::new("属性", crate::icons::Icon::Info, p)
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .open(&mut open)
                .show(ctx, |ui| {
                    egui::Grid::new("properties")
                        .num_columns(2)
                        .spacing([12.0, 6.0])
                        .min_col_width(56.0)
                        // Cap the value column: without it the grid sizes to the
                        // longest value, so a deep path makes the window as wide as
                        // the path is long.
                        .max_col_width(280.0)
                        .show(ui, |ui| {
                            for (label, value) in [
                                ("名称", properties.name.clone()),
                                ("路径", properties.path.clone()),
                                ("类型", properties.kind.to_string()),
                                (
                                    "大小",
                                    properties.size.map_or_else(|| "—".to_string(), format_size),
                                ),
                                (
                                    "修改时间",
                                    properties.mtime.clone().unwrap_or_else(|| "—".into()),
                                ),
                            ] {
                                ui.label(hint(label, p));
                                // Wrapped rather than allowed to stretch the row.
                                ui.add(egui::Label::new(value).wrap());
                                ui.end_row();
                            }
                        });
                    if let Some(edit) = &mut properties.editable {
                        ui.separator();
                        let (asked_apply, asked_count) =
                            permission_editor(ui, edit, p, properties_focus);
                        apply |= asked_apply;
                        count |= asked_count;
                    } else if let Some(perms) = &properties.perms {
                        ui.label(hint(&format!("权限：{perms}"), p));
                    }
                });
            // A recursive change is counted first, so the confirmation can say how
            // much it covers. The walk is the same one the change would do.
            if count {
                self.count_permissions(&mut properties);
            }
            if apply {
                self.apply_permissions(&properties);
            }
            if open && !apply {
                self.properties = Some(properties);
            } else {
                self.counting = None;
            }
        }

        if let Some(rename) = &mut self.renaming {
            let mut open = true;
            let mut window_open = true;
            let mut submit = false;
            let title = if matches!(rename.target, NameTarget::NewDirectory(_)) {
                "新建远程目录"
            } else {
                "重命名"
            };
            crate::dialog::Dialog::new(title, crate::icons::Icon::FileText, p)
                .open(&mut window_open)
                .collapsible(false)
                .resizable(false)
                .default_width(320.0)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    let width = (ui.available_width() - 16.0).max(100.0);
                    let edit =
                        editing::field_with(ui, &mut rename.name, |edit| edit.desired_width(width));
                    rename_focus.request(ui, &edit);
                    let valid = !rename.name.trim().is_empty()
                        && rename.name != "."
                        && (!matches!(rename.target, NameTarget::Local(_))
                            || remote::safe_local_name(&rename.name))
                        && !rename.name.contains(['/', '\\'])
                        && rename.name != "..";
                    if !valid && !rename.name.is_empty() {
                        ui.colored_label(p.danger, "名称无效");
                    }
                    crate::dialog::footer(ui, |ui| {
                        if crate::dialog::secondary(ui, "取消").clicked() {
                            open = false;
                        }
                        if ui
                            .add_enabled_ui(valid, |ui| crate::dialog::primary(ui, "确定", p))
                            .inner
                            .clicked()
                            || (valid
                                && edit.lost_focus()
                                && !editing::ime_composing(ui.ctx())
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            submit = true;
                        }
                    });
                });
            if !window_open {
                open = false;
            }
            if submit {
                let taken = self.renaming.take();
                if let Some(mut rename) = taken {
                    let name = std::mem::take(&mut rename.name);
                    match rename.target {
                        NameTarget::Local(path) => {
                            rename_local(&path, &name, &mut self.error, &mut self.notice);
                            self.refresh_local();
                        }
                        NameTarget::Remote(target) => {
                            let to = join_path(&parent_path(&target.path), &name);
                            let result = self.simple("重命名", Some(Side::Remote));
                            spawn_rename_remote(self.connection.clone(), target, to, result, ctx);
                        }
                        NameTarget::NewDirectory(parent) => {
                            let path = join_path(&parent, &name);
                            let result = self.simple("新建目录", Some(Side::Remote));
                            let connection = self.connection.clone();
                            let wake = wake(ctx);
                            remote::runtime().spawn(async move {
                                let created = async {
                                    let sftp = connection.sftp("新建目录").await?;
                                    remote::create_dir(&sftp, &path).await
                                }
                                .await;
                                *result.locked() = Some(
                                    created
                                        .map(|()| "已新建目录".into())
                                        .map_err(|e| format!("{e:#}")),
                                );
                                wake();
                            });
                        }
                    }
                }
            } else if !open {
                self.renaming = None;
            }
        }

        if let Some(confirm) = &self.confirm {
            let message = confirm.message.clone();
            let mut answer = None;
            let mut open = true;
            crate::dialog::Dialog::new("确认删除", crate::icons::Icon::Warning, p)
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(360.0)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.add(egui::Label::new(RichText::new(message).color(p.warn)).wrap());
                    ui.add_space(4.0);
                    crate::dialog::footer(ui, |ui| {
                        let label = if matches!(confirm.action, ConfirmAction::DeleteLocal(_)) {
                            "移至回收站"
                        } else {
                            "永久删除"
                        };
                        if crate::dialog::primary(ui, label, p).clicked() {
                            answer = Some(true);
                        }
                        let cancel = crate::dialog::secondary(ui, "取消");
                        delete_focus.request(ui, &cancel);
                        if cancel.clicked() {
                            answer = Some(false);
                        }
                    });
                });
            if !open {
                answer = Some(false);
            }
            match answer {
                Some(true) => {
                    let action = self.confirm.take().map(|c| c.action);
                    match action {
                        Some(ConfirmAction::DeleteLocal(path)) => self.delete_local(path),
                        Some(ConfirmAction::DeleteRemote(target)) => {
                            self.delete_remote(target, ctx)
                        }
                        None => {}
                    }
                }
                Some(false) => self.confirm = None,
                None => {}
            }
        }
    }
}
