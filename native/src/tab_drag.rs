use super::*;
use crate::drag_preview::Preview;
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{
        CreateRectRgn, DeleteObject, GetMonitorInfoW, MapWindowPoints, MonitorFromPoint,
        OffsetRect, RedrawWindow, SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_NOERASE, RDW_UPDATENOW,
    },
    UI::Input::KeyboardAndMouse::GetCapture,
};

#[derive(Clone, Copy)]
struct Drag {
    button: isize,
    close: isize,
    start: POINT,
    grip: POINT,
    bounds: RECT,
    close_bounds: RECT,
}

impl Drag {
    fn pill(self) -> RECT {
        chrome::tab_pill(self.preview_bounds())
    }

    fn preview_bounds(self) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: self.close_bounds.right - self.bounds.left,
            bottom: self.bounds.bottom - self.bounds.top,
        }
    }

    fn close_offset(self) -> i32 {
        self.close_bounds.left - self.bounds.left
    }
}

#[derive(Default)]
pub(super) struct Gesture {
    pressed: Option<Drag>,
    deferred: Option<(Drag, POINT)>,
    preview: Option<Preview>,
}

impl Gesture {
    pub(super) unsafe fn reconcile(&mut self, windows: &[BrowserWindow]) {
        let Some(drag) = self.pressed.filter(|drag| GetCapture() != drag.button) else {
            return;
        };
        self.pressed = None;
        self.preview.take();
        if let Some(source) = windows
            .iter()
            .find(|w| tab_index(&w.app, drag.button).is_some())
        {
            Self::finish_reorder(&source.app, drag, false, None);
        }
    }

    pub(super) unsafe fn handle(
        &mut self,
        app: &Browser,
        msg: &MSG,
        windows: &mut Vec<BrowserWindow>,
    ) -> bool {
        if msg.message == WM_LBUTTONDOWN {
            self.preview.take();
            self.pressed = tab_index(app, msg.hwnd).map(|index| {
                let close = app.tabs.borrow()[index].close.handle.hwnd().unwrap() as isize;
                let mut rect = zeroed();
                let mut close_bounds = zeroed();
                GetWindowRect(msg.hwnd, &mut rect);
                GetWindowRect(close, &mut close_bounds);
                let start = msg.pt;
                Drag {
                    button: msg.hwnd,
                    close,
                    start,
                    grip: POINT {
                        x: start.x - rect.left,
                        y: start.y - rect.top,
                    },
                    bounds: rect,
                    close_bounds,
                }
            });
            return false;
        }
        let Some(drag) = self.pressed else {
            return false;
        };
        if msg.message == WM_KEYDOWN && msg.wParam == 0x1b {
            self.preview.take();
            self.pressed = None;
            SendMessageW(drag.button, WM_CANCELMODE, 0, 0);
            Self::finish_reorder(app, drag, false, None);
            return true;
        }
        if !matches!(msg.message, WM_LBUTTONUP | WM_MOUSEMOVE) || msg.hwnd != drag.button {
            return false;
        }
        let Some(index) = tab_index(app, drag.button) else {
            return false;
        };
        let mut window = zeroed();
        let root = app.window.handle.hwnd().unwrap() as isize;
        GetWindowRect(root, &mut window);
        let dx = GetSystemMetrics(SM_CXDRAG).max(1);
        let dy = GetSystemMetrics(SM_CYDRAG).max(1);
        let p = msg.pt;
        let threshold = (8. * nwg::scale_factor()).round() as i32;
        let moved = (p.x - drag.start.x).abs() >= dx.max(threshold)
            || (p.y - drag.start.y).abs() >= dy.max(threshold);
        let outside = !(p.x >= window.left - dx
            && p.x < window.right + dx
            && p.y >= drag.bounds.top - dy
            && p.y < drag.bounds.bottom + dy)
            && moved;
        let reordering = app.tab_motion.borrow().drag_order().is_some();
        if msg.message == WM_MOUSEMOVE && moved {
            chrome::set_tab_drag(root, drag.button, drag.bounds.bottom - drag.bounds.top);
            if self.preview.is_none() && !reordering {
                let (label, favicon) = {
                    let tabs = app.tabs.borrow();
                    let tab = &tabs[index];
                    (
                        tab.button.text(),
                        tab.web.as_ref().and_then(|web| web.favicon()),
                    )
                };
                let rect = drag.preview_bounds();
                let (color, edge, ink) = chrome::tab_preview_colors(index == app.active.get());
                self.preview = Preview::rounded_tab(
                    drag.button,
                    rect.right,
                    rect.bottom,
                    drag.pill(),
                    edge,
                    |dc| {
                        chrome::draw_tab_preview(
                            dc,
                            rect,
                            drag.close_offset(),
                            &label,
                            favicon.as_deref(),
                            color,
                            ink,
                        );
                    },
                );
            }
        }
        if msg.message == WM_MOUSEMOVE && outside {
            if let Some(preview) = &self.preview {
                preview.move_to(p.x - drag.grip.x, p.y - drag.grip.y);
            }
            return true;
        }
        if msg.message == WM_MOUSEMOVE {
            if !moved && !reordering && self.preview.is_none() {
                return false;
            }
            if !reordering {
                app.tab_motion
                    .borrow_mut()
                    .grab(drag.button, drag.close, index);
                if self.preview.is_some() {
                    for button in [drag.button, drag.close] {
                        let empty = CreateRectRgn(0, 0, 0, 0);
                        if empty != 0 && SetWindowRgn(button, empty, 1) == 0 {
                            DeleteObject(empty);
                        }
                    }
                } else {
                    let mut pill = drag.pill();
                    chrome::clip_to_tab_pill(drag.button, pill);
                    OffsetRect(&mut pill, -drag.close_offset(), 0);
                    chrome::clip_to_tab_pill(drag.close, pill);
                }
            }
            Self::follow(app, root, drag, p, self.preview.as_ref());
            return true;
        }
        self.pressed = None;
        if !outside {
            let dragging = reordering || self.preview.is_some();
            if reordering {
                Self::follow(app, root, drag, p, self.preview.as_ref());
            }
            if dragging {
                SendMessageW(drag.button, WM_CANCELMODE, 0, 0);
            }
            Self::finish_reorder(app, drag, reordering, self.preview.take());
            return dragging;
        }
        SendMessageW(drag.button, WM_CANCELMODE, 0, 0);
        self.preview.take();
        Self::finish_reorder(app, drag, false, None);
        if app.tabs.borrow().len() > 1 && (app.busy.get() || app.installing.get()) {
            self.deferred = Some((drag, p));
        } else {
            detach(app, index, drag, p, windows);
        }
        true
    }

