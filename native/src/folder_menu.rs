use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    rc::Rc,
    sync::Once,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::DwmSetWindowAttribute,
        Gdi::*,
    },
    UI::{
        Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        WindowsAndMessaging::*,
    },
};

use crate::{chrome, home_page::Bitmap, icons::Icon, theme};

const WM_MOUSELEAVE: u32 = 0x02A3;
const SCROLL_TIMER: usize = 1;
const ROW_HEIGHT: i32 = 32;
const SEP_HEIGHT: i32 = 11;
const PAD_Y: i32 = 8;
const ARROW_HEIGHT: i32 = 30;
const POPUP_WIDTH: i32 = 328;
const CORNER_DIAMETER: i32 = 22;

struct Entry {
    id: usize,
    label: String,
    enabled: bool,
    has_icon_slot: bool,
    icon: Option<Rc<Bitmap>>,
    y: i32,
    h: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    None,
    UpArrow,
    DownArrow,
    Row(usize),
}

struct State {
    entries: Vec<Entry>,
    width: i32,
    height: i32,
    scrollable: bool,
    viewport_top: i32,
    viewport_bottom: i32,
    max_scroll: i32,
    scroll: Cell<i32>,
    hover: Cell<HoverTarget>,
    timer_active: Cell<bool>,
    result: Cell<Option<(usize, bool)>>,
    done: Cell<bool>,
    middle_down_row: Cell<Option<usize>>,
}

impl State {
    fn can_scroll_up(&self) -> bool {
        self.scrollable && self.scroll.get() > 0
    }

    fn can_scroll_down(&self) -> bool {
        self.scrollable && self.scroll.get() < self.max_scroll
    }

    fn scroll_by(&self, delta: i32) -> bool {
        if !self.scrollable {
            return false;
        }
        let old = self.scroll.get();
        let next = (old + delta).clamp(0, self.max_scroll);
        if next != old {
            self.scroll.set(next);
            true
        } else {
            false
        }
    }

    fn hit_test(&self, y: i32) -> HoverTarget {
        if self.scrollable {
            if y < self.viewport_top {
                return HoverTarget::UpArrow;
            }
            if y >= self.viewport_bottom {
                return HoverTarget::DownArrow;
            }
        } else if y < self.viewport_top || y >= self.viewport_bottom {
            return HoverTarget::None;
        }
        let content_y = y - self.viewport_top + self.scroll.get();
        for (i, entry) in self.entries.iter().enumerate() {
            if content_y >= entry.y && content_y < entry.y + entry.h {
                if entry.id != 0 && entry.enabled {
                    return HoverTarget::Row(i);
                }
                return HoverTarget::None;
            }
        }
        HoverTarget::None
    }

    fn ensure_row_visible(&self, index: usize) {
        if !self.scrollable {
            return;
        }
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        let view_h = self.viewport_bottom - self.viewport_top;
        let cur = self.scroll.get();
        if entry.y < cur {
            self.scroll.set(entry.y.clamp(0, self.max_scroll));
        } else if entry.y + entry.h > cur + view_h {
            self.scroll
                .set((entry.y + entry.h - view_h).clamp(0, self.max_scroll));
        }
    }
}

