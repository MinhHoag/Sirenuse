//! Provider format adapters. Untrusted payloads produce empty lyrics on failure.
use crate::lrc::{finalize_synced, parse_lrc, parse_plain};
use crate::model::{BgVocal, Line, Lyrics, LyricsSyncKind, Singer, Word};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

static YRC_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(\d+),(\d+)\](.*)$").unwrap());
static YRC_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\((\d+),(\d+),-?\d+\)").unwrap());
static CREDIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:作词|作曲|编曲|监制|.*编写|.*和音|.*制作|.*混音|原唱|翻唱|lrc|publish|vocal|guitar|program|produce|write|mix)\s*[:：]").unwrap()
});
static INSTRUMENTAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"纯音乐\s*[,，]?\s*请欣赏").unwrap());

pub fn parse_clock(value: &str) -> Option<u64> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let (value, factor) = if let Some(v) = value.strip_suffix("ms") {
        (v, 1.0)
    } else {
        (value.strip_suffix('s').unwrap_or(value), 1000.0)
    };
    let mut total = 0.0;
    let parts: Vec<_> = value.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    for part in parts {
        let n: f64 = part.parse().ok()?;
        if !n.is_finite() || n < 0.0 {
            return None;
        }
        total = total * 60.0 + n;
    }
    let ms = total * factor;
    (ms.is_finite() && ms >= 0.0 && ms < u64::MAX as f64).then_some(ms.round() as u64)
}

pub fn is_netease_instrumental(text: &str) -> bool {
    INSTRUMENTAL.is_match(text)
}

pub fn parse_yrc(input: &str, fallback: &str, duration_ms: u64) -> Lyrics {
    let mut lyrics = Lyrics::default();
    for raw in input.lines() {
        let Some(line) = YRC_LINE.captures(raw.trim()) else {
            continue;
        };
        let (Ok(time_ms), Ok(duration)) = (line[1].parse::<u64>(), line[2].parse::<u64>()) else {
            continue;
        };
        let body = &line[3];
        let tags: Vec<_> = YRC_WORD.captures_iter(body).collect();
        let mut words: Vec<Word> = Vec::new();
        for (i, c) in tags.iter().enumerate() {
            let Some(tag) = c.get(0) else {
                continue;
            };
            let end = tags.get(i + 1).and_then(|c| c.get(0)).map_or(body.len(), |m| m.start());
            let text = body.get(tag.end()..end).unwrap_or_default();
            if text.trim().is_empty() {
                if let Some(w) = words.last_mut() {
                    w.text.push_str(text);
                }
                continue;
            }
            let (Ok(t), Ok(d)) = (c[1].parse::<u64>(), c[2].parse::<u64>()) else {
                continue;
            };
            words.push(Word {
                time_ms: t,
                end_ms: t.saturating_add(d),
                text: text.into(),
            });
        }
        let text = words.iter().map(|w| w.text.as_str()).collect::<String>();
        if CREDIT.is_match(text.trim()) {
            continue;
        }
        if !words.is_empty() {
            lyrics.lines.push(Line {
                time_ms,
                end_ms: time_ms.saturating_add(duration),
                text: text.trim().into(),
                words,
                ..Line::default()
            });
        }
    }
    if lyrics.lines.is_empty() {
        parse_netease_lrc(fallback, duration_ms)
    } else {
        finalize_synced(lyrics, duration_ms)
    }
}

pub fn parse_netease_lrc(input: &str, duration_ms: u64) -> Lyrics {
    let cleaned = input
        .lines()
        .filter(|line| {
            let mut body = line.trim_start();
            while body.starts_with('[') {
                let Some((_, rest)) = body.split_once(']') else {
                    break;
                };
                body = rest;
            }
            !CREDIT.is_match(body.trim_start())
        })
        .collect::<Vec<_>>()
        .join("\n");
    parse_lrc(&cleaned, duration_ms)
}

