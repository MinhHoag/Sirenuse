//! Local kana and Hangul conversion. Kanji and Chinese pass through unchanged.
use std::{collections::HashMap, sync::LazyLock};
static KANA: LazyLock<HashMap<char, &'static str>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for (kana, romaji) in [
        ("あいうえお", "a i u e o"),
        ("かきくけこ", "ka ki ku ke ko"),
        ("さしすせそ", "sa shi su se so"),
        ("たちつてと", "ta chi tsu te to"),
        ("なにぬねの", "na ni nu ne no"),
        ("はひふへほ", "ha hi fu he ho"),
        ("まみむめも", "ma mi mu me mo"),
        ("やゆよ", "ya yu yo"),
        ("らりるれろ", "ra ri ru re ro"),
        ("わをん", "wa o n"),
        ("がぎぐげご", "ga gi gu ge go"),
        ("ざじずぜぞ", "za ji zu ze zo"),
        ("だぢづでど", "da ji zu de do"),
        ("ばびぶべぼ", "ba bi bu be bo"),
        ("ぱぴぷぺぽ", "pa pi pu pe po"),
        ("ぁぃぅぇぉ", "a i u e o"),
        ("ゔ", "vu"),
    ] {
        for (c, r) in kana.chars().zip(romaji.split(' ')) {
            map.insert(c, r);
            if let Some(k) = char::from_u32(c as u32 + 0x60) {
                map.insert(k, r);
            }
        }
    }
    map
});
static YOON: LazyLock<HashMap<String, &'static str>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for (k, r) in [
        ("きゃ", "kya"),
        ("きゅ", "kyu"),
        ("きょ", "kyo"),
        ("しゃ", "sha"),
        ("しゅ", "shu"),
        ("しょ", "sho"),
        ("ちゃ", "cha"),
        ("ちゅ", "chu"),
        ("ちょ", "cho"),
        ("にゃ", "nya"),
        ("にゅ", "nyu"),
        ("にょ", "nyo"),
        ("ひゃ", "hya"),
        ("ひゅ", "hyu"),
        ("ひょ", "hyo"),
        ("みゃ", "mya"),
        ("みゅ", "myu"),
        ("みょ", "myo"),
        ("りゃ", "rya"),
        ("りゅ", "ryu"),
        ("りょ", "ryo"),
        ("ぎゃ", "gya"),
        ("ぎゅ", "gyu"),
        ("ぎょ", "gyo"),
        ("じゃ", "ja"),
        ("じゅ", "ju"),
        ("じょ", "jo"),
        ("ぢゃ", "ja"),
        ("ぢゅ", "ju"),
        ("ぢょ", "jo"),
        ("びゃ", "bya"),
        ("びゅ", "byu"),
        ("びょ", "byo"),
        ("ぴゃ", "pya"),
        ("ぴゅ", "pyu"),
        ("ぴょ", "pyo"),
    ] {
        map.insert(k.into(), r);
        map.insert(k.chars().filter_map(|c| char::from_u32(c as u32 + 0x60)).collect(), r);
    }
    map
});
const INITIAL: [&str; 19] = [
    "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p", "h",
];
const MEDIAL: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi", "yu", "eu",
    "ui", "i",
];
const FINAL: [&str; 28] = [
    "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "l", "l", "m", "p", "p", "t", "t", "ng", "t",
    "t", "k", "t", "p", "h",
];

pub fn romanize_line(text: &str) -> Option<String> {
    let chars: Vec<_> = text.chars().collect();
    let mut out = String::new();
    let mut converted = false;
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        if let Some(next) = chars.get(i + 1) {
            if let Some(r) = YOON.get(&format!("{c}{next}")) {
                out.push_str(r);
                converted = true;
                i += 2;
                continue;
            }
        }
        if matches!(c, 'っ' | 'ッ') {
            if let Some(r) = chars.get(i + 1).and_then(|c| KANA.get(c)) {
                converted = true;
                if r.starts_with("ch") {
                    out.push('t');
                } else if let Some(first) = r.chars().next() {
                    if !"aeioun".contains(first) {
                        out.push(first);
                    }
                }
            }
        } else if let Some(r) = KANA.get(&c) {
            out.push_str(r);
            converted = true;
        } else if c == 'ー' {
            converted = true;
        } else if c == '・' {
            out.push(' ');
        } else if ('\u{ac00}'..='\u{d7a3}').contains(&c) {
            let code = c as usize - 0xac00;
            out.push_str(INITIAL[code / 588]);
            out.push_str(MEDIAL[code % 588 / 28]);
            out.push_str(FINAL[code % 28]);
            converted = true;
        } else {
            out.push(c);
        }
        i += 1;
    }
    converted.then(|| out.split_whitespace().collect::<Vec<_>>().join(" "))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kana_hangul_and_passthrough() {
        assert_eq!(romanize_line("きょう"), Some("kyou".into()));
        assert_eq!(romanize_line("チャット"), Some("chatto".into()));
        assert_eq!(romanize_line("사랑해"), Some("saranghae".into()));
        assert_eq!(romanize_line("English 中文"), None);
    }
}
