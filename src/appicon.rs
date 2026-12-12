//! The application mark used by the runtime, Windows resources and macOS packaging.
use std::sync::OnceLock;

use image::{RgbaImage, imageops::FilterType};

/// RGBA pixels of the mark at the requested square size, top row first.
pub fn pixels(size: u32) -> Vec<u8> {
    static MARK: OnceLock<RgbaImage> = OnceLock::new();
    let mark = MARK.get_or_init(|| {
        image::load_from_memory_with_format(
            include_bytes!("../assets/app-icon.png"),
            image::ImageFormat::Png,
        )
        .expect("the embedded application mark must be a valid PNG")
        .into_rgba8()
    });
    if size == mark.width() {
        return mark.as_raw().clone();
    }
    // Resize premultiplied colors to keep the antialiased edge neutral.
    let mut premultiplied = mark.clone();
    for pixel in premultiplied.pixels_mut() {
        let a = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * a + 127) / 255) as u8;
        }
    }
    let mut output = image::imageops::resize(&premultiplied, size, size, FilterType::Lanczos3);
    for pixel in output.pixels_mut() {
        let a = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = (u32::from(*channel) * 255 + a / 2)
                .checked_div(a)
                .unwrap_or(0)
                .min(255) as u8;
        }
    }
    output.into_raw()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_has_clear_edges_and_both_prompt_colors_at_icon_sizes() {
        for size in [16, 32, 64, 256, 1024] {
            let icon = pixels(size);
            assert_eq!(icon.len(), (size * size * 4) as usize);
            assert_eq!(&icon[..4], &[0, 0, 0, 0]);
            assert_eq!(&icon[icon.len() - 4..], &[0, 0, 0, 0]);
            assert!(
                icon.as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] > 240 && p[0] > 205 && p[1] > 215 && p[2] > 215)
            );
            assert!(icon.as_chunks::<4>().0.iter().any(|p| p[3] > 240
                && i16::from(p[1]) - i16::from(p[0]) > 30
                && i16::from(p[1]) - i16::from(p[2]) > 10));
        }
    }
}
