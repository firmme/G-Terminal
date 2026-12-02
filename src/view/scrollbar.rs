use crate::theme::Palette;
use eframe::egui::{self, Rect, Sense};

pub(super) const WIDTH: f32 = 14.0;

pub(super) fn show(
    ui: &mut egui::Ui,
    gutter: Rect,
    screen: &mut vt100::Screen,
    palette: Palette,
    grab: &mut f32,
    wheel_fraction: &mut f32,
    line_height: f32,
) -> bool {
    let track = gutter.shrink2(egui::vec2(0.0, 4.0));
    if track.width() <= 6.0 || track.height() <= 2.0 || screen.alternate_screen() {
        return false;
    }

    // vt100 clamps a requested offset to the amount of history it actually holds.
    let offset = screen.scrollback();
    screen.set_scrollback(usize::MAX);
    let history = screen.scrollback();
    screen.set_scrollback(offset);
    if history == 0 {
        return false;
    }

    let visible = f32::from(screen.size().0);
    let height = (track.height() * visible / (visible + history as f32))
        .clamp(18.0_f32.min(track.height() * 0.5), track.height());
    let travel = track.height() - height;
    let thumb_top = |offset| track.top() + travel * (history - offset) as f32 / history as f32;
    let response = ui.interact(
        track,
        ui.make_persistent_id("scrollback"),
        Sense::click_and_drag(),
    );
    let top = thumb_top(offset);
    let pressed_thumb = |y| (top..=top + height).contains(&y);
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(origin) = ui.input(|input| input.pointer.press_origin())
    {
        *grab = if pressed_thumb(origin.y) {
            origin.y - top
        } else {
            height * 0.5
        };
    }
    let clicked = response.clicked_by(egui::PointerButton::Primary);
    if let Some(pos) = response.interact_pointer_pos() {
        let dragging = response.dragged_by(egui::PointerButton::Primary)
            || response.drag_stopped_by(egui::PointerButton::Primary);
        if dragging || (clicked && !pressed_thumb(pos.y)) {
            let anchor = if dragging { *grab } else { height * 0.5 };
            let fraction = ((pos.y - anchor - track.top()) / travel).clamp(0.0, 1.0);
            screen.set_scrollback(((1.0 - fraction) * history as f32).round() as usize);
        }
    }
    if response.hovered() {
        *wheel_fraction += ui.input(|input| input.smooth_scroll_delta.y) / line_height;
        let lines = wheel_fraction.trunc();
        *wheel_fraction -= lines;
        screen.set_scrollback(screen.scrollback().saturating_add_signed(lines as isize));
    }
    let thumb = Rect::from_min_size(
        egui::pos2(track.left(), thumb_top(screen.scrollback())),
        egui::vec2(track.width(), height),
    );
    ui.painter()
        .rect_filled(track.shrink2(egui::vec2(3.0, 0.0)), 4, palette.raised);
    let color = if response.dragged() || response.hovered() {
        palette.accent
    } else {
        palette.muted
    };
    ui.painter()
        .rect_filled(thumb.shrink2(egui::vec2(3.0, 0.0)), 4, color);
    clicked || response.drag_started_by(egui::PointerButton::Primary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_click_and_drag_reach_both_ends_of_history() {
        let ctx = egui::Context::default();
        let gutter = Rect::from_min_size(egui::pos2(100.0, 0.0), egui::vec2(WIDTH, 200.0));
        let mut parser = vt100::Parser::new(4, 20, 100);
        for n in 0..20 {
            parser.process(format!("line {n}\r\n").as_bytes());
        }
        let screen = parser.screen_mut();
        screen.set_scrollback(usize::MAX);
        let history = screen.scrollback();
        assert!(history > 0);
        screen.set_scrollback(0);

        let mut grab = 0.0;
        let mut wheel = 0.0;
        let mut frame = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(300.0, 240.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(
                            ui,
                            gutter,
                            screen,
                            Palette::new(false),
                            &mut grab,
                            &mut wheel,
                            16.0,
                        );
                    });
                },
            );
            screen.scrollback()
        };
        let pointer = |y| egui::pos2(gutter.center().x, y);
        let button = |y, pressed| egui::Event::PointerButton {
            pos: pointer(y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        assert_eq!(frame(vec![]), 0);
        frame(vec![
            egui::Event::PointerMoved(pointer(12.0)),
            button(12.0, true),
        ]);
        assert_eq!(frame(vec![button(12.0, false)]), history);
        frame(vec![button(12.0, true)]);
        assert_eq!(frame(vec![egui::Event::PointerMoved(pointer(220.0))]), 0);
        assert_eq!(frame(vec![button(220.0, false)]), 0);
    }
}
