#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod lyrics;
mod smtc;
mod store;
mod win32_ext;

use lyrics::{LyricsPayload, LyricsService};
use serde::{Deserialize, Serialize};
use smtc::{MediaController, MediaSnapshot};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use store::{load_settings, save_settings, WidgetSettings};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewWindow};
use win32_ext::{apply_always_on_top, spawn_global_hotkey_listener, Win32WidgetHelper};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowConfigPayload {
    mode: String,
    always_on_top: bool,
    locked: bool,
    glass_opacity: f64,
    font_scale: f64,
    show_translation: bool,
    aura_intensity: f64,
    album_bg: bool,
}

impl From<&WidgetSettings> for WindowConfigPayload {
    fn from(s: &WidgetSettings) -> Self {
        Self {
            mode: s.mode.clone(),
            always_on_top: s.always_on_top,
            locked: s.locked,
            glass_opacity: s.glass_opacity,
            font_scale: s.font_scale,
            show_translation: s.show_translation,
            aura_intensity: s.aura_intensity,
            album_bg: s.album_bg,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct InitialStatePayload {
    config: WindowConfigPayload,
    media: MediaSnapshot,
    lyrics: LyricsPayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsPatch {
    glass_opacity: Option<f64>,
    font_scale: Option<f64>,
    show_translation: Option<bool>,
    aura_intensity: Option<f64>,
    album_bg: Option<bool>,
}

struct AppState {
    settings: Mutex<WidgetSettings>,
    lyrics_service: LyricsService,
    current_lyrics: Mutex<LyricsPayload>,
    lyrics_req_id: AtomicU64,
    retried_with_duration: Mutex<String>,
    media: Mutex<Option<MediaController>>,
    win32: Mutex<Option<Win32WidgetHelper>>,
}

fn mode_default_dims(mode: &str) -> (f64, f64) {
    match mode {
        "pill" => (492.0, 96.0),
        "expanded" => (532.0, 456.0),
        _ => (512.0, 232.0),
    }
}

fn mode_min_dims(mode: &str) -> (f64, f64) {
    match mode {
        "pill" => (250.0, 68.0),
        "expanded" => (280.0, 190.0),
        _ => (260.0, 86.0),
    }
}

fn effective_mode_dims(settings: &WidgetSettings, mode: &str) -> (f64, f64) {
    let (min_w, min_h) = mode_min_dims(mode);
    if let Some(&(cw, ch)) = settings.mode_sizes.get(mode) {
        return (cw.clamp(min_w, 1600.0), ch.clamp(min_h, 1100.0));
    }
    mode_default_dims(mode)
}

fn track_offset_key(artist: &str, title: &str) -> String {
    format!(
        "{}::{}",
        artist.trim().to_lowercase(),
        title.trim().to_lowercase()
    )
}

fn get_song_offset(settings: &WidgetSettings, artist: &str, title: &str) -> i64 {
    if title.trim().is_empty() {
        return 0;
    }
    let key = track_offset_key(artist, title);
    settings.song_offsets.get(&key).copied().unwrap_or(0)
}

fn position_window_default(window: &WebviewWindow, logical_w: f64, logical_h: f64) {
    if let Ok(Some(monitor)) = window.primary_monitor() {
        let scale = monitor.scale_factor();
        let msize = monitor.size();
        let mpos = monitor.position();
        let pw = (logical_w * scale).round() as i32;
        let ph = (logical_h * scale).round() as i32;
        let x = mpos.x + ((msize.width as i32 - pw) / 2);
        let y = mpos.y + (msize.height as i32) - ph - (76.0 * scale).round() as i32;
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
}

fn apply_mode_to_window(app: &AppHandle, state: &Arc<AppState>, next_mode: &str) -> WindowConfigPayload {
    let valid_mode = match next_mode {
        "pill" | "compact" | "expanded" => next_mode,
        _ => "compact",
    };

    let ((lw, lh), mut cfg_payload) = {
        let mut s = state.settings.lock().unwrap();
        s.mode = valid_mode.to_string();
        let dims = effective_mode_dims(&s, valid_mode);
        save_settings(&s);
        (dims, WindowConfigPayload::from(&*s))
    };

    if let Some(window) = app.get_webview_window("main") {
        let scale = window.scale_factor().unwrap_or(1.0);
        let new_pw = (lw * scale).round() as i32;
        let _new_ph = (lh * scale).round() as i32;

        if let (Ok(old_pos), Ok(old_size)) = (window.outer_position(), window.outer_size()) {
            let next_x = old_pos.x + ((old_size.width as i32 - new_pw) / 2);
            let next_y = old_pos.y;
            let _ = window.set_size(LogicalSize::new(lw, lh));
            let _ = window.set_position(PhysicalPosition::new(next_x, next_y));

            let mut s = state.settings.lock().unwrap();
            s.x = Some(next_x);
            s.y = Some(next_y);
            save_settings(&s);
            cfg_payload = WindowConfigPayload::from(&*s);
        } else {
            let _ = window.set_size(LogicalSize::new(lw, lh));
        }

        if cfg_payload.always_on_top {
            apply_always_on_top(&window, true);
        }
        let _ = window.emit("window:config", &cfg_payload);
    }

    cfg_payload
}

fn cycle_mode_internal(app: &AppHandle, state: &Arc<AppState>) -> WindowConfigPayload {
    let cur = state.settings.lock().unwrap().mode.clone();
    let next = match cur.as_str() {
        "pill" => "compact",
        "compact" => "expanded",
        _ => "pill",
    };
    apply_mode_to_window(app, state, next)
}

fn toggle_lock_internal(app: &AppHandle, state: &Arc<AppState>) -> WindowConfigPayload {
    let (next_locked, payload) = {
        let mut s = state.settings.lock().unwrap();
        s.locked = !s.locked;
        save_settings(&s);
        (s.locked, WindowConfigPayload::from(&*s))
    };

    if let Some(window) = app.get_webview_window("main") {
        if let Some(ref helper) = *state.win32.lock().unwrap() {
            helper.set_locked(&window, next_locked);
        }
        let _ = window.emit("window:config", &payload);
    }
    payload
}

fn toggle_visibility_internal(app: &AppHandle, state: &Arc<AppState>) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
        } else {
            let _ = window.show();
            let top = state.settings.lock().unwrap().always_on_top;
            if top {
                apply_always_on_top(&window, true);
            }
        }
    }
}

fn trigger_lyrics_fetch(app: AppHandle, state: Arc<AppState>, snap: MediaSnapshot, force_refresh: bool) {
    let req_id = state.lyrics_req_id.fetch_add(1, Ordering::SeqCst) + 1;

    if !snap.active || snap.title.trim().is_empty() {
        let idle = LyricsPayload::default();
        *state.current_lyrics.lock().unwrap() = idle.clone();
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.emit("lyrics:update", &idle);
        }
        return;
    }

    let offset_ms = {
        let s = state.settings.lock().unwrap();
        get_song_offset(&s, &snap.artist, &snap.title)
    };

    let loading = LyricsPayload {
        status: "loading".to_string(),
        synced: false,
        instrumental: false,
        source: "LRCLIB".to_string(),
        track_title: snap.title.clone(),
        track_artist: snap.artist.clone(),
        track_duration_ms: snap.duration_ms,
        offset_ms,
        lines: Vec::new(),
    };
    *state.current_lyrics.lock().unwrap() = loading.clone();
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.emit("lyrics:update", &loading);
    }

