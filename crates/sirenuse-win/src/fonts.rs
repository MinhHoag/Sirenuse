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
