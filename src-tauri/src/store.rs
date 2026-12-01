use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetSettings {
    pub mode: String,
    pub always_on_top: bool,
    pub locked: bool,
    pub glass_opacity: f64,
    pub font_scale: f64,
    pub show_translation: bool,
    pub aura_intensity: f64,
    #[serde(default)]
    pub album_bg: bool,
    pub show_in_taskbar: bool,
    pub x: Option<i32>,
    pub y: Option<i32>,
    #[serde(default)]
    pub mode_sizes: HashMap<String, (f64, f64)>,
    #[serde(default)]
    pub song_offsets: HashMap<String, i64>,
}

impl Default for WidgetSettings {
    fn default() -> Self {
        Self {
            mode: "compact".to_string(),
            always_on_top: true,
            locked: false,
            glass_opacity: 0.42,
            font_scale: 1.0,
            show_translation: true,
            aura_intensity: 0.78,
            album_bg: false,
            show_in_taskbar: false,
            x: None,
            y: None,
            mode_sizes: HashMap::new(),
            song_offsets: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedLyricsEntry {
    pub track_name: String,
    pub artist_name: String,
    pub duration_sec: u64,
    pub instrumental: bool,
    pub synced_lyrics: Option<String>,
    pub plain_lyrics: Option<String>,
    pub last_used: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LyricsDiskCache {
    pub entries: HashMap<String, CachedLyricsEntry>,
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    let dir = base.join("com.liquidglass.spotifylyrics");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn load_settings() -> WidgetSettings {
    let path = app_data_dir().join("settings.json");
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<WidgetSettings>(&raw) {
            return parsed;
        }
    }
    WidgetSettings::default()
}

pub fn save_settings(settings: &WidgetSettings) {
    let path = app_data_dir().join("settings.json");
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(path, json);
    }
}

pub fn load_lyrics_cache() -> LyricsDiskCache {
    let path = app_data_dir().join("lyrics-cache.json");
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<LyricsDiskCache>(&raw) {
            return parsed;
        }
    }
    LyricsDiskCache::default()
}

pub fn save_lyrics_cache(cache: &LyricsDiskCache) {
    let path = app_data_dir().join("lyrics-cache.json");
    if let Ok(json) = serde_json::to_string(cache) {
        let _ = fs::write(path, json);
    }
}