    tauri::async_runtime::spawn(async move {
        let result = state
            .lyrics_service
            .get_lyrics(
                &snap.title,
                &snap.artist,
                &snap.album,
                snap.duration_ms,
                snap.is_demo,
                offset_ms,
                force_refresh,
            )
            .await;

        if state.lyrics_req_id.load(Ordering::SeqCst) != req_id {
            return;
        }

        // Re-read latest offset in case user adjusted during fetch
        let latest_offset = {
            let s = state.settings.lock().unwrap();
            get_song_offset(&s, &snap.artist, &snap.title)
        };
        let mut final_payload = result;
        final_payload.offset_ms = latest_offset;

        *state.current_lyrics.lock().unwrap() = final_payload.clone();
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.emit("lyrics:update", &final_payload);
        }
    });
}

#[tauri::command]
fn get_initial_state(state: State<'_, Arc<AppState>>) -> InitialStatePayload {
    let config = {
        let s = state.settings.lock().unwrap();
        WindowConfigPayload::from(&*s)
    };
    let media = state
        .media
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.get_snapshot())
        .unwrap_or_default();
    let lyrics = state.current_lyrics.lock().unwrap().clone();

    InitialStatePayload {
        config,
        media,
        lyrics,
    }
}

#[tauri::command]
fn media_command(cmd: String, app: AppHandle, state: State<'_, Arc<AppState>>) {
    let opt_snap = state
        .media
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.send_command(&cmd));

    if let Some(snap) = opt_snap {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.emit("media:state", &snap);
        }
    }
}

