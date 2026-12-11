use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    path::PathBuf,
    rc::Rc,
    sync::Once,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::{
        Dwm::DwmSetWindowAttribute,
        Gdi::{
            BeginPaint, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteObject,
            DrawTextW, EndPaint, FillRect, GetStockObject, InvalidateRect, LineTo, MoveToEx,
            RoundRect, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, DT_END_ELLIPSIS,
            DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FW_NORMAL, FW_SEMIBOLD, HOLLOW_BRUSH,
            PAINTSTRUCT, PS_SOLID, TRANSPARENT,
        },
    },
    UI::{
        Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        Shell::ShellExecuteW,
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW,
            RegisterClassExW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
            GWLP_USERDATA, SWP_NOACTIVATE, SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE,
            WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT,
            WNDCLASSEXW, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
};

use crate::{
    chrome,
    engine::{DownloadInfo, DownloadState, Event, Events},
    theme,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const POPUP_WIDTH: i32 = 360;
const HEADER_HEIGHT: i32 = 38;
const ROW_HEIGHT: i32 = 58;
const FOOTER_HEIGHT: i32 = 38;
const MAX_VISIBLE_ROWS: usize = 6;
const MAX_ITEMS: usize = 25;

pub fn format_bytes(bytes: i64) -> String {
    if bytes <= 0 {
        return "0 B".to_string();
    }
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_progress(received: i64, total: i64, state: DownloadState, paused: bool) -> String {
    match state {
        DownloadState::Completed => {
            if total > 0 {
                format!("Completed  ·  {}", format_bytes(total))
            } else if received > 0 {
                format!("Completed  ·  {}", format_bytes(received))
            } else {
                "Completed".to_string()
            }
        }
        DownloadState::Interrupted => "Canceled".to_string(),
        DownloadState::InProgress => {
            let prefix = if paused { "Paused  ·  " } else { "" };
            if total > 0 {
                format!("{prefix}{} of {}", format_bytes(received), format_bytes(total))
            } else if paused {
                format!("Paused  ·  {}", format_bytes(received))
            } else {
                format!("Downloading  ·  {}", format_bytes(received))
            }
        }
    }
}

pub struct Downloads {
    items: Rc<RefCell<Vec<DownloadInfo>>>,
    popup: Cell<HWND>,
    hover: Cell<Option<(usize, bool)>>, // (row_index, is_folder_or_cancel_btn)
    hover_clear: Cell<bool>,
    has_session_download: Cell<bool>,
    events: RefCell<Option<Events>>,
}

impl Downloads {
    pub fn new() -> Self {
        Self {
            items: Rc::new(RefCell::new(Vec::new())),
            popup: Cell::new(0),
            hover: Cell::new(None),
            hover_clear: Cell::new(false),
            has_session_download: Cell::new(false),
            events: RefCell::new(None),
        }
    }

    pub fn set_events(&self, events: Events) {
        self.events.replace(Some(events));
    }

    fn retry(&self, uri: &str) {
        if let Some(events) = self.events.borrow().as_ref() {
            events.post(Event::RetryDownload(uri.to_string()));
        }
    }

    pub fn has_session_download(&self) -> bool {
        self.has_session_download.get()
    }

    pub fn upsert(&self, info: DownloadInfo) {
        self.has_session_download.set(true);
        let mut items = self.items.borrow_mut();
        if let Some(existing) = items.iter_mut().find(|item| item.id == info.id) {
            *existing = info;
        } else {
            items.insert(0, info);
            items.truncate(MAX_ITEMS);
        }
        drop(items);
        let hwnd = self.popup.get();
        if hwnd != 0 {
            unsafe {
                let _ = InvalidateRect(hwnd, std::ptr::null(), 0);
            }
        }
    }

    pub fn active_count(&self) -> usize {
        self.items
            .borrow()
            .iter()
            .filter(|d| d.state == DownloadState::InProgress)
            .count()
    }

    pub fn is_open(&self) -> bool {
        self.popup.get() != 0
    }

    pub fn hide(&self) {
        let hwnd = self.popup.replace(0);
        if hwnd != 0 {
            unsafe {
                DestroyWindow(hwnd);
            }
        }
    }

    pub fn toggle(self: &Rc<Self>, owner: HWND, anchor: RECT) {
        if self.is_open() {
            self.hide();
            return;
        }
        unsafe {
            let count = self.items.borrow().len().clamp(1, MAX_VISIBLE_ROWS);
            let h = HEADER_HEIGHT + (count as i32 * ROW_HEIGHT) + FOOTER_HEIGHT;
            let x = (anchor.right - POPUP_WIDTH).max(8);
            let y = anchor.bottom + 4;
            let state = Rc::into_raw(self.clone()) as isize;
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                popup_class(),
                [0u16].as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                x,
                y,
                POPUP_WIDTH,
                h,
                owner,
                0,
                0,
                state as *const _,
            );
            if hwnd != 0 {
                let round = 2u32;
                let _ = DwmSetWindowAttribute(hwnd, 33, (&round as *const u32).cast(), 4);
                let border = theme::current().field;
                let _ = DwmSetWindowAttribute(hwnd, 34, (&border as *const u32).cast(), 4);
                let region = CreateRoundRectRgn(0, 0, POPUP_WIDTH + 1, h + 1, 22, 22);
                if region != 0 && SetWindowRgn(hwnd, region, 1) == 0 {
                    DeleteObject(region as _);
                }
                self.popup.set(hwnd);
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
            } else {
                drop(Rc::from_raw(state as *const Self));
            }
        }
    }

    fn clear_finished(&self) {
        self.items
            .borrow_mut()
            .retain(|item| item.state == DownloadState::InProgress);
        let hwnd = self.popup.get();
        if hwnd != 0 {
            unsafe {
                let count = self.items.borrow().len().clamp(1, MAX_VISIBLE_ROWS);
                let h = HEADER_HEIGHT + (count as i32 * ROW_HEIGHT) + FOOTER_HEIGHT;
                SetWindowPos(
                    hwnd,
                    0,
                    0,
                    0,
                    POPUP_WIDTH,
                    h,
                    0x0002 | 0x0004 | SWP_NOACTIVATE,
                );
                let region = CreateRoundRectRgn(0, 0, POPUP_WIDTH + 1, h + 1, 22, 22);
                if region != 0 && SetWindowRgn(hwnd, region, 1) == 0 {
                    DeleteObject(region as _);
                }
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
        }
    }
}

fn popup_class() -> *const u16 {
    static CLASS_NAME: [u16; 19] = [
        b'S' as u16, b'i' as u16, b'l' as u16, b'e' as u16, b'n' as u16, b't' as u16,
        b'F' as u16, b'o' as u16, b'x' as u16, b'D' as u16, b'o' as u16, b'w' as u16,
        b'n' as u16, b'l' as u16, b'o' as u16, b'a' as u16, b'd' as u16, b's' as u16,
        0,
    ];
    static INIT: Once = Once::new();
    INIT.call_once(|| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(popup_wndproc),
            lpszClassName: CLASS_NAME.as_ptr(),
            ..zeroed()
        };
        RegisterClassExW(&wc);
    });
    CLASS_NAME.as_ptr()
}

