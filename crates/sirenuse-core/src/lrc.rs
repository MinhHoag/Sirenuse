//! Panic-safe LRC parsing and shared timing post-processing.
use crate::model::{GapMarker, Line, Lyrics, LyricsSyncKind, Singer, Word};
use regex::Regex;
use std::sync::LazyLock;

static TIME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?>").unwrap());
static META: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\[(ti|ar|al|au|by|offset|length|re|ve|tool|la|lang|id|#)\s*:(.*)\]$").unwrap());
static VOICE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^v(\d+):\s*").unwrap());
static TOKENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\S+\s*").unwrap());
static PAUSE_AFTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("[,.;:!?…\u{2014}–、。，！？][\"'”’)\\]]*\\s*$").unwrap());
static SILENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^aeiouyl]e$|[^aeiouyslcgzxh]es$|[^aeiouytd]ed$").unwrap());
static VOWEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("[aeiouyàáâãäåæèéêëìíîïòóôõöøœùúûüýÿāēīōūăąęěőűαεηιουωάέήίόύώаеёиоуыэюяіїє]+").unwrap()
});

fn tag_ms(c: &regex::Captures<'_>) -> Option<u64> {
    let minutes = c.get(1)?.as_str().parse::<u64>().ok()?;
    let seconds = c.get(2)?.as_str().parse::<u64>().ok()?;
    let fraction = c.get(3).map(|s| s.as_str()).unwrap_or("");
    let millis = fraction.parse::<u64>().unwrap_or(0)
        * match fraction.len() {
            1 => 100,
            2 => 10,
            _ => 1,
        };
    Some(minutes * 60000 + seconds * 1000 + millis)
}

pub fn voice_to_singer(n: u64) -> Singer {
    match n {
        1000.. => Singer::Group,
        1.. if n % 2 == 1 => Singer::Left,
        1.. => Singer::Right,
        _ => Singer::Unspecified,
    }
}

fn strip_voice(text: &str) -> (Singer, &str) {
    if let Some(c) = VOICE.captures(text) {
        let end = c.get(0).map_or(0, |m| m.end());
        (
            voice_to_singer(c[1].parse().unwrap_or(0)),
            text.get(end..).unwrap_or_default(),
        )
    } else {
        (Singer::Unspecified, text)
    }
}

pub fn parse_plain(input: &str) -> Lyrics {
    let mut lyrics = Lyrics::default();
    for raw in input.lines() {
        let text = raw.trim();
        if let Some(c) = META.captures(text) {
            lyrics.meta.insert(c[1].to_lowercase(), c[2].trim().into());
            continue;
        }
        let (singer, text) = strip_voice(text);
        let gap = GapMarker::is_marker_text(text);
        if gap && lyrics.lines.last().is_none_or(|l| l.gap) {
            continue;
        }
        lyrics.lines.push(Line {
            text: text.into(),
            singer,
            gap,
            ..Line::default()
        });
    }
    while lyrics.lines.last().is_some_and(|l| l.gap) {
        lyrics.lines.pop();
    }
    lyrics
}

pub fn looks_synced(input: &str) -> bool {
    input.lines().any(|line| TIME.is_match(line.trim_start()))
}

