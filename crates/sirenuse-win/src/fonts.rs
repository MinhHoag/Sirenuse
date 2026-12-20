//! Installed font families through DirectWrite.

use crate::from_wide;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteLocalizedStrings,
};
use windows::core::{BOOL, Result, w};

/// Sorted, deduplicated family names of the system font collection (English names when available).
pub fn system_font_families() -> Result<Vec<String>> {
    // SAFETY: plain DirectWrite COM calls; every out-pointer is a live local.
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut collection: Option<IDWriteFontCollection> = None;
        factory.GetSystemFontCollection(&mut collection, false)?;
        let Some(collection) = collection else { return Ok(Vec::new()) };

        let mut names: Vec<String> = (0..collection.GetFontFamilyCount())
            .filter_map(|i| collection.GetFontFamily(i).and_then(|f| f.GetFamilyNames()).ok())
            .filter_map(|n| family_name(&n).ok())
            .filter(|n| !n.is_empty())
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());
        Ok(names)
    }
}

unsafe fn family_name(names: &IDWriteLocalizedStrings) -> Result<String> {
    let (mut index, mut exists) = (0u32, BOOL(0));
    // SAFETY: out-pointers are live locals; the buffer is sized from GetStringLength.
    unsafe {
        names.FindLocaleName(w!("en-us"), &mut index, &mut exists)?;
        if !exists.as_bool() {
            index = 0;
        }
        let mut buf = vec![0u16; names.GetStringLength(index)? as usize + 1];
        names.GetString(index, &mut buf)?;
        Ok(from_wide(&buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerates_sorted_unique_families() {
        let fonts = system_font_families().unwrap();
        assert!(!fonts.is_empty());
        assert!(fonts.windows(2).all(|w| w[0].to_lowercase() < w[1].to_lowercase()));
        assert!(fonts.iter().any(|f| f == "Segoe UI"));
    }
}

/// Aurora settings.js FONTS, resolved against local DirectWrite families.
pub const AURORA_FONTS: &[(&str,&[&str])]=&[
    ("Spotify Mix",&["SpotifyMixUITitle","Spotify Mix UI Title","Spotify Mix","SpotifyMixUI","Spotify Mix UI","CircularSp","Circular","Helvetica Neue"]),
    ("System",&["Segoe UI Variable Display","SF Pro Display","Segoe UI"]),
    ("Inter",&["Inter"]), ("Outfit",&["Outfit"]),
    ("Rounded",&["SF Pro Rounded","Nunito"]),
    ("Mono",&["JetBrains Mono","Cascadia Code","Consolas"]),
    ("Condensed",&["Oswald","Bahnschrift SemiCondensed","Arial Narrow"]),
    ("Serif",&["Playfair Display","Iowan Old Style","Palatino Linotype","Georgia"]),
    ("Gothic",&["Grenze Gotisch","Old English Text MT","Palatino Linotype","Georgia"]),
    ("Wide",&["Unbounded","Outfit"]), ("Neon tube",&["Tilt Neon","Outfit"])
];
pub fn resolved_family<'a>(requested:&'a str,names:&'a [String])->&'a str {
    let Some((_,stack))=AURORA_FONTS.iter().find(|(label,_)|*label==requested) else {return requested};
    stack.iter().chain(["Segoe UI Variable Display","Segoe UI"].iter())
        .find_map(|name|names.iter().find(|n|n.eq_ignore_ascii_case(name)).map(String::as_str))
        .unwrap_or("Segoe UI")
}
pub fn resolve_aurora(settings:&mut sirenuse_core::settings::Settings) {
    static FAMILIES:std::sync::OnceLock<Vec<String>>=std::sync::OnceLock::new();
    let names=FAMILIES.get_or_init(||system_font_families().unwrap_or_default());
    settings.typography.font_family=resolved_family(&settings.typography.font_family,names).to_string();
}
