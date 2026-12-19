//! Lazy second-line enrichment with bounded memory and disk caches.
use crate::{cache::hash, romanize::romanize_line};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sirenuse_core::{model::Lyrics, settings::SecondLineMode, store};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    time::Duration,
};

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    key: String,
    lines: Vec<Option<String>>,
}
pub struct SecondLineCache {
    dir: PathBuf,
    client: reqwest::Client,
    memory: tokio::sync::Mutex<VecDeque<Entry>>,
}
fn comparable(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
fn base(s: &str) -> &str {
    s.split(['-', '_']).next().unwrap_or_default()
}

pub fn parse_dict_response(value: &Value, count: usize) -> Option<Vec<(String, String)>> {
    let values = value.as_array()?;
    let single;
    let rows = if count == 1 && values.first().is_some_and(Value::is_string) {
        single = vec![value.clone()];
        &single
    } else {
        values
    };
    if rows.len() != count {
        return None;
    }
    rows.iter()
        .map(|row| {
            Some((
                row.get(0)?.as_str()?.into(),
                row.get(1).and_then(Value::as_str).unwrap_or_default().into(),
            ))
        })
        .collect()
}
impl SecondLineCache {
    pub fn new(dir: PathBuf) -> Result<Self, reqwest::Error> {
        Ok(Self {
            dir,
            client: reqwest::Client::builder()
                .user_agent("Sirenuse/0.1.0")
                .timeout(Duration::from_secs(7))
                .build()?,
            memory: tokio::sync::Mutex::default(),
        })
    }
    pub async fn apply(&self, lyrics: &mut Lyrics, mode: SecondLineMode, target: &str) -> Result<(), String> {
        if !matches!(mode, SecondLineMode::Romanization | SecondLineMode::Translation) {
            return Ok(());
        }
        let texts: Vec<_> = lyrics
            .lines
            .iter()
            .map(|l| if l.gap { "" } else { l.text.as_str() })
            .collect();
        let key = format!("{mode:?}:{target}:{}", texts.join("\n"));
        let path = self.dir.join(format!("{:016x}.json", hash(&key)));
        let mut memory = self.memory.lock().await;
        let cached = memory
            .iter()
            .position(|e| e.key == key)
            .and_then(|i| memory.remove(i))
            .or_else(|| store::read_json::<Entry>(&path).filter(|e| e.key == key && e.lines.len() == texts.len()));
        let entry = if let Some(entry) = cached {
            entry
        } else {
            let lines = if mode == SecondLineMode::Romanization {
                texts.iter().map(|s| romanize_line(s)).collect()
            } else {
                self.translate(&texts, target).await?
            };
            let entry = Entry { key, lines };
            store::write_json_atomic(&path, &entry).map_err(|e| e.to_string())?;
            entry
        };
        for (line, text) in lyrics.lines.iter_mut().zip(&entry.lines) {
            match mode {
                SecondLineMode::Romanization => line.romanized = text.clone(),
                SecondLineMode::Translation => line.translated = text.clone(),
                _ => {}
            }
        }
        memory.push_back(entry);
        while memory.len() > 60 {
            memory.pop_front();
        }
        if let Ok(files) = std::fs::read_dir(&self.dir) {
            let mut files: Vec<_> = files
                .flatten()
                .filter(|f| f.path().extension().is_some_and(|s| s == "json"))
                .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
                .collect();
            files.sort_by_key(|v| v.0);
            let count = files.len().saturating_sub(60);
            for (_, path) in files.into_iter().take(count) {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    }
    async fn translate(&self, texts: &[&str], target: &str) -> Result<Vec<Option<String>>, String> {
        let mut unique = Vec::new();
        for text in texts {
            if !text.trim().is_empty() && !unique.contains(text) {
                unique.push(*text);
            }
        }
        let mut translated = HashMap::new();
        let mut start = 0;
        while start < unique.len() {
            let mut end = start;
            let mut chars = 0;
            while end < unique.len() {
                let len = unique[end].chars().count();
                if len > 3500 {
                    return Err("Lyric line exceeds translation limit".into());
                }
                if chars + len > 3500 {
                    break;
                }
                chars += len;
                end += 1;
            }
            let params: Vec<_> = unique[start..end].iter().map(|s| ("q", *s)).collect();
            let response = self
                .client
                .post("https://clients5.google.com/translate_a/t")
                .query(&[("client", "dict-chrome-ex"), ("sl", "auto"), ("tl", target)])
                .form(&params)
                .send()
                .await
                .map_err(|_| "Translation request failed".to_string())?;
            if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
                return Err("Translation rate limit reached. Try again later.".into());
            }
            if !response.status().is_success() {
                return Err(format!("Translation HTTP {}", response.status()));
            }
            let value: Value = response
                .json()
                .await
                .map_err(|_| "Invalid translation response".to_string())?;
            let rows = parse_dict_response(&value, end - start).ok_or("Translation response line count mismatch")?;
            for (text, (result, language)) in unique[start..end].iter().zip(rows) {
                let show =
                    !base(&language).eq_ignore_ascii_case(base(target)) && comparable(text) != comparable(&result);
                translated.insert(*text, show.then_some(result));
            }
            start = end;
        }
        Ok(texts.iter().map(|s| translated.get(s).cloned().flatten()).collect())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dictionary_response_shapes() {
        assert_eq!(
            parse_dict_response(&serde_json::json!(["hello", "vi"]), 1),
            Some(vec![("hello".into(), "vi".into())])
        );
        assert!(parse_dict_response(&serde_json::json!([["hi", "en"]]), 2).is_none());
    }
}
