//! Offline showcase playback (`--demo`) with procedural artwork and word-synced sample lyrics.

use image::{ImageFormat, Rgba, RgbaImage};
use sirenuse_core::model::{
    BgVocal, Line, Lyrics, LyricsSourceInfo, LyricsSyncKind, PlaybackSnapshot, PlaybackStatus,
    Singer, Track, Word,
};
use std::{io::Cursor, time::Duration};

pub struct DemoPlayer {
    tracks: Vec<DemoTrack>,
    index: usize,
    playing: bool,
    position_ms: u64,
}

struct DemoTrack {
    track: Track,
    lyrics: Lyrics,
    art: Vec<u8>,
}

pub enum DemoCommand {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Seek(u64),
}

impl DemoPlayer {
    pub fn new() -> Self {
        let tracks = vec![
            build_aurora(),
            build_velvet(),
            build_harbor(),
        ];
        Self {
            tracks,
            index: 0,
            playing: true,
            position_ms: 4_800,
        }
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        PlaybackSnapshot {
            track: self.current().track.clone(),
            status: if self.playing {
                PlaybackStatus::Playing
            } else {
                PlaybackStatus::Paused
            },
            position_ms: self.position_ms,
            last_updated_unix_ms: 0,
        }
    }

    pub fn lyrics(&self) -> &Lyrics {
        &self.current().lyrics
    }

    pub fn art(&self) -> &[u8] {
        &self.current().art
    }

    pub fn position_ms(&self) -> u64 {
        self.position_ms
    }

    pub fn tick(&mut self, dt: Duration) {
        if !self.playing {
            return;
        }
        let duration = self.current().track.duration_ms.max(1);
        self.position_ms = (self.position_ms + dt.as_millis() as u64) % duration;
    }

    /// Returns `true` when the active track changed.
    pub fn command(&mut self, cmd: DemoCommand) -> bool {
        match cmd {
            DemoCommand::PlayPause => {
                self.playing = !self.playing;
                false
            }
            DemoCommand::Play => {
                self.playing = true;
                false
            }
            DemoCommand::Pause => {
                self.playing = false;
                false
            }
            DemoCommand::Next => {
                self.index = (self.index + 1) % self.tracks.len();
                self.position_ms = 1_200;
                true
            }
            DemoCommand::Previous => {
                self.index = (self.index + self.tracks.len() - 1) % self.tracks.len();
                self.position_ms = 1_200;
                true
            }
            DemoCommand::Seek(pos) => {
                self.position_ms = pos.min(self.current().track.duration_ms);
                false
            }
        }
    }

    /// Smooth synthetic equalizer levels so visuals move even when speakers are muted.
    pub fn bands(&self, active: bool, motion_time: f32) -> [f32; 4] {
        if !active || !self.playing {
            return [0.0; 4];
        }
        let t = motion_time;
        [
            0.36 + 0.24 * (t * 2.1).sin().abs() + 0.12 * (t * 4.7).cos().abs(),
            0.30 + 0.28 * (t * 2.8 + 0.9).sin().abs() + 0.14 * (t * 5.3).sin().abs(),
            0.24 + 0.30 * (t * 3.4 + 1.8).sin().abs() + 0.10 * (t * 6.1).cos().abs(),
            0.18 + 0.26 * (t * 4.1 + 2.6).sin().abs() + 0.10 * (t * 7.2).sin().abs(),
        ]
    }

    fn current(&self) -> &DemoTrack {
        &self.tracks[self.index]
    }
}

