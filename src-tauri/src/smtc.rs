use base64::Engine;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::PWSTR;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

const FILETIME_UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const DEMO_DURATION_MS: u64 = 64_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaSnapshot {
    pub active: bool,
    pub is_demo: bool,
    pub source: String,
    pub is_spotify: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub thumbnail: Option<String>,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub server_now_ms: u64,
    pub has_timeline: bool,
}

impl Default for MediaSnapshot {
    fn default() -> Self {
        Self {
            active: false,
            is_demo: false,
            source: "none".to_string(),
            is_spotify: false,
            is_playing: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            thumbnail: None,
            duration_ms: 0,
            position_ms: 0,
            server_now_ms: now_ms(),
            has_timeline: false,
        }
    }
}

pub enum MediaCmd {
    PlayPause,
    Next,
    Prev,
    SeekMs(u64),
}

struct InternalMediaState {
    active: bool,
    is_demo: bool,
    source: String,
    is_spotify: bool,
    is_playing: bool,
    title: String,
    artist: String,
    album: String,
    thumbnail: Option<String>,
    duration_ms: u64,
    anchor_pos_ms: u64,
    anchor_wall_ms: u64,
    has_timeline: bool,
    last_track_id: String,
}

impl Default for InternalMediaState {
    fn default() -> Self {
        Self {
            active: false,
            is_demo: false,
            source: "none".to_string(),
            is_spotify: false,
            is_playing: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            thumbnail: None,
            duration_ms: 0,
            anchor_pos_ms: 0,
            anchor_wall_ms: now_ms(),
            has_timeline: false,
            last_track_id: String::new(),
        }
    }
}

impl InternalMediaState {
    fn current_pos_ms(&mut self) -> u64 {
        if !self.active {
            return 0;
        }
        let now = now_ms();
        let mut pos = self.anchor_pos_ms;
        if self.is_playing {
            pos = pos.saturating_add(now.saturating_sub(self.anchor_wall_ms));
        }
        if self.duration_ms > 0 && pos >= self.duration_ms {
            if self.is_demo {
                pos %= self.duration_ms;
                self.anchor_pos_ms = pos;
                self.anchor_wall_ms = now;
            } else {
                pos = self.duration_ms;
            }
        }
        pos
    }