pub unsafe fn show(
    anchor: HWND,
    owner: HWND,
    items: &[(usize, String, bool)],
    icons: Vec<(usize, Option<Rc<Bitmap>>)>,
) -> (usize, bool) {
    let mut entries = Vec::with_capacity(items.len());
    let mut y = 0i32;
    for (id, label, enabled) in items {
        let h = if *id == 0 { SEP_HEIGHT } else { ROW_HEIGHT };
        let icon_entry = icons.iter().find(|(icon_id, _)| icon_id == id);
        entries.push(Entry {
            id: *id,
            label: label.replace("&&", "&"),
            enabled: *enabled,
            has_icon_slot: icon_entry.is_some(),
            icon: icon_entry.and_then(|(_, bmp)| bmp.clone()),
            y,
            h,
        });
        y += h;
    }
    let content_h = y;

    let mut anchor_rect: RECT = zeroed();
    GetWindowRect(anchor, &mut anchor_rect);
    let mon = MonitorFromPoint(
        POINT {
            x: anchor_rect.left,
            y: anchor_rect.bottom,
        },
        MONITOR_DEFAULTTONEAREST,
    );
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    let work = if mon != 0 && GetMonitorInfoW(mon, &mut mi) != 0 {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        }
    };

    let width = POPUP_WIDTH.min((work.right - work.left - 16).max(200));
    let x = anchor_rect
        .left
        .clamp(work.left + 8, (work.right - width - 8).max(work.left + 8));
    let top_y = anchor_rect.bottom + 2;
    let avail_h = (work.bottom - top_y - 10).max(ROW_HEIGHT * 4 + ARROW_HEIGHT * 2);

    let (scrollable, height, viewport_top, viewport_bottom, max_scroll) =
        if content_h + PAD_Y * 2 <= avail_h {
            let h = (content_h + PAD_Y * 2).max(ROW_HEIGHT + PAD_Y * 2);
            (false, h, PAD_Y, h - PAD_Y, 0)
        } else {
            let h = avail_h;
            let v_top = ARROW_HEIGHT;
            let v_bot = (h - ARROW_HEIGHT).max(v_top + ROW_HEIGHT);
            let max_s = (content_h - (v_bot - v_top)).max(0);
            (true, h, v_top, v_bot, max_s)
        };

    let state = Rc::new(State {
        entries,
        width,
        height,
        scrollable,
        viewport_top,
        viewport_bottom,
        max_scroll,
        scroll: Cell::new(0),
        hover: Cell::new(HoverTarget::None),
        timer_active: Cell::new(false),
        result: Cell::new(None),
        done: Cell::new(false),
        middle_down_row: Cell::new(None),
    });

    let raw_state = Rc::into_raw(state.clone()) as isize;
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        popup_class(),
        [0u16].as_ptr(),
        WS_POPUP | WS_CLIPCHILDREN,
        x,
        top_y,
        width,
        height,
        owner,
        0,
        0,
        raw_state as *const _,
    );
    if hwnd == 0 {
        drop(Rc::from_raw(raw_state as *const State));
        return (0, false);
    }

    let round = 2u32;
    let _ = DwmSetWindowAttribute(hwnd, 33, (&round as *const u32).cast(), 4);
    let palette = theme::current();
    let border = theme::mix(palette.panel, palette.panel_ink, 24);
    let _ = DwmSetWindowAttribute(hwnd, 34, (&border as *const u32).cast(), 4);
    let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, CORNER_DIAMETER, CORNER_DIAMETER);
    if region != 0 && SetWindowRgn(hwnd, region, 1) == 0 {
        DeleteObject(region as _);
    }

    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);

    let mut msg: MSG = zeroed();
    while !state.done.get() {
        let r = GetMessageW(&mut msg, 0, 0, 0);
        if r <= 0 {
            if r == 0 {
                PostQuitMessage(msg.wParam as i32);
            }
            break;
        }
        if matches!(msg.message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN)
            && msg.hwnd != hwnd
        {
            state.done.set(true);
            DestroyWindow(hwnd);
            if msg.hwnd != anchor {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            break;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    if IsWindow(hwnd) != 0 {
        DestroyWindow(hwnd);
    }
    state.result.get().unwrap_or((0, false))
}

fn popup_class() -> *const u16 {
    static CLASS_NAME: [u16; 21] = [
        b'S' as u16, b'i' as u16, b'l' as u16, b'e' as u16, b'n' as u16, b't' as u16,
        b'F' as u16, b'o' as u16, b'x' as u16, b'F' as u16, b'o' as u16, b'l' as u16,
        b'd' as u16, b'e' as u16, b'r' as u16, b'M' as u16, b'e' as u16, b'n' as u16,
        b'u' as u16, b'1' as u16, 0,
    ];
    static INIT: Once = Once::new();
    INIT.call_once(|| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(popup_wndproc),
            lpszClassName: CLASS_NAME.as_ptr(),
            hCursor: LoadCursorW(0, IDC_ARROW),
            ..zeroed()
        };
        RegisterClassExW(&wc);
    });
    CLASS_NAME.as_ptr()
}