    unsafe fn follow(
        app: &Browser,
        root: isize,
        drag: Drag,
        cursor: POINT,
        preview: Option<&Preview>,
    ) {
        let mut anchor = POINT {
            x: cursor.x - drag.grip.x,
            y: drag.bounds.top,
        };
        MapWindowPoints(0, root, &mut anchor, 1);
        let width = drag.close_bounds.right - drag.bounds.left;
        let offset = drag.close_offset();
        let changed = app
            .tab_motion
            .borrow_mut()
            .move_drop_index(anchor.x + width / 2)
            .is_some();
        let mut bounds: RECT = zeroed();
        GetWindowRect(app.minimize.handle.hwnd().unwrap() as _, &mut bounds);
        MapWindowPoints(0, root, (&mut bounds as *mut RECT).cast(), 2);
        let x = anchor.x.clamp(0, (bounds.left - width).max(0));
        if let Some(preview) = preview {
            let mut point = POINT { x, y: anchor.y };
            MapWindowPoints(root, 0, &mut point, 1);
            preview.move_to(point.x, point.y);
        }
        let mut dirty = drag.bounds;
        GetWindowRect(drag.button, &mut dirty);
        MapWindowPoints(0, root, (&mut dirty as *mut RECT).cast(), 2);
        if x == dirty.left && !changed {
            return;
        }
        let flags = SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOREDRAW;
        let batch = BeginDeferWindowPos(2);
        let batch = DeferWindowPos(batch, drag.button, HWND_TOP, x, anchor.y, 0, 0, flags);
        let batch = DeferWindowPos(
            batch,
            drag.close,
            HWND_TOP,
            x + offset,
            anchor.y,
            0,
            0,
            flags,
        );
        if batch == 0 || EndDeferWindowPos(batch) == 0 {
            SetWindowPos(drag.button, HWND_TOP, x, anchor.y, 0, 0, flags);
            SetWindowPos(drag.close, HWND_TOP, x + offset, anchor.y, 0, 0, flags);
        }
        dirty.right = (dirty.left + width).max(x + width);
        dirty.left = dirty.left.min(x);
        if changed {
            app.refresh_tab_strip();
        }
        if preview.is_none() {
            RedrawWindow(
                root,
                &dirty,
                0,
                RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
        }
    }

    fn finish_reorder(app: &Browser, drag: Drag, dropped: bool, preview: Option<Preview>) {
        unsafe {
            chrome::set_tab_drag(
                app.window.handle.hwnd().unwrap() as isize,
                0,
                drag.bounds.bottom - drag.bounds.top,
            );
        }
        let Some((button, to)) = app.tab_motion.borrow().drag_order() else {
            return;
        };
        if button != drag.button {
            return;
        }
        app.tab_motion.borrow_mut().release(preview);
        if dropped {
            if let Some(from) = tab_index(app, button) {
                let mut tabs = app.tabs.borrow_mut();
                let to = to.min(tabs.len() - 1);
                let active = tabs[app.active.get()].button.handle;
                let tab = tabs.remove(from);
                tabs.insert(to, tab);
                app.active.set(
                    tabs.iter()
                        .position(|tab| tab.button.handle == active)
                        .unwrap(),
                );
            }
        }
        app.refresh_tab_strip();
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
