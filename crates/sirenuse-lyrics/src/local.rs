use crate::cache::hash;
use sirenuse_core::{
    formats::parse_ttml,
    lrc::parse_lrc,
    model::{Lyrics, LyricsSourceInfo, TrackKey},
    store,
};
use std::{
    io,
    path::{Path, PathBuf},
};

pub fn sanitized_track_key(key: &TrackKey) -> String {
    let name: String = key
        .as_str()
        .chars()
        .map(|c| {
            if c.is_control() || "\\/:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(100)
        .collect();
    format!(
        "lyrics-{}-{:016x}",
        name.trim_end_matches([' ', '.']),
        hash(key.as_str())
    )
}
pub fn load_local_lyrics(dir: &Path, key: &TrackKey, duration: u64) -> Option<Lyrics> {
    for ext in ["ttml", "lrc"] {
        let Ok(text) = std::fs::read_to_string(dir.join(format!("{}.{ext}", sanitized_track_key(key)))) else {
            continue;
        };
        let mut lyrics = if ext == "ttml" {
            parse_ttml(&text, duration)
        } else {
            parse_lrc(&text, duration)
        };
        if lyrics.quality() > 0 {
            lyrics.source = Some(LyricsSourceInfo {
                provider: "local".into(),
                imported: true,
            });
            return Some(lyrics);
        }
    }
    None
}
pub fn import_local_lyrics(key: &TrackKey, src: &Path) -> io::Result<PathBuf> {
    import_into(&store::data_dir().join("local-lyrics"), key, src)
}
pub(crate) fn import_into(dir: &Path, key: &TrackKey, src: &Path) -> io::Result<PathBuf> {
    let ext = src
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "lrc" | "ttml") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Import an .lrc or .ttml file",
        ));
    }
    let text = std::fs::read_to_string(src)?;
    let lyrics = if ext == "ttml" {
        parse_ttml(&text, 0)
    } else {
        parse_lrc(&text, 0)
    };
    if lyrics.quality() == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Lyrics file has no displayable content",
        ));
    }
    std::fs::create_dir_all(dir)?;
    let dest = dir.join(format!("{}.{ext}", sanitized_track_key(key)));
    let temp = dest.with_extension(format!("{ext}.tmp"));
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, &dest)?;
    let other = dest.with_extension(if ext == "ttml" { "lrc" } else { "ttml" });
    match std::fs::remove_file(other) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(dest)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn import_safe_override() {
        let dir = std::env::temp_dir().join(format!("sirenuse-local-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("input.lrc");
        std::fs::write(&src, "[00:01]local").unwrap();
        let key = TrackKey::new("AC/DC", "Back In Black");
        let dest = import_into(&dir.join("local"), &key, &src).unwrap();
        assert!(dest.starts_with(&dir));
        assert!(!sanitized_track_key(&key).contains(['|', '/', '\\']));
        let l = load_local_lyrics(&dir.join("local"), &key, 4000).unwrap();
        assert_eq!(l.lines[0].text, "local");
        assert!(l.source.unwrap().imported);
        std::fs::write(&src, "").unwrap();
        assert!(import_into(&dir.join("local"), &key, &src).is_err());
        assert!(load_local_lyrics(&dir.join("local"), &key, 4000).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