unsafe fn set_scroll_timer(hwnd: HWND, state: &State, on: bool) {
    if on && !state.timer_active.get() {
        SetTimer(hwnd, SCROLL_TIMER, 45, None);
        state.timer_active.set(true);
    } else if !on && state.timer_active.get() {
        KillTimer(hwnd, SCROLL_TIMER);
        state.timer_active.set(false);
    }
}

unsafe fn draw_arrow(dc: HDC, rect: RECT, up: bool, active: bool, hovered: bool, bg: u32) {
    if hovered && active {
        let pill = theme::mix(bg, 0x00ffffff, 14);
        chrome::rounded_fill(
            dc,
            (
                (rect.left + 8) as f32,
                (rect.top + 3) as f32,
                (rect.right - rect.left - 16) as f32,
                (rect.bottom - rect.top - 6) as f32,
            ),
            Some(10.0),
            pill,
            255,
        );
    }
    let color = if active {
        0x00ffffff
    } else {
        theme::mix(bg, 0x00ffffff, 30)
    };
    let cx = (rect.left + rect.right) / 2;
    let cy = (rect.top + rect.bottom) / 2;
    let half_w = 7;
    let half_h = 4;
    let pts = if up {
        [
            POINT {
                x: cx,
                y: cy - half_h,
            },
            POINT {
                x: cx - half_w,
                y: cy + half_h,
            },
            POINT {
                x: cx + half_w,
                y: cy + half_h,
            },
        ]
    } else {
        [
            POINT {
                x: cx - half_w,
                y: cy - half_h,
            },
            POINT {
                x: cx + half_w,
                y: cy - half_h,
            },
            POINT {
                x: cx,
                y: cy + half_h,
            },
        ]
    };
    let brush = CreateSolidBrush(color);
    let pen = CreatePen(PS_SOLID, 1, color);
    let old_b = SelectObject(dc, brush as _);
    let old_p = SelectObject(dc, pen as _);
    Polygon(dc, pts.as_ptr(), 3);
    SelectObject(dc, old_p);
    SelectObject(dc, old_b);
    DeleteObject(pen as _);
    DeleteObject(brush as _);
}

