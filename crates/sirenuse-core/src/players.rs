//! Curated desktop music player catalog, browser detection, and session filtering.

use crate::settings::{PlayerFilterMode, SystemSettings};

pub struct CuratedPlayer {
    pub id: &'static str,
    pub name: &'static str,
    /// Case-insensitive patterns matched against SMTC `SourceAppUserModelId`.
    /// A leading `=` requires an exact path or AUMID segment match.
    pub patterns: &'static [&'static str],
}

pub const DEFAULT_DISABLED_CURATED_PLAYERS: &[&str] = &["windows_media_player", "vlc"];

pub fn default_disabled_curated_players() -> Vec<String> {
    DEFAULT_DISABLED_CURATED_PLAYERS
        .iter()
        .map(|id| (*id).to_owned())
        .collect()
}

pub const CURATED_PLAYERS: &[CuratedPlayer] = &[
    CuratedPlayer {
        id: "spotify",
        name: "Spotify",
        patterns: &["spotify", "spotifyab.spotifymusic"],
    },
    CuratedPlayer {
        id: "apple_music",
        name: "Apple Music",
        patterns: &["applemusic", "appleinc.applemusicwin"],
    },
    CuratedPlayer {
        id: "tidal",
        name: "TIDAL",
        patterns: &["tidal", "tidalmusic"],
    },
    CuratedPlayer {
        id: "amazon_music",
        name: "Amazon Music",
        patterns: &["amazon music", "amazonmusic", "amazon.music"],
    },
    CuratedPlayer {
        id: "qobuz",
        name: "Qobuz",
        patterns: &["qobuz"],
    },
    CuratedPlayer {
        id: "deezer",
        name: "Deezer",
        patterns: &["deezer"],
    },
    CuratedPlayer {
        id: "itunes",
        name: "iTunes",
        patterns: &["itunes", "appleinc.itunes"],
    },
    CuratedPlayer {
        id: "windows_media_player",
        name: "Windows Media Player",
        patterns: &["microsoft.zunemusic", "wmplayer", "windowsmediaplayer"],
    },
    CuratedPlayer {
        id: "foobar2000",
        name: "foobar2000",
        patterns: &["foobar2000"],
    },
    CuratedPlayer {
        id: "musicbee",
        name: "MusicBee",
        patterns: &["musicbee"],
    },
    CuratedPlayer {
        id: "vlc",
        name: "VLC",
        patterns: &["=vlc", "=vlc.exe", "videolan.vlc"],
    },
    CuratedPlayer {
        id: "aimp",
        name: "AIMP",
        patterns: &["=aimp", "=aimp.exe", "aimp3", "aimp4", "aimp5", "aimp.exe"],
    },
    CuratedPlayer {
        id: "mediamonkey",
        name: "MediaMonkey",
        patterns: &["mediamonkey"],
    },
    CuratedPlayer {
        id: "winamp",
        name: "Winamp",
        patterns: &["winamp"],
    },
    CuratedPlayer {
        id: "cider",
        name: "Cider",
        patterns: &["cider", "sh.cider"],
    },
    CuratedPlayer {
        id: "youtube_music_desktop",
        name: "YouTube Music Desktop",
        patterns: &[
            "youtube music",
            "youtubemusic",
            "ytmdesktop",
            "th-ch.youtube-music",
            "pear-desktop",
        ],
    },
];

