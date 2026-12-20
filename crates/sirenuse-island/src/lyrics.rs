//! Timing and animation math shared by native lyric surfaces.
use sirenuse_core::{
    model::{Lyrics, LyricsSyncKind},
    settings::{SecondLineMode, Settings, WordAnimation},
};

pub fn prepared(lyrics: &Lyrics, settings: &Settings) -> Lyrics {
    if settings.typography.word_by_word && settings.typography.estimate_words {
        let mut prepared = sirenuse_core::lrc::estimate_words(lyrics);
        prepared.sync = lyrics.sync;
        prepared
    } else {
        lyrics.clone()
    }
}
pub fn active(lyrics: &Lyrics, pos: u64) -> Option<usize> {
    (lyrics.sync != LyricsSyncKind::Plain)
        .then(|| lyrics.line_index_at(pos))
        .flatten()
}
pub fn progress(pos: u64, start: u64, end: u64) -> f32 {
    (pos.saturating_sub(start) as f32 / end.saturating_sub(start).max(1) as f32).clamp(0., 1.)
}
pub fn second_line(lyrics: &Lyrics, index: usize, mode: SecondLineMode) -> Option<&str> {
    let line = &lyrics.lines[index];
    match mode {
        SecondLineMode::Off => None,
        SecondLineMode::NextLine => lyrics
            .lines
            .get(index + 1)
            .filter(|l| !l.gap)
            .map(|l| l.text.as_str()),
        SecondLineMode::Translation => line.translated.as_deref(),
        SecondLineMode::Romanization => line.romanized.as_deref(),
    }
}
pub fn pan_target(width: f32, viewport: f32, left: f32, right: f32) -> f32 {
    let margin = (viewport * 0.15).min(32.);
    let anchor = if right - left > viewport - 2. * margin {
        left - margin
    } else {
        (left + right) * 0.5 - viewport * 0.5
    };
    anchor.clamp(0., (width - viewport).max(0.))
}
/// Aurora styles.css, --aur-ease: cubic-bezier(.22,1,.36,1).
/// Solve x(t) first, then evaluate y(t), as a CSS timing function does.
pub fn aurora_ease(x: f32) -> f32 {
    line_ease(x, 0)
}
pub fn line_ease(x: f32, style: u8) -> f32 {
    let (x1, y1, x2, y2) = match style {
        2 => (0.30, 1.12, 0.44, 1.),
        3 => (0.34, 1.56, 0.64, 1.),
        _ => (0.22, 1., 0.36, 1.),
    };
    let x = x.clamp(0., 1.);
    let mut t = x;
    let bezier = |t: f32, a: f32, b: f32| 3. * t * (1. - t) * ((1. - t) * a + t * b) + t * t * t;
    for _ in 0..5 {
        let dx = 3. * (x1 * (1. - t).powi(2) + 2. * (x2 - x1) * t * (1. - t) + (1. - x2) * t * t);
        t = (t - (bezier(t, x1, x2) - x) / dx).clamp(0., 1.);
    }
    bezier(t, y1, y2)
}
pub fn transition(elapsed: f32) -> (f32, f32) {
    (0.46 + 0.54 * aurora_ease(elapsed / 0.24), 0.)
}
pub fn word_ranges(line: &sirenuse_core::model::Line) -> Vec<(u32, u32)> {
    let mut cursor = 0;
    line.words
        .iter()
        .map(|word| {
            let text = word.text.trim();
            let Some(at) = line.text[cursor..].find(text) else {
                return (0, 0);
            };
            let begin = cursor + at;
            cursor = begin + text.len();
            (
                line.text[..begin].encode_utf16().count() as u32,
                text.encode_utf16().count() as u32,
            )
        })
        .collect()
}
#[derive(Clone, Copy, Debug)]
pub struct WordFrame {
    pub fill: f32,
    pub alpha: f32,
    pub x_scale: f32,
    pub y_scale: f32,
    pub y_em: f32,
    pub glow: f32,
    pub edge_em: f32,
}
pub fn word_frame(
    style: WordAnimation,
    p: f32,
    time: f32,
    index: usize,
    count: usize,
    long: bool,
) -> WordFrame {
    let p = p.clamp(0., 1.);
    let e = p * p * (3. - 2. * p);
    let hop = (e * std::f32::consts::PI).sin();
    let mut f = WordFrame {
        fill: p,
        alpha: 1.,
        x_scale: 1.,
        y_scale: 1.,
        y_em: 0.03 - 0.075 * e,
        glow: 0.,
        edge_em: 0.75,
    };
    match style {
        WordAnimation::Fill => {}
        WordAnimation::Glow => {
            let lit = (e * 3.).min(1.);
            f.fill = lit;
            f.y_em = 0.03 - 0.07 * lit;
            f.x_scale = 1. + 0.04 * hop;
            f.y_scale = f.x_scale;
            f.glow = if p > 0. && p < 1. {
                0.32 + 0.30 * hop
            } else {
                0.
            };
        }
        WordAnimation::Pop => {
            let lit = (e * 4.).min(1.);
            f.fill = lit;
            f.y_em = 0.03 - 0.06 * lit - 0.06 * hop;
            f.x_scale = 1. + 0.12 * hop;
            f.y_scale = f.x_scale;
        }
        WordAnimation::Rise => {
            let up = (e * 2.2).min(1.);
            let up_e = 1. - (1. - up).powi(2);
            f.alpha = 0.45 + 0.55 * up_e;
            f.y_em = (1. - up_e) * 0.2 - 0.04;
        }
        WordAnimation::Karaoke => {
            f.y_em = 0.;
            f.edge_em = 0.18;
        }
        WordAnimation::Focus => {
            let lit = (e * 2.2).min(1.);
            f.fill = lit;
            f.alpha = 0.45 + 0.55 * lit;
            f.y_em = 0.03 - 0.05 * lit;
            f.x_scale = 0.965 + 0.035 * lit;
            f.y_scale = f.x_scale;
        }
        WordAnimation::Bounce => {
            let t = (p * 1.8).min(1.);
            let sin = |x: f32| (x.clamp(0., 1.) * std::f32::consts::PI).sin();
            let h1 = sin(t / 0.6);
            let sq = sin((t - 0.52) / 0.2);
            let h2 = sin((t - 0.66) / 0.34);
            let h = if long { 0.28 } else { 0.2 };
            f.fill = (e * 4.).min(1.);
            f.y_em = 0.02 - h1 * h - h2 * h * 0.25;
            f.x_scale = 1. - 0.03 * h1 + 0.07 * sq;
            f.y_scale = 1. + 0.07 * h1 - 0.09 * sq;
        }
        WordAnimation::Wave => {
            let lit = (e * 3.).min(1.);
            f.fill = lit;
            let wx = index as f32 / count.saturating_sub(1).max(1) as f32;
            f.y_em = 0.03 - 0.05 * lit
                + ((time - wx * 2.2) * std::f32::consts::TAU / 2.6).sin() * 0.07 * p;
        }
        WordAnimation::Typewriter => {
            let lit = (p * 3.5).min(1.);
            f.fill = lit;
            f.alpha = 0.16 + 0.84 * lit;
            f.y_em = (1. - lit) * 0.1;
            f.x_scale = 0.92 + 0.08 * lit;
            f.y_scale = f.x_scale;
        }
    }
    f
}
#[cfg(test)]
mod tests {
    use super::*;
    use sirenuse_core::lrc::parse_lrc;
    #[test]
    fn active_line_gap_and_word_boundaries() {
        let l = parse_lrc(
            "[00:04]<00:04>Hello <00:05>world<00:06>\n[00:10]next",
            15000,
        );
        let i = active(&l, 0).unwrap();
        assert!(l.lines[i].gap);
        let i = active(&l, 4500).unwrap();
        assert_eq!(l.lines[i].word_index_at(4500), Some(0));
        assert_eq!(l.lines[i].word_index_at(5000), Some(1));
        assert_eq!(progress(4500, 4000, 5000), 0.5);
        assert!(active(&sirenuse_core::lrc::parse_plain("plain"), 0).is_none());
    }
    #[test]
    fn estimation_toggle_preserves_original() {
        let l = parse_lrc("[00:01]Hello world\n[00:04]next", 8000);
        let mut s = Settings::default();
        assert!(!prepared(&l, &s).lines[0].words.is_empty());
        s.typography.estimate_words = false;
        assert!(prepared(&l, &s).lines[0].words.is_empty());
        s.typography.estimate_words = true;
        s.typography.word_by_word = false;
        assert!(prepared(&l, &s).lines[0].words.is_empty());
        assert!(l.lines[0].words.is_empty());
    }
    #[test]
    fn pan_tracks_and_clamps() {
        assert_eq!(pan_target(100., 300., 20., 50.), 0.);
        assert_eq!(pan_target(1000., 300., 0., 80.), 0.);
        assert_eq!(pan_target(1000., 300., 930., 1000.), 700.);
        assert!(pan_target(1000., 300., 500., 600.) > pan_target(1000., 300., 200., 300.));
    }
    #[test]
    fn aurora_line_ease_is_monotone_and_pill_stays_still() {
        assert_eq!(aurora_ease(0.), 0.);
        assert_eq!(aurora_ease(1.), 1.);
        assert!((aurora_ease(0.5) - 0.961).abs() < 0.01);
        for tick in 0..100 {
            let t = tick as f32 / 100.;
            assert!(transition(t).0 <= transition(t + 0.01).0);
            assert_eq!(transition(t).1, 0.);
        }
    }
    #[test]
    fn canonical_ranges_trim_lrc_and_indented_ttml_boundaries() {
        for l in [
            parse_lrc("[00:01]<00:01>  Hello <00:02>world ", 5000),
            sirenuse_core::formats::parse_ttml(
                r#"<tt><p begin="1s">  <span begin="1s">Hello </span><span begin="2s">world </span></p></tt>"#,
                5000,
            ),
        ] {
            assert_eq!(l.lines[0].text, "Hello world");
            assert_eq!(word_ranges(&l.lines[0]), vec![(0, 5), (6, 5)]);
        }
    }
    #[test]
    fn all_nine_curves_are_finite_and_bounded() {
        for style in [
            WordAnimation::Fill,
            WordAnimation::Glow,
            WordAnimation::Pop,
            WordAnimation::Rise,
            WordAnimation::Karaoke,
            WordAnimation::Focus,
            WordAnimation::Bounce,
            WordAnimation::Wave,
            WordAnimation::Typewriter,
        ] {
            for p in [0., 0.25, 0.5, 0.75, 1.] {
                let f = word_frame(style, p, 123., 2, 4, true);
                for v in [
                    f.fill, f.alpha, f.x_scale, f.y_scale, f.y_em, f.glow, f.edge_em,
                ] {
                    assert!(v.is_finite());
                }
                assert!((0. ..=1.).contains(&f.fill));
                assert!((0. ..=1.).contains(&f.alpha));
                assert!((0.9..=1.13).contains(&f.x_scale));
                assert!((0.9..=1.13).contains(&f.y_scale));
                assert!(f.y_em.abs() < 0.4);
            }
        }
        assert_eq!(
            word_frame(WordAnimation::Karaoke, 0.5, 0., 0, 1, false).y_em,
            0.
        );
    }
}
