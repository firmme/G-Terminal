use crate::theme::{Palette, ansi_color};
use eframe::egui::{
    self, Align2, Color32, Event, FontId, ImeEvent, Key, Pos2, Rect, Sense, Stroke, StrokeKind,
    Vec2,
};
use g_terminal::LockExt;
use g_terminal::{
    config::{search_engine_label, search_url},
    input::{encode_key, encode_mouse, encode_paste},
    session::Session,
};
use std::time::Duration;

pub struct Pane {
    pub id: u64,
    pub session: Session,
    selection: Option<((i64, u16), (i64, u16))>,
    context_highlight: Option<ContextHighlight>,
    pub background_since: Option<std::time::Instant>,
    selection_epoch: u64,
    preedit: String,
    composing: bool,
    scroll_fraction: f32,
    scrollbar_grab: f32,
    last_mouse: Option<(u16, u16)>,
    graphic: Option<(u64, egui::TextureHandle)>,
    /// Consecutive clicks on one cell, and when the last landed. egui's own count
    /// stops at three, so a fourth click — the "select everything" gesture — has
    /// to be counted here.
    clicks: u8,
    click_time: f64,
    click_cell: (u16, u16),
    /// What the last copy or paste moved, handed to the app for the status bar.
    pub notice: Option<String>,
}

mod gesture;
mod scrollbar;
mod selection;
#[cfg(test)]
mod tests;
use gesture::*;
use selection::*;

enum ContextHighlight {
    Link(String),
    SearchMatch(String),
}

pub struct ViewOptions<'a> {
    pub active: bool,
    pub keyboard_enabled: bool,
    pub size: f32,
    pub palette: Palette,
    pub query: &'a str,
    pub copy_on_select: bool,
    /// Which search engine the selection lookup opens.
    pub search_engine: &'a str,
}