pub fn is_browser_app(app_id: &str) -> bool {
    const EXACT: [&str; 20] = [
        "chrome",
        "chrome.exe",
        "msedge.exe",
        "msedge",
        "edge.exe",
        "firefox.exe",
        "brave.exe",
        "opera.exe",
        "opera_gx.exe",
        "operagx.exe",
        "opera_air.exe",
        "vivaldi.exe",
        "arc.exe",
        "zen.exe",
        "waterfox.exe",
        "librewolf.exe",
        "floorp.exe",
        "thorium.exe",
        "browser.exe",
        "duckduckgo.exe",
    ];
    const SUBSTRINGS: [&str; 19] = [
        "google.chrome",
        "chromium",
        "microsoft.microsoftedge",
        "mozilla.firefox",
        "308046b0af4a39cb",
        "bravesoftware",
        "operasoftware",
        "opera_gx",
        "operagx",
        "opera_air",
        "operaair",
        "vivaldi",
        "thebrowsercompany.arc",
        "zenbrowser",
        "app.zen-browser",
        "waterfox",
        "librewolf",
        "floorp",
        "yandex.browser",
    ];
    let lower = app_id.trim().to_ascii_lowercase();
    let basename = lower.rsplit(['\\', '/', '!']).next().unwrap_or(&lower);
    EXACT.contains(&basename)
        || lower
            .split(['\\', '/', '!', ' '])
            .any(|seg| EXACT.contains(&seg))
        || SUBSTRINGS.iter().any(|pat| lower.contains(pat))
}

fn matches_pattern(lower: &str, basename: &str, pattern: &str) -> bool {
    if let Some(exact) = pattern.strip_prefix('=') {
        basename == exact
            || lower
                .split(['\\', '/', '!', ' '])
                .any(|seg| seg == exact)
    } else {
        lower.contains(pattern)
    }
}

fn matches_custom(app_id: &str, pattern: &str) -> bool {
    let needle = pattern.trim().to_lowercase();
    !needle.is_empty() && app_id.to_lowercase().contains(&needle)
}

pub fn match_curated_player(app_id: &str) -> Option<&'static CuratedPlayer> {
    if is_browser_app(app_id) {
        return None;
    }
    let lower = app_id.trim().to_ascii_lowercase();
    let basename = lower.rsplit(['\\', '/', '!']).next().unwrap_or(&lower);
    CURATED_PLAYERS
        .iter()
        .find(|p| p.patterns.iter().any(|pat| matches_pattern(&lower, basename, pat)))
}

pub fn curated_player_by_id(id: &str) -> Option<&'static CuratedPlayer> {
    CURATED_PLAYERS
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id.trim()))
}

fn match_browser_name(app_id: &str) -> Option<&'static str> {
    const NAMES: [(&[&str], &str); 16] = [
        (&["opera_gx", "operagx"], "Opera GX"),
        (&["opera_air", "operaair"], "Opera Air"),
        (&["opera.exe", "operasoftware"], "Opera"),
        (&["msedge", "edge.exe", "microsoft.microsoftedge"], "Microsoft Edge"),
        (&["brave.exe", "bravesoftware"], "Brave"),
        (&["vivaldi"], "Vivaldi"),
        (&["thebrowsercompany.arc", "=arc.exe"], "Arc"),
        (&["zenbrowser", "app.zen-browser", "=zen.exe"], "Zen Browser"),
        (&["waterfox"], "Waterfox"),
        (&["librewolf"], "LibreWolf"),
        (&["floorp"], "Floorp"),
        (&["thorium.exe"], "Thorium"),
        (&["duckduckgo.exe"], "DuckDuckGo"),
        (&["yandex.browser"], "Yandex Browser"),
        (&["firefox.exe", "mozilla.firefox", "308046b0af4a39cb"], "Firefox"),
        (&["=chrome", "=chrome.exe", "google.chrome", "chromium"], "Chrome"),
    ];
    let lower = app_id.trim().to_ascii_lowercase();
    let basename = lower.rsplit(['\\', '/', '!']).next().unwrap_or(&lower);
    NAMES
        .iter()
        .find(|(pats, _)| pats.iter().any(|pat| matches_pattern(&lower, basename, pat)))
        .map(|(_, name)| *name)
}

fn strip_package_hash(s: &str) -> &str {
    // Package family names look like `Vendor.App_8wekyb3d8bbwe` (13-char Crockford Base32 suffix).
    if let Some((prefix, suffix)) = s.rsplit_once('_')
        && suffix.len() == 13
        && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        prefix
    } else {
        s
    }
}

