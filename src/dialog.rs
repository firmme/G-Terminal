//! Shared window chrome and form styling for application dialogs.

use eframe::egui::{self, Color32, RichText, Stroke};

use crate::{
    icons::{self, Icon},
    theme::Palette,
};

pub(crate) struct Dialog<'a> {
    window: egui::Window<'a>,
    title: String,
    icon: Icon,
    palette: Palette,
    open: Option<&'a mut bool>,
    width: f32,
    resizable: bool,
    height: Option<f32>,
}

impl<'a> Dialog<'a> {
    pub(crate) fn new(title: impl Into<String>, icon: Icon, palette: Palette) -> Self {
        let title = title.into();
        Self {
            window: egui::Window::new(&title)
                .title_bar(false)
                .collapsible(false)
                .resizable(false),
            title,
            icon,
            palette,
            open: None,
            width: 420.0,
            resizable: false,
            height: None,
        }
    }

    pub(crate) fn open(mut self, open: &'a mut bool) -> Self {
        self.open = Some(open);
        self
    }
    pub(crate) fn collapsible(self, _: bool) -> Self {
        self
    }
    pub(crate) fn resizable(mut self, value: bool) -> Self {
        self.resizable = value;
        self.window = self.window.resizable(value);
        self
    }
    pub(crate) fn default_width(mut self, width: f32) -> Self {
        self.width = width;
        self.window = self.window.default_width(width);
        self
    }
    pub(crate) fn default_height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self.window = self.window.default_height(height);
        self
    }
    pub(crate) fn default_size(mut self, size: impl Into<egui::Vec2>) -> Self {
        let size = size.into();
        self.width = size.x;
        self.height = Some(size.y);
        self.window = self.window.default_size(size);
        self
    }
    pub(crate) fn min_width(mut self, width: f32) -> Self {
        self.window = self.window.min_width(width);
        self
    }
    pub(crate) fn min_height(mut self, height: f32) -> Self {
        self.window = self.window.min_height(height);
        self
    }
    pub(crate) fn order(mut self, order: egui::Order) -> Self {
        self.window = self.window.order(order);
        self
    }
    pub(crate) fn anchor(mut self, align: egui::Align2, offset: impl Into<egui::Vec2>) -> Self {
        self.window = self.window.anchor(align, offset);
        self
    }

    pub(crate) fn show<R>(
        self,
        ctx: &egui::Context,
        body: impl FnOnce(&mut egui::Ui) -> R,
    ) -> Option<egui::InnerResponse<Option<R>>> {
        if self.open.as_deref() == Some(&false) {
            return None;
        }
        let p = self.palette;
        let screen = ctx.content_rect().shrink(16.0);
        // Native minimize/restore can briefly report a zero-size viewport.
        // Do not let that overwrite a dialog's remembered layout.
        if screen.width() < 120.0 || screen.height() < 120.0 {
            return None;
        }
        let width = self.width.min(screen.width()).max(240.0);
        let height_limit = if self.resizable {
            self.height.unwrap_or(480.0).min(screen.height())
        } else {
            self.height
                .unwrap_or(620.0)
                .min(ctx.content_rect().height() * 0.8)
                .min(screen.height())
        };
        let height_key = egui::Id::new(("dialog-content-height", &self.title));
        let content_height = ctx
            .data(|data| data.get_temp::<f32>(height_key))
            .unwrap_or(0.0);
        let mut close = false;
        let window = if self.resizable {
            self.window
        } else {
            self.window
                .min_width(width)
                .max_width(width)
                .min_height((content_height + 76.0).min(height_limit).max(100.0))
                .max_height(height_limit)
        };
        let result = window
            .default_width(width)
            .default_height(height_limit.max(100.0))
            .default_pos(egui::pos2(
                screen.center().x - width / 2.0,
                screen.top() + 42.0,
            ))
            .constrain_to(screen)
            .frame(frame(p))
            .show(ctx, |ui| {
                form_style(ui, p);
                ui.set_min_width(width.min(ui.available_width()));
                close = header(ui, &self.title, self.icon, p, self.open.is_some());
                egui::Frame::new()
                    .inner_margin(12)
                    .show(ui, |ui| {
                        // The resizable file browser lays out two panes against
                        // a finite height and has its own table scroll areas.
                        if self.resizable {
                            ui.spacing_mut().interact_size.y = 24.0;
                            ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0);
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
                            return body(ui);
                        }
                        let scroll = egui::ScrollArea::vertical()
                            .max_height((height_limit - 76.0).max(24.0))
                            .auto_shrink([false, true])
                            .show(ui, body);
                        ctx.data_mut(|data| data.insert_temp(height_key, scroll.content_size.y));
                        scroll.inner
                    })
                    .inner
            });
        if close && let Some(open) = self.open {
            *open = false;
        }
        result
    }
}

