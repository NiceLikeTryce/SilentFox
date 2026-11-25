use super::*;
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{
        InflateRect, MapWindowPoints, OffsetRect, PtInRect, RedrawWindow, UnionRect,
        RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_NOERASE,
    },
    UI::Input::KeyboardAndMouse::{GetCapture, GetKeyState},
};

const TIMER: usize = 0xC079;

#[derive(Clone, Copy)]
struct Tile {
    button: isize,
    slot: RECT,
}

struct Drag {
    root: isize,
    page: isize,
    viewport: (i32, i32),
    start: POINT,
    tiles: Vec<Tile>,
    from: usize,
    to: usize,
    moved: bool,
}

struct Slide {
    page: isize,
    viewport: (i32, i32),
    started: Instant,
    targets: Vec<(Tile, POINT)>,
}

#[derive(Default)]
pub(super) struct Gesture {
    drag: Option<Drag>,
    slide: Option<Slide>,
}

impl Gesture {
    pub(super) unsafe fn reconcile(&mut self) {
        let Some(drag) = &self.drag else { return };
        let button = drag.tiles[drag.from].button;
        let resized = client_size(drag.page) != drag.viewport;
        let visible = IsWindowVisible(button) != 0;
        if GetCapture() == button && visible && !resized {
            return;
        }
        let drag = self.drag.take().unwrap();
        if GetCapture() == button {
            SendMessageW(button, WM_CANCELMODE, 0, 0);
        }
        if drag.moved && visible && !resized {
            self.slide_to(&drag, drag.from, true);
        }
    }

    pub(super) unsafe fn handle(&mut self, app: &Browser, msg: &MSG) -> bool {
        let page = app.surface.native_page.handle.hwnd().unwrap() as isize;
        if msg.message == WM_TIMER && msg.wParam == TIMER && msg.hwnd == page {
            self.tick(page, false);
            return true;
        }
        if let Some(drag) = &self.drag {
            let button = drag.tiles[drag.from].button;
            if msg.message == WM_KEYDOWN && msg.wParam == 0x1b {
                let drag = self.drag.take().unwrap();
                SendMessageW(button, WM_CANCELMODE, 0, 0);
                if drag.moved {
                    self.slide_to(&drag, drag.from, true);
                }
                return true;
            }
            if matches!(msg.message, WM_MOUSEMOVE | WM_LBUTTONUP) && msg.hwnd == button {
                let mut drag = self.drag.take().unwrap();
                let dx = msg.pt.x - drag.start.x;
                let dy = msg.pt.y - drag.start.y;
                let origin = drag.tiles[drag.from].slot;
                let moved = dx.abs() >= GetSystemMetrics(SM_CXDRAG).max(1)
                    || dy.abs() >= GetSystemMetrics(SM_CYDRAG).max(1);
                if msg.message == WM_MOUSEMOVE {
                    drag.moved |= moved;
                    if drag.moved {
                        let position = POINT {
                            x: origin.left + dx,
                            y: origin.top + dy,
                        };
                        place(drag.page, &[(button, position)], true);
                        if let Some(index) = drag.drop_index(msg.pt) {
                            if index != drag.to {
                                drag.to = index;
                                self.slide_to(&drag, index, false);
                            }
                        }
                    }
                    let grabbed = drag.moved;
                    self.drag = Some(drag);
                    return grabbed;
                }
                if drag.moved {
                    SendMessageW(button, WM_CANCELMODE, 0, 0);
                    let mut target = drag.drop_index(msg.pt).unwrap_or(drag.from);
                    if drag.root != app.window.handle.hwnd().unwrap() as isize
                        || (target != drag.from && !Self::save(app, drag.from, target))
                    {
                        target = drag.from;
                    }
                    self.slide_to(&drag, target, true);
                    return true;
                }
                return false;
            }
        }
        if app.surface.screen.get() != Screen::Home
            || !matches!(
                msg.message,
                WM_RBUTTONUP | WM_CONTEXTMENU | WM_KEYDOWN | WM_LBUTTONDOWN
            )
        {
            return false;
        }
        let Some(index) = app
            .surface
            .tiles
            .borrow()
            .iter()
            .position(|button| button.handle.hwnd() == Some(msg.hwnd as _) && button.visible())
        else {
            return false;
        };
        match msg.message {
            WM_RBUTTONUP | WM_CONTEXTMENU => app.shortcut_menu(index),
            WM_KEYDOWN if msg.wParam == 0x5d || (msg.wParam == 0x79 && GetKeyState(0x10) < 0) => {
                app.shortcut_menu(index);
            }
            WM_LBUTTONDOWN => {
                if let Some(slide) = &self.slide {
                    self.tick(slide.page, true);
                }
                let mut bounds = zeroed();
                GetClientRect(msg.hwnd, &mut bounds);
                let mut pointer = msg.pt;
                MapWindowPoints(0, msg.hwnd, &mut pointer, 1);
                if PtInRect(&chrome::shortcut_menu_bounds(bounds), pointer) != 0 {
                    app.shortcut_menu(index);
                    return true;
                }
                let tiles = app
                    .surface
                    .tiles
                    .borrow()
                    .iter()
                    .take_while(|button| button.visible())
                    .map(|button| {
                        let button = button.handle.hwnd().unwrap() as isize;
                        Tile {
                            button,
                            slot: bounds_in(page, button),
                        }
                    })
                    .collect();
                self.drag = Some(Drag {
                    root: app.window.handle.hwnd().unwrap() as isize,
                    page,
                    viewport: client_size(page),
                    start: msg.pt,
                    tiles,
                    from: index,
                    to: index,
                    moved: false,
                });
                return false;
            }
            _ => return false,
        }
        true
    }