#[tauri::command]
fn toggle_demo(app: AppHandle, state: State<'_, Arc<AppState>>) -> MediaSnapshot {
    let res = state
        .media
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.toggle_demo());

    if let Some((changed, snap)) = res {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.emit("media:state", &snap);
        }
        if changed {
            trigger_lyrics_fetch(app, Arc::clone(&*state), snap.clone(), false);
        }
        return snap;
    }
    MediaSnapshot::default()
}

#[tauri::command]
fn refresh_lyrics(app: AppHandle, state: State<'_, Arc<AppState>>) {
    let snap_opt = state
        .media
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.get_snapshot());
    if let Some(snap) = snap_opt {
        trigger_lyrics_fetch(app, Arc::clone(&*state), snap, true);
    }
}

#[tauri::command]
fn adjust_offset(delta_ms: i64, app: AppHandle, state: State<'_, Arc<AppState>>) -> i64 {
    let snap = state
        .media
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.get_snapshot())
        .unwrap_or_default();
    if snap.title.trim().is_empty() {
        return 0;
    }

    let key = track_offset_key(&snap.artist, &snap.title);
    let next_val = {
        let mut s = state.settings.lock().unwrap();
        let cur = s.song_offsets.get(&key).copied().unwrap_or(0);
        let updated = (cur + delta_ms).clamp(-15_000, 15_000);
        s.song_offsets.insert(key, updated);
        save_settings(&s);
        updated
    };

    let payload = {
        let mut l = state.current_lyrics.lock().unwrap();
        l.offset_ms = next_val;
        l.clone()
    };
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.emit("lyrics:update", &payload);
    }
    next_val
}

#[tauri::command]
fn reset_offset(app: AppHandle, state: State<'_, Arc<AppState>>) -> i64 {
    let snap = state
        .media
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.get_snapshot())
        .unwrap_or_default();
    if !snap.title.trim().is_empty() {
        let key = track_offset_key(&snap.artist, &snap.title);
        let mut s = state.settings.lock().unwrap();
        s.song_offsets.remove(&key);
        save_settings(&s);
    }

    let payload = {
        let mut l = state.current_lyrics.lock().unwrap();
        l.offset_ms = 0;
        l.clone()
    };
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.emit("lyrics:update", &payload);
    }
    0
}

#[tauri::command]
fn set_mode(mode: String, app: AppHandle, state: State<'_, Arc<AppState>>) -> WindowConfigPayload {
    apply_mode_to_window(&app, &*state, &mode)
}

#[tauri::command]
fn cycle_mode(app: AppHandle, state: State<'_, Arc<AppState>>) -> WindowConfigPayload {
    cycle_mode_internal(&app, &*state)
}