unsafe extern "system" fn popup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    const WM_NCCREATE: u32 = 0x0081;
    if msg == WM_NCCREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &*ptr;
    match msg {
        WM_ERASEBKGND => 1,
        WM_ACTIVATE if (wparam & 0xffff) as u32 == WA_INACTIVE => {
            set_scroll_timer(hwnd, state, false);
            state.done.set(true);
            DestroyWindow(hwnd);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) as u16) as i16;
            let notches = if delta == 0 {
                0
            } else {
                let n = -(delta as i32) / 120;
                if n == 0 {
                    if delta > 0 { -1 } else { 1 }
                } else {
                    n
                }
            };
            if state.scroll_by(notches * ROW_HEIGHT * 3) {
                let mut pt: POINT = zeroed();
                if GetCursorPos(&mut pt) != 0 && ScreenToClient(hwnd, &mut pt) != 0 {
                    state.hover.set(state.hit_test(pt.y));
                }
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_TIMER if wparam == SCROLL_TIMER => {
            let delta = match state.hover.get() {
                HoverTarget::UpArrow => -14,
                HoverTarget::DownArrow => 14,
                _ => {
                    set_scroll_timer(hwnd, state, false);
                    return 0;
                }
            };
            if state.scroll_by(delta) {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            } else {
                set_scroll_timer(hwnd, state, false);
            }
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
            let y = (lparam >> 16) as i16 as i32;
            let next = state.hit_test(y);
            let on_arrow = matches!(
                next,
                HoverTarget::UpArrow if state.can_scroll_up()
            ) || matches!(
                next,
                HoverTarget::DownArrow if state.can_scroll_down()
            );
            set_scroll_timer(hwnd, state, on_arrow);
            if next != state.hover.get() {
                state.hover.set(next);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            set_scroll_timer(hwnd, state, false);
            if state.hover.get() != HoverTarget::None {
                state.hover.set(HoverTarget::None);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let y = (lparam >> 16) as i16 as i32;
            match state.hit_test(y) {
                HoverTarget::UpArrow => {
                    if state.scroll_by(-ROW_HEIGHT * 3) {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                }
                HoverTarget::DownArrow => {
                    if state.scroll_by(ROW_HEIGHT * 3) {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                }
                HoverTarget::Row(i) => {
                    if let Some(entry) = state.entries.get(i) {
                        state.result.set(Some((entry.id, false)));
                        state.done.set(true);
                        DestroyWindow(hwnd);
                    }
                }
                HoverTarget::None => {}
            }
            0
        }
        WM_MBUTTONDOWN => {
            let y = (lparam >> 16) as i16 as i32;
            if let HoverTarget::Row(i) = state.hit_test(y) {
                state.middle_down_row.set(Some(i));
            } else {
                state.middle_down_row.set(None);
            }
            0
        }
        WM_MBUTTONUP => {
            let y = (lparam >> 16) as i16 as i32;
            let down = state.middle_down_row.take();
            if let HoverTarget::Row(i) = state.hit_test(y) {
                if down == Some(i) {
                    if let Some(entry) = state.entries.get(i) {
                        state.result.set(Some((entry.id, true)));
                        state.done.set(true);
                        DestroyWindow(hwnd);
                    }
                }
            }
            0
        }
        WM_KEYDOWN => {
            match wparam as u32 {
                0x1b => {
                    state.done.set(true);
                    DestroyWindow(hwnd);
                }
                0x0d => {
                    if let HoverTarget::Row(i) = state.hover.get() {
                        if let Some(entry) = state.entries.get(i) {
                            state.result.set(Some((entry.id, false)));
                            state.done.set(true);
                            DestroyWindow(hwnd);
                        }
                    }
                }
                0x26 | 0x28 => {
                    let down = wparam as u32 == 0x28;
                    let cur = match state.hover.get() {
                        HoverTarget::Row(i) => Some(i),
                        _ => None,
                    };
                    let len = state.entries.len();
                    if len > 0 {
                        let start = match cur {
                            Some(i) => {
                                if down {
                                    (i + 1) % len
                                } else {
                                    (i + len - 1) % len
                                }
                            }
                            None => {
                                if down {
                                    0
                                } else {
                                    len - 1
                                }
                            }
                        };
                        for step in 0..len {
                            let idx = if down {
                                (start + step) % len
                            } else {
                                (start + len - step) % len
                            };
                            if state.entries[idx].id != 0 && state.entries[idx].enabled {
                                state.hover.set(HoverTarget::Row(idx));
                                state.ensure_row_visible(idx);
                                InvalidateRect(hwnd, std::ptr::null(), 0);
                                break;
                            }
                        }
                    }
                }
                0x21 => {
                    if state.scroll_by(-ROW_HEIGHT * 6) {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                }
                0x22 => {
                    if state.scroll_by(ROW_HEIGHT * 6) {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                }
                _ => {}
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut client: RECT = zeroed();
            GetClientRect(hwnd, &mut client);
            let palette = theme::current();
            let bg = theme::mix(palette.panel, palette.panel_ink, 8);
            let hover_bg = theme::mix(bg, palette.panel_ink, 14);
            let sep_color = theme::mix(bg, palette.panel_ink, 16);

            chrome::buffered(dc, ps.rcPaint, |buffer| {
                chrome::fill(buffer, &client, bg);
                SetBkMode(buffer, TRANSPARENT as i32);

                let clip = CreateRectRgn(0, state.viewport_top, state.width, state.viewport_bottom);
                SelectClipRgn(buffer, clip);

                let font = chrome::cached_font(-14, 400);
                let old_font = SelectObject(buffer, font);
                let scroll = state.scroll.get();

                for (i, entry) in state.entries.iter().enumerate() {
                    let row_top = state.viewport_top + entry.y - scroll;
                    let row_bot = row_top + entry.h;
                    if row_bot <= state.viewport_top || row_top >= state.viewport_bottom {
                        continue;
                    }
                    if entry.id == 0 {
                        let mid = (row_top + row_bot) / 2;
                        chrome::fill(
                            buffer,
                            &RECT {
                                left: 10,
                                top: mid,
                                right: state.width - 10,
                                bottom: mid + 1,
                            },
                            sep_color,
                        );
                        continue;
                    }
                    if state.hover.get() == HoverTarget::Row(i) {
                        chrome::rounded_fill(
                            buffer,
                            (
                                8.0,
                                (row_top + 2) as f32,
                                (state.width - 16) as f32,
                                (entry.h - 4) as f32,
                            ),
                            Some(12.0),
                            hover_bg,
                            255,
                        );
                    }
                    let mut text_left = 14;
                    if entry.has_icon_slot {
                        let side = 16;
                        let icon_top = (row_top + row_bot - side) / 2;
                        let icon_rect = RECT {
                            left: 14,
                            top: icon_top,
                            right: 14 + side,
                            bottom: icon_top + side,
                        };
                        let painted = entry
                            .icon
                            .as_ref()
                            .is_some_and(|bmp| bmp.paint_bookmark_icon(buffer, icon_rect));
                        if !painted {
                            Icon::Globe.paint(buffer, icon_rect, palette.panel_ink);
                        }
                        text_left = 14 + side + 9;
                    }
                    SetTextColor(
                        buffer,
                        if entry.enabled {
                            palette.panel_ink
                        } else {
                            theme::mix(bg, palette.panel_ink, 42)
                        },
                    );
                    let mut text_rect = RECT {
                        left: text_left,
                        top: row_top,
                        right: state.width - 14,
                        bottom: row_bot,
                    };
                    let wide = chrome::wide(&entry.label);
                    DrawTextW(
                        buffer,
                        wide.as_ptr(),
                        -1,
                        &mut text_rect,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }

                SelectObject(buffer, old_font);
                SelectClipRgn(buffer, 0);
                DeleteObject(clip as _);

                if state.scrollable {
                    let top_bar = RECT {
                        left: 0,
                        top: 0,
                        right: state.width,
                        bottom: state.viewport_top,
                    };
                    let bot_bar = RECT {
                        left: 0,
                        top: state.viewport_bottom,
                        right: state.width,
                        bottom: state.height,
                    };
                    chrome::fill(buffer, &top_bar, bg);
                    chrome::fill(buffer, &bot_bar, bg);
                    chrome::fill(
                        buffer,
                        &RECT {
                            left: 10,
                            top: state.viewport_top - 1,
                            right: state.width - 10,
                            bottom: state.viewport_top,
                        },
                        sep_color,
                    );
                    chrome::fill(
                        buffer,
                        &RECT {
                            left: 10,
                            top: state.viewport_bottom,
                            right: state.width - 10,
                            bottom: state.viewport_bottom + 1,
                        },
                        sep_color,
                    );
                    draw_arrow(
                        buffer,
                        top_bar,
                        true,
                        state.can_scroll_up(),
                        state.hover.get() == HoverTarget::UpArrow,
                        bg,
                    );
                    draw_arrow(
                        buffer,
                        bot_bar,
                        false,
                        state.can_scroll_down(),
                        state.hover.get() == HoverTarget::DownArrow,
                        bg,
                    );
                }

                let border_pen = CreatePen(PS_SOLID, 1, theme::mix(bg, palette.panel_ink, 22));
                let old_pen = SelectObject(buffer, border_pen as _);
                let old_brush = SelectObject(buffer, GetStockObject(HOLLOW_BRUSH));
                RoundRect(
                    buffer,
                    0,
                    0,
                    state.width,
                    state.height,
                    CORNER_DIAMETER,
                    CORNER_DIAMETER,
                );
                SelectObject(buffer, old_brush);
                SelectObject(buffer, old_pen);
                DeleteObject(border_pen as _);
            });

            EndPaint(hwnd, &ps);
            0
        }
        WM_NCDESTROY => {
            set_scroll_timer(hwnd, state, false);
            state.done.set(true);
            drop(unsafe { Rc::from_raw(ptr) });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