impl Pane {
    pub fn new(id: u64, session: Session) -> Self {
        Self {
            id,
            session,
            selection: None,
            context_highlight: None,
            background_since: None,
            selection_epoch: 0,
            preedit: String::new(),
            composing: false,
            scroll_fraction: 0.0,
            scrollbar_grab: 0.0,
            last_mouse: None,
            graphic: None,
            clicks: 0,
            click_time: 0.0,
            click_cell: (0, 0),
            notice: None,
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, options: ViewOptions<'_>) -> (bool, Option<String>) {
        let ViewOptions {
            active,
            keyboard_enabled,
            size,
            palette,
            query,
            copy_on_select,
            search_engine,
        } = options;
        let mut error = None;
        let font = FontId::monospace(size);
        let cell = Vec2::new(
            ui.fonts_mut(|f| f.glyph_width(&font, 'M')).max(1.0),
            (size * 1.30).ceil(),
        );
        let (id, rect) = ui.allocate_space(ui.available_size().max(Vec2::splat(1.0)));
        // Reserve the gutter even before there is history so new output can't resize the PTY.
        let mut terminal_rect = rect;
        terminal_rect.max.x -= scrollbar::WIDTH.min((rect.width() - cell.x - 8.0).max(0.0));
        let response = ui.interact(terminal_rect, id, Sense::click_and_drag());
        if active && keyboard_enabled {
            response.request_focus();
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
        } else if response.has_focus() {
            response.surrender_focus();
        }
        let input_focused =
            active && keyboard_enabled && response.has_focus() && ui.input(|input| input.focused);
        if !input_focused {
            self.preedit.clear();
            self.composing = false;
        }
        let content = terminal_rect.shrink(4.0);
        let rows = (content.height() / cell.y).floor().clamp(1.0, 500.0) as u16;
        let cols = (content.width() / cell.x).floor().clamp(1.0, 1000.0) as u16;
        self.session.resize(rows, cols);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, palette.bg);
        painter.rect_stroke(
            rect,
            0,
            Stroke::new(
                1.0_f32,
                if active {
                    palette.accent.gamma_multiply(0.55)
                } else {
                    palette.line
                },
            ),
            StrokeKind::Inside,
        );
        let pointer_cell = |pos: Pos2| -> (u16, u16) {
            (
                ((pos.y - content.min.y) / cell.y)
                    .floor()
                    .clamp(0.0, (rows - 1) as f32) as u16,
                ((pos.x - content.min.x) / cell.x)
                    .floor()
                    .clamp(0.0, (cols - 1) as f32) as u16,
            )
        };
        let mut outgoing = Vec::<Vec<u8>>::new();
        let mut copied = None;
        let mut notice = None;
        let mut terminal = self.session.terminal.locked();
        if self.selection_epoch != terminal.selection_epoch {
            self.selection = None;
            self.selection_epoch = terminal.selection_epoch;
        }
        let mouse_mode = terminal.parser.screen().mouse_protocol_mode();
        let mouse_encoding = terminal.parser.screen().mouse_protocol_encoding();
        let mouse =
            mouse_mode != vt100::MouseProtocolMode::None && !ui.input(|i| i.modifiers.shift);
        let row_under = |screen: &vt100::Screen, pos: Pos2| {
            let inside_grid = Rect::from_min_size(
                content.min,
                Vec2::new(f32::from(cols) * cell.x, f32::from(rows) * cell.y),
            )
            .intersect(content)
            .contains(pos);
            if mouse || !inside_grid {
                return None;
            }
            let (row, mut col) = pointer_cell(pos);
            if screen
                .cell(row, col)
                .is_some_and(|c| c.is_wide_continuation())
            {
                col = col.saturating_sub(1);
            }
            let (text, columns) = row_line(screen, row, cols);
            let index = columns.iter().position(|&column| column == col)?;
            Some((text, columns, row, index))
        };
        let link_under = |screen: &vt100::Screen, pos: Pos2| -> Option<(String, u16, u16, u16)> {
            let (text, columns, row, index) = row_under(screen, pos)?;
            let (link, start, end) = link_at(&text, index)?;
            let end_col = columns[end - 1];
            let wide = screen.cell(row, end_col).is_some_and(|c| c.is_wide());
            Some((
                link.to_owned(),
                row,
                columns[start],
                end_col + u16::from(wide),
            ))
        };
        let mut link = None;
        if response.hovered() {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            self.scroll_fraction += delta / cell.y;
            let lines = self.scroll_fraction.trunc() as i32;
            if lines != 0 {
                if mouse {
                    if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
                        let (row, col) = pointer_cell(pos);
                        for _ in 0..lines.unsigned_abs().min(32) {
                            outgoing.push(encode_mouse(
                                if lines > 0 { 64 } else { 65 },
                                col,
                                row,
                                false,
                                ui.input(|i| i.modifiers),
                                mouse_encoding,
                            ));
                        }
                    }
                } else if terminal.parser.screen().alternate_screen() {
                    // A full-screen program owns the screen and usually has no
                    // scrollback to move, so the wheel is handed to it as arrow
                    // keys — xterm's "alternate scroll", which is what makes
                    // `less` and friends follow the wheel.
                    let key =
                        alternate_scroll_key(lines, terminal.parser.screen().application_cursor());
                    for _ in 0..lines.unsigned_abs().min(32) {
                        outgoing.push(key.to_vec());
                    }
                } else {
                    terminal.scroll(lines);
                }
                self.scroll_fraction -= lines as f32;
                if mouse || terminal.parser.screen().alternate_screen() {
                    self.selection = None;
                }
            }
            link = ui
                .input(|i| i.pointer.hover_pos())
                .and_then(|pos| link_under(terminal.parser.screen(), pos));
            ui.ctx().set_cursor_icon(if link.is_some() {
                egui::CursorIcon::PointingHand
            } else {
                egui::CursorIcon::Text
            });
        }
        if response.drag_started() && !mouse {
            if let Some(pos) = ui.input(|i| i.pointer.press_origin()) {
                let cell = pointer_cell(pos);
                let point = history_point(cell.0, cell.1, terminal.parser.screen().scrollback());
                self.selection = Some((point, point));
            }
            // A drag is not part of a run of clicks.
            self.clicks = 0;
        } else if response.clicked() {
            let link_click = (!mouse && ui.input(|i| i.modifiers.command))
                .then(|| response.interact_pointer_pos())
                .flatten()
                .and_then(|pos| link_under(terminal.parser.screen(), pos));
            if let Some((text, ..)) = link_click {
                // Cmd/Ctrl-click opens the link instead of placing a caret.
                let url = link_url(&text);
                match crate::remote_ui::open_url(url.as_ref()) {
                    Ok(()) => notice = Some(format!("已打开 {url}")),
                    Err(e) => error = Some(e),
                }
            } else if mouse {
                // The application owns the pointer; only drop any selection.
                self.selection = None;
            } else if let Some(pos) = response.interact_pointer_pos() {
                let cell = pointer_cell(pos);
                let now = ui.input(|i| i.time);
                // Taken from the options rather than hard-coded, so this agrees
                // with the interval egui itself uses for double clicks.
                let delay = ui.ctx().options(|o| o.input_options.max_double_click_delay);
                self.clicks = if continues_run(self.click_cell, cell, now - self.click_time, delay)
                {
                    self.clicks.saturating_add(1)
                } else {
                    1
                };
                self.click_time = now;
                self.click_cell = cell;
                let (row, col) = cell;
                match click_gesture(self.clicks) {
                    Gesture::Point => self.selection = None,
                    Gesture::Word => {
                        let screen = terminal.parser.screen();
                        let width = cols.min(screen.size().1);
                        let is_word = |c: Option<&vt100::Cell>| {
                            c.is_some_and(|c| {
                                !c.is_wide_continuation()
                                    && c.contents()
                                        .chars()
                                        .next()
                                        .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
                            })
                        };
                        if is_word(screen.cell(row, col)) {
                            let mut start = col;
                            while start > 0 && is_word(screen.cell(row, start - 1)) {
                                start -= 1;
                            }
                            let mut end = col;
                            while end + 1 < width && is_word(screen.cell(row, end + 1)) {
                                end += 1;
                            }
                            let offset = terminal.parser.screen().scrollback();
                            self.selection = Some((
                                history_point(row, start, offset),
                                history_point(row, end, offset),
                            ));
                        } else {
                            // A word click on whitespace takes the whole line.
                            let offset = terminal.parser.screen().scrollback();
                            self.selection = Some((
                                history_point(row, 0, offset),
                                history_point(row, cols - 1, offset),
                            ));
                        }
                    }
                    Gesture::Line => {
                        let offset = terminal.parser.screen().scrollback();
                        self.selection = Some((
                            history_point(row, 0, offset),
                            history_point(row, cols.saturating_sub(1), offset),
                        ));
                    }
                    Gesture::Screen => {
                        let offset = terminal.parser.screen().scrollback();
                        self.selection = Some((
                            history_point(0, 0, offset),
                            history_point(rows.saturating_sub(1), cols.saturating_sub(1), offset),
                        ));
                    }
                }
            }
        }
        if response.dragged()
            && !mouse
            && let (Some((start, _)), Some(pos)) = (self.selection, response.interact_pointer_pos())
        {
            if !terminal.parser.screen().alternate_screen() {
                let before = terminal.parser.screen().scrollback();
                if pos.y <= content.top() + cell.y {
                    terminal.scroll(2);
                } else if pos.y >= content.bottom() - cell.y {
                    terminal.scroll(-2);
                }
                if terminal.parser.screen().scrollback() != before {
                    ui.ctx().request_repaint_after(Duration::from_millis(35));
                }
            }
            let cell = pointer_cell(pos);
            self.selection = Some((
                start,
                history_point(cell.0, cell.1, terminal.parser.screen().scrollback()),
            ));
        }
        if copy_on_select
            && !mouse
            && (response.drag_stopped() || (response.clicked() && self.clicks >= 2))
            && let Some((a, b)) = self.selection
        {
            let text = selection_text_history(terminal.parser.screen_mut(), a, b);
            if !text.is_empty() {
                copied = Some(text);
            }
        }
        if response.clicked_by(egui::PointerButton::Middle) {
            match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                Ok(text) => {
                    notice = Some(moved_message("粘贴", &text));
                    outgoing.push(encode_paste(
                        &text,
                        terminal.parser.screen().bracketed_paste(),
                    ));
                }
                Err(e) => error = Some(e.to_string()),
            }
        }
        if mouse && response.hovered() {
            for event in ui.input(|i| i.events.clone()) {
                match event {
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers,
                    } if button != egui::PointerButton::Middle => {
                        if pressed || mouse_mode != vt100::MouseProtocolMode::Press {
                            let (row, col) = pointer_cell(pos);
                            let code = if button == egui::PointerButton::Primary {
                                0
                            } else {
                                2
                            };
                            outgoing.push(encode_mouse(
                                code,
                                col,
                                row,
                                !pressed,
                                modifiers,
                                mouse_encoding,
                            ));
                        }
                    }
                    Event::PointerMoved(pos) => {
                        let at = pointer_cell(pos);
                        let primary = ui.input(|i| i.pointer.primary_down());
                        let secondary = ui.input(|i| i.pointer.secondary_down());
                        if self.last_mouse != Some(at)
                            && (mouse_mode == vt100::MouseProtocolMode::AnyMotion
                                || (mouse_mode == vt100::MouseProtocolMode::ButtonMotion
                                    && (primary || secondary)))
                        {
                            outgoing.push(encode_mouse(
                                32 + if primary {
                                    0
                                } else if secondary {
                                    2
                                } else {
                                    3
                                },
                                at.1,
                                at.0,
                                false,
                                ui.input(|i| i.modifiers),
                                mouse_encoding,
                            ));
                        }
                        self.last_mouse = Some(at);
                    }
                    _ => {}
                }
            }
        }

        if input_focused {
            // On Windows the Enter that commits an IME composition also arrives
            // as a key event. Without this it would run the shell as well, so
            // typing pinyin would execute the command the moment it is picked.
            let ime_commit = ui.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, Event::Ime(ImeEvent::Commit(_))))
            });
            for event in ui.input(|i| i.events.clone()) {
                match event {
                    Event::Copy => {
                        // On Windows both Ctrl+C and Ctrl+Shift+C arrive as Copy,
                        // and the unshifted one is the terminal interrupt. On
                        // macOS only Cmd+C arrives here — Ctrl+C stays an
                        // ordinary key event and is sent as the interrupt — so
                        // Copy always means copy.
                        let copy = cfg!(target_os = "macos") || ui.input(|i| i.modifiers.shift);
                        if copy {
                            if let Some((a, b)) = self.selection {
                                copied = Some(selection_text_history(
                                    terminal.parser.screen_mut(),
                                    a,
                                    b,
                                ));
                            }
                        } else {
                            outgoing.push(vec![3]);
                        }
                    }
                    // On Windows Ctrl+X reaches the shell as the control byte.
                    // On macOS this is Cmd+X, which must not turn into Ctrl+X.
                    Event::Cut => {
                        if !cfg!(target_os = "macos") {
                            outgoing.push(vec![24]);
                        }
                    }
                    Event::Paste(text) => {
                        notice = Some(moved_message("粘贴", &text));
                        outgoing.push(encode_paste(
                            &text,
                            terminal.parser.screen().bracketed_paste(),
                        ));
                    }
                    Event::Text(text) if !self.composing => {
                        let alt = ui.input(|i| i.modifiers.alt && !i.modifiers.ctrl);
                        let mut bytes = text.into_bytes();
                        if alt {
                            bytes.insert(0, 27);
                        }
                        outgoing.push(bytes);
                    }
                    Event::Ime(ImeEvent::Preedit(text)) => {
                        // An empty preedit ends the composition; treating it as
                        // still composing would swallow every later keystroke.
                        self.composing = !text.is_empty();
                        self.preedit = text;
                    }
                    Event::Ime(ImeEvent::Commit(text)) => {
                        self.composing = false;
                        self.preedit.clear();
                        outgoing.push(text.into_bytes());
                    }
                    Event::Ime(ImeEvent::Disabled) => {
                        self.composing = false;
                        self.preedit.clear();
                    }
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if !self.composing => {
                        if key == Key::Enter && ime_commit {
                            // The IME consumed this Enter to commit the
                            // composition; it must not reach the shell too.
                        } else if modifiers.ctrl && modifiers.shift && key == Key::C {
                            if let Some((a, b)) = self.selection {
                                copied = Some(selection_text_history(
                                    terminal.parser.screen_mut(),
                                    a,
                                    b,
                                ));
                            }
                        } else if modifiers.ctrl && modifiers.shift && key == Key::V {
                            match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                                Ok(text) => {
                                    notice = Some(moved_message("粘贴", &text));
                                    outgoing.push(encode_paste(
                                        &text,
                                        terminal.parser.screen().bracketed_paste(),
                                    ));
                                }
                                Err(e) => error = Some(format!("无法读取剪贴板：{e}")),
                            }
                        } else if modifiers.shift && matches!(key, Key::PageUp | Key::PageDown) {
                            terminal.scroll(if key == Key::PageUp {
                                rows as i32
                            } else {
                                -(rows as i32)
                            });
                        } else if let Some(bytes) = encode_key(
                            key,
                            modifiers,
                            terminal.parser.screen().application_cursor(),
                        ) {
                            outgoing.push(bytes);
                        }
                    }
                    _ => {}
                }
            }
        }
        if !outgoing.is_empty() {
            terminal.bottom();
            self.selection = None;
        }
        let scrollbar_used = scrollbar::show(
            ui,
            Rect::from_min_max(egui::pos2(terminal_rect.right(), rect.top()), rect.max),
            terminal.parser.screen_mut(),
            palette,
            &mut self.scrollbar_grab,
            &mut self.scroll_fraction,
            cell.y,
        );
        let screen = terminal.parser.screen();
        if response.secondary_clicked() {
            self.context_highlight = response.interact_pointer_pos().and_then(|pos| {
                let (text, columns, _, index) = row_under(screen, pos)?;
                if let Some((link, ..)) = link_at(&text, index) {
                    return Some(ContextHighlight::Link(link.to_owned()));
                }
                if query.is_empty() {
                    return None;
                }
                let mut bytes = text.char_indices();
                let (start, _) = bytes.nth(index)?;
                let cell_chars = columns[index..]
                    .iter()
                    .take_while(|&&col| col == columns[index])
                    .count();
                let end = bytes
                    .nth(cell_chars - 1)
                    .map_or(text.len(), |(byte, _)| byte);
                text.match_indices(query)
                    .any(|(byte, matched)| byte < end && byte + matched.len() > start)
                    .then(|| ContextHighlight::SearchMatch(query.to_owned()))
            });
        }
        let selection = self
            .selection
            .map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
        let text_painter = painter.with_clip_rect(content);
        for row in 0..rows.min(screen.size().0) {
            let row_text = if query.is_empty() {
                String::new()
            } else {
                (0..cols.min(screen.size().1))
                    .filter_map(|col| screen.cell(row, col))
                    .filter(|c| !c.is_wide_continuation())
                    .map(|c| {
                        if c.contents().is_empty() {
                            " "
                        } else {
                            c.contents()
                        }
                    })
                    .collect::<String>()
            };
            let matches: Vec<_> = if query.is_empty() {
                Vec::new()
            } else {
                row_text
                    .match_indices(query)
                    .map(|(i, s)| i..i + s.len())
                    .collect()
            };
            let mut byte = 0;
            let mut shaped_until = 0;
            let mut shaped_runs = Vec::new();
            for col in 0..cols.min(screen.size().1) {
                let Some(c) = screen.cell(row, col) else {
                    continue;
                };
                if c.is_wide_continuation() {
                    continue;
                }
                let pos = content.min + Vec2::new(col as f32 * cell.x, row as f32 * cell.y);
                let wide = if c.is_wide() { 2.0 } else { 1.0 };
                let cell_rect = Rect::from_min_size(pos, Vec2::new(cell.x * wide, cell.y));
                let mut fg = ansi_color(c.fgcolor(), palette.text, c.bold());
                let mut bg = ansi_color(c.bgcolor(), palette.bg, false);
                if c.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                }
                let text = c.contents();
                let length = text.len().max(1);
                if matches
                    .iter()
                    .any(|r| byte < r.end && byte + length > r.start)
                {
                    bg = Color32::from_rgb(120, 93, 29);
                    fg = Color32::WHITE;
                }
                byte += length;
                let absolute_row = i64::from(row) - screen.scrollback() as i64;
                if selection.is_some_and(|(a, b)| {
                    (absolute_row, col) <= b && (absolute_row, col + (wide as u16 - 1)) >= a
                }) {
                    bg = palette.accent.gamma_multiply(0.3);
                }
                if bg != palette.bg {
                    text_painter.rect_filled(cell_rect, 0, bg);
                }
                if col >= shaped_until && crate::shaping::needs_shaping(text) {
                    let mut run = String::new();
                    let mut end = col;
                    while end < cols.min(screen.size().1) {
                        let item = screen.cell(row, end).unwrap();
                        if item.fgcolor() != c.fgcolor()
                            || item.inverse() != c.inverse()
                            || item.bold() != c.bold()
                        {
                            break;
                        }
                        if !item.is_wide_continuation() {
                            run.push_str(if item.contents().is_empty() {
                                " "
                            } else {
                                item.contents()
                            });
                        }
                        end += 1;
                    }
                    shaped_until = end;
                    shaped_runs.push((
                        run,
                        Rect::from_min_size(pos, Vec2::new((end - col) as f32 * cell.x, cell.y)),
                        fg,
                    ));
                } else if col >= shaped_until && !text.is_empty() && text != " " {
                    text_painter.text(
                        pos + Vec2::new(0.0, (cell.y - size) * 0.35),
                        Align2::LEFT_TOP,
                        text,
                        font.clone(),
                        fg,
                    );
                }
                if c.underline() {
                    text_painter.line_segment(
                        [
                            cell_rect.left_bottom() - Vec2::new(0.0, 2.0),
                            cell_rect.right_bottom() - Vec2::new(0.0, 2.0),
                        ],
                        Stroke::new(1.0_f32, fg),
                    );
                }
            }
            for (text, rect, fg) in shaped_runs {
                crate::shaping::draw(&text_painter, text.trim_end(), rect, size, fg);
            }
        }
        if let Some((_, row, start, end)) = link {
            let y = content.min.y + (f32::from(row) + 1.0) * cell.y - 2.0;
            let x0 = content.min.x + f32::from(start) * cell.x;
            let x1 = content.min.x + (f32::from(end) + 1.0) * cell.x;
            text_painter.line_segment(
                [egui::pos2(x0, y), egui::pos2(x1, y)],
                Stroke::new(1.0_f32, palette.accent),
            );
        }
        let (row, col) = screen.cursor_position();
        // A cleared/replaced image must not stay alive in the pane's GPU cache.
        // Scrolling or entering the alternate screen may hide it temporarily;
        // only the terminal dropping that image invalidates its cached texture.
        if self.graphic.as_ref().is_some_and(|(id, _)| {
            terminal
                .graphics
                .back()
                .is_none_or(|graphic| graphic.id != *id)
        }) {
            self.graphic = None;
        }
        if screen.scrollback() == 0
            && let Some(g) = terminal
                .graphics
                .back()
                .filter(|g| g.alternate == screen.alternate_screen())
        {
            if self.graphic.as_ref().is_none_or(|(id, _)| *id != g.id) {
                self.graphic = Some((
                    g.id,
                    ui.ctx().load_texture(
                        "terminal-image",
                        egui::ColorImage::from_rgba_unmultiplied(
                            [g.pixels.width() as usize, g.pixels.height() as usize],
                            g.pixels.as_raw(),
                        ),
                        egui::TextureOptions::LINEAR,
                    ),
                ));
            }
            if let Some((_, texture)) = &self.graphic {
                let pos = content.min + Vec2::new(g.col as f32 * cell.x, g.row as f32 * cell.y);
                let max = (content.right() - pos.x).max(1.0);
                let scale = (max / g.pixels.width() as f32).min(1.0);
                text_painter.image(
                    texture.id(),
                    Rect::from_min_size(
                        pos,
                        Vec2::new(
                            g.pixels.width() as f32 * scale,
                            g.pixels.height() as f32 * scale,
                        ),
                    ),
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        }
        let cursor = Rect::from_min_size(
            content.min + Vec2::new(col as f32 * cell.x, row as f32 * cell.y),
            cell,
        );
        if input_focused {
            ui.ctx().output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    rect: content,
                    cursor_rect: cursor,
                });
                o.mutable_text_under_cursor = true;
            });
        }
        // The selected pane stays active behind dialogs, but only the input
        // owner should paint a blinking caret or publish the terminal IME rect.
        if keyboard_enabled
            && ui.input(|input| input.focused)
            && !screen.hide_cursor()
            && screen.scrollback() == 0
            && content.intersects(cursor)
        {
            if input_focused {
                if ui.input(|i| ((i.time * 2.0) as u64).is_multiple_of(2)) {
                    text_painter.rect_filled(
                        Rect::from_min_size(cursor.min, Vec2::new(2.0, cell.y)),
                        0,
                        palette.accent,
                    );
                }
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            } else if !active {
                text_painter.rect_stroke(
                    cursor,
                    0,
                    Stroke::new(1.0_f32, palette.muted),
                    StrokeKind::Inside,
                );
            }
        }
        if !self.preedit.is_empty() && input_focused {
            let galley = text_painter.layout_no_wrap(self.preedit.clone(), font, palette.text);
            text_painter.rect_filled(
                Rect::from_min_size(cursor.min, galley.size() + Vec2::new(4.0, 4.0)),
                2,
                palette.raised,
            );
            text_painter.galley(cursor.min, galley, palette.text);
        }
        if screen.scrollback() > 0 {
            text_painter.text(
                content.right_bottom(),
                Align2::RIGHT_BOTTOM,
                format!("↑ {} lines · 输入返回底部", screen.scrollback()),
                FontId::proportional(12.0),
                palette.accent,
            );
        }
        let visible_text = screen.contents();
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Label,
                true,
                format!("终端 {}\n{}", self.session.kind.label(), visible_text),
            )
        });
        drop(terminal);
        if let Some(text) = copied {
            notice = Some(moved_message("复制", &text));
            ui.ctx().copy_text(text);
        }
        let selection = self.selection;
        if !mouse {
            response.context_menu(|ui| {
                use crate::icons::{Icon, icon_row};
                let p = palette;
                ui.set_min_width(240.0);
                let mut copy = |ui: &mut egui::Ui, label, text: &str| {
                    if icon_row(ui, Icon::Copy, label, None, p).clicked() {
                        notice = Some(moved_message("复制", text));
                        ui.ctx().copy_text(text.to_owned());
                        ui.close();
                    }
                };
                match &self.context_highlight {
                    Some(ContextHighlight::Link(text)) => {
                        let url = reqwest::Url::parse(&link_url(text)).ok();
                        let domain = url.as_ref().and_then(reqwest::Url::domain);
                        if domain != Some(text.as_str()) {
                            copy(ui, "复制链接", text);
                        }
                        if let Some(domain) = domain {
                            copy(ui, "复制域名", domain);
                        }
                        ui.separator();
                    }
                    Some(ContextHighlight::SearchMatch(text)) => {
                        copy(ui, "复制匹配文本", text);
                        ui.separator();
                    }
                    None => {}
                }
                if ui
                    .add_enabled_ui(selection.is_some(), |ui| {
                        icon_row(
                            ui,
                            Icon::Copy,
                            "复制",
                            Some(&crate::app::accel("Ctrl+Shift+C")),
                            p,
                        )
                    })
                    .inner
                    .clicked()
                {
                    if let Some((a, b)) = selection {
                        let text = {
                            let mut terminal = self.session.terminal.locked();
                            selection_text_history(terminal.parser.screen_mut(), a, b)
                        };
                        notice = Some(moved_message("复制", &text));
                        ui.ctx().copy_text(text);
                    }
                    ui.close();
                }
                if icon_row(ui, Icon::Copy, "复制整屏", None, p).clicked() {
                    notice = Some(moved_message("复制", &visible_text));
                    ui.ctx().copy_text(visible_text);
                    ui.close();
                }
                if icon_row(
                    ui,
                    Icon::FileText,
                    "粘贴",
                    Some(&crate::app::accel("Ctrl+Shift+V")),
                    p,
                )
                .clicked()
                {
                    match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                        Ok(text) => {
                            notice = Some(moved_message("粘贴", &text));
                            let bracketed = self
                                .session
                                .terminal
                                .locked()
                                .parser
                                .screen()
                                .bracketed_paste();
                            outgoing.push(encode_paste(&text, bracketed));
                        }
                        Err(e) => error = Some(e.to_string()),
                    }
                    ui.close();
                }
                // A lookup of the selection, in the configured engine. It is the
                // one action here that leaves the app, so it lives on its own.
                if ui
                    .add_enabled_ui(selection.is_some(), |ui| {
                        icon_row(
                            ui,
                            Icon::Search,
                            &format!("用 {} 搜索", search_engine_label(search_engine)),
                            None,
                            p,
                        )
                    })
                    .inner
                    .clicked()
                {
                    if let Some((a, b)) = selection {
                        let text = {
                            let mut terminal = self.session.terminal.locked();
                            selection_text_history(terminal.parser.screen_mut(), a, b)
                        };
                        let query = text.trim();
                        if query.is_empty() {
                            error = Some("没有选中可搜索的内容".into());
                        } else {
                            match crate::remote_ui::open_url(&search_url(search_engine, query)) {
                                Ok(()) => {
                                    notice = Some(format!(
                                        "已用 {} 搜索",
                                        search_engine_label(search_engine)
                                    ));
                                }
                                Err(e) => error = Some(e),
                            }
                        }
                    }
                    ui.close();
                }
                if icon_row(ui, Icon::ArrowDown, "滚到底部", None, p).clicked() {
                    self.session.terminal.locked().bottom();
                    ui.close();
                }
                ui.separator();
                // Ways to tidy up: 清屏 keeps the scrollback, 清空 throws the
                // whole transcript away, and images are dropped on their own.
                if icon_row(ui, Icon::Close, "清屏（保留历史）", None, p).clicked() {
                    self.session.terminal.locked().clear_screen();
                    ui.close();
                }
                if icon_row(ui, Icon::Trash, "清空全部输出", None, p).clicked() {
                    self.session.terminal.locked().clear_all();
                    ui.close();
                }
                if icon_row(ui, Icon::FileImage, "清除内联图片", None, p).clicked() {
                    self.session.terminal.locked().clear_graphics();
                    self.graphic = None;
                    ui.close();
                }
            });
        }
        self.notice = notice;
        for bytes in outgoing {
            if let Err(e) = self.session.write(bytes) {
                error = Some(e.to_string());
            }
        }
        (
            response.clicked()
                || response.drag_started()
                || scrollbar_used
                || response.secondary_clicked()
                || response.clicked_by(egui::PointerButton::Middle),
            error,
        )
    }
}
