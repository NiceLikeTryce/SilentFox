use std::{
    cell::Cell,
    mem::{size_of, zeroed},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::{
        Dwm::DwmFlush,
        Gdi::{
            EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow,
            UpdateWindow, DEVMODEW, ENUM_CURRENT_SETTINGS, HMONITOR, MONITORINFO, MONITORINFOEXW,
            MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
        },
    },
    UI::{
        Input::KeyboardAndMouse::{GetCapture, GetKeyState, ReleaseCapture, SetCapture, VK_LBUTTON},
        WindowsAndMessaging::{
            GetCursorPos, GetSystemMetrics, GetWindowPlacement, GetWindowRect, IsZoomed,
            KillTimer, PeekMessageW, SetForegroundWindow, SetTimer, SetWindowPlacement,
            SetWindowPos, ShowWindow, MSG, PM_REMOVE, SM_CXDRAG, SM_CYDRAG, SWP_FRAMECHANGED,
            SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOREDRAW, SWP_NOSENDCHANGING,
            SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_MAXIMIZE, SW_RESTORE, SW_SHOWNORMAL,
            WINDOWPLACEMENT, WINDOWPOS, WM_MOUSEMOVE,
        },
    },
};

pub const FLUSH_TIMER: usize = 0xC07C;
pub const TITLEBAR_TIMER: usize = 0xC07E;

const DEFAULT_REFRESH_HZ: u32 = 60;
const MIN_DRAG_HZ: u32 = 30;
const MAX_SC_MOVE_HZ: u32 = 60;
const MAX_CUSTOM_DRAG_HZ: u32 = 120;
const MAX_MEASURED_COST_US: u64 = 33_000;
const MAX_POST_MOVE_BREATHER_US: u64 = 8_000;
const MAX_FLUSH_DELAY_MS: u32 = 20;

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uperiod: u32) -> u32;
    fn timeEndPeriod(uperiod: u32) -> u32;
}

pub fn interval_for_hz(hz: u32) -> Duration {
    interval_for_hz_capped(hz, MAX_SC_MOVE_HZ)
}

pub fn custom_drag_interval_for_hz(hz: u32) -> Duration {
    interval_for_hz_capped(hz, MAX_CUSTOM_DRAG_HZ)
}

fn interval_for_hz_capped(hz: u32, max_hz: u32) -> Duration {
    let clamped = if hz < 30 {
        DEFAULT_REFRESH_HZ
    } else {
        hz.clamp(MIN_DRAG_HZ, max_hz)
    };
    Duration::from_micros(1_000_000 / u64::from(clamped))
}

fn next_deadline(
    started: Instant,
    finished: Instant,
    base_interval: Duration,
    smoothed_cost_us: u64,
) -> Instant {
    let adaptive = base_interval.max(Duration::from_micros(smoothed_cost_us.saturating_mul(2)));
    let from_start = started + adaptive;
    let breather = Duration::from_micros(smoothed_cost_us.min(MAX_POST_MOVE_BREATHER_US));
    let from_finish = finished + breather;
    from_start.max(from_finish)
}

unsafe fn monitor_refresh_hz(monitor: HMONITOR) -> u32 {
    if monitor == 0 {
        return DEFAULT_REFRESH_HZ;
    }
    let mut info: MONITORINFOEXW = zeroed();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast()) == 0 {
        return DEFAULT_REFRESH_HZ;
    }
    let mut mode: DEVMODEW = zeroed();
    mode.dmSize = size_of::<DEVMODEW>() as u16;
    if EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) == 0 {
        return DEFAULT_REFRESH_HZ;
    }
    mode.dmDisplayFrequency
}