#[tauri::command]
fn toggle_always_on_top(app: AppHandle, state: State<'_, Arc<AppState>>) -> WindowConfigPayload {
    let (next_top, payload) = {
        let mut s = state.settings.lock().unwrap();
        s.always_on_top = !s.always_on_top;
        save_settings(&s);
        (s.always_on_top, WindowConfigPayload::from(&*s))
    };
    if let Some(window) = app.get_webview_window("main") {
        apply_always_on_top(&window, next_top);
        let _ = window.emit("window:config", &payload);
    }
    payload
}

#[tauri::command]
fn toggle_lock(app: AppHandle, state: State<'_, Arc<AppState>>) -> WindowConfigPayload {
    toggle_lock_internal(&app, &*state)
}

#[tauri::command]
fn update_settings(
    patch: SettingsPatch,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> WindowConfigPayload {
    let payload = {
        let mut s = state.settings.lock().unwrap();
        if let Some(v) = patch.glass_opacity {
            s.glass_opacity = v.clamp(0.12, 0.90);
        }
        if let Some(v) = patch.font_scale {
            s.font_scale = v.clamp(0.80, 1.35);
        }
        if let Some(v) = patch.show_translation {
            s.show_translation = v;
        }
        if let Some(v) = patch.aura_intensity {
            s.aura_intensity = v.clamp(0.0, 1.0);
        }
        if let Some(v) = patch.album_bg {
            s.album_bg = v;
        }
        save_settings(&s);
        WindowConfigPayload::from(&*s)
    };
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.emit("window:config", &payload);
    }
    payload
}

#[tauri::command]
fn start_drag(app: AppHandle, state: State<'_, Arc<AppState>>) {
    if let Some(window) = app.get_webview_window("main") {
        if let Some(ref helper) = *state.win32.lock().unwrap() {
            helper.start_drag(window);
        }
    }
}

#[tauri::command]
fn end_drag(app: AppHandle, state: State<'_, Arc<AppState>>) {
    if let Some(window) = app.get_webview_window("main") {
        let pos_opt = state
            .win32
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|h| h.end_drag(&window));
        if let Some((x, y)) = pos_opt {
            let mut s = state.settings.lock().unwrap();
            s.x = Some(x);
            s.y = Some(y);
            save_settings(&s);
        }
    }
}

#[tauri::command]
fn start_resize(dir: String, app: AppHandle, state: State<'_, Arc<AppState>>) {
    if let Some(window) = app.get_webview_window("main") {
        let mode = state.settings.lock().unwrap().mode.clone();
        let (min_w, min_h) = mode_min_dims(&mode);
        if let Some(ref helper) = *state.win32.lock().unwrap() {
            helper.start_resize(window, dir, min_w, min_h);
        }
    }
}

#[tauri::command]
fn end_resize(app: AppHandle, state: State<'_, Arc<AppState>>) {
    if let Some(window) = app.get_webview_window("main") {
        let res_opt = state
            .win32
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|h| h.end_resize(&window));
        if let Some((x, y, lw, lh)) = res_opt {
            let mut s = state.settings.lock().unwrap();
            let cur_mode = s.mode.clone();
            s.x = Some(x);
            s.y = Some(y);
            s.mode_sizes.insert(cur_mode, (lw, lh));
            save_settings(&s);
        }
    }
}

#[tauri::command]
fn reset_size(app: AppHandle, state: State<'_, Arc<AppState>>) -> WindowConfigPayload {
    let (mode, lw, lh, cfg_payload) = {
        let mut s = state.settings.lock().unwrap();
        let m = s.mode.clone();
        s.mode_sizes.remove(&m);
        let (dw, dh) = mode_default_dims(&m);
        save_settings(&s);
        (m, dw, dh, WindowConfigPayload::from(&*s))
    };
    let _ = mode;
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_size(LogicalSize::new(lw, lh));
        let _ = window.emit("window:config", &cfg_payload);
    }
    cfg_payload
}