    fn snapshot(&mut self) -> MediaSnapshot {
        let pos = self.current_pos_ms();
        MediaSnapshot {
            active: self.active,
            is_demo: self.is_demo,
            source: self.source.clone(),
            is_spotify: self.is_spotify,
            is_playing: self.is_playing,
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            thumbnail: self.thumbnail.clone(),
            duration_ms: self.duration_ms,
            position_ms: pos,
            server_now_ms: now_ms(),
            has_timeline: self.has_timeline,
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub struct MediaController {
    state: Arc<Mutex<InternalMediaState>>,
    cmd_tx: Sender<MediaCmd>,
}

impl MediaController {
    pub fn start<FTrack, FState>(on_track_change: FTrack, on_state_tick: FState) -> Self
    where
        FTrack: Fn(MediaSnapshot) + Send + Sync + 'static,
        FState: Fn(MediaSnapshot) + Send + Sync + 'static,
    {
        let state = Arc::new(Mutex::new(InternalMediaState::default()));
        let (cmd_tx, cmd_rx) = mpsc::channel::<MediaCmd>();

        let state_clone = Arc::clone(&state);
        let on_track = Arc::new(on_track_change);
        let on_state = Arc::new(on_state_tick);

        thread::spawn(move || {
            smtc_worker_loop(state_clone, cmd_rx, on_track, on_state);
        });

        Self { state, cmd_tx }
    }

    pub fn get_snapshot(&self) -> MediaSnapshot {
        let mut guard = self.state.lock().unwrap();
        guard.snapshot()
    }

    pub fn send_command(&self, raw: &str) -> Option<MediaSnapshot> {
        let trimmed = raw.trim();
        let is_demo = self.state.lock().unwrap().is_demo;

        if is_demo {
            let mut g = self.state.lock().unwrap();
            let now = now_ms();
            let cur_pos = g.current_pos_ms();
            if trimmed == "playpause" {
                g.is_playing = !g.is_playing;
                g.anchor_pos_ms = cur_pos;
                g.anchor_wall_ms = now;
            } else if trimmed == "prev" {
                g.anchor_pos_ms = 0;
                g.anchor_wall_ms = now;
            } else if let Some(rest) = trimmed.strip_prefix("seek:") {
                if let Ok(ms) = rest.parse::<f64>() {
                    g.anchor_pos_ms = (ms.max(0.0) as u64).min(DEMO_DURATION_MS);
                    g.anchor_wall_ms = now;
                }
            }
            return Some(g.snapshot());
        }

        // Optimistic UI update + forward to native WinRT worker
        let mut optimistic = None;
        if trimmed == "playpause" {
            {
                let mut g = self.state.lock().unwrap();
                let pos = g.current_pos_ms();
                g.anchor_pos_ms = pos;
                g.anchor_wall_ms = now_ms();
                g.is_playing = !g.is_playing;
                optimistic = Some(g.snapshot());
            }
            let _ = self.cmd_tx.send(MediaCmd::PlayPause);
        } else if trimmed == "next" {
            let _ = self.cmd_tx.send(MediaCmd::Next);
        } else if trimmed == "prev" {
            let _ = self.cmd_tx.send(MediaCmd::Prev);
        } else if let Some(rest) = trimmed.strip_prefix("seek:") {
            if let Ok(ms) = rest.parse::<f64>() {
                let target = ms.max(0.0).round() as u64;
                {
                    let mut g = self.state.lock().unwrap();
                    g.anchor_pos_ms = target;
                    g.anchor_wall_ms = now_ms();
                    optimistic = Some(g.snapshot());
                }
                let _ = self.cmd_tx.send(MediaCmd::SeekMs(target));
            }
        }
        optimistic
    }

    pub fn toggle_demo(&self) -> (bool, MediaSnapshot) {
        let mut g = self.state.lock().unwrap();
        if g.is_demo {
            *g = InternalMediaState::default();
            (true, g.snapshot())
        } else {
            g.active = true;
            g.is_demo = true;
            g.source = "demo".to_string();
            g.is_spotify = true;
            g.is_playing = true;
            g.title = "Midnight Glass (Live Preview)".to_string();
            g.artist = "Liquid Aurora".to_string();
            g.album = "Refractions EP".to_string();
            g.thumbnail = None;
            g.duration_ms = DEMO_DURATION_MS;
            g.anchor_pos_ms = 0;
            g.anchor_wall_ms = now_ms();
            g.has_timeline = true;
            g.last_track_id = "__demo__".to_string();
            (true, g.snapshot())
        }
    }
}

struct RawPollReading {
    source: &'static str,
    is_spotify: bool,
    is_playing: bool,
    title: String,
    artist: String,
    album: String,
    pos_ms: u64,
    dur_ms: u64,
    has_timeline: bool,
    thumbnail: Option<String>,
}

fn select_best_session(
    mgr: &GlobalSystemMediaTransportControlsSessionManager,
) -> Option<GlobalSystemMediaTransportControlsSession> {
    let sessions = mgr.GetSessions().ok()?;
    let count = sessions.Size().ok()?;
    if count == 0 {
        return None;
    }

    let mut spotify_playing: Option<GlobalSystemMediaTransportControlsSession> = None;
    let mut spotify_any: Option<GlobalSystemMediaTransportControlsSession> = None;
    let mut other_playing: Option<GlobalSystemMediaTransportControlsSession> = None;

    for i in 0..count {
        let Ok(s) = sessions.GetAt(i) else { continue };
        let app_id = s
            .SourceAppUserModelId()
            .map(|h| h.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is_playing = s
            .GetPlaybackInfo()
            .and_then(|pb| pb.PlaybackStatus())
            .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);

        if app_id.contains("spotify") {
            if is_playing && spotify_playing.is_none() {
                spotify_playing = Some(s.clone());
            }
            if spotify_any.is_none() {
                spotify_any = Some(s);
            }
        } else if is_playing && other_playing.is_none() {
            other_playing = Some(s);
        }
    }

    spotify_playing
        .or(spotify_any)
        .or(other_playing)
        .or_else(|| mgr.GetCurrentSession().ok())
}

fn read_thumbnail_data_uri(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<String> {
    let thumb_ref = props.Thumbnail().ok()?;
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()? as u32;
    if size == 0 || size > 5 * 1024 * 1024 {
        return None;
    }
    let mime = stream
        .ContentType()
        .map(|s| s.to_string_lossy())
        .unwrap_or_else(|_| "image/jpeg".to_string());
    let mime = if mime.trim().is_empty() {
        "image/jpeg".to_string()
    } else {
        mime
    };

    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size).ok()?.get().ok()?;
    if loaded == 0 {
        return None;
    }
    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{};base64,{}", mime, b64))
}

struct SpotifyWinSearch {
    window_title: Option<String>,
}

unsafe extern "system" fn enum_windows_spotify(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let mut text_buf = [0u16; 512];
    let len = GetWindowTextW(hwnd, &mut text_buf);
    if len <= 0 {
        return BOOL(1);
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return BOOL(1);
    }

    let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
        return BOOL(1);
    };

    let mut path_buf = [0u16; 512];
    let mut path_len = path_buf.len() as u32;
    let ok = QueryFullProcessImageNameW(
        proc_handle,
        PROCESS_NAME_WIN32,
        PWSTR(path_buf.as_mut_ptr()),
        &mut path_len,
    );
    let _ = CloseHandle(proc_handle);

    if ok.is_ok() && path_len > 0 {
        let exe_path = String::from_utf16_lossy(&path_buf[..path_len as usize]).to_lowercase();
        if exe_path.ends_with("\\spotify.exe") || exe_path.ends_with("/spotify.exe") {
            let wt = String::from_utf16_lossy(&text_buf[..len as usize])
                .trim()
                .to_string();
            if !wt.is_empty() && wt != "GDI+ Window (Spotify.exe)" && wt != "Default IME" {
                let ctx = &mut *(lparam.0 as *mut SpotifyWinSearch);
                // Prefer a window title containing " - " (active track) or "Spotify"
                if wt.contains(" - ") || wt.to_lowercase().starts_with("spotify") {
                    ctx.window_title = Some(wt);
                    return BOOL(0);
                }
            }
        }
    }
    BOOL(1)
}

fn poll_spotify_window_title() -> Option<(bool, String, String)> {
    let mut search = SpotifyWinSearch { window_title: None };
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_spotify),
            LPARAM(&mut search as *mut SpotifyWinSearch as isize),
        );
    }
    let wt = search.window_title?;
    let lower = wt.to_lowercase();
    if lower == "spotify" || lower == "spotify free" || lower == "spotify premium" {
        return Some((false, String::new(), String::new()));
    }
    if let Some(idx) = wt.find(" - ") {
        let artist = wt[..idx].trim().to_string();
        let title = wt[idx + 3..].trim().to_string();
        if !title.is_empty() {
            return Some((true, artist, title));
        }
    }
    None
}

