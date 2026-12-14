//! The session launcher shown within an empty tab.

use super::*;
use crate::icons::Icon;

const TILE_SIZE: egui::Vec2 = egui::vec2(120.0, 88.0);
const TILE_GAP: f32 = 10.0;
const HEADING_HEIGHT: f32 = 24.0;
const HEADING_GAP: f32 = 6.0;
const SECTION_GAP: f32 = 18.0;

impl App {
    pub(super) fn new_tab_page(
        &mut self,
        ui: &mut egui::Ui,
        action: &mut Option<Action>,
        keyboard: bool,
        p: Palette,
    ) {
        let available = ui.available_rect_before_wrap();
        let width = (available.width() - 32.0).max(1.0);
        let tile_width = TILE_SIZE.x.min(width);
        let columns = (((width + TILE_GAP) / (tile_width + TILE_GAP)).floor() as usize).max(1);
        let recent: Vec<_> = self
            .settings
            .recent_connections
            .iter()
            .filter_map(|key| self.recent_connection(key))
            .take(columns * 2)
            .collect();
        let mut local: Vec<_> = local_shells()
            .iter()
            .map(|shell| SessionKind::Local(shell.value.clone()))
            .collect();
        if let Some(index) = local_shells()
            .iter()
            .position(|shell| shell.value == self.settings.default_shell)
        {
            local[..=index].rotate_right(1);
        } else if local.is_empty() {
            local.push(SessionKind::Local(self.settings.default_shell.clone()));
        }
        let rows = [&local[..], &recent[..]];
        let previous = self.new_tab_choice.min(local.len() + recent.len() - 1);
        let mut choice = previous;
        if keyboard && action.is_none() {
            ui.input_mut(|input| {
                choice = launcher_choice(input, choice, local.len(), recent.len(), columns);
                if input.consume_key(egui::Modifiers::NONE, Key::Enter) {
                    let kind = local
                        .get(choice)
                        .unwrap_or_else(|| &recent[choice - local.len()]);
                    *action = Some(Action::New(kind.clone()));
                }
            });
        }
        self.new_tab_choice = choice;

        let items_across = local.len().max(recent.len()).min(columns);
        let grid_width = items_across as f32 * tile_width + (items_across - 1) as f32 * TILE_GAP;
        let row_count = local.len().div_ceil(columns) + recent.len().div_ceil(columns).max(1);
        let content_height = 2.0 * (HEADING_HEIGHT + HEADING_GAP)
            + SECTION_GAP
            + row_count as f32 * TILE_SIZE.y
            + (row_count - 2) as f32 * TILE_GAP;
        let viewport_height = content_height.min((available.height() - 24.0).max(1.0));
        let overflow = content_height > viewport_height;
        // Keep the scrollbar beside the cards when a short window needs it.
        let gutter = if overflow {
            ui.spacing().scroll.allocated_width().clamp(12.0, 24.0)
        } else {
            0.0
        };
        let rect = Rect::from_center_size(
            available.center(),
            egui::vec2(grid_width + gutter, viewport_height),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("new-tab-page")
                .max_rect(rect),
            |ui| {
                ui.set_width(rect.width());
                let mut content = |ui: &mut egui::Ui| {
                    ui.set_width(grid_width);
                    ui.spacing_mut().item_spacing = egui::vec2(TILE_GAP, 0.0);
                    for (row, title) in [(1, "最近连接"), (0, "本地 Shell")] {
                        ui.allocate_ui_with_layout(
                            egui::vec2(grid_width, HEADING_HEIGHT),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_min_height(HEADING_HEIGHT);
                                ui.label(RichText::new(title).size(15.0).strong().color(p.text));
                            },
                        );
                        ui.add_space(HEADING_GAP);
                        if rows[row].is_empty() {
                            egui::Frame::new()
                                .fill(p.panel)
                                .corner_radius(10)
                                .inner_margin(14)
                                .show(ui, |ui| {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(ui.available_width(), TILE_SIZE.y - 28.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.set_min_height(TILE_SIZE.y - 28.0);
                                            ui.label(hint("暂无最近连接", p));
                                        },
                                    );
                                });
                        }
                        for (line, items) in rows[row].chunks(columns).enumerate() {
                            if line > 0 {
                                ui.add_space(TILE_GAP);
                            }
                            ui.horizontal(|ui| {
                                for (column, kind) in items.iter().enumerate() {
                                    let index = row * local.len() + line * columns + column;
                                    let tag = connection_color(kind, &self.settings.group_colors);
                                    let response = launcher_tile(
                                        ui,
                                        kind,
                                        tag,
                                        keyboard && index == choice,
                                        tile_width,
                                        p,
                                    );
                                    if overflow && choice != previous && index == choice {
                                        response.scroll_to_me(None);
                                    }
                                    if response.clicked() {
                                        *action = Some(Action::New(kind.clone()));
                                    }
                                }
                            });
                        }
                        if row == 1 {
                            ui.add_space(SECTION_GAP);
                        }
                    }
                };
                if overflow {
                    egui::ScrollArea::vertical()
                        .max_height(viewport_height)
                        .auto_shrink([false, false])
                        .show(ui, content);
                } else {
                    content(ui);
                }
            },
        );
    }
}