pub fn parse_lrc(input: &str, duration_ms: u64) -> Lyrics {
    if !looks_synced(input) {
        return parse_plain(input);
    }
    let mut lyrics = Lyrics {
        sync: LyricsSyncKind::Line,
        ..Lyrics::default()
    };
    let mut offset = 0i64;
    for raw in input.lines() {
        let mut rest = raw.trim_start();
        if let Some(c) = META.captures(rest) {
            lyrics.meta.insert(c[1].to_lowercase(), c[2].trim().into());
            if c[1].eq_ignore_ascii_case("offset") {
                offset = c[2].trim().parse().unwrap_or(0);
            }
            continue;
        }
        let mut times = Vec::new();
        while let Some(c) = TIME.captures(rest) {
            if let Some(ms) = tag_ms(&c) {
                times.push(ms);
            }
            rest = rest.get(c.get(0).map_or(rest.len(), |m| m.end())..).unwrap_or_default();
        }
        let Some(&first) = times.first() else {
            continue;
        };
        let (singer, body) = strip_voice(rest);
        let tags: Vec<_> = WORD.captures_iter(body).collect();
        let mut words: Vec<Word> = Vec::new();
        for (i, c) in tags.iter().enumerate() {
            let Some(tag) = c.get(0) else {
                continue;
            };
            let end = tags.get(i + 1).and_then(|c| c.get(0)).map_or(body.len(), |m| m.start());
            let text = body.get(tag.end()..end).unwrap_or_default();
            let Some(time_ms) = tag_ms(c) else {
                continue;
            };
            if text.is_empty() {
                if let Some(w) = words.last_mut() {
                    w.end_ms = time_ms.max(w.time_ms);
                }
                continue;
            }
            let prefix = if i == 0 {
                body.get(..tag.start()).unwrap_or_default()
            } else {
                ""
            };
            words.push(Word {
                time_ms,
                end_ms: 0,
                text: format!("{prefix}{text}"),
            });
        }
        let text = if words.is_empty() {
            body.to_string()
        } else {
            words.iter().map(|w| w.text.as_str()).collect::<String>().trim().into()
        };
        for time in times {
            let shifted = words
                .iter()
                .cloned()
                .map(|mut w| {
                    let shift = |v: u64| v.saturating_add(time).saturating_sub(first);
                    w.time_ms = shift(w.time_ms);
                    if w.end_ms > 0 {
                        w.end_ms = shift(w.end_ms);
                    }
                    w
                })
                .collect();
            lyrics.lines.push(Line {
                time_ms: time,
                text: text.clone(),
                singer,
                words: shifted,
                ..Line::default()
            });
        }
    }
    let apply_offset = |ms: u64| -> u64 { (i128::from(ms) - i128::from(offset)).clamp(0, i128::from(u64::MAX)) as u64 };
    for line in &mut lyrics.lines {
        line.time_ms = apply_offset(line.time_ms);
        for word in &mut line.words {
            word.time_ms = apply_offset(word.time_ms);
            if word.end_ms > 0 {
                word.end_ms = apply_offset(word.end_ms);
            }
        }
    }
    finalize_synced(lyrics, duration_ms)
}

pub(crate) fn fill_ends(words: &mut [Word], line_end: u64) {
    for i in 0..words.len() {
        let next = words.get(i + 1).map_or(line_end, |w| w.time_ms);
        if words[i].end_ms == 0 {
            words[i].end_ms = next;
        }
        words[i].end_ms = words[i].end_ms.max(words[i].time_ms);
    }
}

fn trim_words(words: &mut Vec<Word>) {
    for word in words.iter_mut() {
        word.text = word.text.trim_start().into();
        if !word.text.is_empty() {
            break;
        }
    }
    for word in words.iter_mut().rev() {
        word.text.truncate(word.text.trim_end().len());
        if !word.text.is_empty() {
            break;
        }
    }
    words.retain(|w| !w.text.is_empty());
}