pub(crate) fn frame(p: Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0_f32, p.line.linear_multiply(1.35)))
        .corner_radius(10)
        .inner_margin(0)
        .shadow(egui::epaint::Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 2,
            color: Color32::from_black_alpha(115),
        })
}

pub(crate) fn form_style(ui: &mut egui::Ui, p: Palette) {
    let style = ui.style_mut();
    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.text_edit_width = 240.0;
    style.spacing.combo_width = 140.0;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.line.linear_multiply(1.4));
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.line);
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
}

pub(crate) fn header(
    ui: &mut egui::Ui,
    title: &str,
    icon: Icon,
    p: Palette,
    closable: bool,
) -> bool {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius {
            nw: 10,
            ne: 10,
            sw: 0,
            se: 0,
        },
        p.raised.gamma_multiply(0.65),
    );
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0_f32, p.line));
    let glyph = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 24.0, rect.center().y),
        egui::Vec2::splat(20.0),
    );
    icons::draw(
        ui.painter(),
        glyph,
        icon,
        if icon == Icon::Warning {
            p.warn
        } else {
            p.accent
        },
        1.9,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 46.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(18.0),
        p.text,
    );
    if closable {
        let rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 24.0, rect.center().y),
            egui::vec2(28.0, 28.0),
        );
        let response = ui
            .interact(rect, ui.id().with("dialog-close"), egui::Sense::click())
            .on_hover_text("关闭");
        if response.hovered() {
            ui.painter().rect_filled(rect, 6, p.raised);
        }
        icons::draw(ui.painter(), rect.shrink(7.0), Icon::Close, p.muted, 1.5);
        response.clicked()
    } else {
        false
    }
}

/// A plain inset panel for a form.
pub(crate) fn panel<R>(ui: &mut egui::Ui, p: Palette, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(p.bg.gamma_multiply(0.8))
        .stroke(Stroke::new(1.0_f32, p.line))
        .corner_radius(8)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui)
        })
        .inner
}

/// An icon and a title, with optional controls pushed to the right.
pub(crate) fn subheading<R>(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    p: Palette,
    trailing: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
        icons::draw(ui.painter(), rect, icon, p.muted, 1.3);
        ui.label(RichText::new(title).strong().color(p.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), trailing)
            .inner
    })
    .inner
}

/// A small heading over a group of setting rows.
pub(crate) fn group_title(ui: &mut egui::Ui, title: &str, p: Palette) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).size(12.0).strong().color(p.muted));
    ui.add_space(2.0);
}

/// One setting: its icon and name on the left, its control on the right. The
/// explanation, when there is one, is a tooltip rather than more text.
pub(crate) fn setting_row<R>(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tip: Option<&str>,
    p: Palette,
    control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(width, 32.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, 32.0));
            let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
            icons::draw(ui.painter(), rect, icon, p.muted, 1.3);
            let label = ui.label(RichText::new(label).color(if ui.is_enabled() {
                p.text
            } else {
                p.muted
            }));
            if let Some(tip) = tip {
                label.on_hover_text(tip);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control)
                .inner
        },
    )
    .inner
}

