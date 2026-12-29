//! One flat popup for fast path changes, with system-resolved local locations
//! and remote locations derived from actual SFTP directory listings.
use super::*;
use crate::icons::{self, Icon, Size};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub label: String,
    pub path: String,
}
fn add(places: &mut Vec<Place>, label: &str, path: String) {
    if !path.is_empty() && !places.iter().any(|p| p.path == path) {
        places.push(Place {
            label: label.into(),
            path,
        });
    }
}

pub(super) fn local_places(dirs: Option<&directories::UserDirs>) -> Vec<Place> {
    let mut places = Vec::new();
    if let Some(d) = dirs {
        add(&mut places, "主目录", d.home_dir().display().to_string());
        for (label, path) in [
            ("桌面", d.desktop_dir()),
            ("文档", d.document_dir()),
            ("下载", d.download_dir()),
            ("图片", d.picture_dir()),
            ("音乐", d.audio_dir()),
            ("视频", d.video_dir()),
        ] {
            if let Some(path) = path {
                add(&mut places, label, path.display().to_string());
            }
        }
    }
    #[cfg(windows)]
    {
        // GetLogicalDrives is a bit mask; no drive probing or network I/O.
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLogicalDrives() -> u32;
        }
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26 {
            if mask & (1 << i) != 0 {
                let drive = format!("{}:", char::from(b'A' + i as u8));
                add(&mut places, &drive, format!("{drive}\\"));
            }
        }
    }
    #[cfg(unix)]
    add(&mut places, "根目录", "/".into());
    #[cfg(target_os = "macos")]
    add(&mut places, "磁盘", "/Volumes".into());
    places
}

pub(super) fn remote_places(
    home: Option<(&str, &[remote::Entry])>,
    root: Option<(&str, &[remote::Entry])>,
) -> Vec<Place> {
    let mut places = Vec::new();
    if let Some((path, entries)) = home {
        add(&mut places, "主目录", path.into());
        for (name, label) in [
            ("Desktop", "桌面"),
            ("Documents", "文档"),
            ("Downloads", "下载"),
            ("Pictures", "图片"),
            ("Music", "音乐"),
            ("Videos", "视频"),
            ("Movies", "视频"),
            ("桌面", "桌面"),
            ("文档", "文档"),
            ("下载", "下载"),
            ("图片", "图片"),
        ] {
            if let Some(entry) = entries
                .iter()
                .find(|e| (e.directory || e.symlink) && e.name == name)
            {
                add(&mut places, label, join_path(path, &entry.name));
            }
        }
    }
    add(
        &mut places,
        "根目录",
        root.map_or("/", |(path, _)| path).into(),
    );
    if let Some((path, entries)) = root {
        for entry in entries {
            if !entry.directory {
                continue;
            }
            let name = entry.name.as_str();
            // Offer actual directories, not platform guesses or commands.
            if [
                "home", "Users", "etc", "var", "tmp", "opt", "usr", "mnt", "media", "Volumes",
                "srv",
            ]
            .contains(&name)
                || (name.len() == 2
                    && name.as_bytes()[0].is_ascii_alphabetic()
                    && name.ends_with(':'))
            {
                add(&mut places, name, join_path(path, name));
            }
        }
    }
    places
}

// Reserve the dropdown before the optional up button; narrow panes keep the
// path field editable and the quick navigation available as long as it fits.
pub(super) fn path_bar_width(room: f32, spacing: f32) -> (f32, bool, bool) {
    let icon = Size::Button.button().x + spacing;
    let quick = room - icon >= MIN_FIELD_WIDTH;
    let up = room - 2.0 * icon >= MIN_FIELD_WIDTH;
    (
        (room - icon * (quick as u32 + up as u32) as f32).max(1.0),
        quick,
        up,
    )
}

pub(super) fn places_button(
    ui: &mut egui::Ui,
    p: Palette,
    places: &[Place],
    current: &str,
    next: &mut Option<String>,
    loading: bool,
) -> egui::Response {
    let response =
        icons::icon_button(ui, Icon::ChevronDown, p, Size::Button).on_hover_text("常用目录");
    egui::Popup::menu(&response).show(|ui| {
        ui.set_min_width(220.0);
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                for place in places {
                    let label = if place.path == current {
                        format!("✓ {}", place.label)
                    } else {
                        place.label.clone()
                    };
                    if icons::icon_row(ui, Icon::Folder, &label, None, p)
                        .on_hover_text(&place.path)
                        .clicked()
                    {
                        *next = Some(place.path.clone());
                        ui.close();
                    }
                }
                if loading {
                    ui.spinner();
                }
            });
    });
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dir(name: &str) -> remote::Entry {
        remote::Entry {
            name: name.into(),
            directory: true,
            symlink: false,
            size: 0,
            perms: None,
            uid: None,
            gid: None,
            mtime: None,
        }
    }
    #[test]
    fn remote_locations_are_actual_paths_and_root_is_not_duplicated() {
        let home = [dir("Downloads"), dir("Desktop"), dir("Movies")];
        let roots = [dir("etc"), dir("Volumes"), dir("not-common")];
        let p = remote_places(Some(("/Users/test", &home)), Some(("/", &roots)));
        let paths: Vec<_> = p.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/Users/test",
                "/Users/test/Desktop",
                "/Users/test/Downloads",
                "/Users/test/Movies",
                "/",
                "/etc",
                "/Volumes"
            ]
        );
        assert_eq!(remote_places(Some(("/", &[])), Some(("/", &[]))).len(), 1);
    }
    #[test]
    fn dropdown_and_up_reserve_space() {
        let icon = Size::Button.button().x + 6.0;
        assert_eq!(
            path_bar_width(MIN_FIELD_WIDTH + icon, 6.0),
            (MIN_FIELD_WIDTH, true, false)
        );
        assert_eq!(
            path_bar_width(MIN_FIELD_WIDTH + 2.0 * icon, 6.0),
            (MIN_FIELD_WIDTH, true, true)
        );
        assert_eq!(
            path_bar_width(MIN_FIELD_WIDTH, 6.0),
            (MIN_FIELD_WIDTH, false, false)
        );
    }
}

#[cfg(test)]
mod popup_tests {
    use super::*;
    #[test]
    fn quick_path_popup_selects_entry_and_closes() {
        let ctx = egui::Context::default();
        let p = Palette::new(false);
        let places = [Place {
            label: "Downloads".into(),
            path: "/home/test/Downloads".into(),
        }];
        let mut next = None;
        let mut button = egui::Rect::NOTHING;
        let mut popup = egui::Id::NULL;
        let mut frame = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 400.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let r = places_button(ui, p, &places, "/", &mut next, false);
                        button = r.rect;
                        popup = egui::Popup::default_response_id(&r);
                    });
                },
            );
            (button, popup, next.clone())
        };
        let (button, _, _) = frame(vec![]);
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let pos = button.center();
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![click(pos, true)]);
        let (_, popup, _) = frame(vec![click(pos, false)]);
        frame(vec![]);
        assert!(egui::Popup::is_id_open(&ctx, popup));
        let rect = ctx.memory(|m| m.area_rect(popup)).expect("menu bounds");
        let pos = egui::pos2(rect.center().x, rect.top() + 17.0);
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![click(pos, true)]);
        let (_, _, next) = frame(vec![click(pos, false)]);
        assert_eq!(next.as_deref(), Some("/home/test/Downloads"));
        assert!(!egui::Popup::is_id_open(&ctx, popup));
    }
}
