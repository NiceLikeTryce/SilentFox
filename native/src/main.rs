#![windows_subsystem = "windows"]
mod bookmarks;
mod chrome;
mod engine;
mod icons;
mod manager;
mod packages;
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
    web: Option<Rc<engine::Tab>>,
    button: nwg::Button,
    state: TabState,
    manager: bool,
}
use windows_sys::Win32::{
    Foundation::RECT, Graphics::Gdi::InvalidateRect, UI::WindowsAndMessaging::*,
};

struct Browser {
    window: nwg::Window,
    fullscreen: Cell<Option<(i32, WINDOWPLACEMENT)>>,
    address_host: nwg::ExternCanvas,
    address: nwg::TextInput,
    back: nwg::Button,
    go: nwg::Button,
    forward: nwg::Button,
    reload: nwg::Button,
    menu: nwg::Button,
    new_tab: nwg::Button,
    close_tab: nwg::Button,
    minimize: nwg::Button,
    maximize: nwg::Button,
    quit: nwg::Button,
    home: nwg::Button,
    star: nwg::Button,
    extensions: nwg::Button,
    bookmarks_menu: nwg::Button,
    bookmarks: RefCell<Vec<(Url, nwg::Button)>>,
    tabs: RefCell<Vec<Tab>>,
    active: Cell<usize>,
    position: Cell<usize>,
    canvas: nwg::ExternCanvas,
    notice: nwg::Notice,
    view: RefCell<View>,
    panel: manager::Panel,
    packages: RefCell<packages::Packages>,
    installing: Cell<bool>,
    download_tx: mpsc::Sender<Result<tempfile::NamedTempFile, String>>,
    download_rx: mpsc::Receiver<Result<tempfile::NamedTempFile, String>>,
    filters_active: Cell<bool>,
    addons: Rc<RefCell<Addons>>,
    web_events: engine::Events,
    web_rx: mpsc::Receiver<engine::Event>,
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
            .flags(nwg::WindowFlags::MAIN_WINDOW)
            .size((920, 650))
            .title("Cove Native")
            .ex_flags(WS_EX_DLGMODALFRAME)
            .build(&mut window)?;
        let mut address_host = Default::default();
        nwg::ExternCanvas::builder()
            .parent(Some(&window))
            .title("Address field")
            .build(&mut address_host)?;
        let mut address = Default::default();
        nwg::TextInput::builder()
            .parent(&address_host)
            .position((72, 10))
            .size((580, 30))
            .placeholder_text(Some("HTTPS address or search keyword"))
            .background_color(Some([32, 34, 35]))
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
        let (download_tx, download_rx) = mpsc::channel();
        let back = button("Back")?;
        let go = button("Go")?;
        let forward = button("Forward")?;
        let reload = button("Reload")?;
        let menu = button("Browser menu")?;
        let new_tab = button("New tab")?;
        let close_tab = button("Close tab")?;
        let minimize = button("Minimize")?;
        let maximize = button("Fullscreen or restore")?;
        let quit = button("Close window")?;
        let home = button("Home")?;
        let star = button("Toggle bookmark")?;
        let extensions = button("Manage extensions")?;
        let bookmarks_menu = button("Bookmarks")?;
        let first = Tab {
            web: None,
            manager: false,
            button: button("Start page")?,
            state: TabState::default(),
        };
        chrome::style_window(&window, &address);
        let panel = manager::Panel::new(&window)?;
        let directory = std::env::current_exe()
            .map_err(|e| nwg::NwgError::control_create(e.to_string()))?
            .with_file_name("cove-extensions");
        let (web_tx, web_rx) = mpsc::channel();
        let web_events = engine::Events(web_tx, notice.sender());
        let app = Self {
            web_events,
            web_rx,
            panel,
            packages: RefCell::new(packages::Packages::new(directory)),
            installing: Cell::new(false),
            download_tx,
            download_rx,
            filters_active: Cell::new(false),
            window,
            fullscreen: Cell::new(None),
            address_host,
            address,
            back,
            go,
            forward,
            reload,
            menu,
            new_tab,
            close_tab,
            minimize,
            maximize,
            quit,
            home,
            star,
            extensions,
            bookmarks_menu,
            bookmarks: Default::default(),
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
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_owned))
        {
            match bookmarks::read(&dir) {
                Ok(urls) => app.show_bookmarks(urls)?,
                Err(e) => {
                    nwg::modal_info_message(&app.window, "Bookmarks", &e.to_string());
                }
            }
        }
        app.resize();
        app.star.set_enabled(false);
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
                            app.filters_active.set(true);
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
        app.packages.borrow_mut().base = app.addons.borrow().clone();
        if let Err(error) = app.refresh_extensions() {
            app.message(&error);
        }
        Ok(app)
    }
    fn resize(&self) {
        let (w, h) = self.window.size();
        let tabs = self.tabs.borrow();
        let visible = tabs
            .len()
            .min((w.saturating_sub(196) / 100).max(1) as usize);
        let width = ((w.saturating_sub(196) / visible as u32).clamp(46, 219)) as i32;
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
                    self.close_tab.set_position(x + width - 27, 4);
                    self.close_tab.set_size(27, 31);
                }
                x += width + 2;
            }
        }
        self.new_tab.set_position(x, 4);
        self.new_tab.set_size(30, 31);
        for (i, b) in [&self.minimize, &self.maximize, &self.quit]
            .iter()
            .enumerate()
        {
            b.set_position(w as i32 - 120 + i as i32 * 40, 0);
            b.set_size(40, 37);
        }
        let narrow = w < 525;
        self.forward.set_visible(!narrow);
        self.back.set_position(7, 44);
        self.back.set_size(32, 32);
        self.forward.set_position(42, 44);
        self.forward.set_size(32, 32);
        let left = if narrow { 42 } else { 77 };
        self.reload.set_position(left, 44);
        self.reload.set_size(32, 32);
        self.home.set_visible(!narrow);
        let gutter = (w.saturating_sub(900) / 5).min(210) as i32;
        self.home.set_position(left + 36 + gutter / 2, 43);
        self.home.set_size(30, 30);
        let address_x = if narrow {
            left + 42
        } else {
            left + 77 + gutter / 2
        };
        // The native EDIT may be re-themed by Windows. Its non-client edge lies
        // outside this clipping parent so it cannot draw a rectangle on the pill.
        let width = w.saturating_sub((address_x + gutter) as u32 + 140).max(12);
        self.address_host.set_position(address_x, 47);
        self.address_host.set_size(width, 21);
        self.address.set_position(-5, -5);
        self.address.set_size(width + 10, 31);
        self.go.set_position(w as i32 - 132 - gutter, 43);
        self.go.set_size(28, 30);
        self.star.set_position(w as i32 - 104 - gutter, 43);
        self.star.set_size(28, 30);
        self.extensions.set_position(w as i32 - 71, 43);
        self.extensions.set_size(30, 30);
        self.menu.set_position(w as i32 - 41, 44);
        self.menu.set_size(33, 32);
        self.bookmarks_menu.set_position(7, 80);
        self.bookmarks_menu.set_size(104, 24);
        let mut bx = 113;
        for (url, b) in self.bookmarks.borrow().iter() {
            let bw = ((url.host_str().unwrap_or("").len() as i32) * 7 + 20).clamp(64, 155);
            b.set_visible(bx + bw <= w as i32);
            if bx + bw <= w as i32 {
                b.set_position(bx, 80);
                b.set_size(bw as u32, 24);
            }
            bx += bw + 2;
        }
        let manager = tabs[self.active.get()].manager;
        let view = self.view.borrow();
        let catalog = !manager && (view.page.catalog || view.page.form.is_some());
        self.panel.search.set_placeholder_text(Some(if manager {
            "Search addons.mozilla.org"
        } else {
            view.page
                .form
                .as_ref()
                .map(|f| f.prompt.as_str())
                .unwrap_or("Search addons.mozilla.org")
        }));
        drop(view);
        let top = if catalog { 160 } else { 107 };
        self.canvas.set_position(0, top);
        self.canvas.set_size(w, h.saturating_sub(top as u32));
        if let Some(web) = &tabs[self.active.get()].web {
            web.resize(self.canvas.handle.hwnd().unwrap() as isize);
        }
        self.panel.layout(
            w,
            h,
            tabs[self.active.get()].manager,
            catalog,
            self.view.borrow().page.offer.as_deref(),
            &self.packages.borrow().entries,
        );
        self.panel.add.set_enabled(!self.installing.get());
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
    fn toggle_fullscreen(&self) {
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        unsafe {
            let h = self.window.handle.hwnd().unwrap() as isize;
            if let Some((style, placement)) = self.fullscreen.take() {
                SetWindowLongW(h, GWL_STYLE, style);
                SetWindowPlacement(h, &placement);
                SetWindowPos(
                    h,
                    0,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
                );
            } else {
                let mut info: MONITORINFO = zeroed();
                info.cbSize = size_of::<MONITORINFO>() as u32;
                let mut placement: WINDOWPLACEMENT = zeroed();
                placement.length = size_of::<WINDOWPLACEMENT>() as u32;
                if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info) == 0
                    || GetWindowPlacement(h, &mut placement) == 0
                {
                    return;
                }
                let style = GetWindowLongW(h, GWL_STYLE);
                self.fullscreen.set(Some((style, placement)));
                if IsZoomed(h) != 0 {
                    ShowWindow(h, SW_RESTORE);
                }
                SetWindowLongW(
                    h,
                    GWL_STYLE,
                    (style & !((WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZE) as i32))
                        | WS_POPUP as i32,
                );
                let r = info.rcMonitor;
                SetWindowPos(
                    h,
                    HWND_TOP,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
            }
        }
        self.resize();
    }
    fn message(&self, text: &str) {
        self.view.borrow_mut().replace(Page::message(text));
        self.redraw();
    }
    fn navigate(&self, url: Url, target: Option<usize>, assets: bool) {
        if assets || target.is_some() {
            self.native_navigate(url, target, assets);
            return;
        }
        if self.busy.replace(true) {
            return;
        }
        self.stop_video();
        let outcome = self.ensure_web().and_then(|web| web.navigate(&url));
        self.busy.set(false);
        if let Err(error) = outcome {
            self.tabs.borrow_mut()[self.active.get()].web.take();
            self.message(&error);
        } else {
            self.address.set_text(url.as_str());
        }
        self.resize();
        self.nav_buttons();
    }
    fn current_web(&self) -> Option<Rc<engine::Tab>> {
        self.tabs.borrow()[self.active.get()].web.clone()
    }
    fn ensure_web(&self) -> Result<Rc<engine::Tab>, String> {
        if let Some(tab) = self.current_web() {
            return Ok(tab);
        }
        let shared = self.tabs.borrow().iter().find_map(|t| {
            t.web
                .as_ref()
                .map(|w| (w.env.clone(), w.extension_id.clone()))
        });
        let folder = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("cove-web-profile");
        let h = self.canvas.handle.hwnd().unwrap() as isize;
        let web = engine::Tab::create(
            h,
            &folder,
            shared,
            self.addons.clone(),
            self.web_events.clone(),
        )?;
        {
            let mut tabs = self.tabs.borrow_mut();
            let tab = &mut tabs[self.active.get()];
            tab.manager = false;
            tab.web = Some(web.clone());
        }
        self.view.borrow_mut().replace(Page::default());
        self.resize();
        web.visible(true);
        Ok(web)
    }
    fn handle_web(&self, event: engine::Event) {
        use engine::Event;
        let id = match &event {
            Event::Changed(i)
            | Event::Fullscreen(i, _)
            | Event::Popup(i, ..)
            | Event::Key(i, _) => *i,
        };
        let index = self
            .tabs
            .borrow()
            .iter()
            .position(|t| t.web.as_ref().is_some_and(|w| w.id == id));
        let active = index == Some(self.active.get());
        match event {
            Event::Changed(_) => {
                if let Some(i) = index {
                    let web = self.tabs.borrow()[i].web.clone().unwrap();
                    let (source, title, _, _) = web.state();
                    if let Ok(url) = Url::parse(&source) {
                        let label = if title.trim().is_empty() {
                            url.host_str().unwrap_or("Page")
                        } else {
                            title.trim()
                        };
                        let label = label
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(160)
                            .collect::<String>();
                        let window_title = format!("{label} — Cove Native");
                        self.tabs.borrow()[i].button.set_text(&label);
                        if active {
                            if self.history.borrow().last() != Some(&url) {
                                self.history.replace(vec![url]);
                                self.position.set(0);
                                self.address.set_text(&source);
                            }
                            self.window.set_text(&window_title);
                            self.nav_buttons();
                        } else {
                            let mut tabs = self.tabs.borrow_mut();
                            let state = &mut tabs[i].state;
                            state.address = source;
                            state.title = window_title;
                            state.history = vec![url];
                            state.position = 0;
                        }
                    }
                }
            }
            Event::Popup(_, args, deferral) => {
                if index.is_some() && !self.busy.get() {
                    self.add_tab();
                    self.busy.set(true);
                    match self.ensure_web() {
                        Ok(w) => {
                            let _ = unsafe { args.SetNewWindow(&w.core) };
                        }
                        Err(e) => self.message(&e),
                    }
                    self.busy.set(false);
                }
                let _ = unsafe { deferral.Complete() };
            }
            Event::Fullscreen(_, full) if active => {
                if full != self.fullscreen.get().is_some() {
                    self.toggle_fullscreen()
                }
            }
            Event::Key(_, key) if active => match key {
                0x7a => self.toggle_fullscreen(),
                0x4c => {
                    self.address.set_focus();
                    self.address.set_selection(0..u32::MAX)
                }
                0x54 => self.add_tab(),
                0x57 => self.close_active_tab(),
                _ => {}
            },
            _ => {}
        }
    }
    fn native_navigate(&self, url: Url, target: Option<usize>, assets: bool) {
        self.stop_video();
        if self.busy.replace(true) {
            return;
        }
        self.tabs.borrow_mut()[self.active.get()].web.take();
        if self.is_manager() {
            self.tabs.borrow_mut()[self.active.get()].manager = false;
            self.resize();
        }
        self.go.set_enabled(false);
        self.forward.set_enabled(false);
        self.reload.set_enabled(false);
        self.back.set_enabled(false);
        self.returning.set(target);
        self.address.set_text(url.as_str());
        self.message("Loading page…");
        self.resize();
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
        while let Ok(event) = self.web_rx.try_recv() {
            self.handle_web(event);
        }
        if let Ok(done) = self.download_rx.try_recv() {
            self.installing.set(false);
            let still_on_listing = self.view.borrow().page.offer.is_some();
            let result = done.and_then(|temp| self.packages.borrow_mut().install(temp.path()));
            let installed = result.is_ok();
            if self.window.text() == "Downloading extension — Cove Native" {
                self.window.set_text("Mozilla Add-ons — Cove Native");
            }
            self.package_result(result);
            if installed {
                if !self.busy.get() && still_on_listing {
                    self.open_extensions()
                } else {
                    nwg::modal_info_message(
                        &self.window,
                        "Extensions",
                        "Extension installed in Cove Native.",
                    );
                }
            }
        }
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
                if let Some(form) = &page.form {
                    self.panel.search.set_text(&form.value);
                }
                if page.catalog && url.path().trim_end_matches('/').ends_with("/search") {
                    let query = url
                        .query_pairs()
                        .find(|(k, _)| k == "q")
                        .map(|(_, v)| v.into_owned())
                        .unwrap_or_default();
                    self.panel.search.set_text(&query);
                }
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
        self.resize();
    }
    fn search_catalog(&self) {
        if self.busy.get() {
            return;
        }
        let q = self.panel.search.text();
        if !self.is_manager() {
            let target = self
                .view
                .borrow()
                .page
                .form
                .as_ref()
                .map(|form| form.submit(q.trim()));
            if let Some(url) = target {
                self.navigate(url, None, false);
                return;
            }
        }
        if self.is_manager() {
            self.add_tab();
        }
        self.navigate(cove_native::catalog::search_url(q.trim(), 1), None, false);
    }
    fn install_offer(&self, offer: Arc<cove_native::catalog::Offer>) {
        if self.installing.get() {
            return;
        }
        if self
            .packages
            .borrow()
            .entries
            .iter()
            .any(|e| e.id == offer.guid)
        {
            self.open_extensions();
            return;
        }
        let permissions = if offer.permissions.is_empty() {
            "None listed.".to_owned()
        } else {
            offer.permissions.join("\n")
        };
        let message=format!("Install {} {} from Mozilla Add-ons in Cove Native?\n\nPublisher: {}\n\nRequested access:\n{}\n\nCove checks native compatibility before saving. Extensions requiring unsupported APIs will be declined.",offer.name,offer.version,offer.author,permissions);
        let answer = unsafe {
            MessageBoxW(
                self.window.handle.hwnd().unwrap() as _,
                chrome::wide(&message).as_ptr(),
                chrome::wide("Install extension in Cove?").as_ptr(),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        };
        if answer != IDYES {
            return;
        }
        self.installing.set(true);
        self.panel.add.set_enabled(false);
        self.window.set_text("Downloading extension — Cove Native");
        let addons = self.addons.borrow().clone();
        let tx = self.download_tx.clone();
        let n = self.notice.sender();
        std::thread::spawn(move || {
            if tx
                .send(cove_native::catalog::download(&offer, &addons))
                .is_ok()
            {
                n.notice();
            }
        });
    }
    fn enter(&self, assets: bool) {
        if matches!(
            self.address.text().trim(),
            "about:addons" | "cove:extensions"
        ) {
            self.open_extensions();
            return;
        }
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
        if let Some(w) = self.current_web() {
            let (_, _, b, f) = w.state();
            self.back.set_enabled(b);
            self.forward.set_enabled(f);
            self.reload.set_enabled(true);
            self.star.set_enabled(!self.history.borrow().is_empty());
            return;
        }
        let len = self.history.borrow().len();
        self.back
            .set_enabled(self.position.get() > 0 || self.media.borrow().is_some());
        self.forward.set_enabled(self.position.get() + 1 < len);
        self.reload.set_enabled(len > 0);
        self.star.set_enabled(len > 0);
        unsafe {
            InvalidateRect(self.star.handle.hwnd().unwrap() as isize, ptr::null(), 0);
        }
    }
    fn show_bookmarks(&self, urls: Vec<Url>) -> Result<(), nwg::NwgError> {
        let mut buttons = Vec::new();
        for url in urls {
            let b = chrome::button(&self.window, url.as_str())?;
            buttons.push((url, b));
        }
        self.bookmarks.replace(buttons);
        Ok(())
    }
    fn toggle_bookmark(&self) {
        let Some(url) = self.history.borrow().get(self.position.get()).cloned() else {
            return;
        };
        let result =
            std::env::current_exe().and_then(|exe| bookmarks::toggle(exe.parent().unwrap(), &url));
        match result {
            Ok(urls) => match self.show_bookmarks(urls) {
                Ok(()) => self.resize(),
                Err(e) => {
                    nwg::modal_info_message(&self.window, "Bookmarks", &e.to_string());
                }
            },
            Err(e) => {
                nwg::modal_info_message(&self.window, "Bookmarks", &e.to_string());
            }
        }
    }
    fn open_bookmarks(&self) {
        let mut items = vec![(
            1,
            "Add or remove current bookmark".into(),
            !self.history.borrow().is_empty(),
        )];
        for (i, (u, _)) in self.bookmarks.borrow().iter().enumerate() {
            items.push((i + 2, u.as_str().replace('&', "&&"), !self.busy.get()));
        }
        let id = unsafe {
            chrome::menu(
                self.bookmarks_menu.handle.hwnd().unwrap() as isize,
                self.window.handle.hwnd().unwrap() as isize,
                &items,
            )
        };
        if id == 1 {
            self.toggle_bookmark()
        } else if id >= 2 {
            let url = self.bookmarks.borrow().get(id - 2).map(|(u, _)| u.clone());
            if let Some(u) = url {
                self.navigate(u, None, false)
            }
        }
    }
    fn history_step(&self, offset: isize) {
        if let Some(web) = self.current_web() {
            web.step(offset);
            return;
        }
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
        if let Some(web) = self.current_web() {
            web.visible(false);
        }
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
        if let Some(form) = &next.page.form {
            self.panel.search.set_text(&form.value);
        }
        self.address.set_text(&next.address);
        self.window.set_text(&next.title);
        self.history.replace(next.history);
        self.position.set(next.position);
        {
            let mut view = self.view.borrow_mut();
            view.replace(next.page);
            view.restore_offset(next.offset);
        }
        self.resize();
        if let Some(web) = self.current_web() {
            web.visible(true);
        }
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
                    web: None,
                    manager: false,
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
            self.tabs.borrow_mut()[0].web.take();
            self.tabs.borrow_mut()[0].manager = false;
            self.resize();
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
            (3, "Manage extensions".into(), ready),
            (4, "Open address in lightweight reader".into(), ready),
        ];
        if self.current_web().is_some_and(|w| w.full_ubo) {
            items.push((5, "uBlock Origin settings".into(), ready));
        }
        let listing = self
            .current_web()
            .and_then(|w| Url::parse(&w.state().0).ok())
            .filter(cove_native::catalog::is_listing);
        if listing.is_some() {
            items.push((6, "Install this add-on in Cove…".into(), ready));
        }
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
            3 => self.open_extensions(),
            6 => {
                if let Some(url) = listing {
                    self.add_tab();
                    self.native_navigate(url, None, false);
                }
            }
            5 => {
                self.add_tab();
                self.busy.set(true);
                let result = self.ensure_web().and_then(|w| {
                    w.navigate(&w.dashboard().ok_or("uBlock Origin is unavailable.")?)
                });
                self.busy.set(false);
                if let Err(e) = result {
                    self.message(&e)
                }
            }
            4 => {
                let addr = self.address.text();
                if !addr.trim().is_empty() {
                    self.add_tab();
                    self.address.set_text(&addr);
                    self.enter(true);
                }
            }
            i if i >= 100 => self.switch_tab(i - 100),
            _ => {}
        }
    }
    fn is_manager(&self) -> bool {
        self.tabs.borrow()[self.active.get()].manager
    }
    fn refresh_extensions(&self) -> Result<(), String> {
        let engine = self.packages.borrow_mut().refresh()?;
        self.addons.replace(engine);
        Ok(())
    }
    fn open_extensions(&self) {
        if self.busy.get() {
            return;
        }
        let existing = self.tabs.borrow().iter().position(|t| t.manager);
        if let Some(i) = existing {
            self.switch_tab(i)
        } else {
            self.add_tab();
            let i = self.active.get();
            self.tabs.borrow_mut()[i].manager = true;
            self.tabs.borrow()[i].button.set_text("Extensions");
        }
        if let Err(error) = self.refresh_extensions() {
            nwg::modal_info_message(&self.window, "Extensions", &error);
        }
        self.address.set_text("about:addons");
        self.window.set_text("Extensions — Cove Native");
        self.resize();
        self.redraw();
        self.panel.search.set_focus();
    }
    fn manage_entry(&self, index: usize) {
        let Some(entry) = self
            .packages
            .borrow()
            .entries
            .get(index + self.panel.first.get())
            .cloned()
        else {
            return;
        };
        let cmd = unsafe {
            chrome::menu(
                self.panel.actions[index].handle.hwnd().unwrap() as _,
                self.window.handle.hwnd().unwrap() as _,
                &[
                    (
                        1,
                        if entry.enabled { "Disable" } else { "Enable" }.into(),
                        true,
                    ),
                    (2, "Remove extension".into(), true),
                ],
            )
        };
        if !matches!(cmd, 1 | 2) {
            return;
        }
        let result = self.packages.borrow_mut().change(&entry.key, cmd == 2);
        self.package_result(result);
    }
    fn package_result(&self, result: Result<Addons, String>) {
        match result {
            Ok(engine) => {
                self.addons.replace(engine);
            }
            Err(error) => {
                nwg::modal_info_message(&self.window, "Extension compatibility", &error);
            }
        }
        self.resize();
        self.redraw();
    }
    fn import(&self) {
        let mut dialog = nwg::FileDialog::default();
        if let Err(error) = nwg::FileDialog::builder()
            .title("Install a Firefox extension in Cove")
            .action(nwg::FileDialogAction::Open)
            .filters("Firefox extensions (*.xpi)")
            .build(&mut dialog)
        {
            nwg::modal_info_message(&self.window, "Firefox extension", &error.to_string());
            return;
        }
        if dialog.run(Some(&self.window)) {
            if let Ok(path) = dialog.get_selected_item() {
                let result = self.packages.borrow_mut().install(Path::new(&path));
                self.package_result(result);
            }
        }
    }
}
fn run() -> Result<(), nwg::NwgError> {
    nwg::init()?;
    let _icons = icons::GraphicsRuntime::start();
    nwg::Font::set_global_family("Segoe UI")?;
    let app = Rc::new(Browser::new()?);
    let a = app.clone();
    let field = unsafe { windows_sys::Win32::Graphics::Gdi::CreateSolidBrush(chrome::FIELD) };
    let edit_frame =
        nwg::bind_raw_event_handler(&app.address_host.handle, 0x10003, move |_, msg, w, _| {
            use windows_sys::Win32::Graphics::Gdi::*;
            if msg == WM_CTLCOLOREDIT {
                unsafe {
                    SetTextColor(w as isize, chrome::CYAN);
                    SetBkColor(w as isize, chrome::FIELD);
                }
                Some(field)
            } else {
                None
            }
        })?;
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
                        GetWindowRect(a.new_tab.handle.hwnd().unwrap() as isize, &mut bounds);
                        MapWindowPoints(0, raw as isize, &mut bounds as *mut RECT as _, 2);
                        chrome::fill(
                            w as isize,
                            &RECT {
                                bottom: bounds.bottom + 5,
                                ..rect
                            },
                            0,
                        );
                        GetWindowRect(a.address_host.handle.hwnd().unwrap() as isize, &mut bounds);
                        MapWindowPoints(0, raw as isize, &mut bounds as *mut RECT as _, 2);
                        let dc = w as isize;
                        let saved = SaveDC(dc);
                        SelectObject(dc, field);
                        SelectObject(dc, GetStockObject(NULL_PEN));
                        RoundRect(
                            dc,
                            bounds.left - 8,
                            bounds.top - 5,
                            bounds.right + 74,
                            bounds.bottom + 5,
                            30,
                            30,
                        );
                        RestoreDC(dc, saved);
                        Some(1)
                    }
                    WM_NCCALCSIZE if a.fullscreen.get().is_some() => Some(0),
                    WM_NCHITTEST if a.fullscreen.get().is_some() => Some(HTCLIENT as isize),
                    WM_NCHITTEST => {
                        let normal = DefWindowProcW(raw as isize, msg, w, l);
                        if normal != HTCLIENT as isize {
                            return Some(normal);
                        }
                        let mut pt = windows_sys::Win32::Foundation::POINT {
                            x: l as i16 as i32,
                            y: (l >> 16) as i16 as i32,
                        };
                        let mut tab = zeroed();
                        GetWindowRect(a.new_tab.handle.hwnd().unwrap() as isize, &mut tab);
                        if pt.y < tab.bottom + 4 {
                            ScreenToClient(raw as isize, &mut pt);
                            if ChildWindowFromPointEx(raw as isize, pt, CWP_SKIPINVISIBLE)
                                == raw as isize
                            {
                                return Some(HTCAPTION as isize);
                            }
                        }
                        Some(normal)
                    }
                    WM_GETMINMAXINFO => {
                        let info = &mut *(l as *mut MINMAXINFO);
                        DefWindowProcW(raw as isize, msg, w, l);
                        info.ptMinTrackSize.x = 400;
                        info.ptMinTrackSize.y = 230;
                        Some(0)
                    }
                    WM_CTLCOLOREDIT => {
                        SetTextColor(w as isize, chrome::CYAN);
                        SetBkColor(w as isize, chrome::FIELD);
                        Some(field)
                    }
                    WM_DRAWITEM if l != 0 => {
                        let item = &*(l as *const DRAWITEMSTRUCT);
                        let add_label = a.panel.add.text();
                        for (b, face) in [
                            (&a.panel.add, chrome::Face::Action(&add_label)),
                            (&a.panel.submit, chrome::Face::Action("Search")),
                            (&a.panel.installed, chrome::Face::Action("My extensions")),
                            (&a.panel.browse, chrome::Face::Bookmark("Browse add-ons")),
                            (&a.panel.install, chrome::Face::Action("Install from file…")),
                            (&a.panel.previous, chrome::Face::Glyph("←")),
                            (&a.panel.next, chrome::Face::Glyph("→")),
                        ] {
                            if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                chrome::draw(item, face);
                                return Some(1);
                            }
                        }
                        if a.panel
                            .actions
                            .iter()
                            .any(|b| b.handle.hwnd().unwrap() as isize == item.hwndItem)
                        {
                            chrome::draw(item, chrome::Face::Glyph("⋯"));
                            return Some(1);
                        }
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
                            (&a.home, "⌂"),
                            (&a.extensions, "⊞"),
                            (&a.menu, "☰"),
                        ] {
                            if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                chrome::draw(item, chrome::Face::Glyph(g));
                                return Some(1);
                            }
                        }
                        for (b, face) in [
                            (&a.new_tab, chrome::Face::Strip("+")),
                            (&a.close_tab, chrome::Face::CloseTab),
                            (&a.minimize, chrome::Face::Strip("−")),
                            (
                                &a.maximize,
                                chrome::Face::Strip(
                                    if a.fullscreen.get().is_some() || IsZoomed(raw as isize) != 0 {
                                        "❐"
                                    } else {
                                        "□"
                                    },
                                ),
                            ),
                            (&a.quit, chrome::Face::Strip("×")),
                            (&a.go, chrome::Face::FieldGlyph("›")),
                            (&a.bookmarks_menu, chrome::Face::Bookmark("▱  Bookmarks")),
                        ] {
                            if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                chrome::draw(item, face);
                                return Some(1);
                            }
                        }
                        if a.star.handle.hwnd().unwrap() as isize == item.hwndItem {
                            let marked = a
                                .history
                                .try_borrow()
                                .ok()
                                .and_then(|h| h.get(a.position.get()).cloned())
                                .is_some_and(|u| {
                                    a.bookmarks
                                        .try_borrow()
                                        .is_ok_and(|entries| entries.iter().any(|(b, _)| *b == u))
                                });
                            chrome::draw(
                                item,
                                chrome::Face::FieldGlyph(if marked { "★" } else { "☆" }),
                            );
                            return Some(1);
                        }
                        if let Ok(entries) = a.bookmarks.try_borrow() {
                            for (u, b) in entries.iter() {
                                if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                    chrome::draw(
                                        item,
                                        chrome::Face::Bookmark(u.host_str().unwrap_or("Bookmark")),
                                    );
                                    return Some(1);
                                }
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
                if a.is_manager() {
                    unsafe {
                        a.panel.paint(
                            hwnd,
                            a.window.size().0,
                            &a.packages.borrow().entries,
                            a.filters_active.get(),
                        )
                    };
                    return Some(0);
                }
                if let Ok(mut v) = a.view.try_borrow_mut() {
                    unsafe { v.paint(hwnd) };
                    return Some(0);
                }
                None
            }
            WM_ERASEBKGND => Some(1),
            WM_MOUSEWHEEL | WM_VSCROLL => {
                if a.is_manager() {
                    if msg == WM_MOUSEWHEEL {
                        a.panel.shift(((w >> 16) as i16) < 0);
                        a.resize();
                        a.redraw();
                    }
                    return Some(0);
                }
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
                if a.is_manager() {
                    return Some(0);
                }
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
            OnResize | OnWindowMaximize if handle == a.window => a.resize(),
            OnNotice if handle == a.notice => a.arrived(),
            OnButtonClick if handle == a.go => a.enter(false),
            OnButtonClick if handle == a.forward => a.history_step(1),
            OnButtonClick if handle == a.reload => a.history_step(0),
            OnButtonClick if handle == a.new_tab => a.add_tab(),
            OnButtonClick if handle == a.close_tab => a.close_active_tab(),
            OnKeyEnter if handle == a.address => a.enter(false),
            OnButtonClick if handle == a.menu => a.open_menu(),
            OnButtonClick if handle == a.bookmarks_menu => a.open_bookmarks(),
            OnButtonClick if handle == a.star => a.toggle_bookmark(),
            OnButtonClick if handle == a.extensions => a.open_extensions(),
            OnButtonClick if handle == a.panel.install => a.import(),
            OnButtonClick if handle == a.panel.submit => a.search_catalog(),
            OnButtonClick if handle == a.panel.add => {
                let offer = a.view.borrow().page.offer.clone();
                if let Some(o) = offer {
                    a.install_offer(o);
                }
            }
            OnButtonClick if handle == a.panel.installed => a.open_extensions(),
            OnButtonClick if handle == a.panel.browse => {
                if !a.busy.get() {
                    a.add_tab();
                    a.navigate(cove_native::catalog::home(), None, false);
                }
            }
            OnButtonClick if handle == a.panel.previous || handle == a.panel.next => {
                a.panel.shift(handle == a.panel.next);
                a.resize();
                a.redraw();
            }
            OnButtonClick if handle == a.home => {
                if !a.address.text().is_empty() {
                    a.add_tab()
                } else {
                    a.address.set_focus()
                }
            }
            OnButtonClick if handle == a.minimize => unsafe {
                ShowWindow(a.window.handle.hwnd().unwrap() as isize, SW_MINIMIZE);
            },
            OnButtonClick if handle == a.maximize => a.toggle_fullscreen(),
            OnButtonClick if handle == a.quit => unsafe {
                PostMessageW(a.window.handle.hwnd().unwrap() as isize, WM_CLOSE, 0, 0);
            },
            OnButtonClick if handle == a.back => {
                if a.media.borrow().is_some() {
                    a.stop_video();
                    return;
                }
                a.history_step(-1);
            }
            OnButtonClick => {
                if let Some(i) = a.panel.actions.iter().position(|b| b.handle == handle) {
                    a.manage_entry(i);
                    return;
                }
                let bookmark = a
                    .bookmarks
                    .borrow()
                    .iter()
                    .find(|(_, b)| b.handle == handle)
                    .map(|(u, _)| u.clone());
                if let Some(url) = bookmark {
                    a.navigate(url, None, false);
                    return;
                }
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
    app.window.set_visible(true);
    app.address.set_focus();
    unsafe {
        use windows_sys::Win32::Graphics::Gdi::*;
        RedrawWindow(
            app.window.handle.hwnd().unwrap() as _,
            ptr::null(),
            0,
            RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        );
    }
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
                if key == 13 && msg.hwnd == app.panel.search.handle.hwnd().unwrap() as isize {
                    app.search_catalog();
                    continue;
                }
                if key == 13 && msg.hwnd == app.address.handle.hwnd().unwrap() as isize {
                    app.enter(false);
                    continue;
                }
                if (key == 0x7a || (key == 0x1b && app.fullscreen.get().is_some()))
                    && (msg.lParam & (1 << 30)) == 0
                {
                    app.toggle_fullscreen();
                    continue;
                }
                if GetKeyState(VK_CONTROL as i32) < 0 {
                    if key == 0x41 && GetKeyState(0x10) < 0 {
                        app.open_extensions();
                        continue;
                    }
                    match key {
                        0x44 => {
                            app.toggle_bookmark();
                            continue;
                        }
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
    let _ = nwg::unbind_raw_event_handler(&edit_frame);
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