unsafe fn open_path(path: &str, select_in_folder: bool) {
    if select_in_folder {
        let _ = std::process::Command::new("explorer.exe")
            .arg(format!("/select,{path}"))
            .spawn();
    } else {
        let wide = chrome::wide(path);
        let op = chrome::wide("open");
        ShellExecuteW(0, op.as_ptr(), wide.as_ptr(), std::ptr::null(), std::ptr::null(), 1);
    }
}

fn downloads_folder() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads"))
        .unwrap_or_else(|| PathBuf::from("."))
}

unsafe extern "system" fn popup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    const WM_NCCREATE: u32 = 0x0081;
    if msg == WM_NCCREATE {
        let cs = &*(lparam as *const windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Downloads;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &*ptr;
    match msg {
        WM_ERASEBKGND => 1,
        WM_ACTIVATE if (wparam & 0xffff) as u32 == WA_INACTIVE => {
            state.popup.set(0);
            ShowWindow(hwnd, SW_HIDE);
            DestroyWindow(hwnd);
            0
        }
        WM_KEYDOWN if wparam == 0x1b => {
            state.popup.set(0);
            DestroyWindow(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut tme);
            let x = lparam as i16 as i32;
            let y = (lparam >> 16) as i16 as i32;
            let mut rect: RECT = zeroed();
            GetClientRect(hwnd, &mut rect);
            let items_len = state.items.borrow().len().min(MAX_VISIBLE_ROWS);
            let next_hover = if y >= HEADER_HEIGHT && y < HEADER_HEIGHT + items_len as i32 * ROW_HEIGHT
            {
                let row = ((y - HEADER_HEIGHT) / ROW_HEIGHT) as usize;
                let action_hit = x >= POPUP_WIDTH - 76;
                Some((row, action_hit))
            } else {
                None
            };
            let next_clear = y >= rect.bottom - FOOTER_HEIGHT && x >= POPUP_WIDTH - 96;
            if next_hover != state.hover.get() || next_clear != state.hover_clear.get() {
                state.hover.set(next_hover);
                state.hover_clear.set(next_clear);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            state.hover.set(None);
            state.hover_clear.set(false);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_LBUTTONUP => {
            let x = lparam as i16 as i32;
            let y = (lparam >> 16) as i16 as i32;
            let mut rect: RECT = zeroed();
            GetClientRect(hwnd, &mut rect);
            if y >= rect.bottom - FOOTER_HEIGHT {
                if x >= POPUP_WIDTH - 96 {
                    state.clear_finished();
                } else {
                    let folder = downloads_folder();
                    open_path(&folder.to_string_lossy(), false);
                    state.popup.set(0);
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            if y >= HEADER_HEIGHT {
                let row = ((y - HEADER_HEIGHT) / ROW_HEIGHT) as usize;
                let item = state.items.borrow().get(row).cloned();
                if let Some(item) = item {
                    let action_hit = x >= POPUP_WIDTH - 76;
                    let pause_hit = (POPUP_WIDTH - 140..POPUP_WIDTH - 76).contains(&x);
                    if item.state == DownloadState::InProgress && action_hit {
                        if let Some(op) = &item.operation {
                            let _ = op.Cancel();
                        }
                    } else if item.state == DownloadState::InProgress && pause_hit {
                        if let Some(op) = &item.operation {
                            if item.paused {
                                let _ = op.Resume();
                            } else {
                                let _ = op.Pause();
                            }
                        }
                    } else if action_hit
                        && item.state == DownloadState::Interrupted
                        && !item.uri.is_empty()
                    {
                        state.retry(&item.uri);
                        state.popup.set(0);
                        DestroyWindow(hwnd);
                    } else if action_hit {
                        open_path(&item.path, true);
                    } else if item.state == DownloadState::Completed {
                        open_path(&item.path, false);
                        state.popup.set(0);
                        DestroyWindow(hwnd);
                    }
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut rect: RECT = zeroed();
            GetClientRect(hwnd, &mut rect);
            let palette = theme::current();
            let bg = CreateSolidBrush(palette.panel);
            FillRect(dc, &rect, bg);
            DeleteObject(bg as _);
            SetBkMode(dc, TRANSPARENT as i32);

            let title_font = CreateFontW(
                -14, 0, 0, 0, FW_SEMIBOLD as i32, 0, 0, 0, 0, 0, 0, 0, 0,
                chrome::wide("Segoe UI").as_ptr(),
            );
            let body_font = CreateFontW(
                -12, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, 0, 0, 0, 0, 0,
                chrome::wide("Segoe UI").as_ptr(),
            );

            let old_font = SelectObject(dc, title_font as _);
            SetTextColor(dc, palette.panel_ink);
            let mut hdr = RECT {
                left: 14,
                top: 0,
                right: rect.right - 14,
                bottom: HEADER_HEIGHT,
            };
            let mut hdr_w = chrome::wide("Downloads");
            DrawTextW(
                dc,
                hdr_w.as_mut_ptr(),
                -1,
                &mut hdr,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let sep_pen = CreatePen(PS_SOLID, 1, palette.field);
            let old_pen = SelectObject(dc, sep_pen as _);
            MoveToEx(dc, 0, HEADER_HEIGHT - 1, std::ptr::null_mut());
            LineTo(dc, rect.right, HEADER_HEIGHT - 1);

            let items = state.items.borrow();
            if items.is_empty() {
                SelectObject(dc, body_font as _);
                SetTextColor(dc, palette.panel_ink);
                let mut empty = RECT {
                    left: 14,
                    top: HEADER_HEIGHT,
                    right: rect.right - 14,
                    bottom: rect.bottom - FOOTER_HEIGHT,
                };
                let mut msg = chrome::wide("No recent downloads");
                DrawTextW(
                    dc,
                    msg.as_mut_ptr(),
                    -1,
                    &mut empty,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            } else {
                for (i, item) in items.iter().take(MAX_VISIBLE_ROWS).enumerate() {
                    let top = HEADER_HEIGHT + i as i32 * ROW_HEIGHT;
                    let row_rect = RECT {
                        left: 6,
                        top: top + 3,
                        right: rect.right - 6,
                        bottom: top + ROW_HEIGHT - 3,
                    };
                    if state.hover.get().is_some_and(|(r, _)| r == i) {
                        let hover_bg = CreateSolidBrush(palette.field);
                        let old_b = SelectObject(dc, hover_bg as _);
                        RoundRect(
                            dc,
                            row_rect.left,
                            row_rect.top,
                            row_rect.right,
                            row_rect.bottom,
                            8,
                            8,
                        );
                        SelectObject(dc, old_b);
                        DeleteObject(hover_bg as _);
                    }
                    let text_right = if item.state == DownloadState::InProgress {
                        rect.right - 144
                    } else {
                        rect.right - 82
                    };
                    SelectObject(dc, title_font as _);
                    SetTextColor(dc, palette.panel_ink);
                    let mut name_rect = RECT {
                        left: 14,
                        top: top + 7,
                        right: text_right,
                        bottom: top + 27,
                    };
                    let mut name_w = chrome::wide(&item.filename);
                    DrawTextW(
                        dc,
                        name_w.as_mut_ptr(),
                        -1,
                        &mut name_rect,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );

                    SelectObject(dc, body_font as _);
                    SetTextColor(dc, palette.ink);
                    let sub_text =
                        format_progress(item.received, item.total, item.state, item.paused);
                    let mut sub_rect = RECT {
                        left: 14,
                        top: top + 28,
                        right: text_right,
                        bottom: top + 46,
                    };
                    let mut sub_w = chrome::wide(&sub_text);
                    DrawTextW(
                        dc,
                        sub_w.as_mut_ptr(),
                        -1,
                        &mut sub_rect,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );

                    if item.state == DownloadState::InProgress {
                        let pause_label = if item.paused { "Resume" } else { "Pause" };
                        let mut pause_rect = RECT {
                            left: rect.right - 138,
                            top: top + 14,
                            right: rect.right - 78,
                            bottom: top + 42,
                        };
                        let mut pause_w = chrome::wide(pause_label);
                        DrawTextW(
                            dc,
                            pause_w.as_mut_ptr(),
                            -1,
                            &mut pause_rect,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                    }

                    let action_label = match item.state {
                        DownloadState::InProgress => "Cancel",
                        DownloadState::Interrupted if !item.uri.is_empty() => "Retry",
                        _ => "Folder",
                    };
                    let mut act_rect = RECT {
                        left: rect.right - 74,
                        top: top + 14,
                        right: rect.right - 14,
                        bottom: top + 42,
                    };
                    let mut act_w = chrome::wide(action_label);
                    DrawTextW(
                        dc,
                        act_w.as_mut_ptr(),
                        -1,
                        &mut act_rect,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
            drop(items);

            let footer_top = rect.bottom - FOOTER_HEIGHT;
            MoveToEx(dc, 0, footer_top, std::ptr::null_mut());
            LineTo(dc, rect.right, footer_top);
            SelectObject(dc, body_font as _);
            SetTextColor(dc, palette.panel_ink);
            let mut open_folder_r = RECT {
                left: 14,
                top: footer_top,
                right: rect.right - 98,
                bottom: rect.bottom,
            };
            let mut open_w = chrome::wide("Show all downloads");
            DrawTextW(
                dc,
                open_w.as_mut_ptr(),
                -1,
                &mut open_folder_r,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            let mut clear_r = RECT {
                left: rect.right - 88,
                top: footer_top,
                right: rect.right - 14,
                bottom: rect.bottom,
            };
            let mut clear_w = chrome::wide("Clear");
            DrawTextW(
                dc,
                clear_w.as_mut_ptr(),
                -1,
                &mut clear_r,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let border_pen = CreatePen(PS_SOLID, 1, theme::mix(palette.panel, palette.panel_ink, 22));
            let prev_pen = SelectObject(dc, border_pen as _);
            let prev_brush = SelectObject(dc, GetStockObject(HOLLOW_BRUSH));
            RoundRect(dc, 0, 0, rect.right, rect.bottom, 22, 22);
            SelectObject(dc, prev_brush);
            SelectObject(dc, prev_pen);
            DeleteObject(border_pen as _);

            SelectObject(dc, old_pen);
            DeleteObject(sep_pen as _);
            SelectObject(dc, old_font);
            DeleteObject(title_font as _);
            DeleteObject(body_font as _);
            EndPaint(hwnd, &ps);
            0
        }
        WM_NCDESTROY => {
            state.popup.set(0);
            drop(unsafe { Rc::from_raw(ptr) });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::{format_bytes, format_progress};
    use crate::engine::DownloadState;

    #[test]
    fn progress_formats_in_progress_completed_and_canceled() {
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(
            format_progress(524_288, 1_048_576, DownloadState::InProgress, false),
            "512 KB of 1.0 MB"
        );
        assert_eq!(
            format_progress(524_288, 1_048_576, DownloadState::InProgress, true),
            "Paused  ·  512 KB of 1.0 MB"
        );
        assert_eq!(
            format_progress(1_048_576, 1_048_576, DownloadState::Completed, false),
            "Completed  ·  1.0 MB"
        );
        assert_eq!(
            format_progress(100, 1000, DownloadState::Interrupted, false),
            "Canceled"
        );
    }
}