fn launcher_choice(
    input: &mut egui::InputState,
    index: usize,
    local: usize,
    recent: usize,
    columns: usize,
) -> usize {
    use egui::Modifiers;
    let total = local + recent;
    if input.consume_key(Modifiers::SHIFT, Key::Tab) {
        return (index + total - 1) % total;
    }
    if input.consume_key(Modifiers::NONE, Key::Tab) {
        return (index + 1) % total;
    }

    let recent_rows = recent.div_ceil(columns);
    let last_row = recent_rows + local.div_ceil(columns) - 1;
    let (row, column) = if index < local {
        (recent_rows + index / columns, index % columns)
    } else {
        ((index - local) / columns, (index - local) % columns)
    };
    let (row, column) = if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
        (row.saturating_sub(1), column)
    } else if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
        ((row + 1).min(last_row), column)
    } else if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
        (row, column.saturating_sub(1))
    } else if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
        (row, (column + 1).min(columns - 1))
    } else {
        return index;
    };
    if row < recent_rows {
        (local + row * columns + column).min(total - 1)
    } else {
        ((row - recent_rows) * columns + column).min(local - 1)
    }
}

fn launcher_tile_colors(
    p: Palette,
    tint: egui::Color32,
    selected: bool,
    hovered: bool,
) -> (egui::Color32, egui::Color32) {
    match (selected, hovered) {
        (true, true) => (p.raised, blend(p.line, p.muted, 0.35)),
        (true, false) => (blend(p.panel, p.raised, 0.65), p.line),
        (false, true) => (p.raised, blend(p.line, tint, 0.48)),
        (false, false) => (p.panel, p.line),
    }
}

#[cfg(test)]
#[test]
fn launcher_selection_uses_fill_without_an_accent_outline() {
    for light in [false, true] {
        let p = Palette::new(light);
        let (idle, _) = launcher_tile_colors(p, p.executable, false, false);
        let (selected, edge) = launcher_tile_colors(p, p.executable, true, false);
        let (hovered, hover_edge) = launcher_tile_colors(p, p.executable, true, true);
        assert_ne!(selected, idle);
        assert_ne!(selected, hovered);
        assert_eq!(edge, p.line);
        assert_ne!(hover_edge, p.accent);
    }
}

fn launcher_tile(
    ui: &mut egui::Ui,
    kind: &SessionKind,
    tag: Option<egui::Color32>,
    selected: bool,
    width: f32,
    p: Palette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, TILE_SIZE.y), Sense::click());
    let label = kind.label();
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &label)
    });
    if ui.is_rect_visible(rect) {
        let icon = sidebar::kind_icon(kind);
        let tint = match (icon, kind) {
            (Icon::Shell(_, color), _) => color,
            (_, SessionKind::Local(shell)) => match shell.as_str() {
                "cmd" => p.text,
                "wsl" => p.warn,
                _ => p.executable,
            },
            _ => p.symlink,
        };
        let hovered = response.hovered() || response.has_focus();
        let (fill, edge) = launcher_tile_colors(p, tint, selected, hovered);
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            12,
            fill,
            egui::Stroke::new(1.0_f32, edge),
            egui::StrokeKind::Inside,
        );
        let badge = Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 32.0),
            egui::Vec2::splat(38.0),
        );
        let glyph = if matches!(icon, Icon::Shell(..)) {
            badge.shrink(2.0)
        } else {
            painter.rect_filled(badge, 10, blend(fill, tint, 0.15));
            badge.shrink(8.0)
        };
        icons::draw(&painter, glyph, icon, tag.unwrap_or(tint), 1.5);
        let mut caption = egui::text::LayoutJob::simple(
            label.clone(),
            egui::FontId::proportional(13.0),
            p.text,
            (rect.width() - 12.0).max(0.0),
        );
        caption.wrap.max_rows = 1;
        caption.wrap.break_anywhere = true;
        let galley = painter.layout_job(caption);
        painter.galley(
            egui::pos2(rect.center().x - galley.size().x / 2.0, rect.top() + 62.0),
            galley,
            p.text,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(connection_info(kind))
}