unsafe fn span_interval(
    hwnd: HWND,
    proposed: Option<RECT>,
    cache: &Cell<Option<((HMONITOR, HMONITOR), Duration)>>,
    max_hz: u32,
) -> Duration {
    let pair = if let Some(rect) = proposed {
        let y = rect.top + (rect.bottom - rect.top) / 2;
        let left = MonitorFromPoint(POINT { x: rect.left + 1, y }, MONITOR_DEFAULTTONEAREST);
        let right = MonitorFromPoint(
            POINT {
                x: (rect.right - 1).max(rect.left + 1),
                y,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        (left, right)
    } else {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        (monitor, monitor)
    };
    if let Some((cached_pair, cached_interval)) = cache.get() {
        if cached_pair == pair {
            return cached_interval;
        }
    }
    let left_hz = monitor_refresh_hz(pair.0);
    let right_hz = if pair.1 == pair.0 {
        left_hz
    } else {
        monitor_refresh_hz(pair.1)
    };
    let slowest_hz = match (left_hz >= 30, right_hz >= 30) {
        (true, true) => left_hz.min(right_hz),
        (true, false) => left_hz,
        (false, true) => right_hz,
        (false, false) => DEFAULT_REFRESH_HZ,
    };
    let interval = interval_for_hz_capped(slowest_hz, max_hz);
    cache.set(Some((pair, interval)));
    interval
}

pub struct DragPacer {
    active: Cell<bool>,
    flushing: Cell<bool>,
    high_res_timer: Cell<bool>,
    in_move: Cell<Option<Instant>>,
    next_allowed: Cell<Option<Instant>>,
    pending_pos: Cell<Option<(i32, i32)>>,
    move_cost_us: Cell<u64>,
    monitor_cache: Cell<Option<((HMONITOR, HMONITOR), Duration)>>,
}

impl DragPacer {
    pub fn new() -> Self {
        Self {
            active: Cell::new(false),
            flushing: Cell::new(false),
            high_res_timer: Cell::new(false),
            in_move: Cell::new(None),
            next_allowed: Cell::new(None),
            pending_pos: Cell::new(None),
            move_cost_us: Cell::new(0),
            monitor_cache: Cell::new(None),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.get()
    }

    pub fn is_moving(&self) -> bool {
        self.active.get() && (self.in_move.get().is_some() || self.flushing.get())
    }

    fn release_timer_resolution(&self) {
        if self.high_res_timer.replace(false) {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }

    pub unsafe fn on_enter(&self, hwnd: HWND) {
        self.active.set(true);
        self.in_move.set(None);
        self.next_allowed.set(None);
        self.pending_pos.set(None);
        self.move_cost_us.set(0);
        self.monitor_cache.set(None);
        if !self.high_res_timer.get() && timeBeginPeriod(1) == 0 {
            self.high_res_timer.set(true);
        }
        UpdateWindow(hwnd);
    }

    pub unsafe fn on_exit(&self, hwnd: HWND) {
        self.active.set(false);
        KillTimer(hwnd, FLUSH_TIMER);
        self.release_timer_resolution();
        if let Some((x, y)) = self.pending_pos.take() {
            self.flushing.set(true);
            SetWindowPos(
                hwnd,
                0,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            self.flushing.set(false);
        }
        self.in_move.set(None);
        self.next_allowed.set(None);
        self.monitor_cache.set(None);
    }

    pub unsafe fn on_flush_timer(&self, hwnd: HWND) {
        KillTimer(hwnd, FLUSH_TIMER);
        if !self.active.get() {
            self.pending_pos.set(None);
            return;
        }
        if let Some((x, y)) = self.pending_pos.take() {
            let now = Instant::now();
            self.in_move.set(Some(now));
            self.flushing.set(true);
            SetWindowPos(
                hwnd,
                0,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            self.flushing.set(false);
            if self.in_move.take().is_some() {
                self.record_move_complete(hwnd, now, Instant::now(), None);
            }
        }
    }

    /// Returns true if the move was suppressed and the caller should return 0.
    pub unsafe fn on_pos_changing(&self, hwnd: HWND, pos: &mut WINDOWPOS) -> bool {
        if !self.active.get() || self.flushing.get() {
            return false;
        }
        let mut current: RECT = zeroed();
        let has_rect = GetWindowRect(hwnd, &mut current) != 0;
        let width = current.right - current.left;
        let height = current.bottom - current.top;
        let same_size = pos.flags & SWP_NOSIZE != 0
            || (has_rect && pos.cx == width && pos.cy == height);
        let pure_move = same_size
            && pos.flags & SWP_NOMOVE == 0
            && pos.flags & (SWP_SHOWWINDOW | SWP_HIDEWINDOW | SWP_FRAMECHANGED) == 0;
        if !pure_move {
            if self.pending_pos.take().is_some() {
                KillTimer(hwnd, FLUSH_TIMER);
            }
            self.in_move.set(None);
            self.next_allowed.set(None);
            return false;
        }
        if has_rect && pos.x == current.left && pos.y == current.top {
            pos.flags |= SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOREDRAW;
            return true;
        }
        let now = Instant::now();
        if let Some(deadline) = self.next_allowed.get() {
            if now < deadline {
                let had_pending = self.pending_pos.replace(Some((pos.x, pos.y))).is_some();
                if !had_pending {
                    let delay_ms = deadline
                        .saturating_duration_since(now)
                        .as_millis()
                        .clamp(1, u128::from(MAX_FLUSH_DELAY_MS)) as u32;
                    SetTimer(hwnd, FLUSH_TIMER, delay_ms, None);
                }
                pos.flags |= SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOREDRAW;
                return true;
            }
        }
        if self.pending_pos.take().is_some() {
            KillTimer(hwnd, FLUSH_TIMER);
        }
        let proposed = has_rect.then_some(RECT {
            left: pos.x,
            top: pos.y,
            right: pos.x + width,
            bottom: pos.y + height,
        });
        let base = span_interval(hwnd, proposed, &self.monitor_cache, MAX_SC_MOVE_HZ);
        self.in_move.set(Some(now));
        self.next_allowed.set(Some(now + base));
        false
    }

    pub unsafe fn on_pos_changed(&self, hwnd: HWND) {
        if !self.active.get() {
            return;
        }
        if let Some(started) = self.in_move.take() {
            let mut rect: RECT = zeroed();
            let current = (GetWindowRect(hwnd, &mut rect) != 0).then_some(rect);
            self.record_move_complete(hwnd, started, Instant::now(), current);
        }
    }

    unsafe fn record_move_complete(
        &self,
        hwnd: HWND,
        started: Instant,
        finished: Instant,
        rect: Option<RECT>,
    ) {
        let cost_us = finished
            .duration_since(started)
            .as_micros()
            .min(u128::from(MAX_MEASURED_COST_US)) as u64;
        let previous = self.move_cost_us.get();
        let smoothed = if previous == 0 {
            cost_us
        } else {
            (previous * 3 + cost_us) / 4
        };
        self.move_cost_us.set(smoothed);
        let base = span_interval(hwnd, rect, &self.monitor_cache, MAX_SC_MOVE_HZ);
        self.next_allowed
            .set(Some(next_deadline(started, finished, base, smoothed)));
    }
}

impl Drop for DragPacer {
    fn drop(&mut self) {
        self.release_timer_resolution();
    }
}

pub fn restored_drag_rect(
    cursor: POINT,
    drag_start: POINT,
    maximized_rect: RECT,
    normal_rect: RECT,
    work_area: RECT,
    titlebar_height: i32,
    right_controls_width: i32,
) -> RECT {
    let work_w = (work_area.right - work_area.left).max(400);
    let work_h = (work_area.bottom - work_area.top).max(230);
    let mut width = normal_rect.right - normal_rect.left;
    let mut height = normal_rect.bottom - normal_rect.top;
    if width < 400 || height < 230 {
        width = 920.min(work_w);
        height = 650.min(work_h);
    } else if width >= work_w && height >= work_h {
        width = (work_w - 160).max(920).min(work_w);
        height = (work_h - 100).max(650).min(work_h);
    } else {
        width = width.clamp(400, work_w);
        height = height.clamp(230, work_h);
    }
    let max_w = (maximized_rect.right - maximized_rect.left).max(1);
    let ratio = ((drag_start.x - maximized_rect.left) as f64 / max_w as f64).clamp(0.0, 1.0);
    let max_offset_x = (width - right_controls_width.max(0)).max(0);
    let offset_x = (ratio * width as f64)
        .round()
        .clamp(8.0_f64.min(max_offset_x as f64), max_offset_x as f64) as i32;
    let max_offset_y = titlebar_height.max(12);
    let offset_y = (drag_start.y - maximized_rect.top).clamp(6, max_offset_y);
    let left = cursor.x - offset_x;
    let top = cursor.y - offset_y;
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

#[derive(Clone, Copy)]
struct DragSession {
    start_cursor: POINT,
    orig_rect: RECT,
    was_maximized: bool,
    dragging: bool,
    grip: POINT,
    size: (i32, i32),
    last_pos: (i32, i32),
}

/// Handles mouse titlebar dragging directly via SetCapture + live GetCursorPos + DwmFlush.
/// This bypasses Windows' SC_MOVE modal loop so high-polling mice never flood NtUserSetWindowPos
/// and the window always tracks the live cursor without building a DWM backlog.
pub struct TitlebarDrag {
    session: Cell<Option<DragSession>>,
    moving_now: Cell<bool>,
    timer_armed: Cell<bool>,
    high_res_timer: Cell<bool>,
    next_allowed: Cell<Option<Instant>>,
    monitor_cache: Cell<Option<((HMONITOR, HMONITOR), Duration)>>,
}

impl TitlebarDrag {
    pub fn new() -> Self {
        Self {
            session: Cell::new(None),
            moving_now: Cell::new(false),
            timer_armed: Cell::new(false),
            high_res_timer: Cell::new(false),
            next_allowed: Cell::new(None),
            monitor_cache: Cell::new(None),
        }
    }

    pub fn is_captured(&self) -> bool {
        self.session.get().is_some()
    }

    pub fn is_dragging(&self) -> bool {
        self.session.get().is_some_and(|s| s.dragging)
    }

    pub fn is_moving(&self) -> bool {
        self.moving_now.get()
    }

    fn release_timer_resolution(&self) {
        if self.high_res_timer.replace(false) {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }

    pub unsafe fn on_nc_lbutton_down(&self, hwnd: HWND, fallback_point: POINT) -> bool {
        let mut cursor = fallback_point;
        let _ = GetCursorPos(&mut cursor);
        let mut orig_rect: RECT = zeroed();
        if GetWindowRect(hwnd, &mut orig_rect) == 0 {
            return false;
        }
        let was_maximized = IsZoomed(hwnd) != 0;
        SetForegroundWindow(hwnd);
        self.session.set(Some(DragSession {
            start_cursor: cursor,
            orig_rect,
            was_maximized,
            dragging: false,
            grip: POINT {
                x: cursor.x - orig_rect.left,
                y: cursor.y - orig_rect.top,
            },
            size: (orig_rect.right - orig_rect.left, orig_rect.bottom - orig_rect.top),
            last_pos: (orig_rect.left, orig_rect.top),
        }));
        self.timer_armed.set(false);
        self.next_allowed.set(None);
        self.monitor_cache.set(None);
        SetCapture(hwnd);
        true
    }

    /// Returns Some(true) if a real drag just finished, Some(false) if it was only a click,
    /// or None if no capture was active.
    pub unsafe fn on_mouse_move(
        &self,
        hwnd: HWND,
        titlebar_height: i32,
        right_controls_width: i32,
    ) -> Option<bool> {
        let mut session = self.session.get()?;
        if GetCapture() != hwnd || GetKeyState(VK_LBUTTON as i32) >= 0 {
            return Some(self.finish(hwnd, false));
        }
        // Discard any queued intermediate mouse moves so we always jump straight to the live cursor.
        let mut discarded: MSG = zeroed();
        while PeekMessageW(&mut discarded, hwnd, WM_MOUSEMOVE, WM_MOUSEMOVE, PM_REMOVE) != 0 {}

        let mut cursor: POINT = zeroed();
        if GetCursorPos(&mut cursor) == 0 {
            return None;
        }
        if !session.dragging {
            let threshold_x = if session.was_maximized {
                GetSystemMetrics(SM_CXDRAG).max(4)
            } else {
                (GetSystemMetrics(SM_CXDRAG) / 2).max(2)
            };
            let threshold_y = if session.was_maximized {
                GetSystemMetrics(SM_CYDRAG).max(4)
            } else {
                (GetSystemMetrics(SM_CYDRAG) / 2).max(2)
            };
            if (cursor.x - session.start_cursor.x).abs() < threshold_x
                && (cursor.y - session.start_cursor.y).abs() < threshold_y
            {
                return None;
            }
            if !self.high_res_timer.get() && timeBeginPeriod(1) == 0 {
                self.high_res_timer.set(true);
            }
            if session.was_maximized {
                let restored = restore_at_cursor(
                    hwnd,
                    cursor,
                    session.start_cursor,
                    titlebar_height,
                    right_controls_width,
                );
                session.grip = POINT {
                    x: cursor.x - restored.left,
                    y: cursor.y - restored.top,
                };
                session.size = (
                    (restored.right - restored.left).max(400),
                    (restored.bottom - restored.top).max(230),
                );
                session.last_pos = (restored.left, restored.top);
            }
            session.dragging = true;
            self.session.set(Some(session));
            UpdateWindow(hwnd);
        }
        self.step_to_cursor(hwnd, cursor);
        None
    }

    pub unsafe fn on_timer(&self, hwnd: HWND) -> Option<bool> {
        KillTimer(hwnd, TITLEBAR_TIMER);
        self.timer_armed.set(false);
        let session = self.session.get()?;
        if !session.dragging {
            return None;
        }
        if GetCapture() != hwnd || GetKeyState(VK_LBUTTON as i32) >= 0 {
            return Some(self.finish(hwnd, false));
        }
        let mut cursor: POINT = zeroed();
        if GetCursorPos(&mut cursor) != 0 {
            self.step_to_cursor(hwnd, cursor);
        }
        None
    }

    unsafe fn step_to_cursor(&self, hwnd: HWND, cursor: POINT) {
        let Some(mut session) = self.session.get() else {
            return;
        };
        let target_x = cursor.x - session.grip.x;
        let target_y = cursor.y - session.grip.y;
        if (target_x, target_y) == session.last_pos {
            return;
        }
        let now = Instant::now();
        if let Some(deadline) = self.next_allowed.get() {
            if now < deadline {
                if !self.timer_armed.get() {
                    let delay_ms = deadline
                        .saturating_duration_since(now)
                        .as_millis()
                        .clamp(1, u128::from(MAX_FLUSH_DELAY_MS)) as u32;
                    if SetTimer(hwnd, TITLEBAR_TIMER, delay_ms, None) != 0 {
                        self.timer_armed.set(true);
                    }
                }
                return;
            }
        }
        if self.timer_armed.replace(false) {
            KillTimer(hwnd, TITLEBAR_TIMER);
        }
        let proposed = RECT {
            left: target_x,
            top: target_y,
            right: target_x + session.size.0,
            bottom: target_y + session.size.1,
        };
        let base = span_interval(hwnd, Some(proposed), &self.monitor_cache, MAX_CUSTOM_DRAG_HZ);
        self.moving_now.set(true);
        SetWindowPos(
            hwnd,
            0,
            target_x,
            target_y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
        );
        // Wait for DWM to finish compositing this move so frames never pile up in the compositor.
        let _ = DwmFlush();
        self.moving_now.set(false);
        session.last_pos = (target_x, target_y);
        self.session.set(Some(session));
        let finished = Instant::now();
        self.next_allowed.set(Some((now + base).max(finished)));
    }

    /// Ends the drag cleanly. Returns true if the window actually moved/restored during the drag.
    pub unsafe fn finish(&self, hwnd: HWND, allow_top_snap: bool) -> bool {
        let Some(session) = self.session.take() else {
            return false;
        };
        if self.timer_armed.replace(false) {
            KillTimer(hwnd, TITLEBAR_TIMER);
        }
        self.release_timer_resolution();
        self.next_allowed.set(None);
        self.monitor_cache.set(None);
        if GetCapture() == hwnd {
            ReleaseCapture();
        }
        if !session.dragging {
            return false;
        }
        let mut cursor: POINT = zeroed();
        if GetCursorPos(&mut cursor) != 0 {
            let target_x = cursor.x - session.grip.x;
            let target_y = cursor.y - session.grip.y;
            SetWindowPos(
                hwnd,
                0,
                target_x,
                target_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if allow_top_snap {
                let mut monitor: MONITORINFO = zeroed();
                monitor.cbSize = size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(
                    MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
                    &mut monitor,
                ) != 0
                    && cursor.y <= monitor.rcMonitor.top + 1
                {
                    ShowWindow(hwnd, SW_MAXIMIZE);
                }
            }
        }
        true
    }

    /// Cancels an active drag (e.g. Escape key) and restores the window's original position.
    pub unsafe fn cancel_and_revert(&self, hwnd: HWND) -> bool {
        let Some(session) = self.session.take() else {
            return false;
        };
        if self.timer_armed.replace(false) {
            KillTimer(hwnd, TITLEBAR_TIMER);
        }
        self.release_timer_resolution();
        self.next_allowed.set(None);
        self.monitor_cache.set(None);
        if GetCapture() == hwnd {
            ReleaseCapture();
        }
        if !session.dragging {
            return false;
        }
        if session.was_maximized {
            ShowWindow(hwnd, SW_MAXIMIZE);
        } else {
            let r = session.orig_rect;
            SetWindowPos(
                hwnd,
                0,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        true
    }
}

impl Drop for TitlebarDrag {
    fn drop(&mut self) {
        self.release_timer_resolution();
    }
}

unsafe fn restore_at_cursor(
    hwnd: HWND,
    cursor: POINT,
    drag_start: POINT,
    titlebar_height: i32,
    right_controls_width: i32,
) -> RECT {
    let mut maximized_rect: RECT = zeroed();
    if GetWindowRect(hwnd, &mut maximized_rect) == 0 {
        ShowWindow(hwnd, SW_RESTORE);
        let mut rect: RECT = zeroed();
        GetWindowRect(hwnd, &mut rect);
        return rect;
    }
    let mut placement: WINDOWPLACEMENT = zeroed();
    placement.length = size_of::<WINDOWPLACEMENT>() as u32;
    let has_placement = GetWindowPlacement(hwnd, &mut placement) != 0;
    let mut monitor: MONITORINFO = zeroed();
    monitor.cbSize = size_of::<MONITORINFO>() as u32;
    let work_area = if GetMonitorInfoW(
        MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    ) != 0
    {
        monitor.rcWork
    } else {
        maximized_rect
    };
    let normal_rect = if has_placement {
        placement.rcNormalPosition
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 920,
            bottom: 650,
        }
    };
    let target = restored_drag_rect(
        cursor,
        drag_start,
        maximized_rect,
        normal_rect,
        work_area,
        titlebar_height,
        right_controls_width,
    );
    let width = target.right - target.left;
    let height = target.bottom - target.top;
    if has_placement {
        let mut primary: MONITORINFO = zeroed();
        primary.cbSize = size_of::<MONITORINFO>() as u32;
        let (ws_dx, ws_dy) = if GetMonitorInfoW(
            MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
            &mut primary,
        ) != 0
        {
            (
                primary.rcWork.left - primary.rcMonitor.left,
                primary.rcWork.top - primary.rcMonitor.top,
            )
        } else {
            (0, 0)
        };
        placement.showCmd = SW_SHOWNORMAL as u32;
        placement.rcNormalPosition = RECT {
            left: target.left - ws_dx,
            top: target.top - ws_dy,
            right: target.right - ws_dx,
            bottom: target.bottom - ws_dy,
        };
        SetWindowPlacement(hwnd, &placement);
    } else {
        ShowWindow(hwnd, SW_RESTORE);
    }
    SetWindowPos(
        hwnd,
        0,
        target.left,
        target.top,
        width,
        height,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    target
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_windows_gui as nwg;

    #[test]
    fn refresh_rate_interval_matches_monitor_and_clamps_high_rates() {
        assert_eq!(interval_for_hz(0), Duration::from_micros(16_666));
        assert_eq!(interval_for_hz(30), Duration::from_micros(33_333));
        assert_eq!(interval_for_hz(60), Duration::from_micros(16_666));
        assert_eq!(interval_for_hz(144), Duration::from_micros(16_666));
        assert_eq!(interval_for_hz(360), Duration::from_micros(16_666));

        assert_eq!(custom_drag_interval_for_hz(60), Duration::from_micros(16_666));
        assert_eq!(custom_drag_interval_for_hz(360), Duration::from_micros(8_333));
    }

    #[test]
    fn adaptive_deadline_backs_off_when_move_takes_longer_than_frame() {
        let start = Instant::now();
        let fast_finish = start + Duration::from_millis(1);
        let base_60 = interval_for_hz(60);
        let fast_deadline = next_deadline(start, fast_finish, base_60, 1_000);
        assert_eq!(fast_deadline.duration_since(start), base_60);

        let slow_finish = start + Duration::from_millis(12);
        let slow_deadline = next_deadline(start, slow_finish, interval_for_hz(360), 12_000);
        assert!(slow_deadline >= slow_finish + Duration::from_millis(8));
        assert_eq!(slow_deadline.duration_since(start), Duration::from_millis(24));
    }

    #[test]
    fn pacer_throttles_rapid_moves_and_clears_pending_on_resize() {
        nwg::init().unwrap();
        let mut window = nwg::Window::default();
        nwg::Window::builder()
            .position((-10000, -10000))
            .size((400, 300))
            .build(&mut window)
            .unwrap();
        let hwnd = window.handle.hwnd().unwrap() as HWND;
        let pacer = DragPacer::new();
        unsafe {
            pacer.on_enter(hwnd);
            let mut rect: RECT = zeroed();
            assert_ne!(GetWindowRect(hwnd, &mut rect), 0);
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;

            let mut first = WINDOWPOS {
                hwnd,
                hwndInsertAfter: 0,
                x: rect.left + 10,
                y: rect.top + 10,
                cx: w,
                cy: h,
                flags: SWP_NOZORDER | SWP_NOSIZE,
            };
            assert!(!pacer.on_pos_changing(hwnd, &mut first));
            pacer.on_pos_changed(hwnd);

            let mut second = WINDOWPOS {
                hwnd,
                hwndInsertAfter: 0,
                x: rect.left + 20,
                y: rect.top + 20,
                cx: w,
                cy: h,
                flags: SWP_NOZORDER | SWP_NOSIZE,
            };
            assert!(pacer.on_pos_changing(hwnd, &mut second));
            assert_ne!(second.flags & SWP_NOMOVE, 0);
            assert_eq!(pacer.pending_pos.get(), Some((rect.left + 20, rect.top + 20)));

            let mut resize = WINDOWPOS {
                hwnd,
                hwndInsertAfter: 0,
                x: rect.left + 30,
                y: rect.top + 30,
                cx: w + 100,
                cy: h + 50,
                flags: SWP_NOZORDER,
            };
            assert!(!pacer.on_pos_changing(hwnd, &mut resize));
            assert_eq!(pacer.pending_pos.get(), None);

            pacer.on_exit(hwnd);
            assert!(!pacer.is_active());
        }
    }

    #[test]
    fn restored_drag_keeps_cursor_proportionally_on_titlebar_and_off_caption_buttons() {
        let max_rect = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let work = max_rect;
        let normal = RECT {
            left: 200,
            top: 100,
            right: 1400,
            bottom: 900,
        };
        let start = POINT { x: 960, y: 18 };
        let cursor = POINT { x: 970, y: 30 };
        let restored = restored_drag_rect(cursor, start, max_rect, normal, work, 38, 128);
        assert_eq!(restored.right - restored.left, 1200);
        assert_eq!(restored.bottom - restored.top, 800);
        assert_eq!(restored.left, 370);
        assert_eq!(restored.top, 12);

        let right_start = POINT { x: 1860, y: 18 };
        let right_cursor = POINT { x: 1850, y: 28 };
        let right_restored =
            restored_drag_rect(right_cursor, right_start, max_rect, normal, work, 38, 128);
        assert!(right_cursor.x <= right_restored.right - 128);
        assert!(right_cursor.x >= right_restored.left);
    }

    #[test]
    fn restored_drag_shrinks_oversized_saved_bounds_on_secondary_monitor() {
        let work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let oversized = RECT {
            left: -2276,
            top: 5,
            right: -342,
            bottom: 1099,
        };
        let start = POINT { x: -960, y: 20 };
        let cursor = POINT { x: -950, y: 32 };
        let restored = restored_drag_rect(cursor, start, work, oversized, work, 38, 128);
        assert!(restored.right - restored.left < 1920);
        assert!(restored.bottom - restored.top < 1080);
        assert!(cursor.x > restored.left && cursor.x < restored.right);
        assert!(cursor.y > restored.top && cursor.y < restored.top + 40);
    }
}