fn word_line(
    start_ms: u64,
    end_ms: u64,
    text: &str,
    singer: Singer,
    translated: Option<&str>,
    romanized: Option<&str>,
    bg_text: Option<&str>,
) -> Line {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let count = tokens.len().max(1) as u64;
    let span = end_ms.saturating_sub(start_ms).max(count);
    let words = tokens
        .iter()
        .enumerate()
        .map(|(i, tok)| {
            let t0 = start_ms + span * i as u64 / count;
            let t1 = start_ms + span * (i as u64 + 1) / count;
            let trailing = if i + 1 < tokens.len() { " " } else { "" };
            Word {
                time_ms: t0,
                end_ms: t1,
                text: format!("{tok}{trailing}"),
            }
        })
        .collect();
    let bg = bg_text.map(|b| {
        let bt: Vec<&str> = b.split_whitespace().collect();
        let bc = bt.len().max(1) as u64;
        let bstart = start_ms + span / 3;
        let bspan = end_ms.saturating_sub(bstart).max(bc);
        let bwords = bt
            .iter()
            .enumerate()
            .map(|(i, tok)| Word {
                time_ms: bstart + bspan * i as u64 / bc,
                end_ms: bstart + bspan * (i as u64 + 1) / bc,
                text: format!("{tok}{}", if i + 1 < bt.len() { " " } else { "" }),
            })
            .collect();
        BgVocal {
            text: b.into(),
            words: bwords,
        }
    });
    Line {
        time_ms: start_ms,
        end_ms,
        text: text.into(),
        words,
        bg,
        singer,
        gap: false,
        translated: translated.map(Into::into),
        romanized: romanized.map(Into::into),
    }
}

fn demo_lyrics(lines: Vec<Line>) -> Lyrics {
    Lyrics {
        sync: LyricsSyncKind::Word,
        estimated: false,
        lines,
        source: Some(LyricsSourceInfo {
            provider: "demo".into(),
            imported: false,
        }),
        meta: Default::default(),
    }
}

fn build_aurora() -> DemoTrack {
    let entries = [
        ("Drift across the northern glass", "Déjate llevar por el cristal del norte", Singer::Left, None),
        ("Silver ribbons wake the sky", "Cintas de plata despiertan el cielo", Singer::Left, Some("slowly glowing")),
        ("Every echo turns to light", "Cada eco se vuelve luz", Singer::Right, None),
        ("Holding still while midnight flies", "Quietos mientras vuela la medianoche", Singer::Right, Some("we stay awake")),
        ("Signals humming soft and low", "Señales suaves y profundas", Singer::Left, None),
        ("Colors fold above the bay", "Los colores se pliegan sobre la bahía", Singer::Right, None),
    ];
    let mut lines = Vec::new();
    for cycle in 0..8u64 {
        for (i, &(text, tr, singer, bg)) in entries.iter().enumerate() {
            let start = (cycle * entries.len() as u64 + i as u64) * 3_750;
            lines.push(word_line(start, start + 3_550, text, singer, Some(tr), None, bg));
        }
    }
    DemoTrack {
        track: Track {
            title: "Midnight Aurora".into(),
            artist: "Sirenuse Ensemble".into(),
            album: "Northern Drift".into(),
            duration_ms: 180_000,
            source_app: "SirenuseDemo".into(),
        },
        lyrics: demo_lyrics(lines),
        art: render_cover(CoverTheme::Aurora),
    }
}

fn build_velvet() -> DemoTrack {
    let entries = [
        ("Golden dust along the shore", "Poussière dorée le long du rivage", Singer::Unspecified, None),
        ("Warm horizon fading slow", "L'horizon chaud s'efface doucement", Singer::Unspecified, None),
        ("Spin the record one more time", "Fais tourner le disque encore une fois", Singer::Unspecified, Some("soft vinyl hum")),
        ("Let the amber evening glow", "Laisse briller le soir d'ambre", Singer::Unspecified, None),
    ];
    let mut lines = Vec::new();
    for cycle in 0..10u64 {
        for (i, &(text, tr, singer, bg)) in entries.iter().enumerate() {
            let start = (cycle * entries.len() as u64 + i as u64) * 4_000;
            lines.push(word_line(start, start + 3_750, text, singer, Some(tr), None, bg));
        }
    }
    DemoTrack {
        track: Track {
            title: "Velvet Horizon".into(),
            artist: "Luma & Sol".into(),
            album: "Amber Vinyl".into(),
            duration_ms: 160_000,
            source_app: "SirenuseDemo".into(),
        },
        lyrics: demo_lyrics(lines),
        art: render_cover(CoverTheme::Velvet),
    }
}

