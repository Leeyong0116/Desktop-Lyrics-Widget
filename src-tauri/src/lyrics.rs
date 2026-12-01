use crate::store::{load_lyrics_cache, save_lyrics_cache, CachedLyricsEntry};
use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const USER_AGENT: &str = "SpotifyLiquidLyricsWidget/1.0.0 (Rust Tauri Desktop Widget)";
const MAX_CACHE_ENTRIES: usize = 250;

const DEMO_LRC: &str = r#"[00:00.20] ♪  Liquid Glass Lyrics Preview  ♪
[00:03.40] Built natively in Rust — featherlight & instant
[00:07.80] Translucent light refracting across your desktop
[00:12.40] Play any song in Spotify to sync automatically
[00:17.10] Watch each lyric glide into focus right on beat
[00:21.80] Switch between Mini Pill, Sing-Along, and Full View
[00:26.60] Lock click-through mode so clicks pass right underneath
[00:31.50] Drag anywhere on screen and pin it above every app
[00:36.40] Click any lyric line to seek straight to that moment
[00:41.20] Fine-tune timing with instant millisecond offset controls
[00:46.20] Ambient colors breathe gently from your album artwork
[00:51.40] Zero API keys, zero setup — 100% local & effortless
[00:56.80] Ready whenever your music begins... ♪"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub time_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub sub_text: Option<String>,
    pub words: Option<Vec<LyricWord>>,
    pub is_interlude: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsPayload {
    pub status: String,
    pub synced: bool,
    pub instrumental: bool,
    pub source: String,
    pub track_title: String,
    pub track_artist: String,
    pub track_duration_ms: u64,
    pub offset_ms: i64,
    pub lines: Vec<LyricLine>,
}

