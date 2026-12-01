use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tauri::{Emitter, WebviewWindow};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, MOD_ALT, MOD_NOREPEAT, MOD_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowRect, SetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, WM_HOTKEY, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

pub fn extract_hwnd(window: &WebviewWindow) -> Option<HWND> {
    let raw = window.hwnd().ok()?;
    let ptr = (raw.0 as usize) as *mut core::ffi::c_void;
    Some(HWND(ptr))
}

pub fn apply_always_on_top(window: &WebviewWindow, enabled: bool) {
    let _ = window.set_always_on_top(enabled);
    if let Some(hwnd) = extract_hwnd(window) {
        unsafe {
            let insert_after = if enabled {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            let _ = SetWindowPos(
                hwnd,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

pub fn set_raw_click_through(hwnd: HWND, click_through: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = if click_through {
            ex | (WS_EX_LAYERED.0 as isize) | (WS_EX_TRANSPARENT.0 as isize)
        } else {
            ex & !(WS_EX_TRANSPARENT.0 as isize)
        };
        if next != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        }
    }
}

pub struct Win32WidgetHelper {
    locked: Arc<AtomicBool>,
    dragging: Arc<AtomicBool>,
    resizing: Arc<AtomicBool>,
}

impl Win32WidgetHelper {
    pub fn new(window: WebviewWindow, initial_locked: bool) -> Self {
        let locked = Arc::new(AtomicBool::new(initial_locked));
        let dragging = Arc::new(AtomicBool::new(false));
        let resizing = Arc::new(AtomicBool::new(false));

        if let Some(hwnd) = extract_hwnd(&window) {
            set_raw_click_through(hwnd, initial_locked);
        }

        // Smart click-through unlock-badge hit-tester:
        // While locked == true, all clicks pass through the widget EXCEPT when hovering the
        // small Unlock Pill badge in the top-right corner of the glass card!
        let locked_watch = Arc::clone(&locked);
        let win_watch = window.clone();
        thread::spawn(move || {
            let mut badge_hovered = false;
            loop {
                if !locked_watch.load(Ordering::Relaxed) {
                    if badge_hovered {
                        badge_hovered = false;
                        let _ = win_watch.emit("lock:badge-hover", false);
                    }
                    thread::sleep(Duration::from_millis(120));
                    continue;
                }

                if let Some(hwnd) = extract_hwnd(&win_watch) {
                    let scale = win_watch.scale_factor().unwrap_or(1.0);
                    let mut pt = POINT::default();
                    let mut rect = RECT::default();
                    let ok_pt = unsafe { GetCursorPos(&mut pt).is_ok() };
                    let ok_rc = unsafe { GetWindowRect(hwnd, &mut rect).is_ok() };

                    if ok_pt && ok_rc {
                        // Unlock pill sits at top-right inside 14px window shadow padding:
                        // Logical: right 14..128px from right edge, top 14..52px from top edge
                        let right_pad = (12.0 * scale).round() as i32;
                        let badge_w = (118.0 * scale).round() as i32;
                        let top_pad = (12.0 * scale).round() as i32;
                        let badge_h = (42.0 * scale).round() as i32;

                        let x0 = rect.right - right_pad - badge_w;
                        let x1 = rect.right - right_pad;
                        let y0 = rect.top + top_pad;
                        let y1 = rect.top + top_pad + badge_h;

                        let inside_badge =
                            pt.x >= x0 && pt.x <= x1 && pt.y >= y0 && pt.y <= y1;

                        if inside_badge != badge_hovered {
                            badge_hovered = inside_badge;
                            // Temporarily allow clicking the unlock badge while hovering it!
                            set_raw_click_through(hwnd, !inside_badge);
                            let _ = win_watch.emit("lock:badge-hover", inside_badge);
                        }
                    }
                }

                thread::sleep(Duration::from_millis(35));
            }
        });

        Self {
            locked,
            dragging,
            resizing,
        }
    }

    pub fn set_locked(&self, window: &WebviewWindow, next_locked: bool) {
        self.locked.store(next_locked, Ordering::SeqCst);
        if let Some(hwnd) = extract_hwnd(window) {
            set_raw_click_through(hwnd, next_locked);
        }
    }

    pub fn start_drag(&self, window: WebviewWindow) {
        if self.locked.load(Ordering::Relaxed) {
            return;
        }
        self.resizing.store(false, Ordering::SeqCst);
        let Some(hwnd) = extract_hwnd(&window) else {
            return;
        };

        let mut start_pt = POINT::default();
        let mut start_rc = RECT::default();
        unsafe {
            if GetCursorPos(&mut start_pt).is_err() || GetWindowRect(hwnd, &mut start_rc).is_err()
            {
                return;
            }
        }

        let width = start_rc.right - start_rc.left;
        let height = start_rc.bottom - start_rc.top;

        let hwnd_val = hwnd.0 as usize;
        self.dragging.store(true, Ordering::SeqCst);
        let drag_flag = Arc::clone(&self.dragging);

        thread::spawn(move || {
            while drag_flag.load(Ordering::Relaxed) {
                let mut cur = POINT::default();
                unsafe {
                    if GetCursorPos(&mut cur).is_ok() {
                        let nx = start_rc.left + (cur.x - start_pt.x);
                        let ny = start_rc.top + (cur.y - start_pt.y);
                        let h = HWND(hwnd_val as *mut core::ffi::c_void);
                        let _ = SetWindowPos(
                            h,
                            HWND_TOPMOST,
                            nx,
                            ny,
                            width,
                            height,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                thread::sleep(Duration::from_millis(8));
            }
        });
    }

    pub fn end_drag(&self, window: &WebviewWindow) -> Option<(i32, i32)> {
        self.dragging.store(false, Ordering::SeqCst);
        let hwnd = extract_hwnd(window)?;
        let mut rc = RECT::default();
        unsafe {
            if GetWindowRect(hwnd, &mut rc).is_ok() {
                return Some((rc.left, rc.top));
            }
        }
        None
    }

    pub fn start_resize(&self, window: WebviewWindow, dir: String, min_lw: f64, min_lh: f64) {
        if self.locked.load(Ordering::Relaxed) {
            return;
        }
        self.dragging.store(false, Ordering::SeqCst);
        let Some(hwnd) = extract_hwnd(&window) else {
            return;
        };

        let scale = window.scale_factor().unwrap_or(1.0);
        let min_pw = (min_lw * scale).round() as i32;
        let min_ph = (min_lh * scale).round() as i32;
        let max_pw = (1600.0 * scale).round() as i32;
        let max_ph = (1100.0 * scale).round() as i32;

        let mut start_pt = POINT::default();
        let mut start_rc = RECT::default();
        unsafe {
            if GetCursorPos(&mut start_pt).is_err() || GetWindowRect(hwnd, &mut start_rc).is_err()
            {
                return;
            }
        }

        let resize_e = dir.contains('e');
        let resize_w = dir.contains('w');
        let resize_s = dir.contains('s');
        let resize_n = dir.contains('n');
        if !resize_e && !resize_w && !resize_s && !resize_n {
            return;
        }

        let hwnd_val = hwnd.0 as usize;
        self.resizing.store(true, Ordering::SeqCst);
        let resize_flag = Arc::clone(&self.resizing);

        thread::spawn(move || {
            while resize_flag.load(Ordering::Relaxed) {
                let mut cur = POINT::default();
                unsafe {
                    if GetCursorPos(&mut cur).is_ok() {
                        let dx = cur.x - start_pt.x;
                        let dy = cur.y - start_pt.y;

                        let mut left = start_rc.left;
                        let mut right = start_rc.right;
                        let mut top = start_rc.top;
                        let mut bottom = start_rc.bottom;

                        if resize_e {
                            right = (start_rc.right + dx)
                                .clamp(start_rc.left + min_pw, start_rc.left + max_pw);
                        }
                        if resize_w {
                            left = (start_rc.left + dx)
                                .clamp(start_rc.right - max_pw, start_rc.right - min_pw);
                        }
                        if resize_s {
                            bottom = (start_rc.bottom + dy)
                                .clamp(start_rc.top + min_ph, start_rc.top + max_ph);
                        }
                        if resize_n {
                            top = (start_rc.top + dy)
                                .clamp(start_rc.bottom - max_ph, start_rc.bottom - min_ph);
                        }

                        let h = HWND(hwnd_val as *mut core::ffi::c_void);
                        let _ = SetWindowPos(
                            h,
                            HWND_TOPMOST,
                            left,
                            top,
                            right - left,
                            bottom - top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                thread::sleep(Duration::from_millis(8));
            }
        });
    }

    pub fn end_resize(&self, window: &WebviewWindow) -> Option<(i32, i32, f64, f64)> {
        self.resizing.store(false, Ordering::SeqCst);
        let hwnd = extract_hwnd(window)?;
        let scale = window.scale_factor().unwrap_or(1.0);
        let mut rc = RECT::default();
        unsafe {
            if GetWindowRect(hwnd, &mut rc).is_ok() {
                let lw = ((rc.right - rc.left) as f64) / scale;
                let lh = ((rc.bottom - rc.top) as f64) / scale;
                return Some((rc.left, rc.top, lw, lh));
            }
        }
        None
    }
}

pub fn spawn_global_hotkey_listener<F>(on_hotkey: F)
where
    F: Fn(i32) + Send + 'static,
{
    thread::spawn(move || unsafe {
        let null_hwnd = HWND(core::ptr::null_mut());
        // 1 = Alt+Shift+L (Toggle Click-Through Lock)
        // 2 = Alt+Shift+M (Cycle Widget Size Mode)
        // 3 = Alt+Shift+S (Show / Hide Widget)
        let mods = MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        let _ = RegisterHotKey(null_hwnd, 1, mods, b'L' as u32);
        let _ = RegisterHotKey(null_hwnd, 2, mods, b'M' as u32);
        let _ = RegisterHotKey(null_hwnd, 3, mods, b'S' as u32);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_hwnd, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY {
                let id = msg.wParam.0 as i32;
                on_hotkey(id);
            }
        }
    });
}
