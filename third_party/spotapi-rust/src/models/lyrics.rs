//! Synced / unsynced lyrics models with millisecond line lookup and LRC formatting.

use crate::errors::{Result, SpotApiError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricSyllable {
    pub start_time_ms: u64,
    pub num_chars: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricLine {
    pub start_time_ms: u64,
    pub words: String,
    pub end_time_ms: Option<u64>,
    pub syllables: Vec<LyricSyllable>,
    pub transliterated_words: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Lyrics {
    pub sync_type: String,
    pub lines: Vec<LyricLine>,
    pub provider: String,
    pub language: String,
    pub is_rtl: bool,
}

fn parse_u64_field(v: Option<&Value>) -> Option<u64> {
    let val = v?;
    if let Some(n) = val.as_u64() {
        return Some(n);
    }
    if let Some(s) = val.as_str() {
        return s.trim().parse::<u64>().ok();
    }
    None
}

impl Lyrics {
    pub fn from_value(body: &Value) -> Result<Self> {
        let root = body.get("lyrics").unwrap_or(body);
        let raw_lines = root
            .get("lines")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Spotify returned no lyrics"))?;

        let mut lines = Vec::with_capacity(raw_lines.len());
        let mut prev_start = 0u64;
        for (i, item) in raw_lines.iter().enumerate() {
            let start = parse_u64_field(item.get("startTimeMs"))
                .ok_or_else(|| SpotApiError::base("Spotify returned an invalid lyric line"))?;
            let end = parse_u64_field(item.get("endTimeMs")).filter(|&e| e > 0);
            let words = item
                .get("words")
                .and_then(Value::as_str)
                .ok_or_else(|| SpotApiError::base("Spotify returned an invalid lyric line"))?
                .to_string();

            if i > 0 && start < prev_start {
                return Err(SpotApiError::base(
                    "Spotify returned lyrics out of timestamp order",
                ));
            }
            prev_start = start;

            let mut syllables = Vec::new();
            if let Some(syls) = item.get("syllables").and_then(Value::as_array) {
                for s in syls {
                    if let (Some(st), Some(nc)) = (
                        parse_u64_field(s.get("startTimeMs")),
                        parse_u64_field(s.get("numChars")),
                    ) {
                        syllables.push(LyricSyllable {
                            start_time_ms: st,
                            num_chars: nc,
                        });
                    }
                }
            }

            let transliterated_words = item
                .get("transliteratedWords")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();

            lines.push(LyricLine {
                start_time_ms: start,
                words,
                end_time_ms: end,
                syllables,
                transliterated_words,
            });
        }

        Ok(Self {
            sync_type: root
                .get("syncType")
                .and_then(Value::as_str)
                .unwrap_or("UNSYNCED")
                .to_string(),
            lines,
            provider: root
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            language: root
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            is_rtl: root
                .get("isRtlLanguage")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    /// Return all active lines at `position_ms` for `LINE_SYNCED` lyrics.
    pub fn at(&self, position_ms: u64) -> Vec<&LyricLine> {
        if self.sync_type != "LINE_SYNCED" || self.lines.is_empty() {
            return Vec::new();
        }
        let end = self
            .lines
            .partition_point(|l| l.start_time_ms <= position_ms);
        if end == 0 {
            return Vec::new();
        }
        let mut start = end - 1;
        let anchor_ts = self.lines[start].start_time_ms;
        while start > 0 && self.lines[start - 1].start_time_ms == anchor_ts {
            start -= 1;
        }
        self.lines[start..end]
            .iter()
            .filter(|l| l.end_time_ms.is_none_or(|e| position_ms < e))
            .collect()
    }

    /// Render lyrics into standard LRC format (`[mm:ss.xx] line`) if synced, or plain text otherwise.
    pub fn to_lrc(&self) -> String {
        let synced = self.sync_type == "LINE_SYNCED";
        let mut out = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            let text = line.words.trim();
            if synced {
                let total_cs = line.start_time_ms / 10;
                let mins = total_cs / 6000;
                let secs = (total_cs % 6000) / 100;
                let cs = total_cs % 100;
                out.push(format!("[{mins:02}:{secs:02}.{cs:02}] {text}"));
            } else if !text.is_empty() {
                out.push(text.to_string());
            }
        }
        out.join("\n")
    }
}