fn attr<'a>(node: roxmltree::Node<'a, 'a>, key: &str) -> Option<&'a str> {
    node.attributes().find(|a| a.name() == key).map(|a| a.value())
}

fn singer_map(ids: &[String], groups: &HashMap<String, bool>) -> HashMap<String, Singer> {
    let mut unique = Vec::new();
    for id in ids {
        if !id.is_empty() && !unique.contains(id) {
            unique.push(id.clone());
        }
    }
    if unique.len() < 2 {
        return HashMap::new();
    }
    let mut person = 0;
    unique
        .into_iter()
        .map(|id| {
            let singer = if groups.get(&id) == Some(&true) {
                Singer::Group
            } else {
                person += 1;
                if person % 2 == 1 { Singer::Left } else { Singer::Right }
            };
            (id, singer)
        })
        .collect()
}

fn trim_bg(bg: &mut BgVocal) {
    bg.text = bg
        .text
        .trim()
        .strip_prefix('(')
        .unwrap_or(bg.text.trim())
        .strip_suffix(')')
        .unwrap_or_else(|| bg.text.trim().strip_prefix('(').unwrap_or(bg.text.trim()))
        .to_string();
    if let Some(first) = bg.words.first_mut() {
        first.text = first.text.trim_start_matches('(').into();
    }
    if let Some(last) = bg.words.last_mut() {
        let trailing = &last.text[last.text.trim_end().len()..];
        let body = last.text.trim_end().trim_end_matches(')');
        last.text = format!("{body}{trailing}");
    }
}

fn xml_segments(p: roxmltree::Node<'_, '_>, end: u64, main: &mut BgVocal, bg: &mut BgVocal) {
    // Iterate instead of recursing so deeply nested untrusted XML cannot exhaust the stack.
    for node in p.descendants().filter(|n| n.is_text()) {
        let parents: Vec<_> = node.ancestors().take_while(|n| *n != p).collect();
        if parents.iter().any(|n| matches!(attr(*n, "role"), Some("x-translation" | "x-roman"))) {
            continue;
        }
        let background = parents.iter().any(|n| attr(*n, "role") == Some("x-bg"));
        let time = parents.iter().find_map(|n| attr(*n, "begin").and_then(parse_clock));
        let end = parents
            .iter()
            .find_map(|n| attr(*n, "end").and_then(parse_clock))
            .unwrap_or(end);
        let text = node.text().unwrap_or_default();
        let bucket = if background { &mut *bg } else { &mut *main };
        let prefix = if bucket.words.is_empty() {
            bucket.text.clone()
        } else {
            String::new()
        };
        bucket.text.push_str(text);
        if text.trim().is_empty() || time.is_none() {
            if let Some(w) = bucket.words.last_mut() {
                w.text.push_str(text);
            }
        } else if let Some(time_ms) = time {
            bucket.words.push(Word {
                time_ms,
                end_ms: end,
                text: format!("{prefix}{text}"),
            });
        }
    }
}

