use super::*;
use crate::drag_preview::Preview;
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    },
    UI::Input::KeyboardAndMouse::GetCapture,
};

#[derive(Clone, Copy)]
struct Drag {
    button: isize,
    start: POINT,
    grip: POINT,
}

#[derive(Default)]
pub(super) struct Gesture {
    pressed: Option<Drag>,
    deferred: Option<(Drag, POINT)>,
    preview: Option<Preview>,
}

impl Gesture {
    pub(super) unsafe fn handle(
        &mut self,
        app: &Browser,
        msg: &MSG,
        windows: &mut Vec<BrowserWindow>,
    ) -> bool {
        if msg.message == WM_LBUTTONDOWN {
            self.preview.take();
            self.pressed = tab_index(app, msg.hwnd).map(|_| {
                let mut rect = zeroed();
                GetWindowRect(msg.hwnd, &mut rect);
                let start = pointer_position(msg);
                Drag {
                    button: msg.hwnd,
                    start,
                    grip: POINT {
                        x: start.x - rect.left,
                        y: start.y - rect.top,
                    },
                }
            });
            return false;
        }
        let Some(drag) = self.pressed else {
            return false;
        };
        // The native tab button owns capture until release, including outside Cove.
        if GetCapture() != drag.button {
            self.preview.take();
            self.pressed = None;
            return false;
        }
        if msg.message == WM_KEYDOWN && msg.wParam == 0x1b {
            self.preview.take();
            self.pressed = None;
            SendMessageW(drag.button, WM_CANCELMODE, 0, 0);
            return true;
        }
        if !matches!(msg.message, WM_LBUTTONUP | WM_MOUSEMOVE) || msg.hwnd != drag.button {
            return false;
        }
        let Some(index) = tab_index(app, drag.button) else {
            return false;
        };
        let mut strip = zeroed();
        let mut window = zeroed();
        GetWindowRect(drag.button, &mut strip);
        GetWindowRect(app.window.handle.hwnd().unwrap() as _, &mut window);
        let dx = GetSystemMetrics(SM_CXDRAG).max(1);
        let dy = GetSystemMetrics(SM_CYDRAG).max(1);
        let p = pointer_position(msg);
        let outside = !(p.x >= window.left - dx
            && p.x < window.right + dx
            && p.y >= strip.top - dy
            && p.y < strip.bottom + dy)
            && ((p.x - drag.start.x).abs() >= dx || (p.y - drag.start.y).abs() >= dy);
        if msg.message == WM_MOUSEMOVE && outside {
            if self.preview.is_none() {
                self.preview = Preview::new(
                    drag.button,
                    strip.right - strip.left,
                    strip.bottom - strip.top,
                    220,
                    |dc| {
                        SendMessageW(drag.button, WM_PRINTCLIENT, dc as _, PRF_CLIENT as _);
                    },
                );
            }
            if let Some(preview) = &self.preview {
                preview.move_to(p.x - drag.grip.x, p.y - drag.grip.y);
            }
            return true;
        }
        self.preview.take();
        if msg.message == WM_MOUSEMOVE {
            return false;
        }
        self.pressed = None;
        if !outside {
            return false;
        }
        SendMessageW(drag.button, WM_CANCELMODE, 0, 0);
        if app.tabs.borrow().len() > 1 && (app.busy.get() || app.installing.get()) {
            self.deferred = Some((drag, p));
        } else {
            detach(app, index, drag, p, windows);
        }
        true
    }

    pub(super) unsafe fn finish_deferred(&mut self, windows: &mut Vec<BrowserWindow>) {
        let Some((drag, point)) = self.deferred else {
            return;
        };
        let source = windows
            .iter()
            .find_map(|w| tab_index(&w.app, drag.button).map(|i| (w.app.clone(), i)));
        if let Some((app, index)) = source {
            if app.busy.get() || app.installing.get() {
                return;
            }
            self.deferred = None;
            detach(&app, index, drag, point, windows);
        } else {
            self.deferred = None;
        }
    }
}

fn tab_index(app: &Browser, button: isize) -> Option<usize> {
    app.tabs
        .borrow()
        .iter()
        .position(|t| t.button.handle.hwnd().unwrap() as isize == button)
}