fn build_harbor() -> DemoTrack {
    let entries = [
        ("青い雨 ガラスの街", "Aoi ame garasu no machi", "Blue rain across a city of glass"),
        ("ネオンの光 波に揺れる", "Neon no hikari nami ni yureru", "Neon light swaying on the waves"),
        ("静かな夜 君の声", "Shizuka na yoru kimi no koe", "Your voice in the quiet night"),
        ("朝まで続く このメロディ", "Asa made tsuzuku kono merodi", "This melody plays until morning"),
    ];
    let mut lines = Vec::new();
    for cycle in 0..10u64 {
        for (i, &(text, rom, tr)) in entries.iter().enumerate() {
            let start = (cycle * entries.len() as u64 + i as u64) * 4_250;
            lines.push(word_line(start, start + 3_950, text, Singer::Unspecified, Some(tr), Some(rom), None));
        }
    }
    DemoTrack {
        track: Track {
            title: "Glass Harbor".into(),
            artist: "Kira Haze".into(),
            album: "Neon Rain".into(),
            duration_ms: 170_000,
            source_app: "SirenuseDemo".into(),
        },
        lyrics: demo_lyrics(lines),
        art: render_cover(CoverTheme::Harbor),
    }
}

#[derive(Clone, Copy)]
enum CoverTheme {
    Aurora,
    Velvet,
    Harbor,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn mix(base: [f32; 3], top: [f32; 3], alpha: f32) -> [f32; 3] {
    let a = alpha.clamp(0.0, 1.0);
    [
        lerp(base[0], top[0], a),
        lerp(base[1], top[1], a),
        lerp(base[2], top[2], a),
    ]
}

fn glow(x: f32, y: f32, cx: f32, cy: f32, radius: f32) -> f32 {
    let d = (x - cx).hypot(y - cy) / radius;
    (-d * d * 2.4).exp()
}

fn render_cover(theme: CoverTheme) -> Vec<u8> {
    let size = 512u32;
    let mut img = RgbaImage::new(size, size);
    for y in 0..size {
        let ny = y as f32 / (size - 1) as f32;
        for x in 0..size {
            let nx = x as f32 / (size - 1) as f32;
            let mut rgb = match theme {
                CoverTheme::Aurora => {
                    let sky = mix([0.04, 0.06, 0.14], [0.10, 0.13, 0.28], ny);
                    let wave_y = 0.42 + 0.12 * (nx * 4.2 + 0.4).sin() + 0.06 * (nx * 8.0).cos();
                    let ribbon1 = (-((ny - wave_y) * 5.8).powi(2)).exp();
                    let wave_y2 = 0.30 + 0.09 * (nx * 3.5 - 0.8).cos();
                    let ribbon2 = (-((ny - wave_y2) * 6.5).powi(2)).exp();
                    let c = mix(sky, [0.16, 0.88, 0.78], ribbon1 * 0.72);
                    let c = mix(c, [0.58, 0.34, 0.96], ribbon2 * 0.65);
                    let c = mix(c, [0.78, 0.95, 1.0], glow(nx, ny, 0.68, 0.24, 0.26) * 0.35);
                    let ridge = 0.76 + 0.07 * (nx * 6.0).sin() + 0.03 * (nx * 14.0).cos();
                    if ny > ridge {
                        mix(c, [0.02, 0.03, 0.08], 0.92)
                    } else {
                        c
                    }
                }
                CoverTheme::Velvet => {
                    let top = mix([0.11, 0.06, 0.16], [0.68, 0.23, 0.36], (ny * 1.45).clamp(0.0, 1.0));
                    let sky = mix(top, [0.97, 0.64, 0.35], ((ny - 0.25) * 1.8).clamp(0.0, 1.0));
                    let sun_d = (nx - 0.5).hypot(ny - 0.58);
                    let halo = glow(nx, ny, 0.5, 0.58, 0.38);
                    let mut c = mix(sky, [1.0, 0.86, 0.58], halo * 0.62);
                    if sun_d < 0.17 {
                        c = mix(c, [1.0, 0.92, 0.72], 0.92);
                    }
                    let horizon = 0.73 + 0.04 * (nx * 5.0 + 1.2).sin();
                    if ny > horizon {
                        let water = mix([0.14, 0.07, 0.18], [0.85, 0.42, 0.34], halo * 0.55);
                        let ripple = 0.5 + 0.5 * (ny * 95.0 + (nx - 0.5).abs() * 12.0).sin();
                        mix(water, [1.0, 0.76, 0.46], ripple * 0.18 * (1.0 - (nx - 0.5).abs() * 2.0).max(0.0))
                    } else {
                        c
                    }
                }
                CoverTheme::Harbor => {
                    let base = mix([0.03, 0.08, 0.15], [0.06, 0.20, 0.27], ny);
                    let c = mix(base, [0.98, 0.26, 0.64], glow(nx, ny, 0.28, 0.38, 0.34) * 0.78);
                    let c = mix(c, [0.16, 0.82, 0.96], glow(nx, ny, 0.74, 0.34, 0.36) * 0.78);
                    let c = mix(c, [0.46, 0.32, 0.98], glow(nx, ny, 0.52, 0.68, 0.38) * 0.46);
                    if ny > 0.62 {
                        let refl = 0.5 + 0.5 * (ny * 82.0 + nx * 8.0).sin();
                        mix(c, [0.18, 0.85, 0.96], refl * 0.12)
                    } else {
                        c
                    }
                }
            };
            // Subtle vignette keeps edges rich without washing out bright album colors.
            let v = 1.0 - 0.24 * ((nx - 0.5).hypot(ny - 0.5) * 1.35).powi(2);
            rgb = rgb.map(|ch| (ch * v).clamp(0.0, 1.0));
            img.put_pixel(
                x,
                y,
                Rgba([
                    (rgb[0] * 255.0) as u8,
                    (rgb[1] * 255.0) as u8,
                    (rgb[2] * 255.0) as u8,
                    255,
                ]),
            );
        }
    }
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).expect("encode demo cover PNG");
    out.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_tracks_have_valid_png_art_word_lyrics_and_controls() {
        let mut p = DemoPlayer::new();
        assert_eq!(p.snapshot().status, PlaybackStatus::Playing);
        assert!(p.position_ms() > 0);
        assert!(image::load_from_memory(p.art()).is_ok());
        assert_eq!(p.lyrics().sync, LyricsSyncKind::Word);
        assert!(p.lyrics().lines.iter().any(|l| l.translated.is_some()));

        assert!(!p.command(DemoCommand::Pause));
        assert_eq!(p.snapshot().status, PlaybackStatus::Paused);
        let frozen = p.position_ms();
        p.tick(Duration::from_secs(2));
        assert_eq!(p.position_ms(), frozen);
        assert_eq!(p.bands(true, 1.0), [0.0; 4]);

        assert!(p.command(DemoCommand::Next));
        assert_eq!(p.snapshot().track.title, "Velvet Horizon");
        assert!(image::load_from_memory(p.art()).is_ok());

        assert!(p.command(DemoCommand::Next));
        assert_eq!(p.snapshot().track.title, "Glass Harbor");
        assert!(p.lyrics().lines.iter().all(|l| l.romanized.is_some() && l.translated.is_some()));
        assert!(image::load_from_memory(p.art()).is_ok());

        assert!(!p.command(DemoCommand::Seek(999_999)));
        assert_eq!(p.position_ms(), p.snapshot().track.duration_ms);
        assert!(p.command(DemoCommand::Previous));
        assert_eq!(p.snapshot().track.title, "Velvet Horizon");
    }
}