/// An on/off switch. Returns whether it was flipped.
pub(crate) fn switch(ui: &mut egui::Ui, on: &mut bool, p: Palette) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(36.0, 20.0), egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, "")
    });
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(response.id, *on, 0.12);
        let enabled = ui.is_enabled();
        // Off reads as a recessed grey track in both themes.
        let off = p.raised.lerp_to_gamma(p.muted, 0.35);
        let track = if enabled {
            off.lerp_to_gamma(p.accent, t)
        } else {
            off.gamma_multiply(0.6)
        };
        ui.painter().rect_filled(rect, 10, track);
        if response.hovered() && enabled {
            ui.painter().rect_stroke(
                rect,
                10,
                Stroke::new(1.0_f32, p.accent.gamma_multiply(0.6)),
                egui::StrokeKind::Inside,
            );
        }
        let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
        let knob = egui::pos2(x, rect.center().y);
        ui.painter()
            .circle_filled(knob, 7.0, if enabled { Color32::WHITE } else { p.panel });
        ui.painter().circle_stroke(
            knob,
            7.0,
            Stroke::new(1.0_f32, Color32::from_black_alpha(40)),
        );
    }
    response
}

/// A row of mutually exclusive choices, each an icon and a short word.
pub(crate) fn segmented(
    ui: &mut egui::Ui,
    options: &[(Icon, &str)],
    selected: &mut usize,
    p: Palette,
) -> bool {
    let mut changed = false;
    let segment = egui::vec2(64.0, 26.0);
    let (outer, _) = ui.allocate_exact_size(
        egui::vec2(segment.x * options.len() as f32 + 4.0, segment.y + 4.0),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(outer, 8, p.field);
    ui.painter().rect_stroke(
        outer,
        8,
        Stroke::new(1.0_f32, p.line),
        egui::StrokeKind::Inside,
    );
    for (index, (icon, label)) in options.iter().enumerate() {
        let rect = egui::Rect::from_min_size(
            outer.min + egui::vec2(2.0 + segment.x * index as f32, 2.0),
            segment,
        );
        let response = ui.interact(rect, ui.id().with(("segment", index)), egui::Sense::click());
        if response.clicked() && *selected != index {
            *selected = index;
            changed = true;
        }
        let active = *selected == index;
        if active {
            ui.painter().rect_filled(rect, 6, p.raised);
        }
        let color = if active || response.hovered() {
            p.text
        } else {
            p.muted
        };
        icons::draw(
            ui.painter(),
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 16.0, rect.center().y),
                egui::Vec2::splat(14.0),
            ),
            *icon,
            if active { p.accent } else { color },
            1.4,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 28.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            *label,
            egui::FontId::proportional(13.0),
            color,
        );
    }
    changed
}

/// A text field led by an icon, with its name as placeholder text instead of
/// a separate label.
pub(crate) fn icon_field(
    ui: &mut egui::Ui,
    icon: Icon,
    placeholder: &str,
    value: &mut String,
    password: bool,
    p: Palette,
) -> egui::Response {
    let width = ui.available_width();
    egui::Frame::new()
        .fill(p.field)
        .stroke(Stroke::new(1.0_f32, p.line.linear_multiply(1.4)))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.set_width(width - 18.0);
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                icons::draw(ui.painter(), rect, icon, p.muted, 1.3);
                let field_width = ui.available_width();
                crate::editing::field_with(ui, value, |edit| {
                    edit.hint_text(placeholder)
                        .password(password)
                        .frame(false)
                        .desired_width(field_width)
                })
            })
            .inner
        })
        .inner
        .on_hover_text(placeholder)
}

