#![windows_subsystem = "windows"]
mod view;
use cove_native::{
    document::{fetch, Page},
    extensions::Addons,
};
use native_windows_gui as nwg;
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
use windows_sys::Win32::{
    Foundation::RECT, Graphics::Gdi::InvalidateRect, UI::WindowsAndMessaging::*,
};

struct Browser {
    window: nwg::Window,
    address: nwg::TextInput,
    back: nwg::Button,
    go: nwg::Button,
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
        let back = button("Back")?;
        let go = button("Go")?;
        let extension = button("Load XPI")?;
        let app = Self {
            window,
            address,
            back,
            go,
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
        };
        app.resize();
        app.back.set_enabled(false);
        app.address.set_focus();
        Ok(app)
    }
    fn resize(&self) {
        let (w, h) = self.window.size();
        self.back.set_position(8, 8);
        self.back.set_size(56, 30);
        self.address.set_position(70, 8);
        self.address.set_size(w.saturating_sub(241).max(20), 30);
        self.go.set_position(w as i32 - 164, 8);
        self.go.set_size(52, 30);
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
    fn navigate(&self, url: Url, back: bool) {
        if self.busy.replace(true) {
            return;
        }
        self.go.set_enabled(false);
        self.back.set_enabled(false);
        self.returning.set(back);
        self.address.set_text(url.as_str());
        self.message("Loading page…");
        self.window.set_text("Loading — Cove Native");
        let addons = self.addons.borrow().clone();
        let sender = self.send.clone();
        let notify = self.notice.sender();
        std::thread::spawn(move || {
            let _ = sender.send(fetch(url, &addons));
            notify.notice();
        });
    }
    fn arrived(&self) {
        let Ok(result) = self.receive.try_recv() else {
            return;
        };
        self.busy.set(false);
        self.go.set_enabled(true);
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
    fn enter(&self) {
        let address = self.addons.borrow().address(&self.address.text());
        match address {
            Ok(url) => self.navigate(url, false),
            Err(e) => self.message(&e),
        }
    }
    fn import(&self) {
        let mut dialog = nwg::FileDialog::default();
        if nwg::FileDialog::builder()
            .title("Load a Firefox extension for this session")
            .filters("Firefox extensions (*.xpi)|*.xpi")
            .build(&mut dialog)
            .is_err()
        {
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
                if let Some(url) = link {
                    a.navigate(url, false);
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
            OnWindowClose => nwg::stop_thread_dispatch(),
            OnResize if handle == a.window => a.resize(),
            OnNotice if handle == a.notice => a.arrived(),
            OnButtonClick if handle == a.go => a.enter(),
            OnKeyEnter if handle == a.address => a.enter(),
            OnButtonClick if handle == a.extension => a.import(),
            OnButtonClick if handle == a.back => {
                let previous = a.history.borrow().iter().rev().nth(1).cloned();
                if let Some(url) = previous {
                    a.navigate(url, true);
                }
            }
            _ => {}
        }
    });
    if let Some(arg) = std::env::args().nth(1) {
        app.address.set_text(&arg);
        app.enter();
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
