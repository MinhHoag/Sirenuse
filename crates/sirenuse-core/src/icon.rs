const ICON_PNG: &[u8] = include_bytes!("sirenuse.png");

/// Render the Sirenuse Soft Liquid Glass app icon at `size`x`size` RGBA.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    image::load_from_memory(ICON_PNG)
        .expect("bundled Sirenuse artwork")
        .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .into_rgba8()
        .into_raw()
}

/// Render the monochrome Sirenuse system tray icon tinted for light or dark taskbars.
#[allow(dead_code)]
pub fn icon_tray_rgba(size: u32, dark_foreground: bool) -> Vec<u8> {
    let mut out = icon_rgba(size);
    let rgb = if dark_foreground { [17u8, 22, 28] } else { [255, 255, 255] };
    for p in out.chunks_exact_mut(4) {
        p[0] = rgb[0];
        p[1] = rgb[1];
        p[2] = rgb[2];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_sizes_and_polarity() {
        let app = icon_rgba(32);
        assert_eq!(app.len(), 32 * 32 * 4);
        assert_eq!(app[3], 0);
        // Center of the open S-fluke cutout (x=83.5%, y=50%) is transparent.
        assert_eq!(app[(16 * 32 + 26) * 4 + 3], 0);
        // Top-left wall is brighter Reef Cyan than bottom-right wall (Aegean Teal).
        let tl = (8 * 32 + 8) * 4;
        let br = (24 * 32 + 24) * 4;
        assert!(app[tl + 2] > app[br + 2], "blue channel cools from cyan to teal");

        let dark_tray = icon_tray_rgba(16, false);
        let light_tray = icon_tray_rgba(16, true);
        assert_eq!(dark_tray.len(), 16 * 16 * 4);
        assert_eq!(light_tray.len(), 16 * 16 * 4);
        assert_eq!(dark_tray[3], 0);
        let i = (3 * 16 + 8) * 4;
        assert!(dark_tray[i + 3] > 200);
        assert_eq!(&dark_tray[i..i + 3], &[255, 255, 255]);
        assert_eq!(&light_tray[i..i + 3], &[17, 22, 28]);
    }
}