/// Profile authentication selector. While in Agent mode the private-key path
/// is neither displayed nor inspected, and selection only requests public keys.
pub(crate) fn ssh_auth_field(
    ui: &mut egui::Ui,
    profile: &mut g_terminal::config::RemoteProfile,
    width: f32,
    p: Palette,
    salt: &'static str,
) {
    use g_terminal::LockExt;
    use std::sync::{Arc, Mutex};
    type Keys = Arc<Mutex<Option<Result<Vec<(String, String)>, String>>>>;
    let cache_id = ui.make_persistent_id((salt, "keys"));
    ui.vertical(|ui| {
        egui::ComboBox::from_id_salt((salt, "mode"))
            .width(width.min(300.0))
            .selected_text(if profile.agent {
                "本机 SSH Agent"
            } else {
                "私钥文件 / 密码"
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut profile.agent, true, "本机 SSH Agent");
                ui.selectable_value(&mut profile.agent, false, "私钥文件 / 密码");
            });
        if !profile.agent {
            private_key_field(ui, &mut profile.identity, width, p);
            return;
        }
        let current = if profile.agent_fingerprint.is_empty() {
            "仅有一把密钥时自动选择".to_owned()
        } else {
            profile.agent_fingerprint.clone()
        };
        let mut refresh = false;
        let key_width = width.clamp(1.0, 380.0);
        ui.allocate_ui_with_layout(
            egui::vec2(key_width, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::ComboBox::from_id_salt((salt, "key"))
                    .width(key_width)
                    .height(248.0)
                    .wrap_mode(egui::TextWrapMode::Truncate)
                    .selected_text(current.clone())
                    .show_ui(ui, |ui| {
                        let cache = ui.ctx().data(|d| d.get_temp::<Keys>(cache_id));
                        if let Some(cache) = cache {
                            match &*cache.locked() {
                                Some(Ok(keys)) => {
                                    ui.selectable_value(
                                        &mut profile.agent_fingerprint,
                                        String::new(),
                                        "仅有一把密钥时自动选择",
                                    );
                                    if keys.is_empty() {
                                        ui.label("Agent 未加载密钥");
                                    }
                                    for (fingerprint, label) in keys {
                                        if ui
                                            .add(
                                                egui::Button::selectable(
                                                    &profile.agent_fingerprint == fingerprint,
                                                    label.as_str(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(label)
                                            .clicked()
                                        {
                                            profile.agent_fingerprint.clone_from(fingerprint);
                                        }
                                    }
                                }
                                Some(Err(error)) => {
                                    ui.add(egui::Label::new(error).truncate())
                                        .on_hover_text(error);
                                }
                                None => {
                                    ui.spinner();
                                }
                            }
                        } else {
                            refresh = true;
                        }
                        refresh |= ui.button("刷新 Agent 密钥").clicked();
                    })
                    .response
                    .on_hover_text(current);
            },
        );
        if refresh {
            let cache: Keys = Arc::new(Mutex::new(None));
            let ctx = ui.ctx().clone();
            ctx.data_mut(|d| d.insert_temp(cache_id, cache.clone()));
            g_terminal::remote::runtime().spawn(async move {
                let result = g_terminal::remote::agent::list_keys()
                    .await
                    .map(|keys| {
                        keys.into_iter()
                            .map(|key| {
                                let fp = g_terminal::remote::agent::fingerprint(&key);
                                let comment: String = key
                                    .comment()
                                    .chars()
                                    .filter(|c| !c.is_control())
                                    .take(60)
                                    .collect();
                                let label = if comment.trim().is_empty() {
                                    fp.clone()
                                } else {
                                    format!("{comment} · {fp}")
                                };
                                (fp, label)
                            })
                            .collect()
                    })
                    .map_err(|e| format!("{e:#}"));
                *cache.locked() = Some(result);
                ctx.request_repaint();
            });
        }
    });
}

/// Shared by the saved-profile editor and the reconnect credentials form.
/// Cache validation while typing, and recheck on opening, blur and file selection.
pub(crate) fn private_key_field(ui: &mut egui::Ui, value: &mut String, width: f32, p: Palette) {
    ui.vertical(|ui| {
        ui.set_width(width);
        let mut picked = false;
        let response = ui
            .horizontal(|ui| {
                let field = ui
                    .allocate_ui_with_layout(
                        egui::vec2((width - 36.0).max(80.0), 28.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| icon_field(ui, Icon::Key, "私钥路径（可选）", value, false, p),
                    )
                    .inner;
                if ui
                    .add_sized([28.0, 28.0], egui::Button::new("…"))
                    .on_hover_text("选择 SSH 私钥文件")
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_title("选择 SSH 私钥文件")
                        .set_directory(
                            g_terminal::config::identity_path(value)
                                .parent()
                                .unwrap_or(std::path::Path::new(".")),
                        )
                        .pick_file()
                {
                    let path = path.to_string_lossy();
                    *value = g_terminal::config::portable_identity(&path)
                        .unwrap_or_else(|| path.into_owned());
                    picked = true;
                }
                field
            })
            .inner;
        let id = response.id.with("key-validation");
        let frame = ui.ctx().cumulative_frame_nr();
        let previous = ui
            .ctx()
            .data_mut(|data| data.get_temp::<(String, Option<String>, u64)>(id));
        let check = picked
            || response.lost_focus()
            || previous.as_ref().is_none_or(|(path, _, seen)| {
                *seen + 1 < frame || (!response.has_focus() && path != value)
            });
        if check && let Some(portable) = g_terminal::config::portable_identity(value) {
            *value = portable;
        }
        let error = if check {
            if value.trim().is_empty() {
                None
            } else {
                let path = g_terminal::config::identity_path(value);
                match std::fs::metadata(&path) {
                    Ok(info) if info.is_file() => None,
                    Ok(_) => Some("请选择私钥文件，当前路径是目录".into()),
                    Err(error) => Some(format!("私钥文件不可用：{}（{error}）", path.display())),
                }
            }
        } else {
            previous.and_then(|(_, error, _)| error)
        };
        if let Some(error) = &error {
            ui.add(egui::Label::new(RichText::new(error).color(p.danger)).wrap());
        }
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, (value.clone(), error, frame)));
    });
}

pub(crate) fn primary(ui: &mut egui::Ui, label: &str, p: Palette) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(if p.panel.r() > 128 {
            Color32::WHITE
        } else {
            Color32::from_rgb(7, 25, 32)
        }))
        .fill(p.accent)
        .min_size(egui::vec2(96.0, 32.0)),
    )
}

