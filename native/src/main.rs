#![windows_subsystem = "windows"]
mod chrome;
mod view;
use cove_native::{
    document::{fetch_with_assets, Page, Style},
    extensions::Addons,
};
use native_windows_gui as nwg;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    path::Path,
    ptr,
    rc::Rc,
    sync::mpsc,
};
use url::Url;
use view::View;
type MediaResult = (Arc<AtomicBool>, Result<(), String>);
#[derive(Default)]
struct TabState {
    address: String,
    title: String,
    history: Vec<Url>,
    position: usize,
    page: Page,
    offset: i32,
}
struct Tab {
    button: nwg::Button,
    state: TabState,
}
use windows_sys::Win32::{
    Foundation::RECT, Graphics::Gdi::InvalidateRect, UI::WindowsAndMessaging::*,
};

struct Browser {
    window: nwg::Window,
    address: nwg::TextInput,
    back: nwg::Button,
    go: nwg::Button,
    forward: nwg::Button,
    reload: nwg::Button,
    menu: nwg::Button,
    new_tab: nwg::Button,
    close_tab: nwg::Button,
    tabs: RefCell<Vec<Tab>>,
    active: Cell<usize>,
    position: Cell<usize>,
    canvas: nwg::ExternCanvas,
    notice: nwg::Notice,
    view: RefCell<View>,
    addons: RefCell<Addons>,
    history: RefCell<Vec<Url>>,
    busy: Cell<bool>,
    send: mpsc::Sender<Result<(Url, Page), String>>,
    receive: mpsc::Receiver<Result<(Url, Page), String>>,
    returning: Cell<Option<usize>>,
    media: RefCell<Option<Arc<AtomicBool>>>,
    media_tx: mpsc::Sender<MediaResult>,
    media_rx: mpsc::Receiver<MediaResult>,
}
impl Browser {
    fn new() -> Result<Self, nwg::NwgError> {
        let mut window = Default::default();
        nwg::Window::builder()
            .size((920, 650))
            .title("Cove Native")
            .ex_flags(WS_EX_DLGMODALFRAME)
            .build(&mut window)?;
        let mut address = Default::default();
        nwg::TextInput::builder()
            .parent(&window)
            .position((72, 10))
            .size((580, 30))
            .placeholder_text(Some("HTTPS address or search keyword"))
            .build(&mut address)?;
        let button = |label: &str| chrome::button(&window, label);
        let mut canvas = Default::default();
        nwg::ExternCanvas::builder()
            .parent(Some(&window))
            .build(&mut canvas)?;
        let mut notice = Default::default();
        nwg::Notice::builder().parent(&window).build(&mut notice)?;
        let (send, receive) = mpsc::channel();
        let (media_tx, media_rx) = mpsc::channel();
        let back = button("Back")?;
        let go = button("Go")?;
        let forward = button("Forward")?;
        let reload = button("Reload")?;
        let menu = button("Browser menu")?;
        let new_tab = button("New tab")?;
        let close_tab = button("Close tab")?;
        let first = Tab {
            button: button("Start page")?,
            state: TabState::default(),
        };
        chrome::style_window(&window, &address);
        let app = Self {
            window,
            address,
            back,
            go,
            forward,
            reload,
            menu,
            new_tab,
            close_tab,
            tabs: RefCell::new(vec![first]),
            active: Cell::new(0),
            position: Cell::new(0),
            canvas,
            notice,
            view: RefCell::new(View::new()),
            addons: Default::default(),
            history: Default::default(),
            busy: Cell::new(false),
            send,
            receive,
            returning: Cell::new(None),
            media: RefCell::new(None),
            media_tx,
            media_rx,
        };
        app.resize();
        app.back.set_enabled(false);
        app.forward.set_enabled(false);
        app.reload.set_enabled(false);
        app.address.set_focus();
        if let Ok(executable) = std::env::current_exe() {
            if let Some(folder) = executable.parent() {
                let pack = folder.join("cove-filters");
                if pack.exists() {
                    match app.addons.borrow_mut().load_filter_pack(&pack) {
                        Ok(()) => {
                            app.window
                                .set_text("Cove Native — Community filters active");
                            app.message(
                                "Community filters active. Enter an HTTPS address to browse.",
                            );
                        }
                        Err(error) => {
                            app.message(&format!("Community filters could not load. {error}"))
                        }
                    }
                }
            }
        }
        Ok(app)
    }
    fn resize(&self) {
        let (w, h) = self.window.size();
        let tabs = self.tabs.borrow();
        let visible = tabs.len().min((w.saturating_sub(90) / 100).max(1) as usize);
        let width = ((w.saturating_sub(86) / visible as u32).clamp(50, 208)) as i32;
        let first = (self.active.get() + 1).saturating_sub(visible);
        let mut x = 8;
        for (i, t) in tabs.iter().enumerate() {
            let shown = (first..first + visible).contains(&i);
            t.button.set_visible(shown);
            if shown {
                t.button.set_position(x, 4);
                t.button.set_size(
                    (width - if i == self.active.get() { 27 } else { 0 }) as u32,
                    31,
                );
                if i == self.active.get() {
                    self.close_tab.set_position(x + width - 26, 5);
                    self.close_tab.set_size(24, 29);
                }
                x += width + 2;
            }
        }
        self.new_tab.set_position(x, 4);
        self.new_tab.set_size(30, 31);
        let narrow = w < 430;
        self.forward.set_visible(!narrow);
        self.back.set_position(7, 44);
        self.back.set_size(32, 32);
        self.forward.set_position(42, 44);
        self.forward.set_size(32, 32);
        let left = if narrow { 42 } else { 77 };
        self.reload.set_position(left, 44);
        self.reload.set_size(32, 32);
        let address_x = left + 39;
        self.address.set_position(address_x, 44);
        self.address
            .set_size(w.saturating_sub(address_x as u32 + 85).max(12), 32);
        self.go.set_position(w as i32 - 78, 44);
        self.go.set_size(32, 32);
        self.menu.set_position(w as i32 - 41, 44);
        self.menu.set_size(33, 32);
        self.canvas.set_position(0, 84);
        self.canvas.set_size(w, h.saturating_sub(84));
        unsafe {
            use windows_sys::Win32::Graphics::Gdi::*;
            RedrawWindow(
                self.window.handle.hwnd().unwrap() as isize,
                ptr::null(),
                0,
                RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
    }
    fn redraw(&self) {
        unsafe {
            InvalidateRect(self.canvas.handle.hwnd().unwrap() as isize, ptr::null(), 0);
        }
    }
    fn message(&self, text: &str) {
        self.view.borrow_mut().replace(Page::message(text));
        self.redraw();
    }
    fn navigate(&self, url: Url, target: Option<usize>, assets: bool) {
        self.stop_video();
        if self.busy.replace(true) {
            return;
        }
        self.go.set_enabled(false);
        self.forward.set_enabled(false);
        self.reload.set_enabled(false);
        self.back.set_enabled(false);
        self.returning.set(target);
        self.address.set_text(url.as_str());
        self.message("Loading page…");
        self.window.set_text("Loading — Cove Native");
        let addons = self.addons.borrow().clone();
        let sender = self.send.clone();
        let notify = self.notice.sender();
        std::thread::spawn(move || {
            let _ = sender.send(fetch_with_assets(url, &addons, assets));
            notify.notice();
        });
    }
    fn arrived(&self) {
        while let Ok((id, result)) = self.media_rx.try_recv() {
            if self
                .media
                .borrow()
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &id))
            {
                self.stop_video();
                if let Err(err) = result {
                    self.message(&err);
                } else {
                    self.redraw();
                }
            }
        }
        let Ok(result) = self.receive.try_recv() else {
            return;
        };
        self.busy.set(false);
        self.go.set_enabled(true);
        self.window.set_text("Cove Native");
        match result {
            Ok((url, page)) => {
                let mut history = self.history.borrow_mut();
                if let Some(i) = self.returning.take() {
                    history[i] = url.clone();
                    self.position.set(i);
                } else {
                    history.truncate(self.position.get() + 1);
                    if history.last() != Some(&url) {
                        history.push(url.clone());
                    }
                    self.position.set(history.len() - 1);
                }
                if history.len() > 64 {
                    history.remove(0);
                    self.position.set(history.len() - 1);
                }
                self.address.set_text(url.as_str());
                self.window.set_text(&format!(
                    "{} — Cove Native",
                    url.host_str().unwrap_or("Page")
                ));
                self.view.borrow_mut().replace(page);
                self.tabs.borrow()[self.active.get()]
                    .button
                    .set_text(url.host_str().unwrap_or("Page"));
                self.redraw();
            }
            Err(error) => self.message(&error),
        }
        self.nav_buttons();
    }
    fn enter(&self, assets: bool) {
        let address = self.addons.borrow().address(&self.address.text());
        match address {
            Ok(url) => self.navigate(url, None, assets),
            Err(e) => self.message(&e),
        }
    }
    fn stop_video(&self) {
        let playing = self.media.borrow_mut().take();
        if let Some(id) = playing {
            id.store(true, Ordering::Release);
            self.back.set_text("Back");
            self.nav_buttons();
            self.redraw();
        }
    }
    fn play_video(&self, url: Url) {
        if self.media.borrow().is_some() || self.busy.get() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Some(parent) = exe.parent() else { return };
        let folder = parent.join("cove-media");
        let id = Arc::new(AtomicBool::new(false));
        *self.media.borrow_mut() = Some(id.clone());
        self.back.set_text("Stop");
        self.back.set_enabled(true);
        let sender = self.media_tx.clone();
        let notice = self.notice.sender();
        let hwnd = self.canvas.handle.hwnd().unwrap() as isize;
        let addons = self.addons.borrow().clone();
        std::thread::spawn(move || {
            let result = cove_native::media::play(&url, &folder, hwnd, &addons, &id);
            if sender.send((id, result)).is_ok() {
                notice.notice();
            }
        });
    }
    fn nav_buttons(&self) {
        let len = self.history.borrow().len();
        self.back
            .set_enabled(self.position.get() > 0 || self.media.borrow().is_some());
        self.forward.set_enabled(self.position.get() + 1 < len);
        self.reload.set_enabled(len > 0);
    }
    fn history_step(&self, offset: isize) {
        if self.busy.get() {
            return;
        }
        let Some(i) = self.position.get().checked_add_signed(offset) else {
            return;
        };
        let url = self.history.borrow().get(i).cloned();
        if let Some(url) = url {
            self.navigate(url, Some(i), false);
        }
    }
    fn switch_tab(&self, index: usize) {
        if self.busy.get() || index == self.active.get() {
            return;
        }
        self.stop_video();
        let next = {
            let mut tabs = self.tabs.borrow_mut();
            if index >= tabs.len() {
                return;
            }
            let mut view = self.view.borrow_mut();
            tabs[self.active.get()].state = TabState {
                address: self.address.text(),
                title: self.window.text(),
                history: self.history.take(),
                position: self.position.get(),
                page: std::mem::take(&mut view.page),
                offset: view.offset,
            };
            self.active.set(index);
            std::mem::take(&mut tabs[index].state)
        };
        self.address.set_text(&next.address);
        self.window.set_text(&next.title);
        self.history.replace(next.history);
        self.position.set(next.position);
        {
            let mut view = self.view.borrow_mut();
            view.replace(next.page);
            view.offset = next.offset;
        }
        self.resize();
        self.nav_buttons();
        self.redraw();
        self.address.set_focus();
        unsafe {
            InvalidateRect(self.window.handle.hwnd().unwrap() as isize, ptr::null(), 1);
        }
    }
    fn add_tab(&self) {
        if self.busy.get() {
            return;
        }
        match chrome::button(&self.window, "Start page") {
            Ok(button) => {
                self.tabs.borrow_mut().push(Tab {
                    button,
                    state: TabState {
                        title: "Cove Native".into(),
                        page: Page::message("Enter an HTTPS address to browse."),
                        ..Default::default()
                    },
                });
                let index = self.tabs.borrow().len() - 1;
                self.switch_tab(index);
            }
            Err(err) => self.message(&err.to_string()),
        }
    }
    fn close_active_tab(&self) {
        if self.busy.get() {
            return;
        }
        let index = self.active.get();
        if self.tabs.borrow().len() == 1 {
            self.stop_video();
            self.history.borrow_mut().clear();
            self.position.set(0);
            self.address.set_text("");
            self.window.set_text("Cove Native");
            self.tabs.borrow()[0].button.set_text("Start page");
            self.message("Enter an HTTPS address to browse.");
            self.nav_buttons();
            self.address.set_focus();
            return;
        }
        self.switch_tab(if index == 0 { 1 } else { index - 1 });
        self.tabs.borrow_mut().remove(index);
        if index < self.active.get() {
            self.active.set(self.active.get() - 1);
        }
        self.resize();
    }
    fn open_menu(&self) {
        let ready = !self.busy.get();
        let mut items = vec![
            (1, "New tab".into(), ready),
            (2, "Close tab".into(), ready),
            (0, String::new(), false),
            (3, "Open extension package (.xpi)…".into(), true),
            (4, "Load address with site assets".into(), ready),
        ];
        if self.tabs.borrow().len() > 1 {
            items.push((0, String::new(), false));
            for (i, t) in self.tabs.borrow().iter().enumerate() {
                items.push((
                    100 + i,
                    format!("Tab {}   {}", i + 1, t.button.text().replace('&', "&&")),
                    ready && i != self.active.get(),
                ));
            }
        }
        let id = unsafe {
            chrome::menu(
                self.menu.handle.hwnd().unwrap() as isize,
                self.window.handle.hwnd().unwrap() as isize,
                &items,
            )
        };
        match id {
            1 => self.add_tab(),
            2 => self.close_active_tab(),
            3 => self.import(),
            4 => self.enter(true),
            i if i >= 100 => self.switch_tab(i - 100),
            _ => {}
        }
    }
    fn import(&self) {
        let mut dialog = nwg::FileDialog::default();
        if let Err(error) = nwg::FileDialog::builder()
            .title("Open a Firefox extension for this session")
            .action(nwg::FileDialogAction::Open)
            .filters("Firefox extensions (*.xpi)")
            .build(&mut dialog)
        {
            nwg::modal_info_message(&self.window, "Firefox extension", &error.to_string());
            return;
        }
        if dialog.run(Some(&self.window)) {
            if let Ok(path) = dialog.get_selected_item() {
                let result = self.addons.borrow_mut().install(Path::new(&path));
                nwg::modal_info_message(
                    &self.window,
                    "Firefox extension",
                    &result.unwrap_or_else(|e| e),
                );
            }
        }
    }
}
fn run() -> Result<(), nwg::NwgError> {
    nwg::init()?;
    nwg::Font::set_global_family("Segoe UI")?;
    let app = Rc::new(Browser::new()?);
    let a = app.clone();
    let field = unsafe { windows_sys::Win32::Graphics::Gdi::CreateSolidBrush(chrome::FIELD) };
    let toolbar =
        nwg::bind_raw_event_handler(&app.window.handle, 0x10002, move |raw, msg, w, l| {
            use windows_sys::Win32::{Graphics::Gdi::*, UI::Controls::DRAWITEMSTRUCT};
            unsafe {
                match msg {
                    WM_ERASEBKGND => {
                        let mut rect = zeroed();
                        GetClientRect(raw as isize, &mut rect);
                        chrome::fill(w as isize, &rect, chrome::BAR);
                        let mut bounds: RECT = zeroed();
                        GetWindowRect(a.address.handle.hwnd().unwrap() as isize, &mut bounds);
                        MapWindowPoints(0, raw as isize, &mut bounds as *mut RECT as _, 2);
                        let dc = w as isize;
                        let saved = SaveDC(dc);
                        SelectObject(dc, field);
                        SelectObject(dc, GetStockObject(NULL_PEN));
                        RoundRect(
                            dc,
                            bounds.left - 4,
                            bounds.top - 1,
                            bounds.right + 4,
                            bounds.bottom + 1,
                            10,
                            10,
                        );
                        RestoreDC(dc, saved);
                        Some(1)
                    }
                    WM_CTLCOLOREDIT => {
                        SetTextColor(w as isize, 0x00f2f1ed);
                        SetBkColor(w as isize, chrome::FIELD);
                        Some(field)
                    }
                    WM_DRAWITEM if l != 0 => {
                        let item = &*(l as *const DRAWITEMSTRUCT);
                        for (b, g) in [
                            (
                                &a.back,
                                if a.media.try_borrow().is_ok_and(|m| m.is_some()) {
                                    "■"
                                } else {
                                    "←"
                                },
                            ),
                            (&a.forward, "→"),
                            (&a.reload, "↻"),
                            (&a.go, "↗"),
                            (&a.menu, "☰"),
                            (&a.new_tab, "+"),
                            (&a.close_tab, "×"),
                        ] {
                            if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                chrome::draw(item, chrome::Face::Glyph(g));
                                return Some(1);
                            }
                        }
                        if let Ok(tabs) = a.tabs.try_borrow() {
                            for (i, t) in tabs.iter().enumerate() {
                                if t.button.handle.hwnd().unwrap() as isize == item.hwndItem {
                                    chrome::draw(
                                        item,
                                        chrome::Face::Tab(&t.button.text(), i == a.active.get()),
                                    );
                                    return Some(1);
                                }
                            }
                        }
                        None
                    }
                    _ => None,
                }
            }
        })?;
    let a = app.clone();
    let paint = nwg::bind_raw_event_handler(&app.canvas.handle, 0x10001, move |raw, msg, w, l| {
        let hwnd = raw as isize;
        match msg {
            WM_PAINT => {
                if let Ok(mut v) = a.view.try_borrow_mut() {
                    unsafe { v.paint(hwnd) };
                    return Some(0);
                }
                None
            }
            WM_ERASEBKGND => Some(1),
            WM_MOUSEWHEEL | WM_VSCROLL => {
                let mut rect: RECT = unsafe { zeroed() };
                unsafe {
                    GetClientRect(hwnd, &mut rect);
                }
                let Ok(mut view) = a.view.try_borrow_mut() else {
                    return Some(0);
                };
                let delta = if msg == WM_MOUSEWHEEL {
                    -((w >> 16) as i16 as i32) * 72 / 120
                } else {
                    match (w & 0xffff) as i32 {
                        SB_LINEUP => -24,
                        SB_LINEDOWN => 24,
                        SB_PAGEUP => -rect.bottom,
                        SB_PAGEDOWN => rect.bottom,
                        SB_THUMBTRACK | SB_THUMBPOSITION => {
                            let mut s: SCROLLINFO = unsafe { zeroed() };
                            s.cbSize = size_of::<SCROLLINFO>() as u32;
                            s.fMask = SIF_TRACKPOS;
                            unsafe {
                                GetScrollInfo(hwnd, SB_VERT, &mut s);
                            }
                            s.nTrackPos - view.offset
                        }
                        _ => 0,
                    }
                };
                view.scroll(delta, rect.bottom);
                drop(view);
                a.redraw();
                Some(0)
            }
            WM_LBUTTONUP => {
                let link = a
                    .view
                    .borrow()
                    .link(l as i16 as i32, (l >> 16) as i16 as i32);
                match link {
                    Some(Style::Link(url)) => a.navigate((*url).clone(), None, false),
                    Some(Style::Play(url)) => a.play_video((*url).clone()),
                    _ => {}
                }
                Some(0)
            }
            _ => None,
        }
    })?;
    let a = app.clone();
    let events = nwg::full_bind_event_handler(&app.window.handle, move |event, _, handle| {
        use nwg::Event::*;
        match event {
            OnWindowClose => {
                a.stop_video();
                nwg::stop_thread_dispatch()
            }
            OnResize if handle == a.window => a.resize(),
            OnNotice if handle == a.notice => a.arrived(),
            OnButtonClick if handle == a.go => a.enter(false),
            OnButtonClick if handle == a.forward => a.history_step(1),
            OnButtonClick if handle == a.reload => a.history_step(0),
            OnButtonClick if handle == a.new_tab => a.add_tab(),
            OnButtonClick if handle == a.close_tab => a.close_active_tab(),
            OnKeyEnter if handle == a.address => a.enter(false),
            OnButtonClick if handle == a.menu => a.open_menu(),
            OnButtonClick if handle == a.back => {
                if a.media.borrow().is_some() {
                    a.stop_video();
                    return;
                }
                a.history_step(-1);
            }
            OnButtonClick => {
                let i = a
                    .tabs
                    .borrow()
                    .iter()
                    .position(|t| t.button.handle == handle);
                if let Some(i) = i {
                    a.switch_tab(i)
                }
            }
            _ => {}
        }
    });
    if let Some(arg) = std::env::args().nth(1) {
        app.address.set_text(&arg);
        app.enter(false);
    }
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            GetKeyState, VK_CONTROL, VK_F5, VK_LEFT, VK_MENU, VK_RIGHT,
        };
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            let root = GetAncestor(msg.hwnd, GA_ROOT);
            if root == app.window.handle.hwnd().unwrap() as isize
                && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
            {
                let key = msg.wParam as u16;
                if GetKeyState(VK_CONTROL as i32) < 0 {
                    match key {
                        0x4c => {
                            app.address.set_focus();
                            app.address.set_selection(0..u32::MAX);
                            continue;
                        }
                        0x54 => {
                            app.add_tab();
                            continue;
                        }
                        0x57 => {
                            app.close_active_tab();
                            continue;
                        }
                        0x52 => {
                            app.history_step(0);
                            continue;
                        }
                        _ => {}
                    }
                } else if GetKeyState(VK_MENU as i32) < 0 && matches!(key, VK_LEFT | VK_RIGHT) {
                    app.history_step(if key == VK_LEFT { -1 } else { 1 });
                    continue;
                } else if key == VK_F5 {
                    app.history_step(0);
                    continue;
                }
            }
            if IsDialogMessageW(root, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    nwg::unbind_event_handler(&events);
    let _ = nwg::unbind_raw_event_handler(&paint);
    let _ = nwg::unbind_raw_event_handler(&toolbar);
    unsafe {
        windows_sys::Win32::Graphics::Gdi::DeleteObject(field);
    }
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        nwg::error_message("Cove Native", &error.to_string());
    }
}