unsafe fn pointer_position(msg: &MSG) -> POINT {
    let mut p = POINT {
        x: msg.lParam as i16 as i32,
        y: (msg.lParam >> 16) as i16 as i32,
    };
    ClientToScreen(msg.hwnd, &mut p);
    p
}

unsafe fn place(hwnd: isize, source: isize, drag: Drag, point: POINT) {
    let mut placement: WINDOWPLACEMENT = zeroed();
    placement.length = size_of::<WINDOWPLACEMENT>() as _;
    GetWindowPlacement(source, &mut placement);
    let normal = placement.rcNormalPosition;
    let mut monitor: MONITORINFO = zeroed();
    monitor.cbSize = size_of::<MONITORINFO>() as _;
    GetMonitorInfoW(
        MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    );
    let work = monitor.rcWork;
    let width = (normal.right - normal.left)
        .max(400)
        .min((work.right - work.left).max(400));
    let height = (normal.bottom - normal.top)
        .max(230)
        .min((work.bottom - work.top).max(230));
    let x = (point.x - drag.grip.x - 8).clamp(work.left, (work.right - width).max(work.left));
    let y = (point.y - drag.grip.y).clamp(work.top, (work.bottom - height).max(work.top));
    if IsZoomed(hwnd) != 0 {
        ShowWindow(hwnd, SW_RESTORE);
    }
    SetWindowPos(hwnd, HWND_TOP, x, y, width, height, SWP_SHOWWINDOW);
    SetForegroundWindow(hwnd);
}

unsafe fn detach(
    source: &Browser,
    index: usize,
    drag: Drag,
    point: POINT,
    windows: &mut Vec<BrowserWindow>,
) {
    let original = source.window.handle.hwnd().unwrap() as _;
    if source.tabs.borrow().len() == 1 {
        if source.fullscreen.get().is_some() {
            source.toggle_fullscreen();
        }
        place(original, original, drag, point);
        return;
    }
    let window = match create_window(Some(source)) {
        Ok(w) => w,
        Err(e) => {
            nwg::modal_error_message(&source.window, "Move tab", &e.to_string());
            return;
        }
    };
    let destination = &window.app;
    // Reparent the live controller before changing either tab list. On failure
    // the original page and its navigation history remain usable.
    if let Some(web) = source.tabs.borrow()[index].web.as_ref() {
        if let Err(error) = web.move_to_window(
            destination.canvas.handle.hwnd().unwrap() as _,
            &destination.web_events,
        ) {
            nwg::modal_error_message(&source.window, "Move tab", &error);
            return;
        }
    }
    let screen = source.tabs.borrow()[index].screen;
    if screen == Screen::Settings {
        destination
            .surface
            .category
            .set(source.surface.category.get());
        destination
            .surface
            .filter
            .set_text(&source.surface.filter.text());
        destination
            .surface
            .settings_offset
            .set(source.surface.settings_offset.get());
    }
    if source.tabs.borrow()[index].manager {
        destination
            .panel
            .search
            .set_text(&source.panel.search.text());
        destination.panel.first.set(source.panel.first.get());
    }
    if source.active.get() == index {
        source.switch_tab(if index == 0 { 1 } else { index - 1 });
    }
    let moved = source.tabs.borrow_mut().remove(index);
    if source.active.get() > index {
        source.active.set(source.active.get() - 1);
    }
    {
        let mut tabs = destination.tabs.borrow_mut();
        let tab = &mut tabs[0];
        tab.button.set_text(&moved.button.text());
        tab.screen = moved.screen;
        tab.manager = moved.manager;
        tab.web = moved.web;
        if let Some((_, target)) = moved.pending {
            destination.token.set(1);
            tab.pending = Some((1, target));
        }
    }
    source.resize();
    destination.restore_tab_state(moved.state);
    if let Some(web) = destination.current_web() {
        destination.handle_web(engine::Event::Changed(web.id));
        let url = web.state().0;
        if !url.is_empty() && url != "about:blank" {
            web.present(true);
        }
    }
    destination.start_pending();
    place(
        destination.window.handle.hwnd().unwrap() as _,
        original,
        drag,
        point,
    );
    windows.push(window);
}
