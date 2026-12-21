/// Clip the supplied 512px logo to its pill outline before scaling for Windows.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut logo = image::load_from_memory(include_bytes!("sirenuse.jpg"))
        .expect("bundled Sirenuse artwork")
        .into_rgba8();
    for (x, y, pixel) in logo.enumerate_pixels_mut() {
        let dx = ((x as f32 + 0.5 - 256.).abs() - 100.).max(0.);
        let distance = dx.hypot(y as f32 + 0.5 - 256.);
        pixel[3] = (255. * (140.5 - distance).clamp(0., 1.)) as u8;
    }
    image::DynamicImage::ImageRgba8(logo)
        .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .into_rgba8()
        .into_raw()
}