#[tauri::command]
fn hide_to_tray(app: AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

fn setup_system_tray(app: &AppHandle, state: Arc<AppState>) -> tauri::Result<()> {
    let show_hide = MenuItem::with_id(app, "show_hide", "Show / Hide Widget (Alt+Shift+S)", true, None::<&str>)?;
    let toggle_lock_item = MenuItem::with_id(app, "toggle_lock", "Toggle Click-Through Lock (Alt+Shift+L)", true, None::<&str>)?;
    let toggle_top_item = MenuItem::with_id(app, "toggle_top", "Toggle Pin Always on Top", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let mode_pill = MenuItem::with_id(app, "mode_pill", "Mode: Mini Pill (1-Line)", true, None::<&str>)?;
    let mode_compact = MenuItem::with_id(app, "mode_compact", "Mode: Sing-Along Card (3-Line)", true, None::<&str>)?;
    let mode_expanded = MenuItem::with_id(app, "mode_expanded", "Mode: Expanded Lyrics View", true, None::<&str>)?;
    let reset_pos = MenuItem::with_id(app, "reset_pos", "Reset Position to Screen Bottom", true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Spotify Liquid Lyrics", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &show_hide,
            &toggle_lock_item,
            &toggle_top_item,
            &sep1,
            &mode_pill,
            &mode_compact,
            &mode_expanded,
            &reset_pos,
            &sep2,
            &quit_item,
        ],
    )?;

    let state_menu = Arc::clone(&state);
    let state_click = Arc::clone(&state);

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("Spotify Liquid Lyrics (Rust)")
        .show_menu_on_left_click(false)
        .on_menu_event(move |app_handle, event| {
            match event.id().as_ref() {
                "show_hide" => toggle_visibility_internal(app_handle, &state_menu),
                "toggle_lock" => {
                    toggle_lock_internal(app_handle, &state_menu);
                }
                "toggle_top" => {
                    let next_top = {
                        let mut s = state_menu.settings.lock().unwrap();
                        s.always_on_top = !s.always_on_top;
                        save_settings(&s);
                        let p = WindowConfigPayload::from(&*s);
                        if let Some(w) = app_handle.get_webview_window("main") {
                            let _ = w.emit("window:config", &p);
                        }
                        s.always_on_top
                    };
                    if let Some(w) = app_handle.get_webview_window("main") {
                        apply_always_on_top(&w, next_top);
                    }
                }
                "mode_pill" => {
                    apply_mode_to_window(app_handle, &state_menu, "pill");
                }
                "mode_compact" => {
                    apply_mode_to_window(app_handle, &state_menu, "compact");
                }
                "mode_expanded" => {
                    apply_mode_to_window(app_handle, &state_menu, "expanded");
                }
                "reset_pos" => {
                    if let Some(w) = app_handle.get_webview_window("main") {
                        let (lw, lh) = {
                            let mut s = state_menu.settings.lock().unwrap();
                            let m = s.mode.clone();
                            s.mode_sizes.remove(&m);
                            save_settings(&s);
                            mode_default_dims(&m)
                        };
                        let _ = w.set_size(LogicalSize::new(lw, lh));
                        position_window_default(&w, lw, lh);
                        let _ = w.show();
                        if let Ok(pos) = w.outer_position() {
                            let mut s = state_menu.settings.lock().unwrap();
                            s.x = Some(pos.x);
                            s.y = Some(pos.y);
                            save_settings(&s);
                        }
                    }
                }
                "quit" => app_handle.exit(0),
                _ => {}
            }
        })
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_visibility_internal(tray.app_handle(), &state_click);
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    let _tray = builder.build(app)?;
    Ok(())
}

fn main() {
    let initial_settings = load_settings();
    let app_state = Arc::new(AppState {
        settings: Mutex::new(initial_settings),
        lyrics_service: LyricsService::new(),
        current_lyrics: Mutex::new(LyricsPayload::default()),
        lyrics_req_id: AtomicU64::new(0),
        retried_with_duration: Mutex::new(String::new()),
        media: Mutex::new(None),
        win32: Mutex::new(None),
    });

    tauri::Builder::default()
        .manage(Arc::clone(&app_state))
        .setup(move |app| {
            let handle = app.handle().clone();
            let window = app
                .get_webview_window("main")
                .expect("main webview window missing");

            // Restore mode dimensions & screen position
            let ((lw, lh), saved_x, saved_y, always_on_top, locked, show_in_taskbar) = {
                let s = app_state.settings.lock().unwrap();
                (
                    effective_mode_dims(&s, &s.mode),
                    s.x,
                    s.y,
                    s.always_on_top,
                    s.locked,
                    s.show_in_taskbar,
                )
            };
            let _ = window.set_size(LogicalSize::new(lw, lh));
            let _ = window.set_skip_taskbar(!show_in_taskbar);

            if let (Some(x), Some(y)) = (saved_x, saved_y) {
                let _ = window.set_position(PhysicalPosition::new(x, y));
            } else {
                position_window_default(&window, lw, lh);
            }

            let win_helper = Win32WidgetHelper::new(window.clone(), locked);
            *app_state.win32.lock().unwrap() = Some(win_helper);

            apply_always_on_top(&window, always_on_top);
            let _ = window.show();

            // Setup System Tray
            let _ = setup_system_tray(&handle, Arc::clone(&app_state));

            // Setup Global Hotkeys (Alt+Shift+L, Alt+Shift+M, Alt+Shift+S)
            let hk_handle = handle.clone();
            let hk_state = Arc::clone(&app_state);
            spawn_global_hotkey_listener(move |id| match id {
                1 => {
                    toggle_lock_internal(&hk_handle, &hk_state);
                }
                2 => {
                    cycle_mode_internal(&hk_handle, &hk_state);
                }
                3 => {
                    toggle_visibility_internal(&hk_handle, &hk_state);
                }
                _ => {}
            });

            // Start Native Rust SMTC + Spotify Window Media Watcher
            let app_track = handle.clone();
            let state_track = Arc::clone(&app_state);
            let app_tick = handle.clone();
            let state_tick = Arc::clone(&app_state);

            let controller = MediaController::start(
                move |snap| {
                    trigger_lyrics_fetch(
                        app_track.clone(),
                        Arc::clone(&state_track),
                        snap,
                        false,
                    );
                },
                move |snap| {
                    if let Some(w) = app_tick.get_webview_window("main") {
                        let _ = w.emit("media:state", &snap);
                    }
                    // If initial track change lacked duration and LRCLIB missed, retry once duration arrives
                    if snap.active && snap.duration_ms > 0 {
                        let should_retry = {
                            let cur = state_tick.current_lyrics.lock().unwrap();
                            cur.status == "not-found"
                        };
                        if should_retry {
                            let key = track_offset_key(&snap.artist, &snap.title);
                            let mut retried = state_tick.retried_with_duration.lock().unwrap();
                            if *retried != key {
                                *retried = key;
                                drop(retried);
                                trigger_lyrics_fetch(
                                    app_tick.clone(),
                                    Arc::clone(&state_tick),
                                    snap,
                                    false,
                                );
                            }
                        }
                    }
                },
            );
            *app_state.media.lock().unwrap() = Some(controller);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_initial_state,
            media_command,
            toggle_demo,
            refresh_lyrics,
            adjust_offset,
            reset_offset,
            set_mode,
            cycle_mode,
            toggle_always_on_top,
            toggle_lock,
            update_settings,
            start_drag,
            end_drag,
            start_resize,
            end_resize,
            reset_size,
            hide_to_tray,
            quit_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Spotify Liquid Lyrics");
}