fn execute_session_cmd(
    mgr: &GlobalSystemMediaTransportControlsSessionManager,
    cmd: MediaCmd,
) {
    let Some(session) = select_best_session(mgr) else {
        return;
    };
    match cmd {
        MediaCmd::PlayPause => {
            if let Ok(op) = session.TryTogglePlayPauseAsync() {
                let _ = op.get();
            }
        }
        MediaCmd::Next => {
            if let Ok(op) = session.TrySkipNextAsync() {
                let _ = op.get();
            }
        }
        MediaCmd::Prev => {
            if let Ok(op) = session.TrySkipPreviousAsync() {
                let _ = op.get();
            }
        }
        MediaCmd::SeekMs(ms) => {
            let ticks = (ms as i64).saturating_mul(10_000);
            if let Ok(op) = session.TryChangePlaybackPositionAsync(ticks) {
                let _ = op.get();
            }
        }
    }
}

fn fetch_itunes_artwork(http: &Client, artist: &str, title: &str) -> Option<String> {
    let q = format!("{} {}", artist, title).trim().to_string();
    if q.is_empty() {
        return None;
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    rt.block_on(async {
        let resp = http
            .get("https://itunes.apple.com/search")
            .query(&[("term", q.as_str()), ("entity", "song"), ("limit", "2")])
            .timeout(Duration::from_millis(3500))
            .send()
            .await
            .ok()?;
        let val: serde_json::Value = resp.json().await.ok()?;
        let url = val
            .get("results")?
            .as_array()?
            .first()?
            .get("artworkUrl100")?
            .as_str()?;
        Some(url.replace("100x100bb", "600x600bb"))
    })
}

fn smtc_worker_loop(
    state: Arc<Mutex<InternalMediaState>>,
    cmd_rx: Receiver<MediaCmd>,
    on_track: Arc<dyn Fn(MediaSnapshot) + Send + Sync>,
    on_state: Arc<dyn Fn(MediaSnapshot) + Send + Sync>,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let mut mgr_opt: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
    let mut cached_key = String::new();
    let mut cached_title = String::new();
    let mut cached_artist = String::new();
    let mut cached_album = String::new();
    let mut cached_thumb: Option<String> = None;
    let mut tick: u64 = 0;

    let art_http = Client::builder()
        .timeout(Duration::from_millis(3500))
        .build()
        .unwrap_or_else(|_| Client::new());

    loop {
        // Process commands immediately (waiting up to 220ms for wakeup or poll interval)
        match cmd_rx.recv_timeout(Duration::from_millis(220)) {
            Ok(first_cmd) => {
                if mgr_opt.is_none() {
                    mgr_opt = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                        .ok()
                        .and_then(|op| op.get().ok());
                }
                if let Some(ref mgr) = mgr_opt {
                    execute_session_cmd(mgr, first_cmd);
                    while let Ok(extra) = cmd_rx.try_recv() {
                        execute_session_cmd(mgr, extra);
                    }
                }
                tick = 0;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if mgr_opt.is_none() && tick % 6 == 0 {
            mgr_opt = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .ok()
                .and_then(|op| op.get().ok());
        }

        let mut reading: Option<RawPollReading> = None;

        if let Some(ref mgr) = mgr_opt {
            if let Some(session) = select_best_session(mgr) {
                let app_id = session
                    .SourceAppUserModelId()
                    .map(|h| h.to_string_lossy())
                    .unwrap_or_default();
                let is_spotify = app_id.to_lowercase().contains("spotify");
                let is_playing = session
                    .GetPlaybackInfo()
                    .and_then(|pb| pb.PlaybackStatus())
                    .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                    .unwrap_or(false);

                if tick % 2 == 0 || cached_title.is_empty() {
                    if let Ok(op) = session.TryGetMediaPropertiesAsync() {
                        if let Ok(props) = op.get() {
                            let new_title = props
                                .Title()
                                .map(|s| s.to_string_lossy())
                                .unwrap_or_default();
                            let new_artist = props
                                .Artist()
                                .map(|s| s.to_string_lossy())
                                .unwrap_or_default();
                            let new_album = props
                                .AlbumTitle()
                                .map(|s| s.to_string_lossy())
                                .unwrap_or_default();
                            let new_key = format!("{}|{}|{}", new_artist, new_title, new_album);

                            if !new_title.trim().is_empty() && new_key != cached_key {
                                cached_key = new_key;
                                cached_title = new_title;
                                cached_artist = new_artist;
                                cached_album = new_album;
                                cached_thumb = read_thumbnail_data_uri(&props);
                                if cached_thumb.is_none() {
                                    cached_thumb = fetch_itunes_artwork(
                                        &art_http,
                                        &cached_artist,
                                        &cached_title,
                                    );
                                }
                            } else if new_title.trim().is_empty() {
                                cached_title.clear();
                                cached_artist.clear();
                                cached_album.clear();
                            }
                        }
                    }
                }

                if !cached_title.is_empty() {
                    let mut pos_ms: u64 = 0;
                    let mut dur_ms: u64 = 0;
                    let mut has_timeline = false;

                    if let Ok(tl) = session.GetTimelineProperties() {
                        let raw_pos = tl
                            .Position()
                            .map(|t| (t.Duration / 10_000).max(0) as u64)
                            .unwrap_or(0);
                        dur_ms = tl
                            .EndTime()
                            .map(|t| (t.Duration / 10_000).max(0) as u64)
                            .unwrap_or(0);
                        let ft = tl
                            .LastUpdatedTime()
                            .map(|d| d.UniversalTime)
                            .unwrap_or(0);

                        if ft > 126_000_000_000_000_000 && (dur_ms > 0 || raw_pos > 0) {
                            has_timeline = true;
                            let updated_unix_ms =
                                ((ft - FILETIME_UNIX_EPOCH_TICKS) / 10_000).max(0) as u64;
                            let now_u = now_ms();
                            pos_ms = if is_playing {
                                let elapsed = now_u.saturating_sub(updated_unix_ms);
                                let est = raw_pos.saturating_add(elapsed);
                                if dur_ms > 0 { est.min(dur_ms) } else { est }
                            } else {
                                raw_pos
                            };
                        }
                    }

                    reading = Some(RawPollReading {
                        source: "smtc",
                        is_spotify,
                        is_playing,
                        title: cached_title.clone(),
                        artist: cached_artist.clone(),
                        album: cached_album.clone(),
                        pos_ms,
                        dur_ms,
                        has_timeline,
                        thumbnail: cached_thumb.clone(),
                    });
                }
            }
        }

        // Win32 Spotify.exe MainWindowTitle fallback if SMTC returned nothing
        if reading.is_none() {
            if let Some((win_playing, win_artist, win_title)) = poll_spotify_window_title() {
                if !win_title.is_empty() {
                    let new_key = format!("{}|{}|win", win_artist, win_title);
                    if new_key != cached_key {
                        cached_key = new_key;
                        cached_title = win_title.clone();
                        cached_artist = win_artist.clone();
                        cached_album.clear();
                        cached_thumb = fetch_itunes_artwork(&art_http, &cached_artist, &cached_title);
                    }
                    reading = Some(RawPollReading {
                        source: "spotify-window",
                        is_spotify: true,
                        is_playing: win_playing,
                        title: cached_title.clone(),
                        artist: cached_artist.clone(),
                        album: String::new(),
                        pos_ms: 0,
                        dur_ms: 0,
                        has_timeline: false,
                        thumbnail: cached_thumb.clone(),
                    });
                } else if !win_playing && !cached_title.is_empty() {
                    reading = Some(RawPollReading {
                        source: "spotify-window",
                        is_spotify: true,
                        is_playing: false,
                        title: cached_title.clone(),
                        artist: cached_artist.clone(),
                        album: cached_album.clone(),
                        pos_ms: 0,
                        dur_ms: 0,
                        has_timeline: false,
                        thumbnail: cached_thumb.clone(),
                    });
                }
            }
        }

        // Reconcile into shared state & emit events
        let mut emit_track_snap: Option<MediaSnapshot> = None;
        let mut emit_state_snap: Option<MediaSnapshot> = None;

        {
            let mut g = state.lock().unwrap();

            // If user is previewing Demo Mode, stay in Demo until real music is actively playing
            if g.is_demo {
                let real_playing = reading
                    .as_ref()
                    .map(|r| r.is_playing && !r.title.is_empty())
                    .unwrap_or(false);
                if !real_playing {
                    if tick % 2 == 0 {
                        emit_state_snap = Some(g.snapshot());
                    }
                    tick = tick.wrapping_add(1);
                    drop(g);
                    if let Some(s) = emit_state_snap {
                        on_state(s);
                    }
                    continue;
                } else {
                    g.is_demo = false;
                }
            }

            match reading {
                None => {
                    if g.active {
                        *g = InternalMediaState::default();
                        let snap = g.snapshot();
                        emit_track_snap = Some(snap.clone());
                        emit_state_snap = Some(snap);
                    }
                }
                Some(r) => {
                    let now = now_ms();
                    let track_id = format!(
                        "{}::{}",
                        r.artist.trim().to_lowercase(),
                        r.title.trim().to_lowercase()
                    );
                    if track_id != g.last_track_id {
                        g.active = true;
                        g.is_demo = false;
                        g.source = r.source.to_string();
                        g.is_spotify = r.is_spotify;
                        g.is_playing = r.is_playing;
                        g.title = r.title;
                        g.artist = r.artist;
                        g.album = r.album;
                        g.thumbnail = r.thumbnail;
                        g.duration_ms = r.dur_ms;
                        g.anchor_pos_ms = if r.has_timeline { r.pos_ms } else { 0 };
                        g.anchor_wall_ms = now;
                        g.has_timeline = r.has_timeline;
                        g.last_track_id = track_id;

                        let snap = g.snapshot();
                        emit_track_snap = Some(snap.clone());
                        emit_state_snap = Some(snap);
                    } else {
                        if g.thumbnail.is_none() && r.thumbnail.is_some() {
                            g.thumbnail = r.thumbnail;
                        }
                        if g.album.is_empty() && !r.album.is_empty() {
                            g.album = r.album;
                        }
                        if r.dur_ms > 0 {
                            g.duration_ms = r.dur_ms;
                        }

                        let prev_playing = g.is_playing;
                        let predicted = g.current_pos_ms();

                        if r.has_timeline {
                            g.has_timeline = true;
                            let drift = predicted.abs_diff(r.pos_ms);
                            if prev_playing != r.is_playing || drift > 360 {
                                g.anchor_pos_ms = r.pos_ms;
                                g.anchor_wall_ms = now;
                            }
                        } else if prev_playing != r.is_playing {
                            g.anchor_pos_ms = predicted;
                            g.anchor_wall_ms = now;
                        }

                        g.is_playing = r.is_playing;
                        g.source = r.source.to_string();
                        g.is_spotify = r.is_spotify;
                        emit_state_snap = Some(g.snapshot());
                    }
                }
            }
        }

        if let Some(ts) = emit_track_snap {
            on_track(ts);
        }
        if let Some(ss) = emit_state_snap {
            on_state(ss);
        }

        tick = tick.wrapping_add(1);
    }
}