/// A square accent button carrying only an icon, for a form's main action.
pub(crate) fn primary_icon(ui: &mut egui::Ui, icon: Icon, p: Palette) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(34.0, 32.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            p.accent.gamma_multiply(0.85)
        } else {
            p.accent
        };
        ui.painter().rect_filled(rect, 6, fill);
        let ink = if p.panel.r() > 128 {
            Color32::WHITE
        } else {
            Color32::from_rgb(7, 25, 32)
        };
        icons::draw(
            ui.painter(),
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(18.0)),
            icon,
            ink,
            1.8,
        );
    }
    response
}

pub(crate) fn secondary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(egui::Button::new(label).min_size(egui::vec2(80.0, 32.0)))
}

pub(crate) fn footer<R>(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.add_space(4.0);
    // Limit the row height before changing direction. A free-standing
    // horizontal layout would center its buttons in the entire scroll body.
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), body)
            .inner
    })
    .inner
}

pub(crate) fn tab(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    p: Palette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(92.0, 32.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if selected || response.hovered() {
            if selected { p.accent } else { p.text }
        } else {
            p.muted
        };
        icons::draw(
            ui.painter(),
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 22.0, rect.center().y),
                egui::Vec2::splat(16.0),
            ),
            icon,
            color,
            1.4,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(15.0),
            color,
        );
    }
    if selected {
        ui.painter().hline(
            response.rect.x_range(),
            response.rect.bottom(),
            Stroke::new(3.0_f32, p.accent),
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_key_validation_checks_missing_files_again_when_reopened() {
        let ctx = egui::Context::default();
        let path =
            std::env::temp_dir().join(format!("g-terminal-key-{}.key", uuid::Uuid::new_v4()));
        let mut value = path.to_string_lossy().into_owned();
        let mut draw = |visible| {
            ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if visible {
                        private_key_field(ui, &mut value, 420.0, Palette::new(false));
                    }
                });
            })
        };
        let has_error = |output: &egui::FullOutput| {
            output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains("私钥文件不可用"))
        })
        };
        let mut missing = false;
        for _ in 0..3 {
            missing |= has_error(&draw(true));
        }
        assert!(missing, "opening must report a missing key");
        std::fs::write(&path, "validation checks existence, not key contents").unwrap();
        let _ = draw(false);
        let output = draw(true);
        std::fs::remove_file(&path).unwrap();
        assert!(!has_error(&output), "reopening must recheck the filesystem");
    }

    fn render(
        ctx: &egui::Context,
        open: &mut bool,
        events: Vec<egui::Event>,
        size: egui::Vec2,
    ) -> Option<egui::Rect> {
        let mut rect = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| {
                rect = Dialog::new("窗口交互", Icon::Settings, Palette::new(false))
                    .open(open)
                    .default_width(420.0)
                    .show(ctx, |ui| {
                        ui.label("可以拖动标题栏，并关闭弹窗。");
                        for _ in 0..8 {
                            ui.label("表单内容");
                        }
                        secondary(ui, "取消");
                    })
                    .map(|shown| shown.response.rect);
            },
        );
        rect
    }

    fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn ssh_agent_key_picker_stays_compact_and_scrolls_at_fractional_dpi() {
        use std::sync::{Arc, Mutex};
        for scale in [1.25, 1.50] {
            let ctx = egui::Context::default();
            let mut profile = g_terminal::config::RemoteProfile::new_agent_connection();
            let fingerprints: Vec<_> = (0..18)
                .map(|i| format!("SHA256:agent-fixture-{i:02}-{}", "X".repeat(43)))
                .collect();
            profile.agent_fingerprint.clone_from(&fingerprints[0]);
            let keys: Arc<Mutex<Option<Result<Vec<(String, String)>, String>>>> =
                Arc::new(Mutex::new(Some(Ok(fingerprints
                    .iter()
                    .enumerate()
                    .map(|(i, fp)| {
                        (
                            fp.clone(),
                            format!("fixture-{i:02} · {} · {fp}", "W".repeat(120)),
                        )
                    })
                    .collect()))));
            let screen_size = egui::vec2(1280.0, 900.0) / scale;
            let mut render = |events| {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen_size)),
                    events,
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let mut rect = egui::Rect::NOTHING;
                let output = ctx.run(input, |ctx| {
                    rect = Dialog::new("SSH profile", Icon::Host, Palette::new(false))
                        .default_width(430.0)
                        .show(ctx, |ui| {
                            egui::Grid::new("fixture-form").show(ui, |ui| {
                                ui.label("Authentication");
                                let id = ui.make_persistent_id(("fixture-auth", "keys"));
                                ui.ctx().data_mut(|d| d.insert_temp(id, keys.clone()));
                                ssh_auth_field(
                                    ui,
                                    &mut profile,
                                    250.0,
                                    Palette::new(false),
                                    "fixture-auth",
                                );
                                ui.end_row();
                            });
                        })
                        .unwrap()
                        .response
                        .rect;
                });
                assert_eq!(output.pixels_per_point, scale);
                (rect, output)
            };
            // The native pixels-per-point is provided by the same viewport
            // input egui receives from the DX11 renderer's window.
            let visible_text = |out: &egui::FullOutput, needle: &str| {
                out.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text().starts_with(needle) => {
                        let r = egui::Rect::from_min_size(text.pos, text.galley.size());
                        let clipped = r.intersect(shape.clip_rect);
                        (clipped.height() >= r.height() * 0.65 && clipped.width() > 8.0)
                            .then_some(clipped)
                    }
                    _ => None,
                })
            };
            let (before, initial) = (0..4).map(|_| render(vec![])).last().unwrap();
            assert!(
                before.width() < 470.0,
                "key fingerprint grew the form: {before:?}"
            );
            let trigger = visible_text(&initial, "SHA256:agent-fixture-00")
                .expect("selected fingerprint is shown")
                .center();
            render(vec![
                egui::Event::PointerMoved(trigger),
                pointer(trigger, true),
            ]);
            render(vec![pointer(trigger, false)]);
            let (open, popup) = (0..4).map(|_| render(vec![])).last().unwrap();
            assert!((before.width() - open.width()).abs() <= 1.0);
            let first = visible_text(&popup, "fixture-00").expect("first key shown");
            assert!(
                visible_text(&popup, "fixture-03").is_some(),
                "show at least four keys without scrolling at {scale}"
            );
            let wheel = egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -1900.0),
                modifiers: egui::Modifiers::NONE,
            };
            for _ in 0..4 {
                render(vec![
                    egui::Event::PointerMoved(first.center()),
                    wheel.clone(),
                ]);
            }
            let (_, scrolled) = (0..8).map(|_| render(vec![])).last().unwrap();
            let last =
                visible_text(&scrolled, "fixture-17").expect("last key is reachable by scrolling");
            let point = last.center();
            render(vec![egui::Event::PointerMoved(point), pointer(point, true)]);
            render(vec![pointer(point, false)]);
            assert_eq!(profile.agent_fingerprint, fingerprints[17]);
        }
    }

    #[test]
    fn custom_header_can_drag_and_close_the_window() {
        let ctx = egui::Context::default();
        let mut open = true;
        let size = egui::vec2(1280.0, 800.0);
        let mut rect = egui::Rect::NOTHING;
        for _ in 0..3 {
            rect = render(&ctx, &mut open, vec![], size).unwrap();
        }
        assert!(
            rect.height() < 500.0,
            "a short dialog acquired empty space: {rect:?}"
        );
        let start = rect.min + egui::vec2(260.0, 22.0);
        render(
            &ctx,
            &mut open,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
            size,
        );
        let end = start + egui::vec2(60.0, 24.0);
        for _ in 0..3 {
            rect = render(&ctx, &mut open, vec![egui::Event::PointerMoved(end)], size).unwrap();
        }
        render(&ctx, &mut open, vec![pointer(end, false)], size);
        assert!(
            (rect.left() - (start.x - 260.0 + 60.0)).abs() < 2.0,
            "title drag did not move the window: {rect:?}"
        );
        let close = egui::pos2(rect.right() - 24.0, rect.top() + 22.0);
        render(
            &ctx,
            &mut open,
            vec![egui::Event::PointerMoved(close), pointer(close, true)],
            size,
        );
        render(&ctx, &mut open, vec![pointer(close, false)], size);
        assert!(!open, "the custom close control must close the window");
    }

    #[test]
    fn resizable_browser_receives_a_finite_body_height() {
        let ctx = egui::Context::default();
        let mut open = true;
        for _ in 0..3 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    Dialog::new("文件布局", Icon::Folder, Palette::new(false))
                        .open(&mut open)
                        .resizable(true)
                        .default_size([900.0, 560.0])
                        .show(ctx, |ui| {
                            let size = ui.available_size();
                            assert!(
                                size.y.is_finite() && size.y < 600.0,
                                "file panes received unbounded height: {size:?}"
                            );
                            ui.allocate_space(size);
                        });
                },
            );
        }
    }

    #[test]
    fn long_forms_scroll_inside_a_bounded_window() {
        for size in [egui::vec2(1280.0, 800.0), egui::vec2(900.0, 600.0)] {
            let ctx = egui::Context::default();
            let mut rect = egui::Rect::NOTHING;
            for _ in 0..12 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| {
                        rect = Dialog::new("长表单", Icon::Settings, Palette::new(false))
                            .show(ctx, |ui| {
                                for _ in 0..100 {
                                    ui.label("可滚动的表单内容");
                                }
                            })
                            .unwrap()
                            .response
                            .rect;
                    },
                );
            }
            assert!(
                rect.height() <= size.y * 0.8 + 4.0,
                "a long form must leave room around the window: {rect:?}"
            );
        }
    }

    #[test]
    fn minimized_viewport_does_not_shrink_the_remembered_form() {
        let ctx = egui::Context::default();
        let mut open = true;
        let size = egui::vec2(1280.0, 800.0);
        let mut before = egui::Rect::NOTHING;
        for _ in 0..3 {
            before = render(&ctx, &mut open, vec![], size).unwrap();
        }
        assert!(render(&ctx, &mut open, vec![], egui::Vec2::ZERO).is_none());
        let mut after = egui::Rect::NOTHING;
        for _ in 0..3 {
            after = render(&ctx, &mut open, vec![], size).unwrap();
        }
        assert!(
            (before.height() - after.height()).abs() < 2.0,
            "{before:?} became {after:?}"
        );
    }
}