pub fn finalize_synced(mut lyrics: Lyrics, duration_ms: u64) -> Lyrics {
    for line in &mut lyrics.lines {
        line.text = line.text.trim().to_string();
        if line.text.is_empty() {
            if let Some(bg) = line.bg.take() {
                line.text = bg.text;
                line.words = bg.words;
            }
        }
        trim_words(&mut line.words);
        if let Some(bg) = &mut line.bg {
            trim_words(&mut bg.words);
        }
        line.gap = GapMarker::is_marker_text(&line.text);
        if line.gap {
            line.text.clear();
            line.words.clear();
            line.bg = None;
            line.singer = Singer::Unspecified;
        }
    }
    lyrics.lines.sort_by_key(|l| l.time_ms);
    lyrics.lines.dedup_by(|b, a| a.time_ms == b.time_ms && a.text == b.text);
    let mut list: Vec<Line> = Vec::new();
    for line in lyrics.lines {
        if line.gap && list.last().is_some_and(|l| l.gap) {
            continue;
        }
        list.push(line);
    }
    list = list
        .iter()
        .enumerate()
        .filter(|(i, line)| {
            !line.gap
                || list
                    .get(i + 1)
                    .is_some_and(|next| next.time_ms.saturating_sub(line.time_ms) >= GapMarker::MIN_GAP_MS)
        })
        .map(|(_, line)| line.clone())
        .collect();
    if let Some(first) = list.first() {
        if !first.gap && first.time_ms > GapMarker::INTRO_MS {
            list.insert(0, Line::gap(0, first.time_ms));
        }
    }
    let mut timed = Vec::with_capacity(list.len());
    let mut lines = list.into_iter().peekable();
    let mut gap_start = 0;
    while let Some(mut line) = lines.next() {
        let next = lines.peek();
        if line.end_ms <= line.time_ms {
            line.end_ms = next.map_or(duration_ms.max(line.time_ms.saturating_add(5000)), |l| l.time_ms);
        }
        fill_ends(&mut line.words, line.end_ms);
        if let Some(bg) = &mut line.bg {
            fill_ends(&mut bg.words, line.end_ms);
        }
        // Overlapping duet lines remain active until both singers finish.
        gap_start = gap_start.max(line.end_ms);
        let gap_end = next.map_or(duration_ms, |next| next.time_ms);
        let gap = !line.gap && !next.is_some_and(|next| next.gap)
            && gap_end.saturating_sub(gap_start) >= GapMarker::MIN_GAP_MS;
        timed.push(line);
        if gap {
            timed.push(Line::gap(gap_start, gap_end));
        }
    }
    lyrics.sync = if timed.iter().any(|l| !l.words.is_empty()) {
        LyricsSyncKind::Word
    } else {
        LyricsSyncKind::Line
    };
    lyrics.lines = timed;
    lyrics
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}')
}

pub fn syllables(word: &str) -> usize {
    let clean: String = word
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '\'')
        .collect();
    let cjk = clean
        .chars()
        .filter(|&c| is_cjk(c) && !"ぁぃぅぇぉゃゅょっゎァィゥェォャュョッヮ".contains(c))
        .count();
    if clean.is_empty() {
        return 0;
    }
    let rest: String = clean.chars().filter(|c| !is_cjk(*c)).collect();
    let mut runs = VOWEL.find_iter(&rest).count();
    if runs > 1 && rest.chars().all(|c| c.is_ascii_lowercase() || c == '\'') && SILENT.is_match(&rest) {
        runs -= 1;
    }
    (cjk + runs + clean.chars().filter(char::is_ascii_digit).count()).max(1)
}

fn estimate_tokens(text: &str) -> Vec<String> {
    if text.trim().chars().any(char::is_whitespace) {
        TOKENS.find_iter(text).map(|m| m.as_str().into()).collect()
    } else if text
        .chars()
        .any(|c| is_cjk(c) && !('\u{ac00}'..='\u{d7af}').contains(&c))
    {
        text.chars().map(|c| c.to_string()).collect()
    } else {
        vec![text.into()]
    }
}

pub fn estimate_words(lyrics: &Lyrics) -> Lyrics {
    if lyrics.sync != LyricsSyncKind::Line {
        return lyrics.clone();
    }
    let mut out = lyrics.clone();
    let mut rates: Vec<f64> = out
        .lines
        .iter()
        .filter(|l| !l.gap)
        .filter_map(|l| {
            let count: f64 = estimate_tokens(&l.text)
                .iter()
                .map(|s| (syllables(s) as f64).max(0.5))
                .sum();
            (count >= 3.0).then_some(l.end_ms.saturating_sub(l.time_ms) as f64 / count.max(1.0))
        })
        .collect();
    rates.sort_by(f64::total_cmp);
    let rate = if rates.len() < 3 {
        300.0
    } else {
        rates[rates.len() * 3 / 10].clamp(130.0, 650.0)
    };
    for line in &mut out.lines {
        if line.gap || line.text.is_empty() {
            continue;
        }
        let tokens = estimate_tokens(&line.text);
        let mut weights: Vec<f64> = tokens.iter().map(|s| (syllables(s) as f64).max(0.5)).collect();
        let mut pauses = vec![0.0; tokens.len()];
        for i in 0..tokens.len().saturating_sub(1) {
            if PAUSE_AFTER.is_match(&tokens[i]) {
                pauses[i] = 0.6;
            }
        }
        let last = weights.len().saturating_sub(1);
        if let Some(w) = weights.last_mut() {
            *w += if last > 0 { 1.0 } else { 0.5 };
        }
        let units = weights.iter().sum::<f64>() + pauses.iter().sum::<f64>();
        let span = (units * rate * 1.1).min(line.end_ms.saturating_sub(line.time_ms) as f64 * 0.94);
        let mut cursor = line.time_ms as f64;
        for (i, text) in tokens.into_iter().enumerate() {
            let end = cursor + weights[i] / units * span;
            line.words.push(Word {
                time_ms: cursor.round() as u64,
                end_ms: end.round() as u64,
                text,
            });
            cursor = end + pauses[i] / units * span;
        }
    }
    out.estimated = true;
    out.sync = LyricsSyncKind::Word;
    out
}