impl Default for LyricsPayload {
    fn default() -> Self {
        Self {
            status: "idle".to_string(),
            synced: false,
            instrumental: false,
            source: String::new(),
            track_title: String::new(),
            track_artist: String::new(),
            track_duration_ms: 0,
            offset_ms: 0,
            lines: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct LrclibRecord {
    pub track_name: Option<String>,
    pub name: Option<String>,
    pub artist_name: Option<String>,
    pub duration: Option<f64>,
    pub instrumental: Option<bool>,
    pub synced_lyrics: Option<String>,
    pub plain_lyrics: Option<String>,
}

static RE_FEAT_PAREN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s*\((?:feat\.?|ft\.?|with)\s+[^)]+\)").unwrap());
static RE_BRACKET_META: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\s*\[(?:feat\.?|ft\.?|with|official|lyrics?|audio|video)[^\]]*\]").unwrap()
});
static RE_DASH_META: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)\s*-\s*(?:remaster(?:ed)?(?:\s+\d{4})?|live(?:\s+[^-]+)?|radio\s+edit|single\s+version|mono|stereo|deluxe(?:\s+edition)?|from\s+"[^"]+"|bonus\s+track).*$"#).unwrap()
});
static RE_PAREN_META: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\s*\((?:remaster(?:ed)?(?:\s+\d{4})?|deluxe[^)]*|anniversary[^)]*|single\s+version|radio\s+edit)\)").unwrap()
});
static RE_ARTIST_SPLIT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i),|;|/|\s+feat\.?\s+|\s+ft\.?\s+|\s+with\s+").unwrap());
static RE_OFFSET_TAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^\[\s*offset\s*:\s*([+-]?\d+)\s*\]$").unwrap());
static RE_TIME_TAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]").unwrap());
static RE_WORD_TAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"<(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?>([^<]*)").unwrap());
static RE_WORD_STRIP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"<\d{1,3}:\d{2}(?:[.:]\d{1,3})?>").unwrap());

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn clean_track_title(title: &str) -> String {
    let s = RE_FEAT_PAREN.replace_all(title, "");
    let s = RE_BRACKET_META.replace_all(&s, "");
    let s = RE_DASH_META.replace_all(&s, "");
    let s = RE_PAREN_META.replace_all(&s, "");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn extract_primary_artist(artist: &str) -> String {
    RE_ARTIST_SPLIT
        .split(artist)
        .next()
        .unwrap_or(artist)
        .trim()
        .to_string()
}

pub fn normalize_key(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_frac_ms(frac: Option<&str>) -> i64 {
    match frac {
        Some(f) if f.len() == 1 => f.parse::<i64>().unwrap_or(0) * 100,
        Some(f) if f.len() == 2 => f.parse::<i64>().unwrap_or(0) * 10,
        Some(f) if f.len() >= 3 => f[..3].parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

pub fn parse_lrc(lrc_text: &str) -> Vec<LyricLine> {
    let mut global_offset_ms: i64 = 0;

    struct RawItem {
        time_ms: u64,
        text: String,
        words: Option<Vec<LyricWord>>,
    }

    let mut raw_entries: Vec<RawItem> = Vec::new();

    for line in lrc_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if let Some(cap) = RE_OFFSET_TAG.captures(trimmed) {
            if let Ok(v) = cap[1].parse::<i64>() {
                global_offset_ms = v;
            }
            continue;
        }

        let mut timestamps: Vec<i64> = Vec::new();
        for cap in RE_TIME_TAG.captures_iter(trimmed) {
            let mins = cap[1].parse::<i64>().unwrap_or(0);
            let secs = cap[2].parse::<i64>().unwrap_or(0);
            let ms = parse_frac_ms(cap.get(3).map(|m| m.as_str()));
            timestamps.push(mins * 60_000 + secs * 1_000 + ms);
        }

        if timestamps.is_empty() {
            continue;
        }

        let mut content = RE_TIME_TAG.replace_all(trimmed, "").trim().to_string();
        let mut words: Vec<LyricWord> = Vec::new();

        if content.contains('<') && RE_WORD_STRIP.is_match(&content) {
            for wcap in RE_WORD_TAG.captures_iter(&content) {
                let wmin = wcap[1].parse::<i64>().unwrap_or(0);
                let wsec = wcap[2].parse::<i64>().unwrap_or(0);
                let wms = parse_frac_ms(wcap.get(3).map(|m| m.as_str()));
                let wtext = wcap[4].to_string();
                if !wtext.is_empty() {
                    let adj = (wmin * 60_000 + wsec * 1_000 + wms - global_offset_ms).max(0) as u64;
                    words.push(LyricWord {
                        time_ms: adj,
                        text: wtext,
                    });
                }
            }
            content = RE_WORD_STRIP.replace_all(&content, "").trim().to_string();
        }

        for ts in timestamps {
            let adjusted = (ts - global_offset_ms).max(0) as u64;
            raw_entries.push(RawItem {
                time_ms: adjusted,
                text: content.clone(),
                words: if words.is_empty() {
                    None
                } else {
                    Some(words.clone())
                },
            });
        }
    }

    raw_entries.sort_by_key(|e| e.time_ms);

    struct MergedItem {
        time_ms: u64,
        text: String,
        sub_text: Option<String>,
        words: Option<Vec<LyricWord>>,
        phrase_end_ms: Option<u64>,
    }

    let mut merged: Vec<MergedItem> = Vec::new();
    for item in raw_entries {
        if item.text.is_empty() {
            if let Some(last) = merged.last_mut() {
                if last.phrase_end_ms.is_none() {
                    last.phrase_end_ms = Some(item.time_ms);
                }
            }
            continue;
        }

        if let Some(prev) = merged.last_mut() {
            let diff = prev.time_ms.abs_diff(item.time_ms);
            if diff <= 40 && prev.sub_text.is_none() && prev.text != item.text {
                prev.sub_text = Some(item.text);
                continue;
            } else if prev.time_ms == item.time_ms && prev.text == item.text {
                continue;
            }
        }

        merged.push(MergedItem {
            time_ms: item.time_ms,
            text: item.text,
            sub_text: None,
            words: item.words,
            phrase_end_ms: None,
        });
    }

    let mut final_lines: Vec<LyricLine> = Vec::new();
    if let Some(first) = merged.first() {
        if first.time_ms >= 6_500 {
            final_lines.push(LyricLine {
                time_ms: 0,
                end_ms: first.time_ms,
                text: "♪   •   •   ♪".to_string(),
                sub_text: None,
                words: None,
                is_interlude: true,
            });
        }
    }

    for i in 0..merged.len() {
        let cur = &merged[i];
        let next_start = merged
            .get(i + 1)
            .map(|n| n.time_ms)
            .unwrap_or(cur.time_ms + 5_000);
        let natural_end = cur
            .phrase_end_ms
            .map(|pe| pe.min(next_start))
            .unwrap_or(next_start);

        final_lines.push(LyricLine {
            time_ms: cur.time_ms,
            end_ms: natural_end.max(cur.time_ms + 400),
            text: cur.text.clone(),
            sub_text: cur.sub_text.clone(),
            words: cur.words.clone(),
            is_interlude: false,
        });

        if let (Some(pe), Some(next)) = (cur.phrase_end_ms, merged.get(i + 1)) {
            if next.time_ms.saturating_sub(pe) >= 12_000 {
                final_lines.push(LyricLine {
                    time_ms: pe,
                    end_ms: next.time_ms,
                    text: "♪   •   •   ♪".to_string(),
                    sub_text: None,
                    words: None,
                    is_interlude: true,
                });
            }
        }
    }

    final_lines
}

fn parse_plain_lyrics(plain: &str, duration_ms: u64) -> Vec<LyricLine> {
    let raw: Vec<&str> = plain
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if raw.is_empty() {
        return Vec::new();
    }
    let total_ms = if duration_ms > 15_000 {
        (duration_ms as f64) * 0.92
    } else {
        (raw.len() as f64) * 4_000.0
    };
    let step = total_ms / (raw.len() as f64);

    raw.into_iter()
        .enumerate()
        .map(|(i, t)| LyricLine {
            time_ms: ((i as f64) * step).round() as u64,
            end_ms: (((i + 1) as f64) * step).round() as u64,
            text: t.to_string(),
            sub_text: None,
            words: None,
            is_interlude: false,
        })
        .collect()
}

pub struct LyricsService {
    client: Client,
    cache: Mutex<crate::store::LyricsDiskCache>,
}

impl LyricsService {
    pub fn new() -> Self {
        let client = Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_millis(6500))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            client,
            cache: Mutex::new(load_lyrics_cache()),
        }
    }

    fn cache_key(artist: &str, title: &str) -> String {
        format!("{}::{}", normalize_key(artist), normalize_key(title))
    }

    pub async fn get_lyrics(
        &self,
        title: &str,
        artist: &str,
        album: &str,
        duration_ms: u64,
        is_demo: bool,
        offset_ms: i64,
        force_refresh: bool,
    ) -> LyricsPayload {
        if is_demo {
            return LyricsPayload {
                status: "synced".to_string(),
                synced: true,
                instrumental: false,
                source: "Built-in Demo".to_string(),
                track_title: title.to_string(),
                track_artist: artist.to_string(),
                track_duration_ms: 64_000,
                offset_ms,
                lines: parse_lrc(DEMO_LRC),
            };
        }

        if title.trim().is_empty() {
            return LyricsPayload::default();
        }

        let key = Self::cache_key(artist, title);
        if !force_refresh {
            let cached_opt = {
                let mut guard = self.cache.lock().unwrap();
                if let Some(entry) = guard.entries.get_mut(&key) {
                    entry.last_used = now_unix_secs();
                    Some(entry.clone())
                } else {
                    None
                }
            };
            if let Some(entry) = cached_opt {
                return Self::hydrate(&entry, title, artist, duration_ms, offset_ms);
            }
        }

        let duration_sec = if duration_ms > 0 {
            (duration_ms + 500) / 1_000
        } else {
            0
        };
        let cleaned_title = clean_track_title(title);
        let primary_artist = extract_primary_artist(artist);

        let mut best: Option<LrclibRecord> = None;

        // Stage 1: Exact /api/get
        if !artist.is_empty() && !title.is_empty() {
            best = self
                .try_exact_get(title, artist, album, duration_sec)
                .await;
        }

        // Stage 2: Exact /api/get with cleaned title & primary artist
        let has_synced = best
            .as_ref()
            .and_then(|b| b.synced_lyrics.as_ref())
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        if !has_synced && (cleaned_title != title || primary_artist != artist) {
            let t = if cleaned_title.is_empty() {
                title
            } else {
                &cleaned_title
            };
            let a = if primary_artist.is_empty() {
                artist
            } else {
                &primary_artist
            };
            if let Some(alt) = self.try_exact_get(t, a, "", duration_sec).await {
                if alt.synced_lyrics.is_some() || best.is_none() {
                    best = Some(alt);
                }
            }
        }

        // Stage 3: /api/search by track_name + artist_name
        let has_synced = best
            .as_ref()
            .and_then(|b| b.synced_lyrics.as_ref())
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        if !has_synced {
            let t = if cleaned_title.is_empty() {
                title
            } else {
                &cleaned_title
            };
            let a = if primary_artist.is_empty() {
                artist
            } else {
                &primary_artist
            };
            let list = self
                .search_lrclib(&[("track_name", t), ("artist_name", a)])
                .await;
            if let Some(picked) = Self::pick_best_candidate(
                &list,
                title,
                &cleaned_title,
                artist,
                &primary_artist,
                duration_sec,
                false,
            ) {
                if picked.synced_lyrics.is_some() || best.is_none() {
                    best = Some(picked);
                }
            }
        }

        // Stage 4: Broad full-text search ?q=
        let has_synced = best
            .as_ref()
            .and_then(|b| b.synced_lyrics.as_ref())
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        if !has_synced {
            let q = format!(
                "{} {}",
                if primary_artist.is_empty() {
                    artist
                } else {
                    &primary_artist
                },
                if cleaned_title.is_empty() {
                    title
                } else {
                    &cleaned_title
                }
            )
            .trim()
            .to_string();
            let list = self.search_lrclib(&[("q", &q)]).await;
            if let Some(picked) = Self::pick_best_candidate(
                &list,
                title,
                &cleaned_title,
                artist,
                &primary_artist,
                duration_sec,
                false,
            ) {
                if picked.synced_lyrics.is_some() || best.is_none() {
                    best = Some(picked);
                }
            }
        }

        // Stage 5: Title-only strict-duration fallback for localized artist names
        if best.is_none() && cleaned_title.chars().count() >= 3 {
            let list = self.search_lrclib(&[("track_name", &cleaned_title)]).await;
            best = Self::pick_best_candidate(
                &list,
                title,
                &cleaned_title,
                artist,
                &primary_artist,
                duration_sec,
                true,
            );
        }

        let Some(record) = best else {
            return LyricsPayload {
                status: "not-found".to_string(),
                synced: false,
                instrumental: false,
                source: "LRCLIB".to_string(),
                track_title: title.to_string(),
                track_artist: artist.to_string(),
                track_duration_ms: duration_ms,
                offset_ms,
                lines: Vec::new(),
            };
        };

        let stored = CachedLyricsEntry {
            track_name: record
                .track_name
                .or(record.name)
                .unwrap_or_else(|| title.to_string()),
            artist_name: record.artist_name.unwrap_or_else(|| artist.to_string()),
            duration_sec: record
                .duration
                .map(|d| d.round() as u64)
                .unwrap_or(duration_sec),
            instrumental: record.instrumental.unwrap_or(false),
            synced_lyrics: record.synced_lyrics.filter(|s| !s.trim().is_empty()),
            plain_lyrics: record.plain_lyrics.filter(|s| !s.trim().is_empty()),
            last_used: now_unix_secs(),
        };

        {
            let mut guard = self.cache.lock().unwrap();
            guard.entries.insert(key, stored.clone());
            if guard.entries.len() > MAX_CACHE_ENTRIES {
                let mut by_age: Vec<(String, u64)> = guard
                    .entries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.last_used))
                    .collect();
                by_age.sort_by_key(|(_, ts)| *ts);
                let remove_n = guard.entries.len() - MAX_CACHE_ENTRIES;
                for (k, _) in by_age.into_iter().take(remove_n) {
                    guard.entries.remove(&k);
                }
            }
            save_lyrics_cache(&guard);
        }

        Self::hydrate(&stored, title, artist, duration_ms, offset_ms)
    }

    fn hydrate(
        record: &CachedLyricsEntry,
        title: &str,
        artist: &str,
        fallback_dur_ms: u64,
        offset_ms: i64,
    ) -> LyricsPayload {
        let track_duration_ms = if record.duration_sec > 0 {
            record.duration_sec * 1_000
        } else {
            fallback_dur_ms
        };

        if record.instrumental && record.synced_lyrics.is_none() && record.plain_lyrics.is_none() {
            return LyricsPayload {
                status: "instrumental".to_string(),
                synced: false,
                instrumental: true,
                source: "LRCLIB".to_string(),
                track_title: title.to_string(),
                track_artist: artist.to_string(),
                track_duration_ms,
                offset_ms,
                lines: vec![LyricLine {
                    time_ms: 0,
                    end_ms: track_duration_ms.max(60_000),
                    text: "♪  Instrumental Track  ♪".to_string(),
                    sub_text: None,
                    words: None,
                    is_interlude: true,
                }],
            };
        }

        if let Some(ref lrc) = record.synced_lyrics {
            let parsed = parse_lrc(lrc);
            if !parsed.is_empty() {
                return LyricsPayload {
                    status: "synced".to_string(),
                    synced: true,
                    instrumental: false,
                    source: "LRCLIB".to_string(),
                    track_title: title.to_string(),
                    track_artist: artist.to_string(),
                    track_duration_ms,
                    offset_ms,
                    lines: parsed,
                };
            }
        }

        if let Some(ref plain) = record.plain_lyrics {
            let parsed = parse_plain_lyrics(plain, track_duration_ms);
            if !parsed.is_empty() {
                return LyricsPayload {
                    status: "plain".to_string(),
                    synced: false,
                    instrumental: false,
                    source: "LRCLIB (Unsynced)".to_string(),
                    track_title: title.to_string(),
                    track_artist: artist.to_string(),
                    track_duration_ms,
                    offset_ms,
                    lines: parsed,
                };
            }
        }

        LyricsPayload {
            status: "not-found".to_string(),
            synced: false,
            instrumental: false,
            source: "LRCLIB".to_string(),
            track_title: title.to_string(),
            track_artist: artist.to_string(),
            track_duration_ms,
            offset_ms,
            lines: Vec::new(),
        }
    }

    async fn try_exact_get(
        &self,
        track_name: &str,
        artist_name: &str,
        album_name: &str,
        duration_sec: u64,
    ) -> Option<LrclibRecord> {
        let mut params: Vec<(&str, String)> = vec![
            ("track_name", track_name.to_string()),
            ("artist_name", artist_name.to_string()),
        ];
        if !album_name.is_empty() {
            params.push(("album_name", album_name.to_string()));
        }
        if duration_sec > 0 {
            params.push(("duration", duration_sec.to_string()));
        }

        let resp = self
            .client
            .get("https://lrclib.net/api/get")
            .query(&params)
            .send()
            .await
            .ok()?;

        if !resp.status().is_success() {
            return None;
        }
        let rec: LrclibRecord = resp.json().await.ok()?;
        if rec.synced_lyrics.is_some()
            || rec.plain_lyrics.is_some()
            || rec.instrumental.unwrap_or(false)
        {
            Some(rec)
        } else {
            None
        }
    }

    async fn search_lrclib(&self, params: &[(&str, &str)]) -> Vec<LrclibRecord> {
        let filtered: Vec<(&str, &str)> = params
            .iter()
            .copied()
            .filter(|(_, v)| !v.trim().is_empty())
            .collect();
        if filtered.is_empty() {
            return Vec::new();
        }

        let Ok(resp) = self
            .client
            .get("https://lrclib.net/api/search")
            .query(&filtered)
            .send()
            .await
        else {
            return Vec::new();
        };

        if !resp.status().is_success() {
            return Vec::new();
        }
        resp.json::<Vec<LrclibRecord>>().await.unwrap_or_default()
    }

    fn pick_best_candidate(
        candidates: &[LrclibRecord],
        raw_title: &str,
        clean_title: &str,
        raw_artist: &str,
        primary_artist: &str,
        duration_sec: u64,
        strict_duration: bool,
    ) -> Option<LrclibRecord> {
        let norm_raw_title = normalize_key(raw_title);
        let norm_clean_title = normalize_key(clean_title);
        let norm_raw_artist = normalize_key(raw_artist);
        let norm_primary_artist = normalize_key(primary_artist);

        let mut best: Option<LrclibRecord> = None;
        let mut best_score: i64 = i64::MIN;

        for c in candidates {
            let has_synced = c
                .synced_lyrics
                .as_ref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let has_plain = c
                .plain_lyrics
                .as_ref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let is_inst = c.instrumental.unwrap_or(false);
            if !has_synced && !has_plain && !is_inst {
                continue;
            }

            let raw_ctitle = c
                .track_name
                .as_deref()
                .or(c.name.as_deref())
                .unwrap_or("");
            let c_title = normalize_key(raw_ctitle);
            let c_clean_title = normalize_key(&clean_track_title(raw_ctitle));
            let c_artist = normalize_key(c.artist_name.as_deref().unwrap_or(""));

            let mut score: i64 = 0;
            if has_synced {
                score += 120;
            } else if has_plain {
                score += 25;
            } else {
                score += 5;
            }

            if c_title == norm_raw_title
                || c_title == norm_clean_title
                || c_clean_title == norm_clean_title
            {
                score += 70;
            } else if (!norm_clean_title.is_empty() && c_title.contains(&norm_clean_title))
                || (!c_clean_title.is_empty() && norm_clean_title.contains(&c_clean_title))
            {
                score += 40;
            } else {
                score -= 45;
            }

            if !norm_primary_artist.is_empty() {
                if c_artist == norm_raw_artist || c_artist == norm_primary_artist {
                    score += 65;
                } else if !c_artist.is_empty()
                    && (c_artist.contains(&norm_primary_artist)
                        || norm_primary_artist.contains(&c_artist))
                {
                    score += 45;
                } else {
                    score -= if strict_duration { 80 } else { 30 };
                }
            }

            let c_dur = c.duration.unwrap_or(0.0).round() as u64;
            if duration_sec > 0 && c_dur > 0 {
                let diff = duration_sec.abs_diff(c_dur);
                if diff <= 2 {
                    score += 55;
                } else if diff <= 5 {
                    score += 35;
                } else if diff <= 12 {
                    score += 10;
                } else {
                    score -= ((diff as i64) * 2).min(80);
                }
            } else if strict_duration {
                score -= 40;
            }

            if score > best_score {
                best_score = score;
                best = Some(c.clone());
            }
        }

        if best_score >= 40 {
            best
        } else {
            None
        }
    }
}
