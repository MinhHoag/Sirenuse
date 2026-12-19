//! Aurora's title, artist and duration guards, shared by all providers.
use crate::model::Track;
use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

static FEATURE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*[\[(](feat\.?|ft\.?|with)\s[^)\]]*[)\]]").unwrap());
static EDITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\s+-\s+.*(remaster|version|edit|mix|live|mono|stereo|deluxe).*$").unwrap()
});
static PRIMARY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i),|&|\sfeat\.?\s|\sx\s").unwrap());
static ARTISTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*(?:,|&|;|/|\bfeat\.?|\bft\.?|\bwith\b|\sx\s)\s*").unwrap()
});

pub fn normalize_title(s: &str) -> String {
    let lower: String = s
        .nfkd()
        .filter(|c| !('\u{0300}'..='\u{036f}').contains(c))
        .flat_map(char::to_lowercase)
        .collect();
    let featured = FEATURE.replace_all(&lower, "");
    let edition = EDITION.replace_all(&featured, "");
    edition
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn normalize_artist(s: &str) -> String {
    normalize_title(PRIMARY.split(s).next().unwrap_or_default())
}

pub fn title_matches(a: &str, b: &str) -> bool {
    let (a, b) = (normalize_title(a), normalize_title(b));
    !a.is_empty() && a == b
}

pub fn artist_matches(artist: &str, candidates: &[String]) -> bool {
    let split = |s: &str| {
        ARTISTS
            .split(s)
            .map(normalize_title)
            .filter(|s| s.chars().count() > 1)
            .collect::<Vec<_>>()
    };
    let wanted = split(artist);
    candidates.iter().flat_map(|s| split(s)).any(|got| {
        wanted.iter().any(|w| {
            got == *w
                || format!(" {got} ").contains(&format!(" {w} "))
                || format!(" {w} ").contains(&format!(" {got} "))
                || (got.chars().count() > 3
                    && w.chars().count() > 3
                    && (got.contains(w) || w.contains(&got)))
        })
    })
}

#[derive(Debug, Clone, Default)]
pub struct Candidate {
    pub title: String,
    pub artists: Vec<String>,
    pub duration_ms: u64,
}

pub fn same_song(track: &Track, candidate: &Candidate, tolerance_ms: u64) -> bool {
    title_matches(&track.title, &candidate.title)
        && artist_matches(&track.artist, &candidate.artists)
        && (track.duration_ms == 0
            || candidate.duration_ms == 0
            || track.duration_ms.abs_diff(candidate.duration_ms) <= tolerance_ms)
}

pub fn name_key(track: &Track) -> String {
    format!(
        "{}|{}",
        normalize_artist(&track.artist),
        normalize_title(&track.title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unrelated_title_prefixes_never_match() {
        for duration_ms in [0, 120000] {
            let track = Track {
                title: "Hello".into(),
                artist: "Artist".into(),
                duration_ms,
                ..Track::default()
            };
            let candidate = Candidate {
                title: "Hello Goodbye".into(),
                artists: vec!["Artist".into()],
                duration_ms,
            };
            assert!(!same_song(&track, &candidate, 6000));
        }
    }
    #[test]
    fn aurora_matching_vectors() {
        let track = Track {
            title: "Blinding Lights - 2020 Remaster".into(),
            artist: "The Weeknd".into(),
            duration_ms: 200040,
            ..Track::default()
        };
        let mut c = Candidate {
            title: "Blinding Lights".into(),
            artists: vec!["The Weeknd".into()],
            duration_ms: 201000,
        };
        assert!(same_song(&track, &c, 6000));
        c.artists = vec!["Cover Band".into()];
        assert!(!same_song(&track, &c, 6000));
        c.artists = vec![track.artist.clone()];
        c.duration_ms = 260000;
        assert!(!same_song(&track, &c, 6000));
        assert!(artist_matches("BTS", &["BTS (防弹少年团)".into()]));
        assert!(!artist_matches("BTS", &["BTSX Tribute".into()]));
        assert!(!artist_matches("A", &["AB".into()]));
        assert_eq!(
            normalize_title("Corazón (feat. Someone) - Radio Mix"),
            "corazon"
        );
        assert_eq!(normalize_artist("MIN, Other"), "min");
    }
}