pub fn loop_seek_target(lines: &[Line], pos: u64, duration: u64) -> Option<u64> {
    let index = lines.partition_point(|l| l.time_ms <= pos).checked_sub(1)?;
    let current = (0..=index).rev().find(|&i| !lines[i].gap)?;
    let next = lines.get(current + 1).map_or(duration, |l| l.time_ms);
    (pos >= next.saturating_sub(40)).then_some(lines[current].time_ms)
}

fn lrc_time(ms: u64) -> String {
    let cs = ms.saturating_add(5) / 10;
    format!("{:02}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}
pub fn to_lrc(lyrics: &Lyrics) -> String {
    lyrics
        .lines
        .iter()
        .map(|l| {
            if lyrics.sync == LyricsSyncKind::Plain {
                return l.text.clone();
            }
            let prefix = match l.singer {
                Singer::Left => "v1: ",
                Singer::Right => "v2: ",
                Singer::Group => "v1000: ",
                _ => "",
            };
            let text = if l.words.is_empty() {
                l.text.clone()
            } else {
                let mut text = l
                    .words
                    .iter()
                    .map(|w| format!("<{}>{}", lrc_time(w.time_ms), w.text))
                    .collect::<String>();
                if let Some(last) = l.words.last() {
                    text.push_str(&format!("<{}>", lrc_time(last.end_ms)));
                }
                text
            };
            format!("[{}]{prefix}{text}", lrc_time(l.time_ms))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn lrc_file_name(artist: &str, title: &str) -> String {
    let clean = |s: &str| {
        s.chars()
            .filter(|c| !"\\/:*?\"<>|".contains(*c))
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let parts: Vec<_> = [clean(artist), clean(title)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        "lyrics.lrc".into()
    } else {
        format!("{}.lrc", parts.join(" - "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timestamp_offset_and_multitag_vectors() {
        let l = parse_lrc("[00:01.5]a\n[00:02.25]b\n[00:03.125]c\n[00:04]d\n[00:05:50]e", 10000);
        assert_eq!(
            l.lines.iter().map(|l| l.time_ms).collect::<Vec<_>>(),
            [1500, 2250, 3125, 4000, 5500]
        );
        assert_eq!(parse_lrc("[offset:+500]\n[00:02.00]x", 4000).lines[0].time_ms, 1500);
        assert_eq!(parse_lrc("[offset:-250]\n[00:02.00]x", 4000).lines[0].time_ms, 2250);
        let l = parse_lrc("[00:10.00][00:30.00]chorus\n[00:20.00]verse", 40000);
        assert_eq!(
            l.lines
                .iter()
                .filter(|l| !l.gap)
                .map(|l| (l.time_ms, l.text.as_str()))
                .collect::<Vec<_>>(),
            [(10000, "chorus"), (20000, "verse"), (30000, "chorus")]
        );
    }
    #[test]
    fn gap_and_enhanced_vectors() {
        let l = parse_lrc("[00:10.00]a\n[00:12.00]\n[00:13.00]b\n[00:20.00]\n[00:30.00]c", 40000);
        assert_eq!(
            l.lines
                .iter()
                .map(|l| if l.gap {
                    format!("gap@{}", l.time_ms)
                } else {
                    l.text.clone()
                })
                .collect::<Vec<_>>(),
            ["gap@0", "a", "b", "gap@20000", "c"]
        );
        let l = parse_lrc(
            "[00:01.00]<00:01.00>Hello <00:01.50>big <00:02.00>world<00:02.80>",
            4000,
        );
        assert_eq!(
            l.lines[0]
                .words
                .iter()
                .map(|w| (w.time_ms, w.end_ms, w.text.as_str()))
                .collect::<Vec<_>>(),
            [(1000, 1500, "Hello "), (1500, 2000, "big "), (2000, 2800, "world")]
        );
        let multi = parse_lrc("[00:01][00:11]<00:01>Hi <00:02>you<00:03>", 15000);
        assert_eq!(multi.lines[1].words[0].time_ms, 11000);
    }
    #[test]
    fn plain_duet_and_export_vectors() {
        assert_eq!(
            parse_plain("[Chorus: Someone]\nla la").lines[0].text,
            "[Chorus: Someone]"
        );
        let l = parse_plain("\n\nv1: Hello\nv2: Hi\nv1000: Together\nunmarked\n\n");
        assert_eq!(
            l.lines.iter().map(|l| l.singer).collect::<Vec<_>>(),
            [Singer::Left, Singer::Right, Singer::Group, Singer::Unspecified]
        );
        let l = Lyrics {
            sync: LyricsSyncKind::Line,
            lines: vec![Line {
                time_ms: 59999,
                text: "x".into(),
                ..Line::default()
            }],
            ..Lyrics::default()
        };
        assert_eq!(to_lrc(&l), "[01:00.00]x");
        assert_eq!(lrc_file_name("AC/DC", "Back\\In \"Black\""), "ACDC - BackIn Black.lrc");
    }
    #[test]
    fn estimation_and_syllable_vectors() {
        for (s, n) in [
            ("love", 1),
            ("moved", 1),
            ("wanted", 2),
            ("beautiful,", 3),
            ("little", 2),
            ("corazón", 3),
            ("любовь", 2),
            ("사랑해", 3),
            ("きょう", 2),
            ("hmm", 1),
        ] {
            assert_eq!(syllables(s), n, "{s}");
        }
        let l = parse_lrc("[00:01]Hello, beautiful world\n[00:05]you", 10000);
        let e = estimate_words(&l);
        assert_eq!(e.sync, LyricsSyncKind::Word);
        assert!(e.estimated);
        assert_eq!(e.quality(), 2);
        assert_eq!(e.lines[0].words[0].text, "Hello, ");
        assert!(e.lines[0].words[0].end_ms < e.lines[0].words[1].time_ms);
        assert!(e.lines[0].words.last().unwrap().end_ms <= 5000);
    }
    #[test]
    fn loop_seek_vector() {
        let lines = vec![
            Line {
                text: "a".into(),
                ..Line::default()
            },
            Line {
                time_ms: 1000,
                text: "b".into(),
                ..Line::default()
            },
            Line::gap(2000, 3000),
            Line {
                time_ms: 3000,
                text: "c".into(),
                ..Line::default()
            },
        ];
        for (pos, target) in [(500, None), (990, Some(0)), (2500, Some(1000)), (3970, Some(3000))] {
            assert_eq!(loop_seek_target(&lines, pos, 4000), target);
        }
    }
    #[test]
    fn consecutive_gaps_and_last_word_whitespace() {
        let l = parse_lrc("[00:01]a\n[00:02]\n[00:03]\n[00:07]b\n[00:09]", 12000);
        assert_eq!(
            l.lines.iter().filter(|l| l.gap).map(|l| l.time_ms).collect::<Vec<_>>(),
            [2000]
        );
        assert_eq!(l.lines[0].end_ms, 2000);
        let l = parse_lrc("[00:01]<00:01>  Hello <00:02>world  ", 5000);
        assert_eq!(l.lines[0].words[0].text, "Hello ");
        assert_eq!(l.lines[0].words[1].text, "world");
        let l = parse_lrc("[offset:9223372036854775807]\n[00:01]<00:01>x", 0);
        assert_eq!(l.lines[0].time_ms, 0);
    }
}