pub fn parse_ttml(input: &str, duration_ms: u64) -> Lyrics {
    let Ok(doc) = roxmltree::Document::parse(input) else {
        return Lyrics::default();
    };
    let ps: Vec<_> = doc.descendants().filter(|n| n.has_tag_name("p")).collect();
    let groups = doc
        .descendants()
        .filter(|n| n.has_tag_name("agent"))
        .filter_map(|n| Some((attr(n, "id")?.to_string(), attr(n, "type") == Some("group"))))
        .collect();
    let ids: Vec<_> = ps
        .iter()
        .map(|n| attr(*n, "agent").unwrap_or_default().into())
        .collect();
    let singers = singer_map(&ids, &groups);
    let mut lyrics = Lyrics::default();
    let mut timed = false;
    for p in ps {
        let time = attr(p, "begin").and_then(parse_clock);
        timed |= time.is_some();
        let end_ms = attr(p, "end").and_then(parse_clock).unwrap_or(0);
        let mut main = BgVocal::default();
        let mut bg = BgVocal::default();
        // Only child spans provide word times; a timed paragraph alone is line sync.
        xml_segments(p, end_ms, &mut main, &mut bg);
        trim_bg(&mut bg);
        lyrics.lines.push(Line {
            time_ms: time.unwrap_or(0),
            end_ms,
            text: main.text.trim().into(),
            words: main.words,
            bg: (!bg.text.is_empty()).then_some(bg),
            singer: singers
                .get(attr(p, "agent").unwrap_or_default())
                .copied()
                .unwrap_or_default(),
            ..Line::default()
        });
    }
    if timed {
        finalize_synced(lyrics, duration_ms)
    } else {
        parse_plain(
            &lyrics
                .lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }
}

fn number(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or_else(|| {
            value
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(0.0)
                .round() as u64
        })
}
fn string(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
fn rows(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn pax_words(value: &Value) -> BgVocal {
    let mut bucket = BgVocal::default();
    for part in rows(value) {
        let mut text = string(&part["text"]).to_string();
        if !part["part"].as_bool().unwrap_or(false) {
            text.push(' ');
        }
        bucket.text.push_str(&text);
        bucket.words.push(Word {
            time_ms: number(&part["timestamp"]),
            end_ms: number(&part["endtime"]),
            text,
        });
    }
    bucket
}

pub fn parse_paxsenix(value: &Value, duration_ms: u64) -> Lyrics {
    let word_synced = matches!(string(&value["type"]).to_lowercase().as_str(), "syllable" | "word");
    let mut lyrics = Lyrics::default();
    for row in rows(&value["content"]) {
        let mut main = pax_words(&row["text"]);
        if row["text"].is_string() {
            main.text = string(&row["text"]).into();
        }
        let mut bg = pax_words(&row["backgroundText"]);
        trim_bg(&mut bg);
        if !word_synced {
            main.words.clear();
            bg.words.clear();
        }
        lyrics.lines.push(Line {
            time_ms: number(&row["timestamp"]),
            end_ms: number(&row["endtime"]),
            text: main.text.trim().into(),
            words: main.words,
            bg: (!bg.text.is_empty()).then_some(bg),
            singer: if row["oppositeTurn"].as_bool() == Some(true) {
                Singer::Right
            } else {
                Singer::Left
            },
            ..Line::default()
        });
    }
    finalize_synced(lyrics, duration_ms)
}

pub fn parse_lyricsplus(value: &Value, duration_ms: u64) -> Lyrics {
    if string(&value["type"]).eq_ignore_ascii_case("none")
        || !rows(&value["lyrics"])
            .iter()
            .any(|r| r["time"].as_f64().is_some_and(|n| n.is_finite() && n >= 0.0))
    {
        return parse_plain(
            &rows(&value["lyrics"])
                .iter()
                .map(|r| string(&r["text"]))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    let ids: Vec<String> = rows(&value["lyrics"])
        .iter()
        .map(|r| string(&r["element"]["singer"]).into())
        .collect();
    let groups = value["metadata"]["agents"]
        .as_object()
        .map(|map| {
            map.iter()
                .map(|(id, v)| (id.clone(), string(&v["type"]) == "group" || string(v) == "group"))
                .collect()
        })
        .unwrap_or_default();
    let singers = singer_map(&ids, &groups);
    let timed = !string(&value["type"]).eq_ignore_ascii_case("none");
    let word_synced = matches!(string(&value["type"]).to_lowercase().as_str(), "word" | "syllable");
    let mut lyrics = Lyrics::default();
    for row in rows(&value["lyrics"]) {
        let time_ms = number(&row["time"]);
        let duration = number(&row["duration"]);
        let mut main = BgVocal::default();
        let mut bg = BgVocal::default();
        for syllable in rows(&row["syllabus"]) {
            let bucket = if syllable["isBackground"].as_bool() == Some(true) {
                &mut bg
            } else {
                &mut main
            };
            let text = string(&syllable["text"]);
            bucket.text.push_str(text);
            let t = number(&syllable["time"]);
            let d = number(&syllable["duration"]);
            bucket.words.push(Word {
                time_ms: t,
                end_ms: if d > 0 { t.saturating_add(d) } else { 0 },
                text: text.into(),
            });
        }
        let text = if main.text.is_empty() {
            string(&row["text"]).to_string()
        } else {
            main.text.trim().into()
        };
        trim_bg(&mut bg);
        if !word_synced {
            main.words.clear();
            bg.words.clear();
        }
        lyrics.lines.push(Line {
            time_ms,
            end_ms: if duration > 0 {
                time_ms.saturating_add(duration)
            } else {
                0
            },
            text,
            words: main.words,
            bg: (!bg.text.is_empty()).then_some(bg),
            singer: singers
                .get(string(&row["element"]["singer"]))
                .copied()
                .unwrap_or_default(),
            ..Line::default()
        });
    }
    if timed {
        finalize_synced(lyrics, duration_ms)
    } else {
        lyrics.sync = LyricsSyncKind::Plain;
        lyrics
    }
}

pub fn parse_unison(value: &Value, duration_ms: u64) -> Lyrics {
    let data = &value["data"];
    let text = string(&data["lyrics"]);
    match string(&data["format"]).to_lowercase().as_str() {
        "ttml" => parse_ttml(text, duration_ms),
        "lrc" => parse_lrc(text, duration_ms),
        "plain" => parse_plain(text),
        _ => Lyrics::default(),
    }
}

pub fn parse_richsync(input: &str, duration_ms: u64) -> Lyrics {
    let value: Value = serde_json::from_str(input).unwrap_or(Value::Null);
    let mut lyrics = Lyrics::default();
    for row in rows(&value) {
        let Some(start) = row["ts"].as_f64().filter(|n| n.is_finite() && *n >= 0.0) else {
            continue;
        };
        let time_ms = (start * 1000.0).round() as u64;
        let end_ms = row["te"]
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map_or(0, |n| (n * 1000.0).round() as u64);
        let mut words: Vec<Word> = Vec::new();
        for part in rows(&row["l"]) {
            let text = string(&part["c"]);
            let offset = part["o"].as_f64().filter(|n| n.is_finite() && *n >= 0.0);
            if offset.is_none() || text.trim().is_empty() {
                if let Some(w) = words.last_mut() {
                    w.text.push_str(text);
                }
                continue;
            }
            words.push(Word {
                time_ms: time_ms.saturating_add((offset.unwrap_or(0.0) * 1000.0).round() as u64),
                end_ms: 0,
                text: text.into(),
            });
        }
        if let Some(w) = words.last_mut() {
            w.end_ms = end_ms;
        }
        lyrics.lines.push(Line {
            time_ms,
            end_ms,
            text: row["x"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| words.iter().map(|w| w.text.as_str()).collect()),
            words,
            ..Line::default()
        });
    }
    finalize_synced(lyrics, duration_ms)
}

pub fn parse_subtitle(input: &str, duration_ms: u64) -> Lyrics {
    if input.trim_start().starts_with('[') && !input.trim_start().starts_with("[{") && crate::lrc::looks_synced(input) {
        return parse_lrc(input, duration_ms);
    }
    let value: Value = serde_json::from_str(input).unwrap_or(Value::Null);
    let mut lyrics = Lyrics::default();
    for row in rows(&value) {
        let Some(t) = row["time"]["total"].as_f64().filter(|n| n.is_finite() && *n >= 0.0) else {
            continue;
        };
        lyrics.lines.push(Line {
            time_ms: (t * 1000.0).round() as u64,
            text: string(&row["text"]).into(),
            ..Line::default()
        });
    }
    finalize_synced(lyrics, duration_ms)
}

pub fn parse_musixmatch(value: &Value, duration_ms: u64) -> Lyrics {
    let calls = &value["macro_calls"];
    let rich = string(&calls["track.richsync.get"]["message"]["body"]["richsync"]["richsync_body"]);
    if calls["track.richsync.get"]["message"]["header"]["status_code"] == 200 {
        let lyrics = parse_richsync(rich, duration_ms);
        if lyrics.quality() > 0 {
            return lyrics;
        }
    }
    for subtitle in rows(&calls["track.subtitles.get"]["message"]["body"]["subtitle_list"]) {
        let lyrics = parse_subtitle(string(&subtitle["subtitle"]["subtitle_body"]), duration_ms);
        if lyrics.quality() > 0 {
            return lyrics;
        }
    }
    let plain = string(&calls["track.lyrics.get"]["message"]["body"]["lyrics"]["lyrics_body"]);
    parse_plain(plain.split("*****").next().unwrap_or_default().trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn musixmatch_falls_back_from_failed_richsync_and_preserves_duet_voices() {
        let body = json!({"macro_calls": {
            "track.richsync.get": {"message": {"header": {"status_code": 404},
                "body": {"richsync": {"richsync_body": "[{\"ts\":1,\"x\":\"wrong\"}]"}}}},
            "track.subtitles.get": {"message": {"body": {"subtitle_list": [
                {"subtitle": {"subtitle_body": "[00:01.00]v1: hello\n[00:02.00]v2: goodbye"}}
            ]}}}
        }});
        let lyrics = parse_musixmatch(&body, 4000);
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].singer, Singer::Left);
        assert_eq!(lyrics.lines[1].singer, Singer::Right);
    }
    #[test]
    fn clocks_and_invalid_times() {
        for (s, ms) in [
            ("00:01.500", 1500),
            ("1:02:03.5", 3723500),
            ("12.25", 12250),
            ("3.5s", 3500),
            ("1250ms", 1250),
        ] {
            assert_eq!(parse_clock(s), Some(ms));
        }
        for s in ["", "-1", "NaN", "inf", "1:-2", "a:b", "1:2:3:4"] {
            assert_eq!(parse_clock(s), None);
        }
    }
    #[test]
    fn yrc_credits_and_spacing() {
        let l = parse_yrc(
            "{\"t\":0,\"c\":[]}\n[0,900](0,900,0)作曲 : someone\n[1000,2000](1000,500,0)Hi (1500,500,0)there",
            "",
            4000,
        );
        assert_eq!(l.lines.len(), 1);
        assert_eq!(
            l.lines[0].words[0],
            Word {
                time_ms: 1000,
                end_ms: 1500,
                text: "Hi ".into()
            }
        );
        assert!(is_netease_instrumental("纯音乐，请欣赏"));
    }
    #[test]
    fn ttml_preserves_silence_and_aligned_words() {
        let l = parse_ttml(r#"<tt><p begin="1s" end="2s">
            <span begin="1s" end="2s">Hello</span><span role="x-translation">Hi</span>
            </p><p begin="10s">Next</p></tt>"#, 12000);
        assert_eq!(l.lines[0].text, "Hello");
        assert_eq!(l.lines[0].words[0].text, "Hello");
        assert_eq!(l.lines[0].end_ms, 2000);
        assert_eq!(l.lines[1], Line::gap(2000, 10000));
    }
    #[test]
    fn ttml_duet_background_and_entities() {
        let l = parse_ttml(
            r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><ttm:agent type="person" xml:id="v2"/><ttm:agent type="person" xml:id="v1"/><ttm:agent type="group" xml:id="v1000"/></head><body><p begin="1s" end="3s" ttm:agent="v2"><span begin="1s" end="2s">Hi</span> <span begin="2s" end="3s">&amp; you</span><span ttm:role="x-bg"><span begin="1s" end="2s">(oh)</span></span></p><p begin="3s" end="4s" ttm:agent="v1">you</p><p begin="4s" end="5s" ttm:agent="v1000">all</p></body></tt>"#,
            6000,
        );
        assert_eq!(l.sync, LyricsSyncKind::Word);
        assert_eq!(l.lines[0].singer, Singer::Left);
        assert_eq!(l.lines[1].singer, Singer::Right);
        assert_eq!(l.lines[2].singer, Singer::Group);
        assert_eq!(l.lines[0].words[0].text, "Hi ");
        assert_eq!(l.lines[0].bg.as_ref().unwrap().text, "oh");
        let single = parse_ttml(
            r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><p begin="1s" ttm:agent="v1">only</p></tt>"#,
            4000,
        );
        assert_eq!(single.lines[0].singer, Singer::Unspecified);
        assert_eq!(
            parse_ttml("<tt><p>hello &amp; world</p></tt>", 0).sync,
            LyricsSyncKind::Plain
        );
    }
    #[test]
    fn json_formats_preserve_syllables_and_background() {
        let pax = parse_paxsenix(
            &json!({"type":"Syllable","content":[{"timestamp":1000,"endtime":3000,"oppositeTurn":true,"text":[{"text":"hel","timestamp":1000,"endtime":1500,"part":true},{"text":"lo","timestamp":1500,"endtime":2000,"part":false}],"backgroundText":[{"text":"(oh)","timestamp":2000,"endtime":3000}]}]}),
            4000,
        );
        assert_eq!(pax.lines[0].words[0].text, "hel");
        assert_eq!(pax.lines[0].words[1].text, "lo");
        assert_eq!(pax.lines[0].singer, Singer::Right);
        let plus = parse_lyricsplus(
            &json!({"type":"Word","lyrics":[{"time":1000,"duration":2000,"text":"I enough","syllabus":[{"time":1000,"duration":500,"text":"I "},{"time":1500,"duration":500,"text":"e"},{"time":2000,"duration":1000,"text":"nough"},{"time":2000,"duration":500,"text":"(oh)","isBackground":true}]}]}),
            4000,
        );
        assert_eq!(plus.lines[0].words[0].text, "I ");
        assert_eq!(plus.lines[0].bg.as_ref().unwrap().text, "oh");
        assert_eq!(
            parse_unison(&json!({"data":{"format":"lrc","lyrics":"[00:01]hi"}}), 4000).sync,
            LyricsSyncKind::Line
        );
        let rich = parse_richsync(
            r#"[{"ts":1,"te":3,"x":"hi you","l":[{"c":"hi","o":0},{"c":" "},{"c":"you","o":1}]}]"#,
            4000,
        );
        assert_eq!(rich.lines[0].words[0].text, "hi ");
        assert_eq!(rich.lines[0].words[1].end_ms, 3000);
        assert_eq!(
            parse_subtitle(r#"[{"time":{"total":1.5},"text":"hello"}]"#, 4000).lines[0].time_ms,
            1500
        );
    }
    #[test]
    fn malformed_payloads_never_panic() {
        let seeds = [
            "",
            "é🎶",
            "[",
            "<p begin='-1'>",
            "[999999999999999999999999,9](0,9,0)a",
            "[00:01]<00:02>é",
            "\0",
            "{\"lyrics\":[null,42]}",
        ];
        for seed in seeds {
            for end in seed.char_indices().map(|(i, _)| i).chain(std::iter::once(seed.len())) {
                let s = &seed[..end];
                let _ = parse_lrc(s, 0);
                let _ = parse_ttml(s, 0);
                let _ = parse_yrc(s, s, 0);
                let _ = parse_richsync(s, 0);
                let _ = parse_subtitle(s, 0);
                let v = serde_json::from_str(s).unwrap_or(Value::Null);
                let _ = parse_paxsenix(&v, 0);
                let _ = parse_lyricsplus(&v, 0);
                let _ = parse_unison(&v, 0);
                let _ = parse_musixmatch(&v, 0);
            }
        }
    }
}
