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
    deferred: Option<(Drag, POINT, Option<Target>)>,
    preview: Option<Preview>,
    insertion_mark: Option<Preview>,
    hover: Option<(POINT, Target)>,
}

impl Gesture {
    pub(super) unsafe fn reconcile(&mut self, windows: &[BrowserWindow]) {
        let Some(drag) = self.pressed.filter(|drag| GetCapture() != drag.button) else {
            return;
        };
        self.pressed = None;
        self.insertion_mark.take();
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
            self.hover = None;
            self.insertion_mark.take();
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
            self.insertion_mark.take();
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
        // A release often follows the last mouse move at the same pixel. Use
        // the slot that the insertion mark showed, even if an overlay is now
        // under the pointer. A release elsewhere gets a fresh hit test.
        let marked = self.hover.take().and_then(|(point, target)| {
            (msg.message == WM_LBUTTONUP && point.x == p.x && point.y == p.y).then_some(target)
        });
        if msg.message == WM_LBUTTONUP && marked.is_none() {
            self.insertion_mark.take();
            if let Some(preview) = &self.preview {
                preview.hide();
            }
        }
        let target = if moved && marked.is_none() {
            drop_target(app, p, windows)
        } else {
            None
        };
        let outside = marked.is_some()
            || target.is_some()
            || !(p.x >= window.left - dx
                && p.x < window.right + dx
                && p.y >= drag.bounds.top - dy
                && p.y < drag.bounds.bottom + dy)
                && moved;
        let reordering = app.tab_motion.borrow().drag_order().is_some();
        if msg.message == WM_MOUSEMOVE && moved {
            chrome::set_tab_drag(root, drag.button, drag.bounds.bottom - drag.bounds.top);
            if self.preview.is_none() && !reordering {
                let (label, favicon, audio) = {
                    let tabs = app.tabs.borrow();
                    let tab = &tabs[index];
                    (
                        tab.button.text(),
                        tab.web.as_ref().and_then(|web| web.favicon()),
                        tab.web.as_ref().and_then(|web| web.audio_indicator()),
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
                            audio,
                            color,
                            ink,
                        );
                    },
                );
            }
        }
        if msg.message != WM_MOUSEMOVE || target.is_none() {
            self.insertion_mark.take();
        }
        if msg.message == WM_MOUSEMOVE && outside {
            if let Some(preview) = &self.preview {
                let y = if target.is_some() {
                    p.y + 12
                } else {
                    p.y - drag.grip.y
                };
                preview.move_to(p.x - drag.grip.x, y);
            }
            if let Some((target, edge)) = target {
                self.hover = Some((p, target));
                let height = (drag.bounds.bottom - drag.bounds.top - 6).max(1);
                if self.insertion_mark.is_none() {
                    let bounds = RECT {
                        left: 0,
                        top: 0,
                        right: 3,
                        bottom: height,
                    };
                    self.insertion_mark = Preview::new(drag.button, 3, height, 255, |dc| {
                        chrome::fill(dc, &bounds, chrome::tab_preview_colors(true).2);
                    });
                }
                if let Some(mark) = &self.insertion_mark {
                    mark.move_to(edge.x - 1, edge.y + 3);
                }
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
        self.insertion_mark.take();
        self.preview.take();
        Self::finish_reorder(app, drag, false, None);
        let target = marked.or_else(|| target.map(|(target, _)| target));
        if transfer_busy(app, target.as_ref()) {
            self.deferred = Some((drag, p, target));
        } else {
            finish_drop(app, index, drag, p, target, windows);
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
        let Some((drag, point, target)) = self.deferred.clone() else {
            return;
        };
        let source = windows
            .iter()
            .find_map(|w| tab_index(&w.app, drag.button).map(|i| (w.app.clone(), i)));
        if let Some((app, index)) = source {
            if transfer_busy(&app, target.as_ref()) {
                return;
            }
            self.deferred = None;
            finish_drop(&app, index, drag, point, target, windows);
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

#[derive(Clone)]
enum Target {
    Local(std::rc::Weak<Browser>, usize),
    OtherProcess(isize),
}

const DROP_QUERY: u32 = WM_APP + 0x76;
const DROP_DATA: usize = 0x53465444;
const DROP_WINDOW: *const u16 = windows_sys::w!("SilentFoxTabDrop");

fn shared_profile() -> bool {
    !private_window() && !silentfox::proxy::enabled()
}

pub(super) unsafe fn register(app: &Browser) {
    if shared_profile() {
        SetPropW(app.window.handle.hwnd().unwrap() as _, DROP_WINDOW, 1);
    }
}

unsafe fn same_executable(window: isize) -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    };
    let mut pid = 0;
    GetWindowThreadProcessId(window, &mut pid);
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if process == 0 {
        return false;
    }
    let mut path = vec![0u16; 32768];
    let mut size = path.len() as u32;
    let found = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size) != 0;
    CloseHandle(process);
    found
        && std::env::current_exe().ok().is_some_and(|exe| {
            exe.to_string_lossy()
                .eq_ignore_ascii_case(&String::from_utf16_lossy(&path[..size as usize]))
        })
}

#[repr(C)]
struct CopyData {
    kind: usize,
    size: u32,
    bytes: *const u8,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct TabDrop {
    x: i32,
    y: i32,
    url: Option<String>,
}

pub(super) unsafe fn receive(app: &Browser, msg: u32, w: usize, l: isize) -> Option<isize> {
    if !matches!(msg, DROP_QUERY | WM_COPYDATA) || !shared_profile() {
        return None;
    }
    if msg == DROP_QUERY {
        let edge = drop_slot(
            app,
            POINT {
                x: w as i32,
                y: l as i32,
            },
        );
        return Some(edge.map_or(0, |(_, p)| {
            1 + (((p.y as u16 as u32) << 16) | p.x as u16 as u32) as isize
        }));
    }
    if msg != WM_COPYDATA || l == 0 {
        return None;
    }
    let data = &*(l as *const CopyData);
    if data.kind != DROP_DATA {
        return None;
    }
    if data.bytes.is_null()
        || data.size > 65536
        || GetPropW(w as _, DROP_WINDOW) == 0
        || !same_executable(w as _)
        || app.busy.get()
        || app.installing.get()
    {
        return Some(0);
    }
    let Ok(request) = serde_json::from_slice::<TabDrop>(std::slice::from_raw_parts(
        data.bytes,
        data.size as usize,
    )) else {
        return Some(0);
    };
    let Some((slot, _)) = drop_slot(
        app,
        POINT {
            x: request.x,
            y: request.y,
        },
    ) else {
        return Some(0);
    };
    let url = match request.url {
        Some(text) => match url_drop::parse(&text) {
            Some(url) => Some(url),
            None => return Some(0),
        },
        None => None,
    };
    if app
        .append_tab(if url.is_some() {
            Screen::Web
        } else {
            Screen::Home
        })
        .is_err()
    {
        return Some(0);
    }
    let mut tabs = app.tabs.borrow_mut();
    let tab = tabs.pop().unwrap();
    tabs.insert(slot, tab);
    drop(tabs);
    if slot <= app.active.get() {
        app.active.set(app.active.get() + 1);
    }
    app.select_tab(slot);
    if let Some(url) = url {
        app.queue_web_at(slot, Destination::Address(url));
    }
    Some(1)
}

unsafe fn send_to_window(source: &Browser, index: usize, window: isize, point: POINT) {
    if !shared_profile() || GetPropW(window, DROP_WINDOW) == 0 || !same_executable(window) {
        return;
    }
    let url = {
        let tabs = source.tabs.borrow();
        let tab = &tabs[index];
        if tab.screen == Screen::Home {
            None
        } else if let Some(url) = tab
            .web
            .as_ref()
            .and_then(|web| url_drop::parse(&web.state().0))
            .or_else(|| tab.restore_url.clone())
            .or_else(|| match &tab.pending {
                Some((_, Destination::Address(url))) => Some(url.clone()),
                _ => None,
            })
        {
            Some(url.to_string())
        } else {
            return;
        }
    };
    let bytes = serde_json::to_vec(&TabDrop {
        x: point.x,
        y: point.y,
        url,
    })
    .unwrap();
    if bytes.len() > 65536 {
        return;
    }
    let data = CopyData {
        kind: DROP_DATA,
        size: bytes.len() as u32,
        bytes: bytes.as_ptr(),
    };
    let mut accepted = 0;
    if SendMessageTimeoutW(
        window,
        WM_COPYDATA,
        source.window.handle.hwnd().unwrap() as usize,
        &data as *const _ as isize,
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        1000,
        &mut accepted,
    ) != 0
        && accepted == 1
    {
        SetForegroundWindow(window);
        source.close_at(index);
    }
}

unsafe fn drop_target(
    source: &Browser,
    point: POINT,
    windows: &[BrowserWindow],
) -> Option<(Target, POINT)> {
    let root = GetAncestor(WindowFromPoint(point), GA_ROOT);
    if root == 0 || source.window.handle.hwnd() == Some(root as _) {
        return None;
    }
    if let Some(dest) = windows
        .iter()
        .find(|w| w.app.window.handle.hwnd() == Some(root as _))
    {
        let (slot, edge) = drop_slot(&dest.app, point)?;
        return Some((Target::Local(Rc::downgrade(&dest.app), slot), edge));
    }
    if !shared_profile() || GetPropW(root, DROP_WINDOW) == 0 {
        return None;
    }
    let mut result = 0;
    if SendMessageTimeoutW(
        root,
        DROP_QUERY,
        point.x as usize,
        point.y as isize,
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        50,
        &mut result,
    ) == 0
        || result == 0
    {
        return None;
    }
    let edge = result - 1;
    Some((
        Target::OtherProcess(root),
        POINT {
            x: edge as i16 as i32,
            y: (edge >> 16) as i16 as i32,
        },
    ))
}

unsafe fn drop_slot(dest: &Browser, point: POINT) -> Option<(usize, POINT)> {
    if dest.closing.get() || dest.fullscreen.get().is_some() || dest.is_minimized() {
        return None;
    }
    let tabs = dest.tabs.borrow();
    let mut row: RECT = zeroed();
    let mut caption: RECT = zeroed();
    GetWindowRect(dest.new_tab.handle.hwnd()? as _, &mut row);
    GetWindowRect(dest.minimize.handle.hwnd()? as _, &mut caption);
    if point.y < row.top || point.y >= row.bottom || point.x >= caption.left {
        return None;
    }
    let mut trailing = None;
    for (index, tab) in tabs.iter().enumerate() {
        if IsWindowVisible(tab.button.handle.hwnd()? as _) == 0 {
            continue;
        }
        let mut button: RECT = zeroed();
        let mut close: RECT = zeroed();
        GetWindowRect(tab.button.handle.hwnd()? as _, &mut button);
        GetWindowRect(tab.close.handle.hwnd()? as _, &mut close);
        if point.x < button.left + (close.right - button.left) / 2 {
            return Some((
                index,
                POINT {
                    x: button.left,
                    y: row.top,
                },
            ));
        }
        trailing = Some((
            index + 1,
            POINT {
                x: close.right,
                y: row.top,
            },
        ));
    }
    trailing
}

fn transfer_busy(app: &Browser, target: Option<&Target>) -> bool {
    let busy = |app: &Browser| app.busy.get() || app.installing.get();
    (target.is_some() || app.tabs.borrow().len() > 1) && busy(app)
        || target
            .and_then(|target| match target {
                Target::Local(dest, _) => dest.upgrade(),
                Target::OtherProcess(_) => None,
            })
            .is_some_and(|dest| busy(&dest))
}

unsafe fn finish_drop(
    source: &Browser,
    index: usize,
    drag: Drag,
    point: POINT,
    target: Option<Target>,
    windows: &mut Vec<BrowserWindow>,
) {
    match target {
        Some(Target::Local(dest, slot)) => {
            if let Some(dest) = dest.upgrade().filter(|app| !app.closing.get()) {
                if transfer(source, index, &dest, Some(slot)) {
                    SetForegroundWindow(dest.window.handle.hwnd().unwrap() as _);
                }
            }
        }
        Some(Target::OtherProcess(window)) => send_to_window(source, index, window, point),
        None => detach(source, index, drag, point, windows),
    }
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
    if transfer(source, index, &window.app, None) {
        place(
            window.app.window.handle.hwnd().unwrap() as _,
            original,
            drag,
            point,
        );
        windows.push(window);
    }
}

// A newly detached window already has an empty tab. An existing destination
// needs its own buttons so their input and drawing stay with the right window.
unsafe fn transfer(
    source: &Browser,
    index: usize,
    destination: &Browser,
    slot: Option<usize>,
) -> bool {
    let last = source.tabs.borrow().len() == 1;
    if last {
        if let Err(error) = source.append_tab(Screen::Home) {
            source.message(&error.to_string());
            return false;
        }
    }
    if slot.is_some() {
        if let Err(error) = destination.append_tab(Screen::Home) {
            if last {
                source.tabs.borrow_mut().pop();
            }
            source.message(&error.to_string());
            return false;
        }
    }
    // Reparent the live controller before removing the original tab. On failure
    // the original page and its navigation history remain usable.
    let web = source.tabs.borrow()[index].web.clone();
    if let Some(web) = web {
        if let Err(error) = web.move_to_window(
            destination.canvas.handle.hwnd().unwrap() as _,
            &destination.web_events,
        ) {
            if last {
                source.tabs.borrow_mut().pop();
            }
            if slot.is_some() {
                destination.tabs.borrow_mut().pop();
            }
            nwg::modal_error_message(&source.window, "Move tab", &error);
            return false;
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
    source.finish_web_handoff();
    let moved = source.tabs.borrow_mut().remove(index);
    if source.active.get() > index {
        source.active.set(source.active.get() - 1);
    }
    let at = {
        let mut tabs = destination.tabs.borrow_mut();
        let mut tab = tabs.pop().expect("reserved destination tab");
        tab.button.set_text(&moved.button.text());
        tab.screen = moved.screen;
        tab.manager = moved.manager;
        tab.web = moved.web;
        tab.state = moved.state;
        tab.restore_url = moved.restore_url;
        if let Some((_, target)) = moved.pending {
            let token = destination.token.get() + 1;
            destination.token.set(token);
            tab.pending = Some((token, target));
        }
        let at = slot.unwrap_or(0).min(tabs.len());
        tabs.insert(at, tab);
        at
    };
    if last {
        source.closing.set(true);
    } else {
        source.resize();
    }
    if slot.is_some() && at <= destination.active.get() {
        destination.active.set(destination.active.get() + 1);
    }
    if slot.is_some() {
        destination.select_tab(at);
    } else {
        let state = std::mem::take(&mut destination.tabs.borrow_mut()[at].state);
        destination.restore_tab_state(state);
        let url = destination.tabs.borrow_mut()[at].restore_url.take();
        if let Some(url) = url {
            destination.queue_web_at(at, Destination::Address(url));
        }
    }
    if let Some(web) = destination.current_web() {
        destination.handle_web(engine::Event::Changed(web.id));
        let url = web.state().0;
        if !url.is_empty() && url != "about:blank" {
            web.present(true);
        }
    }
    destination.start_pending();
    true
}

#[cfg(test)]
#[test]
fn drop_between_existing_tabs_moves_state_and_closes_empty_source() {
    nwg::init().unwrap();
    nwg::Font::set_global_family("Segoe UI").unwrap();
    let first = create_window(None).unwrap();
    let second = create_window(Some(&first.app)).unwrap();
    let mut windows = vec![first, second];
    let source = windows[0].app.clone();
    let destination = windows[1].app.clone();
    source.can_warm_web.set(false);
    destination.can_warm_web.set(false);
    destination.append_tab(Screen::Home).unwrap();
    unsafe {
        for (app, y) in [(&source, 40), (&destination, 420)] {
            SetWindowPos(
                app.window.handle.hwnd().unwrap() as _,
                HWND_TOP,
                50,
                y,
                740,
                340,
                SWP_SHOWWINDOW,
            );
            app.resize();
        }
        // Read settled tab positions and keep the test strip unobscured by
        // unrelated desktop windows during the native point hit test.
        let root = destination.window.handle.hwnd().unwrap() as _;
        SetWindowPos(
            root,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        std::thread::sleep(std::time::Duration::from_millis(230));
        destination.tab_motion.borrow_mut().tick(root);
        let old_buttons: Vec<_> = destination
            .tabs
            .borrow()
            .iter()
            .map(|tab| tab.button.handle)
            .collect();
        source.address.set_text("draft to move");
        source.tabs.borrow()[0].button.set_text("Moving");
        let button = source.tabs.borrow()[0].button.handle.hwnd().unwrap() as _;
        let mut start: RECT = zeroed();
        let mut bounds: RECT = zeroed();
        GetWindowRect(button, &mut start);
        GetWindowRect(old_buttons[1].hwnd().unwrap() as _, &mut bounds);
        let mut message = MSG {
            hwnd: button,
            message: WM_LBUTTONDOWN,
            pt: POINT {
                x: start.left + 5,
                y: start.top + 5,
            },
            ..zeroed()
        };
        let mut gesture = Gesture::default();
        assert!(!gesture.handle(&source, &message, &mut windows));
        message.pt = POINT {
            x: bounds.left + 5,
            y: bounds.top + 5,
        };
        message.message = WM_MOUSEMOVE;
        assert!(gesture.handle(&source, &message, &mut windows));
        assert!(gesture.insertion_mark.is_some());
        message.message = WM_LBUTTONUP;
        assert!(gesture.handle(&source, &message, &mut windows));
        assert_eq!(windows.len(), 2);
        assert!(
            source.closing.get(),
            "source tabs {}, destination tabs {}, deferred {}",
            source.tabs.borrow().len(),
            destination.tabs.borrow().len(),
            gesture.deferred.is_some()
        );
        assert_eq!(destination.active.get(), 1);
        let tabs = destination.tabs.borrow();
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs[0].button.handle, old_buttons[0]);
        assert_eq!(tabs[1].button.text(), "Moving");
        assert_eq!(tabs[2].button.handle, old_buttons[1]);
        assert_eq!(destination.address.text(), "draft to move");
        drop(tabs);
        // Exercise the same copy-data contract used across processes without
        // starting another browser against the user's profile.
        source.closing.set(false);
        ShowWindow(source.window.handle.hwnd().unwrap() as _, SW_SHOW);
        source.resize();
        let source_root = source.window.handle.hwnd().unwrap() as _;
        let destination_root = destination.window.handle.hwnd().unwrap() as _;
        std::thread::sleep(std::time::Duration::from_millis(230));
        source.tab_motion.borrow_mut().tick(source_root);
        let mut plus: RECT = zeroed();
        GetWindowRect(source.new_tab.handle.hwnd().unwrap() as _, &mut plus);
        let point = POINT {
            x: plus.left,
            y: plus.top + 5,
        };
        assert!(drop_slot(&source, point).is_some(), "destination tab strip geometry");
        let mut slot = 0;
        assert_ne!(
            SendMessageTimeoutW(
                source_root,
                DROP_QUERY,
                point.x as usize,
                point.y as isize,
                SMTO_ABORTIFHUNG,
                100,
                &mut slot
            ),
            0
        );
        assert_ne!(slot, 0);
        assert_ne!(GetPropW(destination_root, DROP_WINDOW), 0);
        send_to_window(&destination, 1, source_root, point);
        assert_eq!(source.tabs.borrow().len(), 2);
        assert_eq!(source.active.get(), 1);
        assert_eq!(destination.tabs.borrow().len(), 2);
    }
}