pub fn friendly_app_name(app_id: &str) -> String {
    if let Some(player) = match_curated_player(app_id) {
        return player.name.into();
    }
    if is_browser_app(app_id)
        && let Some(name) = match_browser_name(app_id)
    {
        return name.into();
    }
    let trimmed = app_id.trim();
    if trimmed.is_empty() {
        return "Unknown app".into();
    }
    let base = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    let cleaned = match base.split_once('!') {
        Some((pkg, entry)) => {
            let entry_clean = entry.trim();
            if entry_clean.is_empty()
                || entry_clean.eq_ignore_ascii_case("app")
                || entry_clean.eq_ignore_ascii_case("application")
            {
                strip_package_hash(pkg)
            } else {
                entry_clean
            }
        }
        None => strip_package_hash(base),
    };
    let no_ext = if cleaned.len() > 4 && cleaned[cleaned.len() - 4..].eq_ignore_ascii_case(".exe") {
        &cleaned[..cleaned.len() - 4]
    } else {
        cleaned
    };
    let result = no_ext.trim();
    if result.is_empty() {
        "Unknown app".into()
    } else {
        result.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerFilter {
    pub mode: PlayerFilterMode,
    pub disabled_curated_players: Vec<String>,
    pub preferred_players: Vec<String>,
    pub ignore_browsers: bool,
}

impl Default for PlayerFilter {
    fn default() -> Self {
        Self {
            mode: PlayerFilterMode::Curated,
            disabled_curated_players: Vec::new(),
            preferred_players: Vec::new(),
            ignore_browsers: true,
        }
    }
}

impl PlayerFilter {
    pub fn from_system(system: &SystemSettings) -> Self {
        Self {
            mode: system.player_filter_mode,
            disabled_curated_players: system.disabled_curated_players.clone(),
            preferred_players: system.preferred_players.clone(),
            ignore_browsers: system.ignore_browsers,
        }
    }

    pub fn allows(&self, app_id: &str) -> bool {
        let browser = is_browser_app(app_id);
        let in_custom = self
            .preferred_players
            .iter()
            .any(|p| matches_custom(app_id, p));
        match self.mode {
            PlayerFilterMode::Curated => {
                if browser {
                    !self.ignore_browsers || in_custom
                } else {
                    in_custom
                        || match_curated_player(app_id).is_some_and(|c| {
                            !self
                                .disabled_curated_players
                                .iter()
                                .any(|d| d.eq_ignore_ascii_case(c.id))
                        })
                }
            }
            PlayerFilterMode::All => {
                if self.ignore_browsers && browser {
                    return false;
                }
                if self.preferred_players.is_empty() {
                    true
                } else {
                    in_custom
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_players_match_real_aumids_and_avoid_vlc_false_positives() {
        let cases = [
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "spotify"),
            ("Spotify.exe", "spotify"),
            ("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", "apple_music"),
            ("TIDALMusic.TIDAL", "tidal"),
            ("AmazonMusic.exe", "amazon_music"),
            ("Qobuz.exe", "qobuz"),
            ("Deezer.exe", "deezer"),
            ("AppleInc.iTunes_nzyj5cx40ttqa!iTunes", "itunes"),
            (
                "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
                "windows_media_player",
            ),
            ("foobar2000.exe", "foobar2000"),
            ("MusicBee.exe", "musicbee"),
            ("C:\\Program Files\\VideoLAN\\VLC\\vlc.exe", "vlc"),
            ("vlc", "vlc"),
            ("VideoLAN.VLC_0123456789abc!App", "vlc"),
            ("AIMP.exe", "aimp"),
            ("MediaMonkey.exe", "mediamonkey"),
            ("Winamp.exe", "winamp"),
            ("sh.cider.Cider", "cider"),
            ("th-ch.youtube-music", "youtube_music_desktop"),
            ("ytmdesktop.exe", "youtube_music_desktop"),
        ];
        for (app_id, expected_id) in cases {
            let matched = match_curated_player(app_id)
                .unwrap_or_else(|| panic!("expected curated match for {app_id}"));
            assert_eq!(matched.id, expected_id, "for {app_id}");
        }
        assert!(match_curated_player("myvlcplayer.exe").is_none());
        assert!(match_curated_player("campaign.exe").is_none());
        assert!(match_curated_player("aimpoints.exe").is_none());
        assert!(match_curated_player("chrome.exe").is_none());
        assert!(match_curated_player("msedge.exe").is_none());
    }

    #[test]
    fn filter_defaults_allow_curated_music_and_block_browsers() {
        let filter = PlayerFilter::from_system(&SystemSettings::default());
        assert!(filter.allows("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        assert!(filter.allows("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App"));
        assert!(filter.allows("foobar2000.exe"));
        assert!(filter.allows("MusicBee.exe"));
        assert!(filter.allows("sh.cider.Cider"));
        assert!(filter.allows("th-ch.youtube-music"));
        assert!(!filter.allows("chrome.exe"));
        assert!(!filter.allows("Microsoft.MicrosoftEdge_8wekyb3d8bbwe!MicrosoftEdge"));
        assert!(!filter.allows("RandomGame.exe"));
        // Hybrid video/audio players stay unchecked by default so videos do not hijack the island.
        assert!(!filter.allows("vlc.exe"));
        assert!(!filter.allows("VideoLAN.VLC_0123456789abc!App"));
        assert!(!filter.allows("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"));
        assert!(!filter.allows("wmplayer.exe"));
    }

    #[test]
    fn filter_honors_browser_toggle_custom_entries_and_disabled_curated() {
        let mut filter = PlayerFilter::from_system(&SystemSettings::default());
        assert!(!filter.allows("vlc.exe"));
        assert!(!filter.allows("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"));
        filter.disabled_curated_players.clear();
        assert!(filter.allows("vlc.exe"));
        assert!(filter.allows("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"));

        filter.disabled_curated_players = vec!["spotify".into()];
        assert!(!filter.allows("Spotify.exe"));
        assert!(filter.allows("MusicBee.exe"));

        filter.ignore_browsers = false;
        assert!(filter.allows("chrome.exe"));

        filter.ignore_browsers = true;
        filter.preferred_players = vec!["chrome.exe".into(), "RandomSynth.exe".into()];
        assert!(filter.allows("chrome.exe"));
        assert!(!filter.allows("firefox.exe"));
        assert!(filter.allows("RandomSynth.exe"));
    }

    #[test]
    fn legacy_all_mode_keeps_original_semantics() {
        let filter = PlayerFilter {
            mode: PlayerFilterMode::All,
            disabled_curated_players: Vec::new(),
            preferred_players: vec!["Spotify".into()],
            ignore_browsers: false,
        };
        assert!(filter.allows("Spotify.exe"));
        assert!(!filter.allows("chrome.exe"));
        assert!(!filter.allows("MusicBee.exe"));

        let open = PlayerFilter {
            mode: PlayerFilterMode::All,
            disabled_curated_players: Vec::new(),
            preferred_players: Vec::new(),
            ignore_browsers: false,
        };
        assert!(open.allows("chrome.exe"));
        assert!(open.allows("Anything.exe"));
    }

    #[test]
    fn friendly_names_clean_curated_browsers_and_raw_ids() {
        assert_eq!(
            friendly_app_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            "Spotify"
        );
        assert_eq!(
            friendly_app_name("Microsoft.MicrosoftEdge_8wekyb3d8bbwe!MicrosoftEdge"),
            "Microsoft Edge"
        );
        assert_eq!(friendly_app_name("308046B0AF4A39CB"), "Firefox");
        assert_eq!(friendly_app_name("OperaSoftware.OperaGXWebBrowser"), "Opera GX");
        assert_eq!(
            friendly_app_name("C:\\Tools\\CoolPlayer.exe"),
            "CoolPlayer"
        );
        assert_eq!(
            friendly_app_name("Vendor.MyAudio_8wekyb3d8bbwe!App"),
            "Vendor.MyAudio"
        );
        assert_eq!(friendly_app_name("   "), "Unknown app");
    }
}
