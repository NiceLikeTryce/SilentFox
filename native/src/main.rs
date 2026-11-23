#![windows_subsystem = "windows"]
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
use windows_sys::Win32::{
    Foundation::RECT, Graphics::Gdi::InvalidateRect, UI::WindowsAndMessaging::*,
};

struct Browser {
    window: nwg::Window,
    address: nwg::TextInput,
    back: nwg::Button,
    go: nwg::Button,
    assets: nwg::Button,
    extension: nwg::Button,
    canvas: nwg::ExternCanvas,
    notice: nwg::Notice,
    view: RefCell<View>,
    addons: RefCell<Addons>,
    history: RefCell<Vec<Url>>,
    busy: Cell<bool>,
    send: mpsc::Sender<Result<(Url, Page), String>>,
    receive: mpsc::Receiver<Result<(Url, Page), String>>,
    returning: Cell<bool>,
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
            .build(&mut window)?;
        let mut address = Default::default();
        nwg::TextInput::builder()
            .parent(&window)
            .position((72, 10))
            .size((580, 30))
            .placeholder_text(Some("HTTPS address or search keyword"))
            .build(&mut address)?;
        let button = |label: &str| -> Result<nwg::Button, nwg::NwgError> {
            let mut b = Default::default();
            nwg::Button::builder()
                .parent(&window)
                .text(label)
                .build(&mut b)?;
            Ok(b)
        };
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
        let assets = button("Go + site assets")?;
        let extension = button("Load XPI")?;
        let app = Self {
            window,
            address,
            back,
            go,
            assets,
            extension,
            canvas,
            notice,
            view: RefCell::new(View::new()),
            addons: Default::default(),
            history: Default::default(),
            busy: Cell::new(false),
            send,
            receive,
            returning: Cell::new(false),
            media: RefCell::new(None),
            media_tx,
            media_rx,
        };
        app.resize();
        app.back.set_enabled(false);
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
        self.back.set_position(8, 8);
        self.back.set_size(56, 30);
        self.address.set_position(70, 8);
        self.address.set_size(w.saturating_sub(365).max(20), 30);
        self.go.set_position(w as i32 - 288, 8);
        self.go.set_size(52, 30);
        self.assets.set_position(w as i32 - 230, 8);
        self.assets.set_size(118, 30);
        self.extension.set_position(w as i32 - 106, 8);
        self.extension.set_size(98, 30);
        self.canvas.set_position(0, 46);
        self.canvas.set_size(w, h.saturating_sub(46));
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
    fn navigate(&self, url: Url, back: bool, assets: bool) {
        self.stop_video();
        if self.busy.replace(true) {
            return;
        }
        self.go.set_enabled(false);
        self.assets.set_enabled(false);
        self.back.set_enabled(false);
        self.returning.set(back);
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
        self.assets.set_enabled(true);
        self.window.set_text("Cove Native");
        match result {
            Ok((url, page)) => {
                let mut history = self.history.borrow_mut();
                if self.returning.get() {
                    history.pop();
                }
                if history.last() != Some(&url) {
                    history.push(url.clone());
                }
                if history.len() > 64 {
                    history.remove(0);
                }
                self.address.set_text(url.as_str());
                self.window.set_text(&format!(
                    "{} — Cove Native",
                    url.host_str().unwrap_or("Page")
                ));
                self.view.borrow_mut().replace(page);
                self.redraw();
            }
            Err(error) => self.message(&error),
        }
        self.back.set_enabled(self.history.borrow().len() > 1);
    }
    fn enter(&self, assets: bool) {
        let address = self.addons.borrow().address(&self.address.text());
        match address {
            Ok(url) => self.navigate(url, false, assets),
            Err(e) => self.message(&e),
        }
    }
    fn stop_video(&self) {
        if let Some(id) = self.media.borrow_mut().take() {
            id.store(true, Ordering::Release);
            self.back.set_text("Back");
            self.back.set_enabled(self.history.borrow().len() > 1);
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
    fn import(&self) {
        let mut dialog = nwg::FileDialog::default();
        if let Err(error) = nwg::FileDialog::builder()
            .title("Load a Firefox extension for this session")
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
                    Some(Style::Link(url)) => a.navigate((*url).clone(), false, false),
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
            OnButtonClick if handle == a.assets => a.enter(true),
            OnKeyEnter if handle == a.address => a.enter(false),
            OnButtonClick if handle == a.extension => a.import(),
            OnButtonClick if handle == a.back => {
                if a.media.borrow().is_some() {
                    a.stop_video();
                    return;
                }
                let previous = a.history.borrow().iter().rev().nth(1).cloned();
                if let Some(url) = previous {
                    a.navigate(url, true, false);
                }
            }
            _ => {}
        }
    });
    if let Some(arg) = std::env::args().nth(1) {
        app.address.set_text(&arg);
        app.enter(false);
    }
    nwg::dispatch_thread_events();
    nwg::unbind_event_handler(&events);
    let _ = nwg::unbind_raw_event_handler(&paint);
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        nwg::error_message("Cove Native", &error.to_string());
    }
}
