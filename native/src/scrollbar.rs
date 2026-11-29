use crate::{chrome, motion, theme};
use std::{cell::RefCell, collections::HashMap, mem::zeroed, ptr, sync::OnceLock, time::Instant};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::{LVM_ENSUREVISIBLE, LVM_SCROLL, STATE_SYSTEM_INVISIBLE, WM_MOUSELEAVE},
        Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const HOLD_MS: u64 = 650;
const FADE_MS: u64 = 220;
const TIMER: usize = 0x5342;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Axis {
    Vertical,
    Horizontal,
}

impl Axis {
    const ALL: [Self; 2] = [Self::Vertical, Self::Horizontal];

    fn vertical(self) -> bool {
        self == Self::Vertical
    }

    fn hit(self) -> usize {
        (if self.vertical() {
            HTVSCROLL
        } else {
            HTHSCROLL
        }) as usize
    }

    fn rect(self, across: i32, start: i32, width: i32, end: i32) -> RECT {
        if self.vertical() {
            RECT {
                left: across,
                top: start,
                right: across + width,
                bottom: end,
            }
        } else {
            RECT {
                left: start,
                top: across,
                right: end,
                bottom: across + width,
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Scrollbar {
    overlay: HWND,
    background: u32,
    bounds: [i32; 4],
    thumb: (i32, i32),
    visible: bool,
    enabled: bool,
    high_contrast: bool,
    hover: bool,
    dragging: bool,
    active: Option<Instant>,
}

thread_local! {
    static BARS: RefCell<HashMap<(HWND, Axis), Scrollbar>> = RefCell::new(HashMap::new());
}

fn scrollbar(owner: HWND, axis: Axis) -> Option<Scrollbar> {
    BARS.with(|bars| bars.borrow().get(&(owner, axis)).copied())
}

pub(super) unsafe fn install(owner: HWND, background: u32) {
    if Axis::ALL
        .into_iter()
        .any(|axis| scrollbar(owner, axis).is_some())
    {
        return;
    }
    let parent = GetParent(owner);
    let module = GetWindowLongPtrW(parent, GWLP_HINSTANCE);
    let class = windows_sys::w!("SilentFoxScrollbar");
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    if !REGISTERED.get_or_init(|| {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(overlay_proc),
            hInstance: module,
            lpszClassName: class,
            ..zeroed()
        }) != 0
    }) {
        return;
    }
    if SetWindowSubclass(owner, Some(owner_proc), 0x5342, 0) == 0 {
        return;
    }
    SetWindowLongW(
        owner,
        GWL_STYLE,
        GetWindowLongW(owner, GWL_STYLE) | WS_CLIPSIBLINGS as i32,
    );
    let contrast = high_contrast();
    for axis in Axis::ALL {
        let overlay = CreateWindowExW(
            WS_EX_NOACTIVATE,
            class,
            ptr::null(),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            parent,
            if axis.vertical() { 0 } else { 1 },
            module,
            ptr::null(),
        );
        if overlay != 0 {
            SetWindowLongPtrW(overlay, GWLP_USERDATA, owner);
            BARS.with(|bars| {
                bars.borrow_mut().insert(
                    (owner, axis),
                    Scrollbar {
                        overlay,
                        background,
                        bounds: [0; 4],
                        thumb: (0, 0),
                        visible: false,
                        enabled: true,
                        high_contrast: contrast,
                        hover: false,
                        dragging: false,
                        active: None,
                    },
                )
            });
            sync(owner, axis, false);
        }
    }
}

pub(super) unsafe fn set_background(owner: HWND, background: u32) {
    for axis in Axis::ALL {
        if let Some(mut bar) = scrollbar(owner, axis) {
            if bar.background != background {
                bar.background = background;
                BARS.with(|bars| bars.borrow_mut().insert((owner, axis), bar));
                InvalidateRect(bar.overlay, ptr::null(), 0);
            }
        }
    }
}

pub(super) unsafe fn set_enabled(owner: HWND, enabled: bool) {
    for axis in Axis::ALL {
        if let Some(mut bar) = scrollbar(owner, axis) {
            if bar.enabled != enabled {
                bar.enabled = enabled;
                BARS.with(|bars| bars.borrow_mut().insert((owner, axis), bar));
                sync(owner, axis, false);
            }
        }
    }
}

unsafe fn high_contrast() -> bool {
    let mut state: HIGHCONTRASTW = zeroed();
    state.cbSize = size_of::<HIGHCONTRASTW>() as u32;
    SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        state.cbSize,
        (&mut state as *mut HIGHCONTRASTW).cast(),
        0,
    ) != 0
        && state.dwFlags & HCF_HIGHCONTRASTON != 0
}

fn strength(elapsed: u64, animations: bool) -> u32 {
    if elapsed <= HOLD_MS {
        100
    } else if animations && elapsed < HOLD_MS + FADE_MS {
        let progress = (elapsed - HOLD_MS) as f32 / FADE_MS as f32;
        (100. * (1. - progress * progress * (3. - 2. * progress))).round() as u32
    } else {
        0
    }
}

unsafe fn sync(owner: HWND, axis: Axis, scrolled: bool) {
    let Some(mut bar) = scrollbar(owner, axis) else {
        return;
    };
    let mut info: SCROLLBARINFO = zeroed();
    info.cbSize = size_of::<SCROLLBARINFO>() as u32;
    let (style, object) = if axis.vertical() {
        (WS_VSCROLL, OBJID_VSCROLL)
    } else {
        (WS_HSCROLL, OBJID_HSCROLL)
    };
    if !bar.enabled
        || IsWindowVisible(owner) == 0
        || bar.high_contrast
        || GetWindowLongW(owner, GWL_STYLE) & style as i32 == 0
        || GetScrollBarInfo(owner, object, &mut info) == 0
        || info.rgstate[0] & STATE_SYSTEM_INVISIBLE == STATE_SYSTEM_INVISIBLE
        || info.rcScrollBar.right <= info.rcScrollBar.left
        || info.rcScrollBar.bottom <= info.rcScrollBar.top
    {
        if bar.visible {
            bar.visible = false;
            bar.hover = false;
            bar.active = None;
            BARS.with(|bars| bars.borrow_mut().insert((owner, axis), bar));
            KillTimer(bar.overlay, TIMER);
            ShowWindow(bar.overlay, SW_HIDE);
        }
        return;
    }
    let screen = info.rcScrollBar;
    let mut bounds = screen;
    MapWindowPoints(0, GetParent(owner), (&mut bounds as *mut RECT).cast(), 2);
    let next = [
        bounds.left,
        bounds.top,
        bounds.right - bounds.left,
        bounds.bottom - bounds.top,
    ];
    let thumb = (info.xyThumbTop, info.xyThumbBottom);
    let moved = bar.visible && bar.thumb != thumb && bar.bounds == next;
    if scrolled || moved {
        bar.active = Some(Instant::now());
    }
    let layout = !bar.visible || bar.bounds != next;
    bar.visible = true;
    bar.bounds = next;
    bar.thumb = thumb;
    BARS.with(|bars| bars.borrow_mut().insert((owner, axis), bar));
    if layout {
        // The History Library clips its list to rounded corners.
        let mut list_rect: RECT = zeroed();
        let region = CreateRectRgn(0, 0, 0, 0);
        if region != 0 {
            if GetWindowRect(owner, &mut list_rect) != 0 && GetWindowRgn(owner, region) != 0 {
                OffsetRgn(
                    region,
                    list_rect.left - screen.left,
                    list_rect.top - screen.top,
                );
                if SetWindowRgn(bar.overlay, region, 0) == 0 {
                    DeleteObject(region);
                }
            } else {
                DeleteObject(region);
                SetWindowRgn(bar.overlay, 0, 0);
            }
        }
        SetWindowPos(
            bar.overlay,
            HWND_TOP,
            next[0],
            next[1],
            next[2],
            next[3],
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    if layout || scrolled || moved {
        redraw(bar);
    }
}

unsafe fn redraw(bar: Scrollbar) {
    KillTimer(bar.overlay, TIMER);
    InvalidateRect(bar.overlay, ptr::null(), 0);
    if bar.visible && !bar.hover && !bar.dragging {
        if let Some(active) = bar.active {
            let elapsed = active.elapsed().as_millis() as u64;
            let animations = motion::enabled();
            if strength(elapsed, animations) > 0 {
                let delay = if elapsed <= HOLD_MS {
                    HOLD_MS + 1 - elapsed
                } else {
                    16
                };
                SetTimer(bar.overlay, TIMER, delay as u32, None);
            }
        }
    }
}

unsafe fn paint(window: HWND, axis: Axis, bar: Scrollbar) {
    let mut paint: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(window, &mut paint);
    let mut bounds: RECT = zeroed();
    GetClientRect(window, &mut bounds);
    chrome::fill(dc, &bounds, bar.background);
    let hot = bar.hover || bar.dragging;
    let amount = if hot {
        100
    } else {
        bar.active.map_or(0, |active| {
            strength(active.elapsed().as_millis() as u64, motion::enabled())
        })
    };
    if amount > 0 {
        let scale = native_windows_gui::scale_factor();
        let (across, length) = if axis.vertical() {
            (bounds.right, bounds.bottom)
        } else {
            (bounds.bottom, bounds.right)
        };
        let width = (((if hot { 8. } else { 5. }) * scale).round() as i32).min(across);
        let top = bar.thumb.0.max(0);
        let bottom = bar.thumb.1.min(length);
        if width >= 2 && bottom > top {
            let contrast = if chrome::relative_luminance(bar.background) > 0.4 {
                0
            } else {
                0x00ffffff
            };
            let color = theme::mix(
                bar.background,
                contrast,
                (if hot { 24 } else { 17 }) * amount / 100,
            );
            let left = (across - width) / 2;
            // Match Codex Lite's narrow thumb and softly clipped ends.
            let cap = i32::from(width >= 4);
            chrome::fill(
                dc,
                &axis.rect(left + cap, top, width - cap * 2, bottom),
                color,
            );
            if bottom - top > 2 {
                chrome::fill(dc, &axis.rect(left, top + 1, width, bottom - 1), color);
            }
        }
    }
    EndPaint(window, &paint);
}

unsafe extern "system" fn overlay_proc(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    match message {
        WM_NCHITTEST => HTTRANSPARENT as isize,
        WM_ERASEBKGND => 1,
        WM_PAINT | WM_TIMER => {
            let owner = GetWindowLongPtrW(window, GWLP_USERDATA);
            let axis = if GetDlgCtrlID(window) == 0 {
                Axis::Vertical
            } else {
                Axis::Horizontal
            };
            if let Some(bar) = scrollbar(owner, axis) {
                if message == WM_PAINT {
                    paint(window, axis, bar);
                } else if w == TIMER {
                    redraw(bar);
                }
                return 0;
            }
            DefWindowProcW(window, message, w, l)
        }
        _ => DefWindowProcW(window, message, w, l),
    }
}

unsafe extern "system" fn owner_proc(
    owner: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        RemoveWindowSubclass(owner, Some(owner_proc), id);
        for axis in Axis::ALL {
            let bar = BARS.with(|bars| bars.borrow_mut().remove(&(owner, axis)));
            if let Some(bar) = bar {
                DestroyWindow(bar.overlay);
            }
        }
        return DefSubclassProc(owner, message, w, l);
    }

    for axis in Axis::ALL {
        let drag = message == WM_NCLBUTTONDOWN && w == axis.hit();
        let hover = match message {
            WM_NCMOUSEMOVE => Some(w == axis.hit()),
            WM_MOUSEMOVE | WM_NCMOUSELEAVE | WM_MOUSELEAVE => Some(false),
            _ if drag => Some(true),
            _ => None,
        };
        if let (Some(hover), Some(mut bar)) = (hover, scrollbar(owner, axis)) {
            if !bar.visible || (bar.hover == hover && !drag) {
                continue;
            }
            bar.hover = hover;
            bar.dragging |= drag;
            bar.active = Some(Instant::now());
            BARS.with(|bars| bars.borrow_mut().insert((owner, axis), bar));
            if hover {
                TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: owner,
                    dwHoverTime: 0,
                });
            }
            redraw(bar);
        }
    }
    let result = DefSubclassProc(owner, message, w, l);
    for axis in Axis::ALL {
        if let Some(mut bar) = scrollbar(owner, axis) {
            let drag = message == WM_NCLBUTTONDOWN && w == axis.hit();
            if message == WM_SETTINGCHANGE {
                bar.high_contrast = high_contrast();
                BARS.with(|bars| bars.borrow_mut().insert((owner, axis), bar));
            }
            if drag && bar.dragging {
                let mut cursor: POINT = zeroed();
                if GetCursorPos(&mut cursor) != 0 && ScreenToClient(bar.overlay, &mut cursor) != 0 {
                    bar.hover = (0..bar.bounds[2]).contains(&cursor.x)
                        && (0..bar.bounds[3]).contains(&cursor.y);
                }
                bar.dragging = false;
                bar.active = Some(Instant::now());
                BARS.with(|bars| bars.borrow_mut().insert((owner, axis), bar));
                redraw(bar);
            }
        }
        match message {
            WM_VSCROLL | WM_MOUSEWHEEL if axis.vertical() => sync(owner, axis, true),
            WM_HSCROLL | WM_MOUSEHWHEEL if !axis.vertical() => sync(owner, axis, true),
            LVM_SCROLL => sync(owner, axis, if axis.vertical() { l != 0 } else { w != 0 }),
            WM_PAINT | WM_NCPAINT | WM_WINDOWPOSCHANGED | WM_SHOWWINDOW | WM_SETREDRAW
            | WM_KEYDOWN | WM_SETTINGCHANGE | LVM_ENSUREVISIBLE => sync(owner, axis, false),
            _ => {}
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_windows_gui as nwg;

    #[test]
    fn scrollbar_fades_after_the_hold_interval() {
        assert_eq!(strength(650, true), 100);
        assert_eq!(strength(760, true), 50);
        assert_eq!(strength(870, true), 0);
        assert_eq!(strength(651, false), 0);
    }

    #[test]
    fn overlay_tracks_native_history_scrolling_and_filtering() {
        nwg::init().unwrap();
        let mut window = nwg::Window::default();
        nwg::Window::builder()
            .position((-10000, -10000))
            .size((360, 240))
            .build(&mut window)
            .unwrap();
        let mut list = nwg::ListView::default();
        nwg::ListView::builder()
            .parent(&window)
            .size((300, 180))
            .list_style(nwg::ListViewStyle::Detailed)
            .flags(nwg::ListViewFlags::VISIBLE)
            .build(&mut list)
            .unwrap();
        list.insert_column(nwg::InsertListViewColumn {
            index: Some(0),
            fmt: None,
            width: Some(580),
            text: Some("Name".into()),
        });
        for index in 0..80 {
            list.insert_items_row(
                Some(index),
                &[nwg::InsertListViewItem {
                    index: None,
                    column_index: 0,
                    text: Some(format!("Entry {index}")),
                }],
            );
        }
        window.set_visible(true);
        let handle = list.handle.hwnd().unwrap() as HWND;
        unsafe {
            install(handle, 0x00e8dfd3);
            let initial = scrollbar(handle, Axis::Vertical).unwrap();
            if initial.high_contrast {
                assert!(!initial.visible);
                return;
            }
            assert!(initial.visible);
            let horizontal = scrollbar(handle, Axis::Horizontal).unwrap();
            assert!(horizontal.visible);
            assert_eq!(
                SendMessageW(initial.overlay, WM_NCHITTEST, 0, 0),
                HTTRANSPARENT as isize
            );
            SendMessageW(handle, LVM_SCROLL, 100, 200);
            let scrolled = scrollbar(handle, Axis::Vertical).unwrap();
            assert!(scrolled.thumb.0 > initial.thumb.0);
            assert!(scrolled.active.is_some());
            let moved = scrollbar(handle, Axis::Horizontal).unwrap();
            assert!(moved.thumb.0 > horizontal.thumb.0);
            assert!(moved.active.is_some());
            list.clear();
            sync(handle, Axis::Vertical, false);
            assert!(!scrollbar(handle, Axis::Vertical).unwrap().visible);
        }
    }
}