    fn save(app: &Browser, from: usize, to: usize) -> bool {
        let mut order: Vec<_> = app
            .tiles()
            .into_iter()
            .take(24)
            .map(|tile| tile.url)
            .collect();
        if from >= order.len() || to >= order.len() {
            return false;
        }
        let moved = order.remove(from);
        order.insert(to, moved);
        let saved = std::env::current_exe().and_then(|path| {
            Prefs::update(path.parent().unwrap(), |prefs| prefs.shortcut_order = order)
        });
        match saved {
            Ok(prefs) => {
                app.prefs.replace(prefs);
                let mut buttons = app.surface.tiles.borrow_mut();
                let moved = buttons.remove(from);
                buttons.insert(to, moved);
                true
            }
            Err(error) => {
                dialogs::info(&app.window, "Move shortcut", &error.to_string());
                false
            }
        }
    }

    unsafe fn slide_to(&mut self, drag: &Drag, to: usize, settle: bool) {
        let mut order: Vec<_> = drag.tiles.iter().map(|tile| tile.button).collect();
        let dragged = order.remove(drag.from);
        order.insert(to, dragged);
        let targets = order
            .into_iter()
            .zip(&drag.tiles)
            .filter_map(|(button, target)| {
                if !settle && button == dragged {
                    return None;
                }
                let from = bounds_in(drag.page, button);
                let end = POINT {
                    x: target.slot.left,
                    y: target.slot.top,
                };
                (from.left != end.x || from.top != end.y)
                    .then_some((Tile { button, slot: from }, end))
            })
            .collect();
        self.slide = Some(Slide {
            page: drag.page,
            viewport: drag.viewport,
            started: Instant::now(),
            targets,
        });
        let animate = motion::enabled() && SetTimer(drag.page, TIMER, 15, None) != 0;
        self.tick(drag.page, !animate);
    }

    unsafe fn tick(&mut self, page: isize, finish: bool) {
        let Some(slide) = self.slide.as_ref().filter(|slide| slide.page == page) else {
            KillTimer(page, TIMER);
            return;
        };
        if client_size(page) != slide.viewport || IsWindowVisible(page) == 0 {
            KillTimer(page, TIMER);
            self.slide = None;
            return;
        }
        let t = slide.started.elapsed().as_secs_f32() / 0.18;
        let done = finish || t >= 1. || slide.targets.is_empty();
        let eased = if done { 1. } else { motion::ease(t) };
        let positions: Vec<_> = slide
            .targets
            .iter()
            .filter(|(tile, _)| IsWindowVisible(tile.button) != 0)
            .map(|(tile, end)| {
                let lerp =
                    |start: i32, end: i32| start + ((end - start) as f32 * eased).round() as i32;
                (
                    tile.button,
                    POINT {
                        x: lerp(tile.slot.left, end.x),
                        y: lerp(tile.slot.top, end.y),
                    },
                )
            })
            .collect();
        place(page, &positions, false);
        if done {
            KillTimer(page, TIMER);
            self.slide = None;
        }
    }
}

impl Drag {
    unsafe fn drop_index(&self, mut pointer: POINT) -> Option<usize> {
        MapWindowPoints(0, self.page, &mut pointer, 1);
        self.tiles.iter().position(|tile| {
            let mut hit = tile.slot;
            InflateRect(&mut hit, 3, 3);
            PtInRect(&hit, pointer) != 0
        })
    }
}

unsafe fn bounds_in(page: isize, button: isize) -> RECT {
    let mut rect = zeroed();
    GetWindowRect(button, &mut rect);
    MapWindowPoints(0, page, (&mut rect as *mut RECT).cast(), 2);
    rect
}

unsafe fn client_size(page: isize) -> (i32, i32) {
    let mut rect = zeroed();
    GetClientRect(page, &mut rect);
    (rect.right, rect.bottom)
}

unsafe fn place(page: isize, positions: &[(isize, POINT)], raised: bool) {
    if positions.is_empty() {
        return;
    }
    let flags = SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOREDRAW | if raised { 0 } else { SWP_NOZORDER };
    let mut dirty: RECT = zeroed();
    let mut batch = BeginDeferWindowPos(positions.len() as i32);
    for &(button, end) in positions {
        let from = bounds_in(page, button);
        let mut to = from;
        OffsetRect(&mut to, end.x - from.left, end.y - from.top);
        let previous = dirty;
        UnionRect(&mut dirty, &previous, &from);
        let previous = dirty;
        UnionRect(&mut dirty, &previous, &to);
        if batch != 0 {
            batch = DeferWindowPos(batch, button, HWND_TOP, end.x, end.y, 0, 0, flags);
        }
    }
    if batch == 0 || EndDeferWindowPos(batch) == 0 {
        for &(button, end) in positions {
            SetWindowPos(button, HWND_TOP, end.x, end.y, 0, 0, flags);
        }
    }
    RedrawWindow(
        page,
        &dirty,
        0,
        RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
    );
}
