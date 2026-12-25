#![windows_subsystem = "windows"]

// RTSS reads this PE export to decide whether to activate its graphics hooks.
#[cfg(target_env = "msvc")]
#[used]
#[unsafe(export_name = "RTSSHooksCompatibility")]
pub static RTSS_HOOKS_COMPATIBILITY: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);
mod autocomplete;
mod backup;
mod bookmark_library;
mod bookmark_toolbar;
mod bookmarks;
mod dialogs;
mod downloads;
mod drag_preview;
mod ext_action_popup;
mod extensions_popup;
mod find_bar;
mod folder_menu;
mod internal_pages;
mod personalize;
mod privacy_stats;
mod profile_migration;
mod proxy_switch;
mod recovery;
mod history;
mod history_library;
mod site_data_ui;
mod scrollbar;
mod shortcuts;
mod logins;
mod shortcut_drag;
mod surface;
mod startup_timing;
mod tab_drag;
mod tab_menu;
mod theme;
mod theme_artwork;
mod theme_svg;
mod updater;
mod url_drop;
use personalize::{Prefs, Shortcut};
use surface::Screen;
mod chrome;
mod menu_window;
mod cookies;
mod engine;
mod home_page;
mod icons;
mod manager;
mod motion;
mod packages;
mod variant;
mod view;
mod webpackages;
mod window_drag;
mod window_state;
use native_windows_gui as nwg;
use silentfox::{
    document::Page,
    extensions::Addons,
};

use std::sync::{
    atomic::Ordering,
    Arc,
};
use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    path::Path,
    ptr,
    rc::Rc,
    sync::mpsc,
    time::Instant,
};
use url::Url;
use view::View;
const LOADING: &str = "Loading...";
const LOADING_TIMER: usize = 0xC073;
const WEB_HANDOFF_TIMER: usize = 0xC074;
const WARM_TAB_TIMER: usize = 0xC075;
const VIDEO_FOCUS_TIMER: usize = 0xC07B;
const TAB_SLEEP_TIMER: usize = 0xC07C;
const STARTUP_UPDATE_TIMER: usize = 0xC07D;
const TAB_SLEEP_CHECK_MS: u32 = 30_000;
const STARTUP_UPDATE_DELAY_MS: u32 = 4_000;
const WARM_TAB_LIFETIME_MS: u32 = 15_000;
const WARM_TAB: u64 = u64::MAX;
const WM_REPAINT_RETURNED_WINDOW: u32 = WM_APP + 0x32;
const WM_CONFIRM_HTTP: u32 = WM_APP + 0x34;
const WM_SHORTCUT_ACTION: u32 = WM_APP + 0x35;
#[derive(Default)]
struct TabState {
    address: String,
    title: String,
    history: Vec<Url>,
    position: usize,
    page: Page,
    offset: i32,
}
struct PopupTarget(
    webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2NewWindowRequestedEventArgs,
    webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Deferral,
);
impl Drop for PopupTarget {
    fn drop(&mut self) {
        unsafe {
            let _ = self.1.Complete();
        }
    }
}
enum Destination {
    Address(Url),
    ExtensionOptions(webpackages::OptionsPage),
    ExtensionUrl(Url),
    Popup(PopupTarget),
    Internal(internal_pages::InternalPage, String),
}
struct InstallPreview {
    offer: Arc<silentfox::catalog::Offer>,
    selection: AddonSelection,
}
enum AddonSelection {
    Extension(variant::Selection),
    Theme(tempfile::NamedTempFile),
}
type InstallReply = (u64, Url, Result<InstallPreview, String>);
struct Tab {
    pending: Option<(u64, Destination)>,
    restore_url: Option<Url>,
    screen: Screen,
    internal: Option<internal_pages::InternalPage>,
    web: Option<Rc<engine::Tab>>,
    button: nwg::Button,
    close: nwg::Button,
    state: TabState,
    manager: bool,
    pinned: bool,
    last_active: Instant,
}
struct ClosedTab {
    state: TabState,
    screen: Screen,
    label: String,
    manager: bool,
    index: usize,
    address: Option<Url>,
}
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{InvalidateRect, MapWindowPoints},
    UI::WindowsAndMessaging::*,
};

struct Browser {
    closing: Cell<bool>,
    dropped_url: RefCell<Option<(url_drop::Destination, Url)>>,
    surface: surface::Surface,
    home_data: home_page::PageData,
    prefs: RefCell<Prefs>,
    saved: RefCell<Vec<bookmarks::Bookmark>>,
    recent: RefCell<Vec<Url>>,
    history_db: Option<rusqlite::Connection>,
    bg_store: Option<Rc<history::BackgroundStore>>,
    new_window_requested: Cell<bool>,
    exit_requested: Cell<bool>,
    recent_titles: RefCell<std::collections::HashMap<String, String>>,
    completion: Option<autocomplete::Completion>,
    completion_dirty: Cell<bool>,
    bookmark_library: RefCell<Option<bookmark_library::Window>>,
    window: nwg::Window,
    fullscreen: Cell<Option<(i32, WINDOWPLACEMENT)>>,
    address_host: nwg::ExternCanvas,
    address_brush: RefCell<Option<chrome::EditBackdrop>>,
    address: nwg::TextInput,
    allow_page_focus: Cell<bool>,
    video_focus_until: Cell<Option<Instant>>,
    back: nwg::Button,
    go: nwg::Button,
    forward: nwg::Button,
    reload: nwg::Button,
    menu: nwg::Button,
    new_tab: nwg::Button,
    minimize: nwg::Button,
    maximize: nwg::Button,
    quit: nwg::Button,
    home: nwg::Button,
    translate: nwg::Button,
    star: nwg::Button,
    proxy_button: nwg::Button,
    http_prompt_open: Cell<bool>,
    pending_http_prompts: RefCell<std::collections::VecDeque<(u64, u64, Url)>>,
    downloads_button: nwg::Button,
    downloads: Rc<downloads::Downloads>,
    extensions_popup: Rc<extensions_popup::ExtensionsPopup>,
    ext_action_popup: Rc<ext_action_popup::ExtActionPopup>,
    pinned_buttons: [nwg::Button; 3],
    pinned_keys: RefCell<[Option<String>; 3]>,
    pinned_icons: RefCell<[Option<home_page::Bitmap>; 3]>,
    find_bar: find_bar::FindBar,
    extensions: nwg::Button,
    bookmarks: RefCell<Vec<(Url, nwg::Button)>>,
    bookmark_folders: RefCell<Vec<(String, nwg::Button)>>,
    tabs: RefCell<Vec<Tab>>,
    tab_motion: RefCell<motion::TabStrip>,
    closed_tabs: RefCell<Vec<ClosedTab>>,
    opening: Cell<Option<u64>>,
    shared_runtime: RefCell<Option<engine::SharedRuntime>>,
    warm_web: RefCell<Option<Rc<engine::Tab>>>,
    can_warm_web: Cell<bool>,
    token: Cell<u64>,
    active: Cell<usize>,
    position: Cell<usize>,
    canvas: nwg::ExternCanvas,
    web_staging: nwg::ExternCanvas,
    outgoing_web: RefCell<Option<Rc<engine::Tab>>>,
    notice: nwg::Notice,
    view: RefCell<View>,
    panel: manager::Panel,
    packages: Rc<RefCell<packages::Packages>>,
    installing: Cell<bool>,
    preview_tx: mpsc::Sender<InstallReply>,
    preview_rx: mpsc::Receiver<InstallReply>,
    listing_tx: mpsc::Sender<Result<Url, String>>,
    listing_rx: mpsc::Receiver<Result<Url, String>>,
    update_status: RefCell<updater::UpdateStatus>,
    update_tx: mpsc::Sender<updater::UpdateStatus>,
    update_rx: mpsc::Receiver<updater::UpdateStatus>,
    finding_listing: Cell<bool>,
    switch_job: RefCell<Option<(String, Option<bool>)>>,
    switch_web: RefCell<Option<Rc<engine::Tab>>>,
    extension_rows: RefCell<Vec<packages::Entry>>,
    addons: Rc<RefCell<Addons>>,
    web_events: engine::Events,
    web_rx: mpsc::Receiver<engine::Event>,
    history: RefCell<Vec<Url>>,
    busy: Cell<bool>,
    reload_is_stop: Cell<bool>,
    returning: Cell<Option<usize>>,
}
fn private_window() -> bool {
    static MODE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        std::env::args()
            .skip(1)
            .any(|arg| arg == "--private-window")
    })
}
fn private_border_width() -> i32 {
    (2.0 * nwg::scale_factor()).round().max(1.0) as i32
}

fn trim_process_working_set() {
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn SetProcessWorkingSetSize(
            process: isize,
            min_working_set_size: usize,
            max_working_set_size: usize,
        ) -> i32;
    }
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

fn browser_name() -> &'static str {
    if silentfox::proxy::enabled() {
        "SilentFox VPN"
    } else {
        "SilentFox"
    }
}
impl Browser {
    fn new(source: Option<&Browser>, initial_prefs: Option<Prefs>) -> Result<Self, nwg::NwgError> {
        let mut window = Default::default();
        nwg::Window::builder()
            .flags(nwg::WindowFlags::MAIN_WINDOW)
            .size((920, 650))
            .title(browser_name())
            .build(&mut window)?;
        chrome::apply_app_icon(&window);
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
            .build(&mut address)?;
        let button = |label: &str| chrome::button(&window, label);
        let mut canvas = Default::default();
        nwg::ExternCanvas::builder()
            .parent(Some(&window))
            .build(&mut canvas)?;
        unsafe {
            let ch = canvas.handle.hwnd().unwrap() as isize;
            SetWindowLongW(
                ch,
                GWL_STYLE,
                GetWindowLongW(ch, GWL_STYLE) | (WS_CLIPCHILDREN | WS_CLIPSIBLINGS) as i32,
            );
        }
        let mut web_staging = Default::default();
        nwg::ExternCanvas::builder()
            .parent(Some(&window))
            .flags(nwg::ExternCanvasFlags::NONE)
            .build(&mut web_staging)?;
        let mut notice = Default::default();
        nwg::Notice::builder().parent(&window).build(&mut notice)?;
        let (preview_tx, preview_rx) = mpsc::channel();
        let (listing_tx, listing_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let back = button("Back")?;
        let go = button("Go")?;
        let forward = button("Forward")?;
        let reload = button("Reload")?;
        let menu = button("Browser menu")?;
        let new_tab = button("New tab")?;
        chrome::clip_tab_siblings(&new_tab);
        let minimize = button("Minimize")?;
        let maximize = button("Maximize or restore")?;
        let quit = button("Close window")?;
        let home = button("Home")?;
        let translate = button("Translate page")?;
        translate.set_enabled(false);
        let star = button("Toggle bookmark")?;
        let proxy_button = button("VPN")?;
        proxy_button.set_enabled(!private_window());
        let downloads_button = button("Downloads")?;
        downloads_button.set_visible(false);
        let downloads = Rc::new(downloads::Downloads::new());
        let extensions_popup = Rc::new(extensions_popup::ExtensionsPopup::new());
        let ext_action_popup = Rc::new(ext_action_popup::ExtActionPopup::new());
        let pinned_buttons = [
            button("Pinned extension")?,
            button("Pinned extension")?,
            button("Pinned extension")?,
        ];
        for pb in &pinned_buttons {
            pb.set_visible(false);
        }
        let find_bar = find_bar::FindBar::new(&window)?;
        let extensions = button("Extensions")?;
        let first = Tab {
            pending: None,
            restore_url: None,
            screen: Screen::Home,
            internal: None,
            web: None,
            manager: false,
            pinned: false,
            last_active: Instant::now(),
            button: button("Start page")?,
            close: button("Close tab")?,
            state: TabState::default(),
        };
        chrome::pair_hover(&first.button, &first.close);
        chrome::style_window(&window, &address);
        let panel = manager::Panel::new(&window)?;
        let directory = std::env::current_exe()
            .map_err(|e| nwg::NwgError::control_create(e.to_string()))?
            .with_file_name("silentfox-extensions");
        let (web_tx, web_rx) = mpsc::channel();
        let web_events = engine::Events(web_tx, notice.sender());
        downloads.set_events(web_events.clone());
        extensions_popup.set_events(web_events.clone());
        ext_action_popup.set_events(web_events.clone());
        let dir = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .to_owned();
        let prefs = initial_prefs
            .or_else(|| source.map(|s| s.prefs.borrow().clone()))
            .unwrap_or_else(|| {
                Prefs::load(&dir).unwrap_or_else(|e| {
                    dialogs::info(&window, "Settings", &e.to_string());
                    Prefs::default()
                })
            });
        proxy_button.set_visible(proxy_switch::available() && prefs.show_vpn_button);
        address.set_placeholder_text(Some(&prefs.search_hint()));
        theme::apply(&prefs);
        let surface = surface::Surface::new(&window)?;
        let completion = autocomplete::Completion::new(
            window.handle.hwnd().unwrap() as _,
            address_host.handle.hwnd().unwrap() as _,
            address.handle.hwnd().unwrap() as _,
        );
        let retention_days = prefs.retention_days();
        let bg_store = if private_window() {
            None
        } else {
            source
                .and_then(|s| s.bg_store.clone())
                .or_else(|| Some(Rc::new(history::BackgroundStore::spawn(dir.clone()))))
        };
        let app = Self {
            closing: Cell::new(false),
            allow_page_focus: Cell::new(true),
            video_focus_until: Cell::new(None),
            dropped_url: Default::default(),
            surface,
            home_data: Default::default(),
            completion,
            completion_dirty: Cell::new(true),
            prefs: RefCell::new(prefs),
            saved: Default::default(),
            bookmark_library: Default::default(),
            recent: Default::default(),
            history_db: if private_window() {
                None
            } else {
                std::env::current_exe()
                    .ok()
                    .and_then(|exe| history::open(exe.parent()?).ok())
                    .inspect(|db| {
                        if retention_days > 0 {
                            let _ = history::prune_older_than_days(db, retention_days);
                        }
                    })
            },
            bg_store,
            new_window_requested: Cell::new(false),
            exit_requested: Cell::new(false),
            recent_titles: RefCell::new(
                source.map_or_else(Default::default, |app| app.recent_titles.borrow().clone()),
            ),
            web_events,
            web_rx,
            panel,
            packages: source
                .map(|s| s.packages.clone())
                .unwrap_or_else(|| Rc::new(RefCell::new(packages::Packages::new(directory)))),
            installing: Cell::new(false),
            switch_job: Default::default(),
            preview_tx,
            preview_rx,
            listing_tx,
            listing_rx,
            update_status: RefCell::new(updater::UpdateStatus::default()),
            update_tx,
            update_rx,
            finding_listing: Cell::new(false),
            switch_web: Default::default(),
            extension_rows: Default::default(),
            window,
            fullscreen: Cell::new(None),
            address_host,
            address_brush: RefCell::new(None),
            address,
            back,
            go,
            forward,
            reload,
            menu,
            new_tab,
            minimize,
            maximize,
            quit,
            home,
            translate,
            star,
            proxy_button,
            http_prompt_open: Cell::new(false),
            pending_http_prompts: Default::default(),
            downloads_button,
            downloads,
            extensions_popup,
            ext_action_popup,
            pinned_buttons,
            pinned_keys: RefCell::new([None, None, None]),
            pinned_icons: RefCell::new([None, None, None]),
            find_bar,
            extensions,
            bookmarks: Default::default(),
            bookmark_folders: Default::default(),
            tabs: RefCell::new(vec![first]),
            tab_motion: Default::default(),
            closed_tabs: Default::default(),
            active: Cell::new(0),
            opening: Cell::new(None),
            shared_runtime: RefCell::new(
                source.and_then(|window| window.shared_runtime.borrow().clone()),
            ),
            warm_web: Default::default(),
            can_warm_web: Cell::new(!private_window() && source.is_none()),
            token: Cell::new(0),
            position: Cell::new(0),
            canvas,
            web_staging,
            outgoing_web: Default::default(),
            notice,
            view: RefCell::new(View::new()),
            addons: source.map(|s| s.addons.clone()).unwrap_or_default(),
            history: Default::default(),
            busy: Cell::new(false),
            reload_is_stop: Cell::new(false),
            returning: Cell::new(None),
        };
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_owned))
        {
            match bookmarks::read(&dir) {
                Ok(urls) => app.show_bookmarks(urls)?,
                Err(e) => {
                    dialogs::info(&app.window, "Bookmarks", &e.to_string());
                }
            }
        }
        if let Some(source) = source {
            app.recent.replace(source.recent.borrow().clone());
            app.refresh_rows();
        }
        app.update_completion();
        app.resize();
        app.star.set_enabled(false);
        app.back.set_enabled(false);
        app.forward.set_enabled(false);
        app.reload.set_enabled(false);
        app.address.set_focus();
        Ok(app)
    }
    fn is_minimized(&self) -> bool {
        unsafe { IsIconic(self.window.handle.hwnd().unwrap() as _) != 0 }
    }
    fn client_y(&self, logical: i32) -> i32 {
        let mut rect: RECT = unsafe { zeroed() };
        unsafe { GetClientRect(self.window.handle.hwnd().unwrap() as _, &mut rect) };
        (logical as f32 * rect.right as f32 / self.window.size().0.max(1) as f32).round() as i32
    }
    fn save_window_state(&self) {
        if private_window() {
            return;
        }
        let hwnd = self.window.handle.hwnd().unwrap() as isize;
        let before_fullscreen = self.fullscreen.get().map(|(_, placement)| placement);
        if let Some(state) = window_state::WindowState::capture(hwnd, before_fullscreen) {
            if let Ok(executable) = std::env::current_exe() {
                if let Some(folder) = executable.parent() {
                    window_state::save(folder.to_owned(), state, self.recent_titles.borrow().clone());
                }
            }
        }
    }
    fn layout_tabs(&self, w: u32) {
        let tabs = self.tabs.borrow();
        let reserved = 196 + if private_window() { chrome::PRIVATE_BADGE_WIDTH } else { 0 };
        let visible = tabs
            .len()
            .min((w.saturating_sub(reserved) / 100).max(1) as usize);
        let width = ((w.saturating_sub(reserved) / visible.max(1) as u32).clamp(46, 219)) as i32;
        let first = (self.active.get() + 1).saturating_sub(visible);
        let scale = nwg::scale_factor();
        let px = |n: i32| (n as f64 * scale).round() as i32;
        let height = px(chrome::TAB_CONTROL_HEIGHT as i32);
        let mut positions = Vec::with_capacity(tabs.len() * 2 + 1);
        let mut order: Vec<_> = (0..tabs.len()).collect();
        if let Some((button, to)) = self.tab_motion.borrow().drag_order() {
            if let Some(from) = tabs
                .iter()
                .position(|tab| tab.button.handle.hwnd() == Some(button as _))
            {
                order.remove(from);
                order.insert(to.min(order.len()), from);
            }
        }
        let mut x = 8;
        for (i, index) in order.into_iter().enumerate() {
            let t = &tabs[index];
            let shown = (first..first + visible).contains(&i);
            let flags = if shown {
                SWP_SHOWWINDOW
            } else {
                SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE
            };
            let tab_w = if t.pinned { 42 } else { width };
            let close_flags = if shown && !t.pinned {
                SWP_SHOWWINDOW
            } else {
                SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE
            };
            let btn_w = if t.pinned { tab_w } else { tab_w - 27 };
            positions.push((
                t.button.handle.hwnd().unwrap() as isize,
                px(x),
                px(btn_w),
                flags,
            ));
            positions.push((
                t.close.handle.hwnd().unwrap() as isize,
                px(x + tab_w - 27),
                px(27),
                close_flags,
            ));
            if shown {
                x += tab_w + 2;
            }
        }
        positions.push((
            self.new_tab.handle.hwnd().unwrap() as isize,
            px(x),
            px(30),
            0,
        ));
        drop(tabs);
        unsafe {
            self.tab_motion.borrow_mut().layout(
                self.window.handle.hwnd().unwrap() as isize,
                px(w as i32),
                height,
                positions,
            );
        }
    }
    fn refresh_tab_strip(&self) {
        recovery::changed();
        if !self.is_minimized() {
            self.layout_tabs(self.window.size().0);
        }
    }
    fn resize(&self) {
        recovery::changed();
        if self.is_minimized() {
            return;
        }
        let (w, h) = self.window.size();
        self.layout_tabs(w);
        let parent = self.window.handle.hwnd().unwrap() as isize;
        let scale = nwg::scale_factor();
        let px = |n: i32| (n as f64 * scale).round() as i32;
        let mut batch: Vec<(isize, i32, i32, i32, i32, u32)> = Vec::with_capacity(32);
        let mut place = |hwnd: isize, lx: i32, ly: i32, lw: i32, lh: i32, visible: bool| unsafe {
            let was_visible = IsWindowVisible(hwnd) != 0;
            if !visible {
                if was_visible {
                    batch.push((
                        hwnd,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE,
                    ));
                }
                return;
            }
            let x = px(lx);
            let y = px(ly);
            let cw = px(lw);
            let ch = px(lh);
            let mut cur: RECT = zeroed();
            let same_rect = GetWindowRect(hwnd, &mut cur) != 0 && {
                MapWindowPoints(0, parent, (&mut cur as *mut RECT).cast(), 2);
                cur.left == x && cur.top == y && (cur.right - cur.left) == cw && (cur.bottom - cur.top) == ch
            };
            if was_visible && same_rect {
                return;
            }
            let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
            if !was_visible {
                flags |= SWP_SHOWWINDOW;
            }
            if same_rect {
                flags |= SWP_NOMOVE | SWP_NOSIZE;
            } else if cur.left == x && cur.top == y {
                flags |= SWP_NOMOVE;
            } else if (cur.right - cur.left) == cw && (cur.bottom - cur.top) == ch {
                flags |= SWP_NOSIZE;
            }
            batch.push((hwnd, x, y, cw, ch, flags));
        };
        let tabs = self.tabs.borrow();
        for (i, b) in [&self.minimize, &self.maximize, &self.quit]
            .iter()
            .enumerate()
        {
            place(
                b.handle.hwnd().unwrap() as isize,
                w as i32 - 120 + i as i32 * 40,
                0,
                40,
                37,
                true,
            );
        }
        let narrow = w < 525;
        place(self.back.handle.hwnd().unwrap() as isize, 7, 44, 32, 32, true);
        place(
            self.forward.handle.hwnd().unwrap() as isize,
            42,
            44,
            32,
            32,
            !narrow,
        );
        let left = if narrow { 42 } else { 77 };
        place(
            self.reload.handle.hwnd().unwrap() as isize,
            left,
            44,
            32,
            32,
            true,
        );
        let show_home = self.prefs.borrow().show_home_button && !narrow;
        let gutter = (w.saturating_sub(900) / 5).min(210) as i32;
        place(
            self.home.handle.hwnd().unwrap() as isize,
            left + 36 + gutter / 2,
            47,
            30,
            30,
            show_home,
        );
        let address_x = if narrow || !show_home {
            left + 42 + if narrow { 0 } else { gutter / 2 }
        } else {
            left + 77 + gutter / 2
        };
        let proxy_visible = proxy_switch::available() && self.prefs.borrow().show_vpn_button;
        let show_ext = self.prefs.borrow().show_extensions_button;
        let pinned_count = self.sync_pinned_toolbar();
        let has_downloads = !self.prefs.borrow().auto_hide_downloads_button
            || self.downloads.has_session_download();
        let right_btns = (if show_ext { 36 } else { 0 })
            + (pinned_count as i32 * 36)
            + (if has_downloads { 36 } else { 0 });
        let vpn_offset = 107 + right_btns;
        let star_offset = 60;
        let star_width = 24;
        let right_inset =
            (gutter + 134 + right_btns).max(vpn_offset + star_offset + star_width + 12);
        let width = w.saturating_sub((address_x + right_inset) as u32).max(12);
        place(
            self.address_host.handle.hwnd().unwrap() as isize,
            address_x,
            50,
            width as i32,
            chrome::EDIT_VIEWPORT_HEIGHT as i32,
            true,
        );
        place(
            self.go.handle.hwnd().unwrap() as isize,
            address_x + width as i32 + 8,
            50,
            24,
            24,
            true,
        );
        place(
            self.translate.handle.hwnd().unwrap() as isize,
            address_x + width as i32 + 34,
            50,
            24,
            24,
            true,
        );
        place(
            self.star.handle.hwnd().unwrap() as isize,
            address_x + width as i32 + star_offset,
            50,
            star_width,
            24,
            true,
        );
        let toolbar_top = chrome::TAB_CONTROL_HEIGHT as i32 + 2;
        place(
            self.proxy_button.handle.hwnd().unwrap() as isize,
            w as i32 - vpn_offset,
            toolbar_top + 3,
            61,
            28,
            proxy_visible,
        );
        let mut rx = w as i32 - 41;
        place(
            self.menu.handle.hwnd().unwrap() as isize,
            rx,
            toolbar_top,
            33,
            32,
            true,
        );
        if show_ext {
            rx -= 36;
        }
        place(
            self.extensions.handle.hwnd().unwrap() as isize,
            rx,
            toolbar_top,
            36,
            36,
            show_ext,
        );
        // Position pinned extension icons right next to the puzzle icon (left of puzzle, right-to-left)
        for i in (0..personalize::MAX_PINNED_EXTENSIONS).rev() {
            let active_slot = i < pinned_count;
            if active_slot {
                rx -= 36;
            }
            place(
                self.pinned_buttons[i].handle.hwnd().unwrap() as isize,
                rx,
                toolbar_top + 1,
                34,
                34,
                active_slot,
            );
        }
        if has_downloads {
            rx -= 36;
        }
        place(
            self.downloads_button.handle.hwnd().unwrap() as isize,
            rx,
            toolbar_top,
            34,
            34,
            has_downloads,
        );
        let show_bar = self.bookmarks_bar_shown();
        unsafe {
            theme::set_toolbar_edge(
                parent,
                self.client_y(if show_bar { 107 } else { 80 }),
            );
        }
        let mut bx = 7;
        let folders = self.bookmark_folders.borrow();
        let bookmarks = self.bookmarks.borrow();
        let mut visible_sites = Vec::new();
        for (b, site) in folders
            .iter()
            .map(|(_, b)| (b, None))
            .chain(bookmarks.iter().map(|(url, b)| (b, Some(url.as_str()))))
        {
            let bw = (b.text().chars().count() as i32 * 7 + 38).clamp(64, 155);
            let visible = show_bar && bx + bw <= w as i32;
            place(
                b.handle.hwnd().unwrap() as isize,
                bx,
                bookmark_toolbar::TOP,
                bw,
                bookmark_toolbar::HEIGHT as i32,
                visible,
            );
            if visible {
                visible_sites.extend(site);
            }
            bx += bw + 6;
        }
        if !batch.is_empty() {
            unsafe {
                let mut hdwp = BeginDeferWindowPos(batch.len() as i32);
                for &(hwnd, x, y, cw, ch, flags) in &batch {
                    if hdwp != 0 {
                        hdwp = DeferWindowPos(hdwp, hwnd, 0, x, y, cw, ch, flags);
                    }
                    if hdwp == 0 {
                        SetWindowPos(hwnd, 0, x, y, cw, ch, flags);
                    }
                }
                if hdwp != 0 {
                    EndDeferWindowPos(hdwp);
                }
            }
        }
        // Center the taller EDIT inside the clip to keep its system edge out of the pill.
        unsafe {
            let edit_hwnd = self.address.handle.hwnd().unwrap() as isize;
            let host_hwnd = self.address_host.handle.hwnd().unwrap() as isize;
            let ex = px(-5);
            let ey = px(-3);
            let ew = px(width as i32 + 10);
            let eh = px(30);
            let mut cur: RECT = zeroed();
            let same = GetWindowRect(edit_hwnd, &mut cur) != 0 && {
                MapWindowPoints(0, host_hwnd, (&mut cur as *mut RECT).cast(), 2);
                cur.left == ex && cur.top == ey && (cur.right - cur.left) == ew && (cur.bottom - cur.top) == eh
            };
            if !same {
                SetWindowPos(edit_hwnd, 0, ex, ey, ew, eh, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        if let Some(completion) = &self.completion {
            completion.reposition();
        }
        let manager = tabs[self.active.get()].manager;
        let catalog = false;
        let top = if catalog {
            160
        } else if show_bar || manager {
            107
        } else {
            80
        };
        // Move the canvas first so the Start page controls sample the final wallpaper position.
        let canvas_size = (w, h.saturating_sub(top as u32 + self.find_bar.height()));
        unsafe {
            let canvas = self.canvas.handle.hwnd().unwrap() as isize;
            let need_z = GetWindow(canvas, GW_HWNDNEXT) != 0;
            let need_move = self.canvas.position() != (0, top);
            let need_size = self.canvas.size() != canvas_size;
            if need_z || need_move || need_size {
                let mut flags = SWP_NOACTIVATE;
                if !need_z {
                    flags |= SWP_NOZORDER;
                }
                if !need_move {
                    flags |= SWP_NOMOVE;
                }
                if !need_size {
                    flags |= SWP_NOSIZE;
                }
                SetWindowPos(
                    canvas,
                    HWND_BOTTOM,
                    px(0),
                    px(top),
                    px(canvas_size.0 as i32),
                    px(canvas_size.1 as i32),
                    flags,
                );
            }
        }
        self.find_bar.layout(w, h);
        let tiles = if tabs[self.active.get()].screen == Screen::Home {
            self.tiles()
        } else {
            Vec::new()
        };
        self.surface.layout(
            if manager {
                Screen::Extensions
            } else {
                tabs[self.active.get()].screen
            },
            w as i32,
            h as i32,
            top,
            &self.prefs.borrow(),
            &tiles,
        );
        self.home_data.load_icons(
            tiles.iter().map(|tile| tile.url.as_str()),
            visible_sites,
            &self.addons.borrow(),
            self.notice.sender(),
        );
        if tabs[self.active.get()].screen == Screen::Home {
            self.update_weather();
        }
        if let Some(web) = &tabs[self.active.get()].web {
            web.resize(self.canvas.handle.hwnd().unwrap() as isize);
        }
        self.panel.layout(
            w,
            h,
            manager.then_some(self.surface.native_page.handle),
            catalog,
            None,
            &self.extension_rows.borrow(),
        );
        self.panel.add.set_enabled(!self.installing.get());
        self.update_extension_switches();
        if self.surface.screen.get() != Screen::Web {
            self.surface.reveal_native_page();
        }
        unsafe {
            use windows_sys::Win32::Graphics::Gdi::*;
            RedrawWindow(
                self.window.handle.hwnd().unwrap() as isize,
                ptr::null(),
                0,
                RDW_INVALIDATE | RDW_NOERASE | RDW_NOCHILDREN,
            );
            InvalidateRect(self.canvas.handle.hwnd().unwrap() as _, ptr::null(), 0);
        }
    }
    unsafe fn paint_frame(&self, hwnd: isize, dc: isize, dirty: Option<RECT>) {
        use windows_sys::Win32::Graphics::Gdi::*;
        let mut rect: RECT = zeroed();
        GetClientRect(hwnd, &mut rect);
        self.find_bar.paint(dc, rect.right, rect.bottom);
        let mut page: RECT = zeroed();
        GetWindowRect(self.canvas.handle.hwnd().unwrap() as isize, &mut page);
        MapWindowPoints(0, hwnd, (&mut page as *mut RECT).cast(), 2);
        if page.top > 0 {
            rect.bottom = rect.bottom.min(page.top);
        }
        let clip = match dirty {
            Some(d) => RECT {
                left: rect.left.max(d.left),
                top: rect.top.max(d.top),
                right: rect.right.min(d.right),
                bottom: rect.bottom.min(d.bottom),
            },
            None => rect,
        };
        if clip.right <= clip.left || clip.bottom <= clip.top {
            return;
        }
        let palette = theme::current();
        let mut bounds: RECT = zeroed();
        GetWindowRect(self.new_tab.handle.hwnd().unwrap() as isize, &mut bounds);
        MapWindowPoints(0, hwnd, &mut bounds as *mut RECT as _, 2);
        chrome::buffered(dc, clip, |buffer| {
            chrome::fill(buffer, &clip, palette.toolbar);
            let frame_bottom = (bounds.bottom + 2).min(clip.bottom);
            if frame_bottom > clip.top {
                chrome::fill(
                    buffer,
                    &RECT {
                        bottom: frame_bottom,
                        ..clip
                    },
                    if GetForegroundWindow() == hwnd {
                        palette.frame
                    } else {
                        palette.inactive
                    },
                );
            }
            theme::paint_header(buffer, hwnd, clip);
            if private_window() {
                let mut controls: RECT = zeroed();
                GetWindowRect(self.minimize.handle.hwnd().unwrap() as isize, &mut controls);
                MapWindowPoints(0, hwnd, (&mut controls as *mut RECT).cast(), 2);
                chrome::paint_private_badge(buffer, controls, nwg::scale_factor() as f32);
            }
            let pill = self.address_pill_bounds(hwnd);
            chrome::translucent_field(buffer, pill, true);
            let focused_addr = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus()
                == self.address.handle.hwnd().unwrap() as isize;
            let pill_border = if focused_addr {
                theme::mix(palette.toolbar, palette.accent, 72)
            } else {
                theme::mix(palette.toolbar, palette.ink, 14)
            };
            let pill_h = (pill.bottom - pill.top) as f32;
            let pill_d = 22.0_f32.min(pill_h);
            chrome::rounded_stroke(
                buffer,
                (
                    pill.left as f32 + 0.5,
                    pill.top as f32 + 0.5,
                    (pill.right - pill.left) as f32 - 1.0,
                    pill_h - 1.0,
                ),
                pill_d,
                if focused_addr { 1.6 } else { 1.0 },
                pill_border,
                255,
            );
            let show_bar = self.bookmarks_bar_shown();
            let divider_y = self.client_y(if show_bar { 107 } else { 80 }) - 1;
            if divider_y >= clip.top && divider_y < clip.bottom {
                chrome::fill(
                    buffer,
                    &RECT {
                        left: clip.left,
                        top: divider_y,
                        right: clip.right,
                        bottom: divider_y + 1,
                    },
                    theme::mix(palette.toolbar, palette.ink, 12),
                );
            }
        });
    }
    unsafe fn address_pill_bounds(&self, hwnd: isize) -> RECT {
        let mut bounds: RECT = zeroed();
        GetWindowRect(
            self.address_host.handle.hwnd().unwrap() as isize,
            &mut bounds,
        );
        MapWindowPoints(0, hwnd, &mut bounds as *mut RECT as _, 2);
        RECT {
            left: bounds.left - 8,
            top: bounds.top - 4,
            right: bounds.right + 96,
            bottom: bounds.bottom + 4,
        }
    }
    fn repaint_chrome(&self) {
        use windows_sys::Win32::Graphics::Gdi::*;
        self.address_brush.borrow_mut().take();
        unsafe {
            RedrawWindow(
                self.window.handle.hwnd().unwrap() as _,
                ptr::null(),
                0,
                RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
            );
        }
    }
    fn redraw(&self) {
        let target = if self.surface.screen.get() != Screen::Web {
            self.surface.native_page.handle
        } else {
            self.canvas.handle
        };
        unsafe {
            InvalidateRect(target.hwnd().unwrap() as isize, ptr::null(), 0);
        }
    }
    fn toggle_fullscreen(&self) {
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        unsafe {
            let h = self.window.handle.hwnd().unwrap() as isize;
            if let Some((style, placement)) = self.fullscreen.take() {
                // Setting WS_MAXIMIZE directly leaves Windows with the old fullscreen bounds.
                SetWindowLongW(h, GWL_STYLE, style & !((WS_MAXIMIZE | WS_MINIMIZE) as i32));
                SetWindowPos(
                    h,
                    0,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
                );
                window_state::restore_placement(h, placement);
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
    fn show_loading(&self) {
        self.view.borrow_mut().replace(Page::loading());
        self.redraw();
    }
    fn displays_loader(&self) -> bool {
        self.surface.screen.get() == Screen::Web
            && !self.is_minimized()
            && self.view.try_borrow().is_ok_and(|view| view.page.loading)
            && self.tabs.try_borrow().is_ok_and(|tabs| {
                let tab = &tabs[self.active.get()];
                !tab.manager && tab.web.as_ref().is_none_or(|web| !web.is_presentable())
            })
    }
    fn has_presented_web(&self) -> bool {
        self.tabs.try_borrow().is_ok_and(|tabs| {
            tabs[self.active.get()]
                .web
                .as_ref()
                .is_some_and(|web| web.is_presentable())
        })
    }
    fn navigate(&self, url: Url, _target: Option<usize>, _assets: bool) {
        {
            let mut tabs = self.tabs.borrow_mut();
            let active = self.active.get();
            tabs[active].screen = Screen::Web;
            tabs[active].internal = None;
        }
        if self.busy.get() {
            return;
        }
        self.allow_page_focus.set(true);
        if let Some(web) = self.current_web() {
            if let Err(e) = web.navigate(&url) {
                self.message(&e)
            } else {
                self.address.set_text(url.as_str())
            }
        } else {
            self.address.set_text(url.as_str());
            self.queue_web(Destination::Address(url));
        }

        self.nav_buttons();
    }
    fn current_web(&self) -> Option<Rc<engine::Tab>> {
        self.tabs.borrow()[self.active.get()].web.clone()
    }
    fn queue_web(&self, target: Destination) {
        self.queue_web_at(self.active.get(), target);
    }
    fn queue_web_at(&self, index: usize, target: Destination) {
        let mut tabs = self.tabs.borrow_mut();
        let tab = &mut tabs[index];
        tab.restore_url = None;
        tab.manager = false;
        tab.screen = Screen::Web;
        let id = tab.pending.as_ref().map(|(id, _)| *id).unwrap_or_else(|| {
            let id = self.token.get() + 1;
            self.token.set(id);
            id
        });
        let is_internal = matches!(target, Destination::Internal(..));
        tab.pending = Some((id, target));
        if !is_internal {
            tab.button.set_text(LOADING);
        }
        drop(tabs);
        if index == self.active.get() {
            self.show_loading();
            self.resize();
            self.update_reload();
        }
        self.start_pending();
    }
    fn start_pending(&self) {
        if self.opening.get().is_some() {
            return;
        }
        let tabs = self.tabs.borrow();
        let Some(id) = tabs[self.active.get()]
            .pending
            .as_ref()
            .map(|(id, _)| *id)
            .or_else(|| {
                tabs.iter()
                    .find_map(|t| t.pending.as_ref().map(|(id, _)| *id))
            })
            .or_else(|| self.switch_job.borrow().as_ref().map(|_| 0))
            .or_else(|| self.can_warm_web.replace(false).then_some(WARM_TAB))
        else {
            return;
        };
        drop(tabs);
        self.can_warm_web.set(false);
        if !matches!(id, 0 | WARM_TAB) {
            let warm = self.warm_web.borrow_mut().take();
            if let Some(web) = warm {
                unsafe {
                    KillTimer(self.window.handle.hwnd().unwrap() as _, WARM_TAB_TIMER);
                }
                self.web_ready(id, Ok(web));
                return;
            }
        }
        let shared = self.shared_runtime.borrow().clone();
        self.opening.set(Some(id));
        match proxy_switch::web_profile() {
            Ok(profile) => engine::Tab::start(
                id,
                self.web_staging.handle.hwnd().unwrap() as _,
                &profile,
                shared,
                self.addons.clone(),
                self.web_events.clone(),
            ),
            Err(e) => self.handle_web(engine::Event::Ready(id, Err(e.to_string()))),
        }
    }
    fn web_ready(&self, id: u64, result: Result<Rc<engine::Tab>, String>) {
        self.opening.set(None);
        let pending = {
            let mut tabs = self.tabs.borrow_mut();
            tabs.iter_mut()
                .enumerate()
                .find(|(_, t)| t.pending.as_ref().is_some_and(|(n, _)| *n == id))
                .map(|(i, t)| (i, t.pending.take().unwrap().1))
        };
        if let Some((i, target)) = pending {
            let active = i == self.active.get();
            let result = result.and_then(|web| {
                let parent = self.canvas.handle.hwnd().unwrap() as isize;
                web.set_parent(parent)?;
                web.apply_prefs(&self.prefs.borrow());
                self.tabs.borrow_mut()[i].web = Some(web.clone());
                web.resize(parent);
                web.visible(active && !self.is_minimized());
                match target {
                    Destination::Address(u) => web.navigate(&u),
                    Destination::ExtensionOptions(page) => web.open_options(&page),
                    Destination::ExtensionUrl(u) => web.open_extension_url(&u),
                    Destination::Popup(p) => {
                        let outcome = web.attach_popup(&p.0, active && !self.is_minimized());
                        drop(p);
                        if !active {
                            web.visible(false);
                        }
                        outcome
                    }
                    Destination::Internal(page, section) => {
                        let nonce = web.internal_nonce();
                        let html = self.render_internal_page(page, &section, &nonce);
                        let (tab_label, addr_text, win_title) = match page {
                            internal_pages::InternalPage::Preferences => {
                                let a = if section.is_empty() || section == "general" {
                                    "about:preferences".to_owned()
                                } else {
                                    format!("about:preferences#{section}")
                                };
                                ("Settings", a, format!("Settings — {}", browser_name()))
                            }
                            internal_pages::InternalPage::Addons => {
                                let a = if section.is_empty() || section == "extensions" {
                                    "about:addons".to_owned()
                                } else {
                                    format!("about:addons#{section}")
                                };
                                (
                                    "Add-ons Manager",
                                    a,
                                    format!("Add-ons Manager — {}", browser_name()),
                                )
                            }
                        };
                        {
                            let mut tabs = self.tabs.borrow_mut();
                            tabs[i].internal = Some(page);
                            tabs[i].button.set_text(tab_label);
                            tabs[i].state.address = addr_text.clone();
                            tabs[i].state.title = win_title.clone();
                        }
                        if active {
                            self.address.set_text(&addr_text);
                            self.window.set_text(&win_title);
                        }
                        web.load_internal_html(&html, active && !self.is_minimized())
                    }
                }
            });
            if let Err(e) = result {
                let mut tabs = self.tabs.borrow_mut();
                tabs[i].web.take();
                tabs[i].button.set_text("Page unavailable");
                tabs[i].state.page = Page::message(&e);
                drop(tabs);
                if active {
                    self.message(&e)
                }
            }
            if active {
                self.resize();
                self.nav_buttons();
            }
        }
        self.start_pending();
    }
    fn handle_web(&self, event: engine::Event) {
        use engine::Event;
        if let Event::ExtensionResult(result) = event {
            self.installing.set(false);
            self.switch_web.borrow_mut().take();
            self.extension_status(&result.unwrap_or_else(|e| e));
            return;
        }
        if let Event::Ready(token, result) = event {
            if let Ok(web) = &result {
                self.shared_runtime
                    .replace(Some((web.env.clone(), web.extension_id.clone())));
            }
            if token == WARM_TAB {
                self.opening.set(None);
                if let Ok(web) = result {
                    let timer = unsafe {
                        SetTimer(
                            self.window.handle.hwnd().unwrap() as _,
                            WARM_TAB_TIMER,
                            WARM_TAB_LIFETIME_MS,
                            None,
                        )
                    };
                    if timer != 0 {
                        self.warm_web.replace(Some(web));
                    }
                }
                self.start_pending();
                return;
            }
            if token == 0 {
                self.opening.set(None);
                let job = self.switch_job.borrow_mut().take();
                if let Some((id, on)) = job {
                    let outcome = result.and_then(|w| {
                        self.switch_web.replace(Some(w.clone()));
                        w.change_package(id, on, self.web_events.clone())
                    });
                    if let Err(e) = outcome {
                        self.switch_web.borrow_mut().take();
                        self.installing.set(false);
                        self.extension_status(&e);
                    }
                }
                self.start_pending();
                return;
            }
            self.web_ready(token, result);
            return;
        }
        if let Event::ShowDownloads = event {
            self.show_downloads_library();
            return;
        }
        if let Event::ExtensionPopup(action) = event {
            self.handle_extension_popup_action(action);
            return;
        }
        if let Event::Download(info) = event {
            let first_session_download = !self.downloads.has_session_download();
            let started = info.state == engine::DownloadState::InProgress
                && !self.downloads.is_open()
                && self.downloads.active_count() == 0;
            self.downloads.upsert(info);
            if first_session_download {
                self.resize();
                self.redraw();
            }
            unsafe {
                if let Some(h) = self.downloads_button.handle.hwnd() {
                    InvalidateRect(h as _, ptr::null(), 0);
                }
            }
            if started && self.prefs.borrow().always_open_downloads_panel {
                self.toggle_downloads_popup();
            }
            return;
        }
        if let Event::RetryDownload(uri) = event {
            if let Ok(url) = Url::parse(&uri) {
                if let Some(web) = self.current_web() {
                    let _ = web.navigate(&url);
                } else {
                    self.open_link_tab(url, true);
                }
            }
            return;
        }
        let id = match &event {
            Event::Ready(..)
            | Event::ExtensionResult(..)
            | Event::Download(..)
            | Event::RetryDownload(..)
            | Event::ShowDownloads
            | Event::ExtensionPopup(..) => unreachable!(),
            Event::DocumentReady(i)
            | Event::PageFocus(i)
            | Event::VideoFocus(i, _)
            | Event::Listing(i, _)
            | Event::InsecureNavigation(i, ..)
            | Event::Changed(i)
            | Event::Loading(i)
            | Event::Favicon(i, ..)
            | Event::Audio(i)
            | Event::Popup(i, ..)
            | Event::OpenLink(i, ..)
            | Event::WaitForUbo(i, _)
            | Event::OpenImage(i, _)
            | Event::FindMatches(i, ..)
            | Event::Key(i, _)
            | Event::InternalMessage(i, _) => *i,
        };
        let index = self
            .tabs
            .borrow()
            .iter()
            .position(|t| t.web.as_ref().is_some_and(|w| w.id == id));
        let active = index == Some(self.active.get());
        match event {
            Event::Loading(_) if active => self.update_reload(),
            Event::InsecureNavigation(id, navigation, address) => {
                self.pending_http_prompts
                    .borrow_mut()
                    .push_back((id, navigation, address));
                unsafe {
                    // Let the WebView callback finish before the dialog starts a modal loop.
                    PostMessageW(self.window.handle.hwnd().unwrap() as _, WM_CONFIRM_HTTP, 0, 0);
                }
            }
            Event::Favicon(_, favicon) => {
                if let Some((url, icon)) = favicon {
                    self.home_data.remember_icon(&url, icon.clone());
                    if let Some(completion) = &self.completion {
                        completion.remember_favicon(&url, icon);
                        completion.refresh_icons(|url| self.home_data.cached_icon(url));
                    }
                }
                if let Some(i) = index {
                    chrome::invalidate_tab(&self.tabs.borrow()[i].button);
                }
            }
            Event::Audio(_) => {
                if let Some(i) = index {
                    chrome::invalidate_tab(&self.tabs.borrow()[i].button);
                }
            }
            Event::DocumentReady(_) => {
                if let Some(i) = index {
                    if let Some(web) = self.tabs.borrow()[i].web.as_ref() {
                        if active {
                            startup_timing::mark("page_presented");
                        }
                        web.present(active && !self.is_minimized())
                    }
                }
            }
            Event::PageFocus(_) if active => self.focus_active_page(),
            Event::VideoFocus(_, source) if active => {
                if let Some(web) = self.video_focus_candidate().filter(|web| web.state().0 == source) {
                    self.stop_video_focus();
                    web.focus_video();
                }
            }
            Event::Listing(_, listing) if active => {
                if self
                    .current_web()
                    .and_then(|w| Url::parse(&w.state().0).ok())
                    .is_some_and(|u| u.origin() == listing.origin() && u.path() == listing.path())
                {
                    self.request_install(id, listing);
                }
            }
            Event::InternalMessage(tab_id, raw) => {
                self.handle_internal_message(tab_id, &raw);
            }
            Event::Changed(_) => {
                if let Some(i) = index {
                    if self.tabs.borrow()[i].internal.is_some() {
                        let web = self.tabs.borrow()[i].web.clone().unwrap();
                        let (source, _, _, _) = web.state();
                        if source.is_empty()
                            || source == "about:blank"
                            || source.starts_with("data:text/html")
                        {
                            return;
                        }
                        self.tabs.borrow_mut()[i].internal = None;
                    }
                    let web = self.tabs.borrow()[i].web.clone().unwrap();
                    let (source, title, _, _) = web.state();
                    if let Ok(url) = Url::parse(&source) {
                        self.remember(&url);
                        let title_changed = self.remember_page_title(&url, &title);
                        recovery::changed();
                        if title_changed {
                            self.update_completion();
                        }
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
                        let window_title = format!(
                            "{label} — {}{}",
                            if private_window() {
                                "Private window · "
                            } else {
                                ""
                            },
                            browser_name(),
                        );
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
            Event::Popup(_, args, deferral, activate) => {
                if index.is_some() && !self.busy.get() {
                    self.open_web_tab(Destination::Popup(PopupTarget(args, deferral)), activate);
                } else {
                    let _ = unsafe { deferral.Complete() };
                }
            }
            Event::OpenLink(_, url, activate) if index.is_some() && !self.busy.get() => {
                self.open_link_tab(url, activate);
            }
            Event::WaitForUbo(_, url) => {
                if let Some(i) = index {
                    if let Some(web) = self.tabs.borrow()[i].web.clone() {
                        let _ = web.navigate(&url);
                    }
                }
            }
            Event::OpenImage(_, url) if index.is_some() => self.open_link_tab(url, true),
            Event::FindMatches(_, active_idx, total) if active => {
                let has_query = !self.find_bar.input.text().is_empty();
                self.find_bar.set_matches(
                    self.window.handle.hwnd().unwrap() as isize,
                    active_idx,
                    total,
                    has_query,
                );
            }
            Event::Key(_, action) if active => unsafe {
                PostMessageW(self.window.handle.hwnd().unwrap() as _, WM_SHORTCUT_ACTION, action as usize, 0);
            },
            _ => {}
        }
    }
    fn confirm_http(&self, id: u64, navigation: u64, address: Url) {
        let Some(web) = self
            .tabs
            .borrow()
            .iter()
            .filter_map(|tab| tab.web.clone())
            .find(|web| web.id == id)
        else {
            return;
        };
        if !web.awaiting_insecure(navigation, &address) {
            return;
        }
        let https_only = self.prefs.borrow().https_only;
        let allowed = if https_only || self.http_prompt_open.replace(true) {
            false
        } else {
            let allowed = dialogs::confirm_http(&self.window, &address);
            self.http_prompt_open.set(false);
            allowed
        };
        if web.resolve_insecure(navigation, &address, allowed) && !allowed {
            let current = web.state().0;
            let position = self.tabs.borrow().iter().position(|tab| {
                tab.web.as_ref().is_some_and(|item| item.id == web.id)
            });
            if let Some(i) = position {
                let active = i == self.active.get();
                if matches!(current.as_str(), "" | "about:blank") {
                    let mut tabs = self.tabs.borrow_mut();
                    let tab = &mut tabs[i];
                    tab.button.set_text("Navigation canceled");
                    tab.state.page = Page::message("Navigation canceled.");
                    tab.state.address.clear();
                    drop(tabs);
                    if active {
                        self.address.set_text("");
                                self.message(if https_only { "HTTPS-only mode blocked this HTTP page." } else { "Navigation canceled." });
                    }
                } else if active {
                    self.address.set_text(&current);
                }
                if active {
                    self.nav_buttons();
                }
            }
        }
    }
    fn keyboard_action(&self, action: shortcuts::Action) {
        use shortcuts::Action::*;
        match action {
            Address => {
                self.allow_page_focus.set(false);
                self.address.set_focus();
                self.address.set_selection(0..u32::MAX);
                self.refresh_address_suggestions(false, true);
            }
            NewTab => self.add_tab(),
            CloseTab => {
                let is_pinned = self
                    .tabs
                    .borrow()
                    .get(self.active.get())
                    .is_some_and(|t| t.pinned);
                if !is_pinned {
                    self.close_active_tab();
                }
            }
            ReopenTab => self.reopen_tab(),
            NextTab | PreviousTab => {
                let count = self.tabs.borrow().len();
                let delta = if action == PreviousTab { count - 1 } else { 1 };
                self.switch_tab((self.active.get() + delta) % count);
            }
            Bookmark => self.toggle_bookmark(),
            Bookmarks => self.library(false),
            BookmarksToolbar => self.edit_pref(|p| {
                let next = if p.bookmarks_bar_mode == 1 { 0 } else { 1 };
                p.set_bookmarks_bar_mode(next);
            }),
            History => self.library(true),
            Extensions => self.open_extensions(),
            Back => self.history_step(-1),
            Forward => self.history_step(1),
            Reload => self.history_step(0),
            Fullscreen => self.toggle_fullscreen(),
            Logins => logins::show(self),
            Find => self.open_find_bar(),
            FindNext => {
                if self.find_bar.is_open() {
                    if let Some(web) = self.current_web() {
                        let _ = web.find_next();
                    }
                } else {
                    self.open_find_bar();
                }
            }
            FindPrevious => {
                if self.find_bar.is_open() {
                    if let Some(web) = self.current_web() {
                        let _ = web.find_previous();
                    }
                } else {
                    self.open_find_bar();
                }
            }
            Downloads => self.toggle_downloads_popup(),
            NewWindow => {
                if !private_window() {
                    self.new_window_requested.set(true);
                    unsafe {
                        PostMessageW(self.window.handle.hwnd().unwrap() as _, WM_NULL, 0, 0);
                    }
                } else if let Ok(exe) = std::env::current_exe() {
                    let mut command = std::process::Command::new(exe);
                    if silentfox::proxy::enabled() {
                        command.arg(proxy_switch::VPN_WINDOW);
                    }
                    let _ = command.spawn();
                }
            }
            NewPrivateWindow => {
                if let Ok(exe) = std::env::current_exe() {
                    let mut command = std::process::Command::new(exe);
                    command.arg("--private-window");
                    if silentfox::proxy::enabled() {
                        command.arg(proxy_switch::VPN_WINDOW);
                    }
                    let _ = command.spawn();
                }
            }
            Print => {
                if let Some(w) = self.current_web() {
                    let _ = w.menu_action(15);
                }
            }
            ZoomReset => {
                if let Some(w) = self.current_web() {
                    let _ = w.menu_action(14);
                }
            }
            ClearData => self.clear_data(),
            SavePage => {
                if let Some(w) = self.current_web() {
                    let _ = w.menu_action(18);
                }
            }
            MuteTab => {
                let index = self.active.get();
                if let Some(w) = self.current_web() {
                    if let Some(muted) = w.muted() {
                        w.set_muted(!muted);
                        if let Some(tab) = self.tabs.borrow().get(index) {
                            chrome::invalidate_tab(&tab.button);
                        }
                    }
                }
            }
            HardReload => {
                if let Some(w) = self.current_web() {
                    w.hard_reload();
                } else {
                    self.history_step(0);
                }
            }
            Home => {
                let home = self
                    .prefs
                    .borrow()
                    .home_url
                    .as_deref()
                    .and_then(url_drop::parse);
                if let Some(url) = home {
                    self.navigate(url, None, false);
                } else if !self.address.text().is_empty() {
                    self.add_tab();
                }
            }
            DevTools => {
                if let Some(w) = self.current_web() {
                    let _ = w.menu_action(20);
                }
            }
            Exit => {
                self.exit_requested.set(true);
                unsafe {
                    PostMessageW(self.window.handle.hwnd().unwrap() as _, WM_NULL, 0, 0);
                }
            }
        }
    }
    fn open_find_bar(&self) {
        if self.current_web().is_none() {
            return;
        }
        self.find_bar.open();
        self.resize();
        self.redraw();
        self.run_find();
    }
    fn close_find_bar(&self) {
        if !self.find_bar.is_open() {
            return;
        }
        self.find_bar.close();
        if let Some(web) = self.current_web() {
            let _ = web.find_stop();
        }
        self.resize();
        self.redraw();
    }
    fn run_find(&self) {
        let query = self.find_bar.input.text();
        let Some(web) = self.current_web() else {
            return;
        };
        if query.is_empty() {
            let _ = web.find_stop();
            self.find_bar.set_matches(
                self.window.handle.hwnd().unwrap() as isize,
                0,
                0,
                false,
            );
            return;
        }
        let _ = web.find_start(
            &query,
            self.find_bar.case_sensitive.get(),
            self.find_bar.whole_words.get(),
            self.find_bar.highlight_all.get(),
        );
    }
    fn toggle_downloads_popup(&self) {
        let owner = self.window.handle.hwnd().unwrap() as isize;
        let anchor_btn = if self.downloads_button.visible() {
            &self.downloads_button
        } else {
            &self.menu
        };
        let btn = anchor_btn.handle.hwnd().unwrap() as isize;
        let mut rect: RECT = unsafe { zeroed() };
        unsafe {
            GetWindowRect(btn, &mut rect);
        }
        self.downloads.toggle(owner, rect);
        unsafe {
            if let Some(h) = self.downloads_button.handle.hwnd() {
                InvalidateRect(h as _, ptr::null(), 0);
            }
        }
    }
    fn sync_pinned_toolbar(&self) -> usize {
        let pinned_list = self.prefs.borrow().pinned_extensions.clone();
        let rows = self.extension_rows.borrow();
        let mut keys: [Option<String>; 3] = [None, None, None];
        let mut icons: [Option<home_page::Bitmap>; 3] = [None, None, None];
        let mut names: [Option<String>; 3] = [None, None, None];
        let mut count = 0usize;
        for key in pinned_list.iter() {
            if count >= personalize::MAX_PINNED_EXTENSIONS {
                break;
            }
            if let Some(row) = rows.iter().find(|r| r.key == *key && r.enabled) {
                keys[count] = Some(row.key.clone());
                icons[count] = webpackages::icon_bitmap(row);
                names[count] = Some(row.name.clone());
                count += 1;
            }
        }
        drop(rows);
        self.pinned_keys.replace(keys);
        self.pinned_icons.replace(icons);
        for (i, name) in names.into_iter().enumerate() {
            if let Some(label) = name {
                self.pinned_buttons[i].set_text(&label);
            }
        }
        count
    }
    fn toggle_extensions_popup(&self) {
        self.ext_action_popup.hide();
        let _ = self.refresh_extensions();
        let owner = self.window.handle.hwnd().unwrap() as isize;
        let btn = self.extensions.handle.hwnd().unwrap() as isize;
        let mut rect: RECT = unsafe { zeroed() };
        unsafe {
            GetWindowRect(btn, &mut rect);
        }
        let on_web_site = {
            let tabs = self.tabs.borrow();
            let active = self.active.get();
            tabs.get(active).is_some_and(|t| {
                if t.screen != Screen::Web || t.internal.is_some() {
                    return false;
                }
                let live = t
                    .web
                    .as_ref()
                    .map(|w| w.state().0)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| t.state.address.clone());
                live.starts_with("https://") || live.starts_with("http://")
            })
        };
        let prefs = self.prefs.borrow();
        let rows = self.extension_rows.borrow();
        let ordered = prefs.ordered_extension_indices(&rows);
        let pinned_count = prefs
            .pinned_extensions
            .iter()
            .filter(|k| rows.iter().any(|r| r.key == **k && r.enabled))
            .count();
        let can_pin_more = pinned_count < personalize::MAX_PINNED_EXTENSIONS;
        let unpinned: Vec<&packages::Entry> = ordered
            .into_iter()
            .filter_map(|i| rows.get(i))
            .filter(|r| r.enabled && !prefs.is_extension_pinned(&r.key))
            .collect();
        let can_remove = !private_window() && !self.installing.get();
        let items: Vec<extensions_popup::ExtPopupItem> = unpinned
            .iter()
            .enumerate()
            .map(|(pos, row)| {
                let site_caption = if on_web_site {
                    "Can always read and change data on this site".to_owned()
                } else {
                    "Can't read and change data on this site".to_owned()
                };
                extensions_popup::ExtPopupItem {
                    key: row.key.clone(),
                    name: row.name.clone(),
                    site_caption,
                    pinned: false,
                    can_pin: can_pin_more,
                    can_move_up: pos > 0,
                    can_move_down: pos + 1 < unpinned.len(),
                    can_remove,
                    icon: webpackages::icon_bitmap(row),
                }
            })
            .collect();
        drop(rows);
        drop(prefs);
        self.extensions_popup.toggle(owner, rect, items);
    }
    fn click_pinned_extension(&self, handle: nwg::ControlHandle) {
        self.extensions_popup.hide();
        let Some(idx) = self.pinned_buttons.iter().position(|b| b.handle == handle) else {
            return;
        };
        let key = self.pinned_keys.borrow()[idx].clone();
        let Some(key) = key else {
            return;
        };
        let btn = self.pinned_buttons[idx].handle.hwnd().unwrap() as isize;
        let mut rect: RECT = unsafe { zeroed() };
        unsafe {
            GetWindowRect(btn, &mut rect);
        }
        self.open_extension_action(&key, rect);
    }
    fn open_extension_action(&self, key: &str, anchor: RECT) {
        let row = self
            .extension_rows
            .borrow()
            .iter()
            .find(|r| r.key == key)
            .cloned();
        let Some(row) = row else {
            return;
        };
        let Some(page) = webpackages::popup_page(&row) else {
            self.open_extensions_at(&format!("detail:{key}"));
            return;
        };
        let active_url = {
            let tabs = self.tabs.borrow();
            let active = self.active.get();
            tabs.get(active).and_then(|t| {
                if t.screen != Screen::Web || t.internal.is_some() {
                    return None;
                }
                let live = t
                    .web
                    .as_ref()
                    .map(|w| w.state().0)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| t.state.address.clone());
                (live.starts_with("https://") || live.starts_with("http://")).then_some(live)
            })
        };
        let runtime = self.shared_runtime.borrow().clone();
        if let Some((env, bundled_id)) = runtime {
            if let Some(url) = page.url(bundled_id.as_deref()) {
                let owner = self.window.handle.hwnd().unwrap() as isize;
                self.ext_action_popup.open_or_toggle(
                    owner,
                    anchor,
                    row.key.clone(),
                    url,
                    active_url,
                    &env,
                );
                return;
            }
        }
        // Fallback if WebView2 runtime isn't warm yet: open centered in a tab
        self.new_tab(Screen::Web);
        self.queue_web(Destination::ExtensionOptions(page));
    }
    fn handle_extension_popup_action(&self, action: extensions_popup::ExtPopupAction) {
        match action {
            extensions_popup::ExtPopupAction::Open(key, anchor) => {
                self.open_extension_action(&key, anchor);
            }
            extensions_popup::ExtPopupAction::OpenUrl(raw) => {
                self.ext_action_popup.hide();
                if let Ok(url) = Url::parse(&raw) {
                    if url.scheme() == "chrome-extension" {
                        self.new_tab(Screen::Web);
                        self.queue_web(Destination::ExtensionUrl(url));
                    } else if matches!(url.scheme(), "https" | "http") {
                        self.open_link_tab(url, true);
                    }
                }
            }
            extensions_popup::ExtPopupAction::PinToggle(key) => {
                let mut err_msg: Option<&'static str> = None;
                self.edit_pref(|p| {
                    if let Err(e) = p.toggle_pin_extension(&key) {
                        err_msg = Some(e);
                    }
                });
                if let Some(msg) = err_msg {
                    dialogs::info(&self.window, "Extensions", msg);
                } else {
                    self.resize();
                    self.redraw();
                }
            }
            extensions_popup::ExtPopupAction::MoveUp(key) => {
                let visible_keys: Vec<String> = {
                    let prefs = self.prefs.borrow();
                    let rows = self.extension_rows.borrow();
                    prefs
                        .ordered_extension_indices(&rows)
                        .into_iter()
                        .filter_map(|i| rows.get(i))
                        .filter(|r| r.enabled && !prefs.is_extension_pinned(&r.key))
                        .map(|r| r.key.clone())
                        .collect()
                };
                self.edit_pref(|p| p.move_extension_up(&key, &visible_keys));
            }
            extensions_popup::ExtPopupAction::MoveDown(key) => {
                let visible_keys: Vec<String> = {
                    let prefs = self.prefs.borrow();
                    let rows = self.extension_rows.borrow();
                    prefs
                        .ordered_extension_indices(&rows)
                        .into_iter()
                        .filter_map(|i| rows.get(i))
                        .filter(|r| r.enabled && !prefs.is_extension_pinned(&r.key))
                        .map(|r| r.key.clone())
                        .collect()
                };
                self.edit_pref(|p| p.move_extension_down(&key, &visible_keys));
            }
            extensions_popup::ExtPopupAction::ManageOne(key) => {
                self.open_extensions_at(&format!("detail:{key}"));
            }
            extensions_popup::ExtPopupAction::Remove(key) => {
                let row = self
                    .extension_rows
                    .borrow()
                    .iter()
                    .find(|r| r.key == key)
                    .cloned();
                if let Some(row) = row {
                    self.edit_pref(|p| {
                        p.pinned_extensions.retain(|k| k != &key);
                    });
                    self.remove_extension(&row);
                    self.resize();
                    self.redraw();
                }
            }
            extensions_popup::ExtPopupAction::Report(key) => {
                let row = self
                    .extension_rows
                    .borrow()
                    .iter()
                    .find(|r| r.key == key)
                    .cloned();
                if let Some(row) = row {
                    self.finding_listing.set(true);
                    let id = if row.key == "web:ubo" {
                        webpackages::UBO.to_owned()
                    } else {
                        row.id
                    };
                    let tx = self.listing_tx.clone();
                    let n = self.notice.sender();
                    let addons = self.addons.borrow().clone();
                    std::thread::spawn(move || {
                        let result = silentfox::catalog::listing_for_id(&id, &addons);
                        if tx.send(result).is_ok() {
                            n.notice();
                        }
                    });
                }
            }
            extensions_popup::ExtPopupAction::ManageAll => {
                self.open_extensions();
            }
        }
    }
    fn show_downloads_library(&self) {
        let snapshot = self.downloads.items_snapshot();
        let mut rows: Vec<(String, String)> = Vec::with_capacity(snapshot.len() + 1);
        for item in &snapshot {
            let status = downloads::format_progress(item.received, item.total, item.state, item.paused);
            rows.push((format!("{}  ·  {}", item.filename, status), item.path.clone()));
        }
        let folder_path = downloads::downloads_folder().to_string_lossy().into_owned();
        rows.push(("Open Downloads Folder in Explorer".into(), folder_path.clone()));
        if let Ok(Some(selected)) = dialogs::library(&self.window, "Downloads", rows) {
            unsafe {
                if selected == folder_path {
                    downloads::open_path(&selected, false);
                } else {
                    downloads::open_path(&selected, true);
                }
            }
        }
    }
    fn request_install(&self, id: u64, listing: Url) {
        if private_window() {
            self.extension_status("Open a regular SilentFox window to install add-ons.");
            return;
        }
        if self.installing.replace(true) {
            return;
        }
        let runtime = self
            .current_web()
            .map(|web| {
                web.listing_progress(&listing, true);
                web.runtime_version()
            })
            .unwrap_or_default();
        let tx = self.preview_tx.clone();
        let notice = self.notice.sender();
        let addons = self.addons.borrow().clone();
        std::thread::spawn(move || {
            let result = (|| {
                let offer = Arc::new(silentfox::catalog::fetch_offer(&listing, &addons)?);
                if offer.is_theme {
                    let archive = silentfox::catalog::download(&offer, &addons)?;
                    return Ok(InstallPreview {
                        offer,
                        selection: AddonSelection::Theme(archive),
                    });
                }
                if webpackages::entries().iter().any(|e| e.id == offer.guid) {
                    return Err(format!(
                        "{} is already installed in SilentFox web tabs.",
                        offer.name
                    ));
                }
                if offer.guid == "uBlock0@raymondhill.net"
                    && std::env::current_exe().is_ok_and(|p| {
                        p.with_file_name("full-extensions")
                            .join("uBlock0.chromium/manifest.json")
                            .is_file()
                    })
                    && !webpackages::bundled_removed()
                {
                    return Err("uBlock Origin is already installed in SilentFox web tabs.".into());
                }
                let selection = variant::select(&offer, &addons, &runtime)?;
                Ok(InstallPreview {
                    offer,
                    selection: AddonSelection::Extension(selection),
                })
            })();
            if tx.send((id, listing, result)).is_ok() {
                notice.notice()
            }
        });
    }
    fn finish_preview(&self, id: u64, listing: Url, result: Result<InstallPreview, String>) {
        self.installing.set(false);
        let source = self
            .tabs
            .borrow()
            .iter()
            .filter_map(|t| t.web.as_ref())
            .find(|w| w.id == id)
            .cloned();
        if let Some(source) = source {
            source.listing_progress(&listing, false);
        }
        let preview = match result {
            Ok(p) => p,
            Err(e) => {
                self.extension_status(&e);
                return;
            }
        };
        let Some(web) = self.current_web().filter(|w| {
            w.id == id
                && Url::parse(&w.state().0)
                    .is_ok_and(|u| u.origin() == listing.origin() && u.path() == listing.path())
        }) else {
            return;
        };
        let (build, permissions) = match &preview.selection {
            AddonSelection::Theme(_) => ("Firefox theme", &[][..]),
            AddonSelection::Extension(selection) => {
                (selection.build, selection.permissions.as_slice())
            }
        };
        match dialogs::install(&self.window, &preview.offer.name, build, permissions) {
            Ok(false) => {}
            Err(e) => self.extension_status(&e.to_string()),
            Ok(true) => {
                let selection = match preview.selection {
                    AddonSelection::Theme(archive) => {
                        self.apply_theme_file(archive.path());
                        return;
                    }
                    AddonSelection::Extension(selection) => selection,
                };
                self.installing.set(true);
                let record = webpackages::Installed {
                    id: String::new(),
                    guid: preview.offer.guid.clone(),
                    name: preview.offer.name.clone(),
                    version: preview.offer.version.clone(),
                    enabled: false,
                    folder: String::new(),
                    registered_path: None,
                    note: None,
                };
                let result = web.install_package(selection.folder, record, self.web_events.clone());
                if let Err(e) = result {
                    self.installing.set(false);
                    self.extension_status(&e)
                }
            }
        }
    }
    fn arrived(&self) {
        while let Some(event) = self.home_data.next() {
            match event {
                home_page::Event::Icon(page, icon) => {
                    self.home_data.store_icon(page, icon);
                    if let Some(completion) = &self.completion {
                        completion.refresh_icons(|url| self.home_data.cached_icon(url));
                    }
                    let bookmarks = self.bookmarks.borrow();
                    for button in self
                        .surface
                        .tiles
                        .borrow()
                        .iter()
                        .chain(bookmarks.iter().map(|(_, button)| button))
                    {
                        unsafe {
                            InvalidateRect(button.handle.hwnd().unwrap() as _, ptr::null(), 0);
                        }
                    }
                }
                home_page::Event::BookmarkTitle(mark, title) => {
                    if let Ok(saved) = std::env::current_exe().and_then(|exe| {
                        bookmarks::update_default_title(exe.parent().unwrap(), &mark, &title)
                    }) {
                        self.refresh_toolbar_bookmarks(saved);
                    }
                }
                home_page::Event::Places(Ok(locations)) if !locations.is_empty() => {
                    let choices = locations
                        .iter()
                        .enumerate()
                        .map(|(index, place)| (place.name.clone(), index.to_string()))
                        .collect();
                    if let Ok(Some(index)) =
                        dialogs::choose(&self.window, "Weather location", choices, "Select")
                    {
                        if let Some(place) = index
                            .parse::<usize>()
                            .ok()
                            .and_then(|index| locations.get(index))
                        {
                            self.edit_pref(|prefs| prefs.weather_location = Some(place.clone()));
                        }
                    }
                    self.update_weather();
                }
                home_page::Event::Places(result) => {
                    let message = result
                        .err()
                        .unwrap_or_else(|| "No matching locations were found.".into());
                    dialogs::info(&self.window, "Weather location", &message);
                    self.update_weather();
                }
                home_page::Event::Forecast(location, result) => {
                    if self.prefs.borrow().weather_location.as_ref() == Some(&location) {
                        self.home_data.weather.replace(Some((location, result)));
                        self.update_weather();
                    }
                }
            }
        }
        if let Ok(result) = self.listing_rx.try_recv() {
            self.finding_listing.set(false);
            match result {
                Ok(url) => self.open_catalog(url),
                Err(e) => self.extension_status(&e),
            }
        }
        let mut received_update = false;
        while let Ok(status) = self.update_rx.try_recv() {
            self.update_status.replace(status);
            received_update = true;
        }
        if received_update {
            self.push_internal_pages_state();
        }
        if let Ok((id, listing, result)) = self.preview_rx.try_recv() {
            self.finish_preview(id, listing, result);
        }

        let decoded = {
            let tabs = self.tabs.borrow();
            engine::take_decoded_favicons(|tab_id| {
                tabs.iter()
                    .any(|t| t.web.as_ref().is_some_and(|w| w.id == tab_id))
            })
        };
        for (tab_id, rev, source, bitmap) in decoded {
            let applied = {
                let tabs = self.tabs.borrow();
                tabs.iter()
                    .find(|t| t.web.as_ref().is_some_and(|w| w.id == tab_id))
                    .and_then(|t| t.web.as_ref()?.apply_decoded_favicon(rev, bitmap))
            };
            if let Some(icon) = applied {
                self.handle_web(engine::Event::Favicon(tab_id, source.zip(icon)));
            }
        }
        while let Ok(event) = self.web_rx.try_recv() {
            self.handle_web(event);
        }
    }
    fn search_catalog(&self) {
        if self.busy.get() {
            return;
        }
        let q = self.panel.search.text();
        self.open_catalog(silentfox::catalog::search_url(q.trim(), 1));
    }
    fn open_catalog(&self, url: Url) {
        if self.busy.get() {
            return;
        }
        self.new_tab(Screen::Web);
        self.navigate(url, None, false);
    }
    fn extension_status(&self, msg: &str) {
        self.panel.status.replace(msg.to_owned());
        let count = self.extension_rows.borrow().len();
        self.refresh_rows();
        if self.is_manager() {
            self.repaint_addons(count);
        }
        let has_addons_tab = self
            .tabs
            .borrow()
            .iter()
            .any(|t| t.internal == Some(internal_pages::InternalPage::Addons));
        if has_addons_tab {
            self.push_internal_pages_state();
        } else if !self.is_manager() {
            self.open_extensions();
        }
    }
    pub(crate) fn bookmarks_bar_shown(&self) -> bool {
        let on_new_tab = self
            .tabs
            .try_borrow()
            .ok()
            .and_then(|tabs| tabs.get(self.active.get()).map(|t| t.screen == Screen::Home && !t.manager))
            .unwrap_or(self.surface.screen.get() == Screen::Home);
        self.prefs.borrow().bookmarks_bar_visible(on_new_tab)
    }

    pub(crate) fn open_customize_toolbar(self: &Rc<Self>) {
        let current = {
            let p = self.prefs.borrow();
            dialogs::ToolbarConfig {
                show_home: p.show_home_button,
                show_extensions: p.show_extensions_button,
                show_vpn: p.show_vpn_button,
                auto_hide_downloads: p.auto_hide_downloads_button,
                bookmarks_mode: p.bookmarks_bar_mode,
            }
        };
        let app = Rc::clone(self);
        let _ = dialogs::customize_toolbar(
            &self.window,
            current,
            proxy_switch::available(),
            move |updated| {
                app.edit_pref(|p| {
                    p.show_home_button = updated.show_home;
                    p.show_extensions_button = updated.show_extensions;
                    p.show_vpn_button = updated.show_vpn;
                    p.auto_hide_downloads_button = updated.auto_hide_downloads;
                    p.set_bookmarks_bar_mode(updated.bookmarks_mode);
                });
                app.repaint_chrome();
            },
        );
    }

    fn toolbar_context(self: &Rc<Self>, target: isize, coords: isize) -> bool {
        let owner = self.window.handle.hwnd().unwrap() as isize;
        let addr_hwnd = self.address.handle.hwnd().unwrap() as isize;
        if target == addr_hwnd {
            return false;
        }
        let point = if coords == -1 {
            let mut control: RECT = unsafe { zeroed() };
            if unsafe { GetWindowRect(target, &mut control) } == 0 {
                return false;
            }
            windows_sys::Win32::Foundation::POINT {
                x: (control.left + control.right) / 2,
                y: (control.top + control.bottom) / 2,
            }
        } else {
            windows_sys::Win32::Foundation::POINT {
                x: coords as i16 as i32,
                y: (coords >> 16) as i16 as i32,
            }
        };
        let mut client_pt = point;
        unsafe {
            windows_sys::Win32::Graphics::Gdi::ScreenToClient(owner, &mut client_pt);
        }
        let chrome_bottom = self.client_y(if self.bookmarks_bar_shown() { 107 } else { 80 });
        if client_pt.y < 0 || client_pt.y > chrome_bottom {
            return false;
        }
        let home_h = self.home.handle.hwnd().unwrap() as isize;
        let ext_h = self.extensions.handle.hwnd().unwrap() as isize;
        let vpn_h = self.proxy_button.handle.hwnd().unwrap() as isize;
        let dl_h = self.downloads_button.handle.hwnd().unwrap() as isize;
        if let Some(pin_idx) = self
            .pinned_buttons
            .iter()
            .position(|b| b.handle.hwnd() == Some(target as _))
        {
            if let Some(key) = self.pinned_keys.borrow()[pin_idx].clone() {
                let mut rect: RECT = unsafe { zeroed() };
                unsafe {
                    GetWindowRect(target, &mut rect);
                }
                extensions_popup::show_pinned_context_menu(
                    owner,
                    rect,
                    key,
                    !private_window() && !self.installing.get(),
                    self.web_events.clone(),
                );
                return true;
            }
        }
        let in_tab_strip = client_pt.y < self.client_y(chrome::TAB_CONTROL_HEIGHT as i32 + 2);
        let on_downloads = target == dl_h;
        let removable = if target == home_h {
            Some(910usize)
        } else if target == ext_h {
            Some(911usize)
        } else if target == vpn_h {
            Some(912usize)
        } else {
            None
        };
        let (bm_mode, auto_hide_dl, always_open_dl) = {
            let p = self.prefs.borrow();
            (
                p.bookmarks_bar_mode,
                p.auto_hide_downloads_button,
                p.always_open_downloads_panel,
            )
        };
        let mark = |on: bool, label: &str| {
            if on {
                format!("✓  {label}")
            } else {
                label.to_owned()
            }
        };
        let idle = !self.busy.get();
        let has_current_url = !self.history.borrow().is_empty();
        let mut items: Vec<(usize, String, bool)> = Vec::new();
        if in_tab_strip {
            items.extend([
                (920, "New Tab".into(), idle),
                (0, String::new(), false),
                (921, "Reload Selected Tab".into(), idle),
                (922, "Bookmark Selected Tab…".into(), idle && has_current_url),
                (
                    923,
                    "Reopen Closed Tab".into(),
                    idle && !self.closed_tabs.borrow().is_empty(),
                ),
                (0, String::new(), false),
            ]);
        } else if on_downloads {
            items.extend([
                (913, mark(auto_hide_dl, "Hide Button When Empty"), true),
                (
                    914,
                    mark(always_open_dl, "Show Panel When Download Begins"),
                    true,
                ),
                (0, String::new(), false),
            ]);
        } else if let Some(id) = removable {
            items.push((id, "Remove from Toolbar".into(), true));
            items.push((0, String::new(), false));
        }
        items.extend([
            (901, mark(bm_mode == 0, "Always Show"), true),
            (902, mark(bm_mode == 1, "Never Show"), true),
            (903, mark(bm_mode == 2, "Only Show on New Tab"), true),
            (0, String::new(), false),
            (904, "Customize Toolbar…".into(), true),
        ]);
        if self.fullscreen.get().is_some() {
            items.push((0, String::new(), false));
            items.push((924, "Exit Full Screen Mode".into(), true));
        }
        match unsafe { chrome::grouped_context_menu(owner, &items, (point.x, point.y)) } {
            910 => self.edit_pref(|p| p.show_home_button = false),
            911 => self.edit_pref(|p| p.show_extensions_button = false),
            912 => self.edit_pref(|p| p.show_vpn_button = false),
            913 => {
                self.edit_pref(|p| p.auto_hide_downloads_button = !p.auto_hide_downloads_button);
                self.resize();
                self.redraw();
            }
            914 => self.edit_pref(|p| p.always_open_downloads_panel = !p.always_open_downloads_panel),
            920 => self.add_tab(),
            921 => self.history_step(0),
            922 => self.toggle_bookmark(),
            923 => self.reopen_tab(),
            924 => self.toggle_fullscreen(),
            901 => self.edit_pref(|p| p.set_bookmarks_bar_mode(0)),
            902 => self.edit_pref(|p| p.set_bookmarks_bar_mode(1)),
            903 => self.edit_pref(|p| p.set_bookmarks_bar_mode(2)),
            904 => self.open_customize_toolbar(),
            _ => {}
        }
        true
    }

    fn open_suggestion_menu(&self) {
        let Some(req) = self.completion.as_ref().and_then(|c| c.take_row_menu()) else {
            return;
        };
        let items = [
            (1usize, "Remove from history".to_owned(), true),
            (2usize, "Learn more".to_owned(), true),
        ];
        let owner = self.window.handle.hwnd().unwrap() as isize;
        let choice = unsafe { chrome::context_menu(owner, &items, req.point) };
        if let Some(c) = &self.completion {
            c.end_row_menu();
        }
        match choice {
            1 => {
                self.flush_bg_store();
                if let Some(dir) = self.history_dir() {
                    if let Ok(db) = history::open(&dir) {
                        let _ = history::delete_url(&db, &req.url);
                    }
                }
                self.purge_url_from_memory(&req.url);
                self.refresh_address_suggestions(false, false);
            }
            2 => {
                if let Some(c) = &self.completion {
                    c.hide();
                }
                if let Ok(url) = Url::parse(
                    "https://support.mozilla.org/en-US/kb/address-bar-autocomplete-firefox",
                ) {
                    self.navigate(url, None, false);
                }
            }
            _ => {}
        }
    }

    fn enter(&self, assets: bool) {
        let picked = self.completion.as_ref().and_then(|completion| {
            let choice = completion.selected();
            completion.hide();
            choice
        });
        match picked {
            Some(autocomplete::Choice::Search(query)) => {
                let url = self.prefs.borrow().query(&query);
                self.navigate(url, None, assets);
                return;
            }
            Some(autocomplete::Choice::SearchUrl(target)) => {
                if let Ok(url) = Url::parse(&target) {
                    self.navigate(url, None, assets);
                    return;
                }
            }
            Some(autocomplete::Choice::SwitchTab(target)) => {
                let matched = self.tabs.borrow().iter().position(|tab| {
                    Self::suggestion_tab_url(tab)
                        .is_some_and(|url| url.as_str() == target)
                });
                if let Some(index) = matched {
                    self.select_tab(index);
                    return;
                }
                self.address.set_text(&target);
            }
            Some(autocomplete::Choice::Site(url)) => self.address.set_text(&url),
            None => {}
        }
        let raw_addr = self.address.text();
        let trimmed_addr = raw_addr.trim();
        if let Some(rest) = trimmed_addr
            .strip_prefix("about:preferences")
            .or_else(|| trimmed_addr.strip_prefix("about:settings"))
            .or_else(|| trimmed_addr.strip_prefix("silentfox:settings"))
        {
            let cat = rest.trim_start_matches('#');
            self.open_settings_at(if cat.is_empty() { "general" } else { cat });
            return;
        }
        if let Some(rest) = trimmed_addr
            .strip_prefix("about:addons")
            .or_else(|| trimmed_addr.strip_prefix("silentfox:extensions"))
        {
            let view = rest.trim_start_matches('#');
            self.open_extensions_at(if view.is_empty() { "extensions" } else { view });
            return;
        }
        match trimmed_addr {
            "about:keyboard" => { shortcuts::settings(self); return; }
            "about:logins" => { logins::show(self); return; }
            "about:history" => { self.library(true); return; }
            "about:downloads" => { self.show_downloads_library(); return; }
            _ => {}
        }
        let address = self.resolve(&self.address.text());
        match address {
            Ok(url) => {
                let input = self.address.text();
                let input = input.trim();
                if input.contains(['.', ':', '/'])
                    && !input.contains(char::is_whitespace)
                    && silentfox::web_destination(input, None).is_ok_and(|typed| typed == url)
                {
                    self.remember_address_selection(&url);
                }
                self.navigate(url, None, assets);
            }
            Err(e) => {
                dialogs::info(&self.window, "Address", &e);
            }
        }
    }
    fn stop_video(&self) {}
    fn nav_buttons(&self) {
        self.update_reload();
        self.translate.set_enabled(self.translation_source().is_some());
        if let Some(w) = self.current_web() {
            let (_, _, b, f) = w.state();
            self.back.set_enabled(b);
            self.forward.set_enabled(f);
            self.star.set_enabled(!self.history.borrow().is_empty());
            return;
        }
        let len = self.history.borrow().len();
        self.back.set_enabled(self.position.get() > 0);
        self.forward.set_enabled(self.position.get() + 1 < len);
        self.star.set_enabled(len > 0);
        unsafe {
            InvalidateRect(self.star.handle.hwnd().unwrap() as isize, ptr::null(), 0);
        }
    }
    fn update_reload(&self) {
        let (loading, web) = {
            let tabs = self.tabs.borrow();
            let tab = &tabs[self.active.get()];
            (
                self.busy.get() || tab.pending.is_some()
                    || tab.web.as_ref().is_some_and(|web| web.is_loading()),
                tab.web.is_some(),
            )
        };
        if self.reload_is_stop.replace(loading) != loading {
            self.reload.set_text(if loading { "Stop loading" } else { "Reload" });
            unsafe {
                InvalidateRect(self.reload.handle.hwnd().unwrap() as _, ptr::null(), 0);
            }
        }
        self.reload.set_enabled(loading || web || !self.history.borrow().is_empty());
    }
    fn reload_or_stop(&self) {
        if !self.reload_is_stop.get() {
            self.history_step(0);
            return;
        }
        if let Some(web) = self.current_web() {
            web.stop_loading();
            if !web.is_presentable() {
                self.message("Loading stopped.");
            }
        } else {
            self.tabs.borrow_mut()[self.active.get()].pending.take();
            if self.busy.replace(false) {
                self.returning.set(None);
                self.go.set_enabled(true);
            }
            self.tabs.borrow()[self.active.get()].button.set_text("Loading stopped");
            self.window.set_text(browser_name());
            self.message("Loading stopped.");
        }
        self.nav_buttons();
    }
    fn translation_source(&self) -> Option<Url> {
        let source = self.current_web().map(|web| web.state().0)?;
        let mut url = silentfox::destination(&source, None).ok()?;
        let host = url.domain()?;
        if !host.contains('.') || [".local", ".lan", ".internal", ".localhost", ".home.arpa"]
            .iter().any(|suffix| host.ends_with(suffix))
        {
            return None;
        }
        url.set_query(None);
        url.set_fragment(None);
        Some(url)
    }
    fn translate_page(&self) {
        let Some(source) = self.translation_source() else { return; };
        let languages = [
            ("English", "en"), ("Spanish", "es"), ("French", "fr"), ("German", "de"),
            ("Italian", "it"), ("Portuguese", "pt"), ("Japanese", "ja"), ("Korean", "ko"),
            ("Chinese (simplified)", "zh-CN"),
        ];
        let mut items = vec![(900, "Translate page with Google".into(), false)];
        items.extend(languages.iter().enumerate().map(|(index, (name, _))| {
            (index + 1, format!("Translate to {name}"), true)
        }));
        let choice = unsafe {
            let button = self.translate.handle.hwnd().unwrap() as isize;
            let choice = chrome::menu(button, self.window.handle.hwnd().unwrap() as isize, &items);
            chrome::finish_translation_menu(button);
            choice
        };
        let Some((_, language)) = choice.checked_sub(1).and_then(|index| languages.get(index)) else { return; };
        let mut target = Url::parse("https://translate.google.com/translate").unwrap();
        target.query_pairs_mut().append_pair("sl", "auto").append_pair("tl", language).append_pair("u", source.as_str());
        self.open_link_tab(target, true);
    }
    fn tiles(&self) -> Vec<Shortcut> {
        let p = self.prefs.borrow();
        let mut tiles = p.shortcuts.clone();
        if p.recent_tiles && tiles.len() < personalize::MAX_HOME_SHORTCUTS {
            for u in self.recent.borrow().iter() {
                if !p.dismissed_shortcuts.iter().any(|url| url == u.as_str())
                    && !tiles.iter().any(|s| {
                        Url::parse(&s.url)
                            .ok()
                            .and_then(|u| u.host_str().map(str::to_owned))
                            .as_deref()
                            == u.host_str()
                    })
                {
                    tiles.push(Shortcut {
                        name: u.host_str().unwrap_or("").into(),
                        url: u.to_string(),
                    });
                    if tiles.len() == personalize::MAX_HOME_SHORTCUTS {
                        break;
                    }
                }
            }
        }
        if !p.shortcut_order.is_empty() {
            // Reorder known tiles in their existing slots. Newly pinned tiles and
            // recent sites keep their default positions until moved by the user.
            let rank = |tile: &Shortcut| p.shortcut_order.iter().position(|url| url == &tile.url);
            let mut ordered: Vec<_> = tiles
                .iter()
                .filter(|tile| rank(tile).is_some())
                .cloned()
                .collect();
            ordered.sort_by_key(rank);
            let mut ordered = ordered.into_iter();
            for tile in &mut tiles {
                if rank(tile).is_some() {
                    *tile = ordered.next().unwrap();
                }
            }
        }
        tiles.truncate(personalize::MAX_HOME_SHORTCUTS);
        tiles
    }
    fn shortcut_url(&self, index: usize) -> Option<Url> {
        Url::parse(&self.tiles().get(index)?.url).ok()
    }
    fn update_weather(&self) {
        let prefs = self.prefs.borrow();
        let text = if let Some(place) = prefs.weather_location.as_ref() {
            if prefs.show_weather && self.surface.screen.get() == Screen::Home {
                self.home_data.forecast(place, self.notice.sender());
            }
            match self
                .home_data
                .weather
                .borrow()
                .as_ref()
                .filter(|(old, _)| old == place)
            {
                Some((_, Ok(reading))) => reading.label(place, prefs.weather_fahrenheit),
                Some((_, Err(_))) => "Weather unavailable  ·  Change location".into(),
                None => "Loading weather…".into(),
            }
        } else {
            "Set weather location".into()
        };
        if self.surface.weather.text() != text {
            self.surface.weather.set_text(&text);
        }
    }
    fn choose_weather_place(&self) {
        if let Ok(Some(query)) = dialogs::text_entry(
            &self.window,
            "Weather location",
            "City or postal code",
            "",
            "Search",
            |text| {
                if text.chars().count() < 2 {
                    Err("Enter a city or postal code.")
                } else {
                    Ok(text.chars().take(96).collect::<String>())
                }
            },
        ) {
            self.surface.weather.set_text("Finding locations…");
            self.home_data.lookup(query, self.notice.sender());
        }
    }
    fn open_weather(&self) {
        let prefs = self.prefs.borrow();
        if prefs.weather_location.is_none() {
            drop(prefs);
            self.choose_weather_place();
            return;
        }
        let units = if prefs.weather_fahrenheit {
            "Switch to Celsius"
        } else {
            "Switch to Fahrenheit"
        };
        drop(prefs);
        let choice = unsafe {
            chrome::menu(
                self.surface.weather.handle.hwnd().unwrap() as _,
                self.window.handle.hwnd().unwrap() as _,
                &[
                    (1, "Change location…".into(), true),
                    (2, units.into(), true),
                    (3, "Hide weather".into(), true),
                ],
            )
        };
        match choice {
            1 => self.choose_weather_place(),
            2 => self.edit_pref(|prefs| prefs.weather_fahrenheit = !prefs.weather_fahrenheit),
            3 => self.edit_pref(|prefs| prefs.show_weather = false),
            _ => {}
        }
    }
    fn customize_home(&self) {
        use home_page::Background;
        let weather = if self.prefs.borrow().show_weather {
            "Hide weather"
        } else {
            "Show weather"
        };
        let choice = unsafe {
            chrome::menu(
                self.surface.customize.handle.hwnd().unwrap() as _,
                self.window.handle.hwnd().unwrap() as _,
                &[
                    (1, "Use theme background".into(), true),
                    (2, "Choose background image…".into(), true),
                    (3, "Choose background color…".into(), true),
                    (0, String::new(), false),
                    (4, weather.into(), true),
                    (5, "Go to Themes".into(), true),
                ],
            )
        };
        match choice {
            1 => self.edit_pref(|prefs| prefs.home_background = Background::Theme),
            2 => {
                let mut picker = nwg::FileDialog::default();
                let built = nwg::FileDialog::builder()
                    .title("Choose New Tab Background")
                    .action(nwg::FileDialogAction::Open)
                    .filters("Images (*.png;*.jpg;*.jpeg;*.webp;*.gif)")
                    .build(&mut picker);
                if let Err(error) = built {
                    dialogs::info(&self.window, "New Tab background", &error.to_string());
                } else if picker.run(Some(&self.window)) {
                    if let Ok(path) = picker.get_selected_item() {
                        match home_page::save_wallpaper(Path::new(&path)) {
                            Some(image) => self.edit_pref(|prefs| {
                                prefs.home_background = Background::Image(image)
                            }),
                            None => dialogs::info(
                                &self.window,
                                "New Tab background",
                                "The image could not be loaded or is too large.",
                            ),
                        }
                    }
                }
            }
            3 => {
                let initial = match self.prefs.borrow().home_background {
                    Background::Color(color) => color,
                    _ => theme::current().panel,
                };
                if let Some(color) = dialogs::pick_color(&self.window, initial) {
                    self.edit_pref(|prefs| prefs.home_background = Background::Color(color));
                }
            }
            4 => self.edit_pref(|prefs| prefs.show_weather = !prefs.show_weather),
            5 => self.open_theme_settings(),
            _ => {}
        }
    }
    fn flush_bg_store(&self) {
        if let Some(store) = &self.bg_store {
            store.flush();
        }
    }
    fn remember_page_title(&self, url: &Url, title: &str) -> bool {
        if !matches!(url.scheme(), "http" | "https") || title.is_empty() || title == LOADING {
            return false;
        }
        let title: String = title
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect();
        let mut titles = self.recent_titles.borrow_mut();
        if title.is_empty() || titles.get(url.as_str()) == Some(&title) {
            return false;
        }
        titles.insert(url.as_str().to_owned(), title.clone());
        if let Some(store) = &self.bg_store {
            store.title(url.clone(), title);
        } else if let Some(db) = &self.history_db {
            let _ = history::title(db, url, &title);
        }
        true
    }
    fn remember(&self, u: &Url) {
        if !matches!(u.scheme(), "http" | "https") {
            return;
        }
        if !self.prefs.borrow().should_remember_history() {
            return;
        }
        {
            let mut recent = self.recent.borrow_mut();
            if recent.first() == Some(u) {
                return;
            }
            recent.retain(|x| x != u);
            recent.insert(0, u.clone());
            if recent.len() > 200 {
                if let Some(removed) = recent.pop() {
                    self.recent_titles.borrow_mut().remove(removed.as_str());
                }
            }
        }
        if let Some(store) = &self.bg_store {
            store.remember(u.clone());
        } else if let Some(db) = &self.history_db {
            let _ = history::remember(db, u);
        }
        self.update_completion();
    }
    fn update_completion(&self) {
        self.completion_dirty.set(true);
    }
    fn ensure_completion_fresh(&self) {
        if !self.completion_dirty.replace(false) {
            return;
        }
        if let Some(completion) = &self.completion {
            let prefs = self.prefs.borrow();
            let saved = self.saved.borrow();
            let titles = self.recent_titles.borrow();
            let choices = if private_window() {
                &[][..]
            } else {
                prefs.address_choices.as_slice()
            };
            let bookmark_map: std::collections::HashMap<&str, &bookmarks::Bookmark> =
                saved.iter().map(|b| (b.url.as_str(), b)).collect();
            let shortcut_map: std::collections::HashMap<&str, &Shortcut> =
                prefs.shortcuts.iter().map(|s| (s.url.as_str(), s)).collect();
            let choice_map: std::collections::HashMap<&str, u32> =
                choices.iter().map(|(u, c)| (u.as_str(), *c)).collect();
            let mut entries = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for url in self
                .recent
                .borrow()
                .iter()
                .map(Url::as_str)
                .chain(saved.iter().map(|bookmark| bookmark.url.as_str()))
                .chain(prefs.shortcuts.iter().map(|shortcut| shortcut.url.as_str()))
                .chain(choices.iter().map(|(url, _)| url.as_str()))
                .take(4096)
            {
                let Ok(address) = silentfox::web_destination(url, None) else {
                    continue;
                };
                if !seen.insert(address.to_string()) {
                    continue;
                }
                let addr_str = address.as_str();
                let bookmark = bookmark_map.get(url).or_else(|| bookmark_map.get(addr_str)).copied();
                let shortcut = shortcut_map.get(url).or_else(|| shortcut_map.get(addr_str)).copied();
                let title = bookmark
                    .map(|item| item.title.as_str())
                    .filter(|title| !title.is_empty())
                    .or_else(|| titles.get(addr_str).map(String::as_str))
                    .or_else(|| {
                        (!private_window())
                            .then(|| prefs.address_titles.get(addr_str))
                            .flatten()
                            .map(String::as_str)
                    })
                    .or_else(|| shortcut.map(|item| item.name.as_str()))
                    .filter(|title| !title.is_empty())
                    .or_else(|| {
                        address
                            .host_str()
                            .map(|host| host.strip_prefix("www.").unwrap_or(host))
                    })
                    .unwrap_or(url)
                    .to_owned();
                let count = choice_map.get(addr_str).copied().unwrap_or(0);
                let search = (!private_window() && bookmark.is_none() && shortcut.is_none())
                    .then(|| prefs.search_term(&address))
                    .flatten();
                let kind = if shortcut.is_some() {
                    autocomplete::Kind::Shortcut
                } else if bookmark.is_some() {
                    autocomplete::Kind::Bookmark
                } else if search.is_some() {
                    autocomplete::Kind::Search
                } else {
                    autocomplete::Kind::History
                };
                entries.push(autocomplete::Entry {
                    url: address.into(),
                    title: search.unwrap_or(title),
                    choices: count,
                    kind,
                });
            }
            completion.update(entries, prefs.suggestions);
        }
    }
    fn suggestion_tab_url(tab: &Tab) -> Option<Url> {
        tab.restore_url.clone().or_else(|| url_drop::parse(&tab.state.address))
    }
    fn refresh_address_suggestions(&self, allow_inline: bool, on_focus: bool) {
        self.ensure_completion_fresh();
        let Some(completion) = &self.completion else {
            return;
        };
        let input = self.address.text();
        let prefix_len = input.encode_utf16().count() as u32;
        let selection = self.address.selection();
        let prefs = self.prefs.borrow();
        let open_tabs = self.tabs.borrow();
        let page_address = open_tabs.get(self.active.get()).map(|tab| tab.state.address.as_str());
        let show_top_sites = on_focus
            && (selection == (0..prefix_len) || page_address == Some(input.as_str()));
        let query = if show_top_sites { "" } else { input.as_str() };
        let tabs: Vec<_> = open_tabs.iter().enumerate()
            .filter(|(index, _)| *index != self.active.get())
            .filter_map(|(_, tab)| {
                let url = Self::suggestion_tab_url(tab)?;
                let mut title = tab.button.text();
                if title.is_empty() || title == "New tab" {
                    title = url.host_str().unwrap_or(url.as_str()).into();
                }
                Some(autocomplete::Entry { url: url.into(), title, choices: 0, kind: autocomplete::Kind::Tab })
            })
            .collect();
        drop(open_tabs);
        let fill = completion.suggest(
            query,
            prefs.search_name(),
            &tabs,
            prefs.suggestions,
            allow_inline && prefs.inline_completion && selection == (prefix_len..prefix_len),
            |url| self.home_data.cached_icon(url),
        );
        if let Some(fill) = fill {
            self.address.set_text(&fill);
            self.address
                .set_selection(prefix_len..fill.encode_utf16().count() as u32);
        }
    }
    fn remember_address_selection(&self, url: &Url) {
        if private_window() {
            return;
        }
        self.prefs
            .borrow_mut()
            .remember_address_choice(url.as_str());
        if let Some(store) = &self.bg_store {
            store.address_choice(url.as_str().to_owned());
        } else if let Ok(saved) = std::env::current_exe().and_then(|p| {
            Prefs::update(p.parent().unwrap(), |prefs| {
                prefs.remember_address_choice(url.as_str())
            })
        }) {
            self.prefs.borrow_mut().address_choices = saved.address_choices;
        }
        self.update_completion();
    }
    fn resolve(&self, text: &str) -> Result<Url, String> {
        let s = text.trim();
        if s.is_empty() {
            return Err("Enter an address or search term.".into());
        }
        if s.split_whitespace().count() > 1 {
            return Ok(self
                .addons
                .borrow()
                .address(s)
                .unwrap_or_else(|_| self.prefs.borrow().query(s)));
        }
        if !s.contains(['.', ':', '/']) && s != "localhost" {
            return Ok(self.prefs.borrow().query(s));
        }
        self.addons.borrow().address(s)
    }
    fn edit_pref(&self, change: impl FnOnce(&mut Prefs)) {
        self.flush_bg_store();
        let r = std::env::current_exe().and_then(|p| Prefs::update(p.parent().unwrap(), change));
        match r {
            Ok(p) => {
                if self.prefs.borrow().search != p.search {
                    self.address.set_placeholder_text(Some(&p.search_hint()));
                }
                let theme_changed = {
                    let old = self.prefs.borrow();
                    old.toolbar_theme != p.toolbar_theme
                        || old.appearance != p.appearance
                        || old.active_theme().and_then(|item| item.archive.as_ref())
                            != p.active_theme().and_then(|item| item.archive.as_ref())
                };
                theme::apply(&p);
                unsafe {
                    theme::arm_animation(self.window.handle.hwnd().unwrap() as _);
                }
                self.prefs.replace(p);
                silentfox::secure_dns::select(self.prefs.borrow().secure_dns);
                self.update_completion();
                for t in self.tabs.borrow().iter() {
                    if let Some(w) = &t.web {
                        w.apply_prefs(&self.prefs.borrow());
                    }
                }
                self.resize();
                if theme_changed {
                    self.repaint_chrome();
                } else {
                    self.redraw();
                }
                self.push_internal_pages_state();
            }
            Err(e) => {
                dialogs::info(&self.window, "Settings", &e.to_string());
            }
        }
    }
    fn choose_setting(&self, i: usize) {
        match i {
            personalize::SHORTCUT_SETTINGS => return shortcuts::settings(self),
            personalize::SAVED_LOGINS => return logins::show(self),
            personalize::CLEAR_DATA => return self.clear_data(),
            personalize::MANAGE_SITE_DATA => return self.manage_site_data(),
            personalize::CLEAR_ON_CLOSE => return self.configure_clear_on_close(),
            personalize::INSTALL_VPN => {
                if let Err(error) = proxy_switch::install_vpn() {
                    dialogs::info(&self.window, "Install 1-Click VPN", &error.to_string());
                }
                return;
            }
            _ => {}
        }
        if i == personalize::REMOVE_THEME {
            if dialogs::confirm(
                &self.window,
                "Remove theme",
                "Remove this theme from SilentFox?",
            ) {
                self.edit_pref(Prefs::remove_active_theme);
            }
            return;
        }
        if i == personalize::BROWSE_THEMES {
            match dialogs::theme_search(&self.window) {
                Ok(Some(query)) => self.open_catalog(silentfox::catalog::theme_search_url(&query)),
                Ok(None) => {}
                Err(error) => {
                    dialogs::info(&self.window, "Search Firefox Themes", &error.to_string());
                }
            }
            return;
        }
        if i == personalize::IMPORT_THEME {
            self.import_theme();
            return;
        }
        let (options, current) = {
            let prefs = self.prefs.borrow();
            match i {
                personalize::THEME => (personalize::theme_choices(&prefs), prefs.toolbar_theme),
                personalize::HOME_PAGE => (
                    vec!["SilentFox Home".into(), "Custom URL…".into()],
                    usize::from(prefs.home_url.is_some()),
                ),
                _ => (personalize::choices(i), personalize::index(&prefs, i)),
            }
        };
        let items: Vec<_> = options
            .iter()
            .enumerate()
            .map(|(k, v)| {
                (
                    k + 1,
                    if k == current {
                        format!("✓  {v}")
                    } else {
                        v.clone()
                    },
                    true,
                )
            })
            .collect();
        let choice = unsafe {
            chrome::settings_menu(
                self.surface.fields[i].handle.hwnd().unwrap() as _,
                self.window.handle.hwnd().unwrap() as _,
                &items,
            )
        };
        if choice > 0 {
            match i {
                personalize::THEME => self.edit_pref(|p| p.toolbar_theme = choice - 1),
                personalize::DNS if choice - 1 != current => {
                    self.edit_pref(|prefs| prefs.secure_dns = choice - 1);
                    dialogs::info(
                        &self.window,
                        "Secure DNS",
                        "Restart all SilentFox windows to apply this setting to web tabs.",
                    );
                }
                personalize::ISOLATE_SITES if choice - 1 != current => {
                    self.edit_pref(|prefs| prefs.isolate_sites = choice == 2);
                    dialogs::info(
                        &self.window,
                        "Third-party cookies",
                        "Restart all SilentFox windows to apply this setting.",
                    );
                }
                personalize::RIVATUNER => {
                    let enabled = choice == 2;
                    if choice - 1 != current {
                        self.edit_pref(|prefs| prefs.rivatuner_compatibility = enabled);
                        if self.prefs.borrow().rivatuner_compatibility == enabled {
                            dialogs::info(
                                &self.window,
                                "RivaTuner compatibility",
                                "Restart all SilentFox windows to apply this setting.",
                            );
                        }
                    }
                }
                personalize::HOME_PAGE if choice == 1 => self.edit_pref(|p| p.home_url = None),
                personalize::HOME_PAGE => {
                    let current = self.prefs.borrow().home_url.clone().unwrap_or_default();
                    match dialogs::homepage(&self.window, &current) {
                        Ok(Some(url)) => {
                            self.edit_pref(|prefs| prefs.home_url = Some(url.to_string()))
                        }
                        Ok(None) => {}
                        Err(error) => {
                            dialogs::info(&self.window, "Homepage", &error.to_string());
                        }
                    }
                }
                personalize::HISTORY_RETENTION => {
                    self.edit_pref(|p| personalize::set(p, i, choice - 1));
                    let days = self.prefs.borrow().retention_days();
                    if days > 0 {
                        if let Some(db) = &self.history_db {
                            let _ = history::prune_older_than_days(db, days);
                        }
                    }
                }
                _ => self.edit_pref(|p| personalize::set(p, i, choice - 1)),
            }
        }
    }
    fn any_web(&self) -> Option<Rc<engine::Tab>> {
        self.current_web()
            .or_else(|| self.tabs.borrow().iter().find_map(|tab| tab.web.clone()))
            .or_else(|| self.warm_web.borrow().clone())
    }

    fn history_dir(&self) -> Option<std::path::PathBuf> {
        if private_window() {
            None
        } else {
            std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf))
        }
    }

    fn purge_site_from_memory(&self, site: &str) {
        self.recent.borrow_mut().retain(|u| {
            u.host_str()
                .is_none_or(|h| !history::host_matches_site(h, site))
        });
        self.recent_titles.borrow_mut().retain(|raw, _| {
            Url::parse(raw)
                .ok()
                .and_then(|u| u.host_str().map(|h| !history::host_matches_site(h, site)))
                .unwrap_or(true)
        });
        if !private_window() {
            self.edit_pref(|p| {
                p.address_choices.retain(|(raw, _)| {
                    Url::parse(raw)
                        .ok()
                        .and_then(|u| u.host_str().map(|h| !history::host_matches_site(h, site)))
                        .unwrap_or(true)
                });
                p.address_titles.retain(|raw, _| {
                    Url::parse(raw)
                        .ok()
                        .and_then(|u| u.host_str().map(|h| !history::host_matches_site(h, site)))
                        .unwrap_or(true)
                });
            });
        }
        self.update_completion();
    }

    fn purge_url_from_memory(&self, url: &str) {
        self.recent.borrow_mut().retain(|u| u.as_str() != url);
        self.recent_titles.borrow_mut().remove(url);
        if !private_window() {
            self.edit_pref(|p| {
                p.address_choices.retain(|(u, _)| u != url);
                p.address_titles.remove(url);
            });
        }
        self.update_completion();
    }

    fn manage_site_data(&self) {
        self.flush_bg_store();
        let web = self.any_web();
        let hist_dir = self.history_dir();
        let profile = proxy_switch::web_profile().ok();
        let cleared_history_sites = Rc::new(RefCell::new(Vec::<String>::new()));

        let web_load = web.clone();
        let dir_load = hist_dir.clone();
        let prof_load = profile.clone();

        let web_clear = web.clone();
        let dir_clear = hist_dir.clone();
        let prof_clear = profile.clone();
        let cleared_sites_cb = cleared_history_sites.clone();

        let web_list = web.clone();
        let prof_list = profile.clone();

        let web_del = web.clone();
        let prof_del = profile.clone();

        let res = site_data_ui::manage_sites(
            &self.window,
            move || {
                let cookies = web_load
                    .as_ref()
                    .and_then(|w| w.list_cookies().ok())
                    .or_else(|| {
                        prof_load
                            .as_ref()
                            .and_then(|p| cookies::list_offline(p).ok())
                    })
                    .unwrap_or_default();
                let visits = dir_load
                    .as_ref()
                    .and_then(|d| history::open(d).ok())
                    .and_then(|db| history::site_counts(&db).ok())
                    .unwrap_or_default();
                site_data_ui::summarize_sites(&cookies, &visits)
            },
            move |site, clear_cookies, clear_cache, clear_history| {
                let mut parts = Vec::new();
                if clear_cookies || clear_cache {
                    if let Some(w) = web_clear.as_ref() {
                        let removed = w.clear_site_data(site, clear_cookies, clear_cache)?;
                        if clear_cookies {
                            parts.push(format!(
                                "{removed} {}",
                                if removed == 1 { "cookie" } else { "cookies" }
                            ));
                        }
                        if clear_cache {
                            parts.push("cache & storage".into());
                        }
                    } else if clear_cookies {
                        if let Some(p) = prof_clear.as_ref() {
                            let removed =
                                cookies::delete_site_offline(p, site).map_err(|e| e.to_string())?;
                            parts.push(format!(
                                "{removed} {}",
                                if removed == 1 { "cookie" } else { "cookies" }
                            ));
                        }
                        if clear_cache {
                            parts.push("cache (open a web tab for live storage)".into());
                        }
                    } else if clear_cache {
                        return Err(
                            "Open any web tab first to clear cached storage for a site.".into(),
                        );
                    }
                }
                if clear_history {
                    if let Some(d) = dir_clear.as_ref() {
                        if let Ok(db) = history::open(d) {
                            let n = history::delete_site(&db, site).map_err(|e| e.to_string())?;
                            parts.push(format!(
                                "{n} history {}",
                                if n == 1 { "entry" } else { "entries" }
                            ));
                        }
                    }
                    cleared_sites_cb.borrow_mut().push(site.to_owned());
                }
                if parts.is_empty() {
                    Ok(format!("Nothing selected to clear for {site}."))
                } else {
                    Ok(format!("Cleared {} for {site}.", parts.join(", ")))
                }
            },
            move |site| {
                web_list
                    .as_ref()
                    .and_then(|w| w.list_cookies().ok())
                    .or_else(|| {
                        prof_list
                            .as_ref()
                            .and_then(|p| cookies::list_offline(p).ok())
                    })
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| history::host_matches_site(&c.domain, site))
                    .collect()
            },
            move |cookie| {
                if let Some(w) = web_del.as_ref() {
                    w.delete_cookie(&cookie.name, &cookie.domain, &cookie.path)
                } else if let Some(p) = prof_del.as_ref() {
                    cookies::delete_single_offline(p, &cookie.domain, &cookie.name, &cookie.path)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                } else {
                    Err("Profile unavailable.".into())
                }
            },
        );
        for site in cleared_history_sites.borrow().iter() {
            self.purge_site_from_memory(site);
        }
        match res {
            Ok(site_data_ui::ManageAction::OpenClearAll) => self.clear_data(),
            Ok(site_data_ui::ManageAction::Done) => {}
            Err(error) => dialogs::info(&self.window, "Manage site data", &error.to_string()),
        }
    }

    fn configure_clear_on_close(&self) {
        let prefs = self.prefs.borrow();
        let initial = site_data_ui::ClearOnCloseConfig {
            enabled: prefs.clear_on_close,
            history: prefs.clear_on_close_history,
            cookies: prefs.clear_on_close_cookies,
            cache: prefs.clear_on_close_cache,
            downloads: prefs.clear_on_close_downloads,
        };
        drop(prefs);
        match site_data_ui::clear_on_close_dialog(&self.window, initial) {
            Ok(Some(cfg)) => {
                self.edit_pref(|p| {
                    if cfg.enabled && p.history_mode == 0 {
                        p.history_mode = 2;
                    }
                    p.clear_on_close = cfg.enabled;
                    p.clear_on_close_history = cfg.history;
                    p.clear_on_close_cookies = cfg.cookies;
                    p.clear_on_close_cache = cfg.cache;
                    p.clear_on_close_downloads = cfg.downloads;
                });
            }
            Ok(None) => {}
            Err(error) => {
                dialogs::info(&self.window, "Clear on close", &error.to_string());
            }
        }
    }

    fn clear_data(&self) {
        let Ok(Some(selection)) = dialogs::clear_browsing_data(&self.window) else {
            return;
        };
        if selection.open_manage_sites {
            self.manage_site_data();
            return;
        }
        let history = selection.history;
        let site_data = selection.cookies;
        let cache = selection.cache;
        let autofill = selection.autofill;
        let since = selection.range.since_epoch_secs();
        let web = self.any_web();
        if let Some(web) = web {
            if let Err(error) = web.clear_data(history, site_data, cache, autofill, history, since)
            {
                dialogs::info(&self.window, "Clear browsing data", &error);
                return;
            }
        } else if site_data && since.is_none() {
            if let Ok(profile) = proxy_switch::web_profile() {
                if let Err(error) = cookies::clear_all_offline(&profile) {
                    dialogs::info(&self.window, "Clear browsing data", &error.to_string());
                    return;
                }
            }
            if cache || autofill {
                dialogs::info(
                    &self.window,
                    "Clear browsing data",
                    "Cookies cleared. Open a web tab to clear cached files or autofill.",
                );
                return;
            }
        } else if site_data || cache || autofill {
            dialogs::info(
                &self.window,
                "Clear browsing data",
                "Open a web tab to access site data, cache, and autofill.",
            );
            return;
        }
        if history {
            self.flush_bg_store();
            if let Some(db) = &self.history_db {
                if let Err(error) = history::delete_since(db, since) {
                    dialogs::info(&self.window, "Clear browsing data", &error.to_string());
                    return;
                }
            }
            if since.is_none() {
                self.recent.borrow_mut().clear();
                self.recent_titles.borrow_mut().clear();
                if !private_window() {
                    self.edit_pref(|p| {
                        p.address_choices.clear();
                        p.address_titles.clear();
                    });
                }
            }
            self.update_completion();
        }
        dialogs::info(&self.window, "Clear browsing data", "Selected data cleared.");
    }
    fn import_theme(&self) {
        let mut file = nwg::FileDialog::default();
        let result = nwg::FileDialog::builder()
            .title("Import Firefox theme")
            .action(nwg::FileDialogAction::Open)
            .filters("Firefox theme (*.xpi;*.zip)")
            .build(&mut file);
        if let Err(error) = result {
            dialogs::info(&self.window, "Import Firefox theme", &error.to_string());
        } else if file.run(Some(&self.window)) {
            if let Ok(path) = file.get_selected_item() {
                self.apply_theme_file(Path::new(&path));
            }
        }
    }
    fn apply_theme_file(&self, path: &Path) {
        match theme::install(path) {
            Ok(imported) => self.edit_pref(|prefs| prefs.add_theme(imported)),
            Err(error) => {
                dialogs::info(&self.window, "Import Firefox theme", &error);
            }
        }
    }
    fn open_settings(&self) {
        self.open_settings_at("general");
    }
    fn open_settings_at(&self, category: &str) {
        if self.busy.get() {
            return;
        }
        let cat = match category {
            "home" | "search" | "privacy" | "backup" => category,
            _ => "general",
        };
        let addr = if cat == "general" {
            "about:preferences".to_owned()
        } else {
            format!("about:preferences#{cat}")
        };
        let existing = self
            .tabs
            .borrow()
            .iter()
            .position(|t| t.internal == Some(internal_pages::InternalPage::Preferences));
        if let Some(index) = existing {
            let web = self.tabs.borrow()[index].web.clone();
            if let Some(web) = web {
                let data = self.preferences_state_json(cat, None);
                let msg = format!(
                    r#"{{"type":"state","select_category":"{cat}","data":{data}}}"#
                );
                web.post_internal_state(&msg);
            }
            {
                let mut tabs = self.tabs.borrow_mut();
                tabs[index].button.set_text("Settings");
                tabs[index].state.address = addr.clone();
                tabs[index].state.title = format!("Settings — {}", browser_name());
            }
            if index == self.active.get() {
                self.address.set_text(&addr);
                self.window.set_text(&format!("Settings — {}", browser_name()));
            } else {
                self.select_tab(index);
            }
            return;
        }
        let index = match self.append_tab(Screen::Web) {
            Ok(index) => index,
            Err(error) => {
                self.message(&error.to_string());
                return;
            }
        };
        {
            let mut tabs = self.tabs.borrow_mut();
            let tab = &mut tabs[index];
            tab.internal = Some(internal_pages::InternalPage::Preferences);
            tab.button.set_text("Settings");
            tab.state.address = addr.clone();
            tab.state.title = format!("Settings — {}", browser_name());
        }
        self.select_tab(index);
        self.address.set_text(&addr);
        self.window.set_text(&format!("Settings — {}", browser_name()));
        self.queue_web_at(
            index,
            Destination::Internal(internal_pages::InternalPage::Preferences, cat.into()),
        );
    }
    fn open_theme_settings(&self) {
        self.open_extensions_at("themes");
    }
    fn shortcut_menu(&self, index: usize) {
        let Some(tile) = self.tiles().get(index).cloned() else {
            return;
        };
        let pinned = self
            .prefs
            .borrow()
            .shortcuts
            .iter()
            .any(|s| s.url == tile.url);
        let button = self.surface.tiles.borrow()[index].handle.hwnd().unwrap();
        let id = unsafe {
            chrome::menu(
                button as _,
                self.window.handle.hwnd().unwrap() as _,
                &[
                    (1, if pinned { "Unpin" } else { "Pin" }.into(), true),
                    (2, "Edit".into(), true),
                    (4, "Open in a New Tab".into(), !self.busy.get()),
                    (5, "Open in a New Window".into(), true),
                    (6, "Open in a New Private Window".into(), true),
                    (0, String::new(), false),
                    (3, "Dismiss".into(), true),
                ],
            )
        };
        match id {
            1 if pinned => self.edit_pref(|p| p.shortcuts.retain(|s| s.url != tile.url)),
            1 => self.edit_pref(|p| {
                p.shortcuts.insert(0, tile);
                p.shortcuts.truncate(64)
            }),
            2 => self.edit_shortcut(Some(tile)),
            4 => {
                if let Ok(url) = Url::parse(&tile.url) {
                    self.open_link_tab(url, true);
                }
            }
            5 | 6 => {
                if let Ok(exe) = std::env::current_exe() {
                    let mut command = std::process::Command::new(exe);
                    if id == 6 || private_window() {
                        command.arg("--private-window");
                    }
                    if silentfox::proxy::enabled() {
                        command.arg(proxy_switch::VPN_WINDOW);
                    }
                    let _ = command.arg(&tile.url).spawn();
                }
            }
            3 => self.edit_pref(|p| {
                p.shortcuts.retain(|s| s.url != tile.url);
                if !p.dismissed_shortcuts.contains(&tile.url) {
                    p.dismissed_shortcuts.push(tile.url)
                }
            }),
            _ => {}
        }
    }
    fn edit_shortcut(&self, old: Option<Shortcut>) {
        let title = if old.is_some() { "Edit shortcut" } else { "Add shortcut" };
        match dialogs::shortcut(&self.window, title, old.as_ref(), true) {
            Ok(Some(new)) => {
                let url = new.url.clone();
                self.edit_pref(|p| {
                    if let Some(i) = old
                        .as_ref()
                        .and_then(|o| p.shortcuts.iter().position(|s| s.url == o.url))
                    {
                        p.shortcuts.remove(i);
                    }
                    p.dismissed_shortcuts.retain(|url| *url != new.url);
                    p.shortcuts.retain(|s| s.url != new.url);
                    p.shortcuts.insert(0, new);
                    p.shortcuts.truncate(64);
                });
                if self
                    .prefs
                    .borrow()
                    .shortcuts
                    .iter()
                    .any(|shortcut| shortcut.url == url)
                {
                    self.home_data.refresh_shortcut_icon(
                        &url,
                        &self.addons.borrow(),
                        self.notice.sender(),
                    );
                }
            }
            Ok(None) => {}
            Err(e) => {
                dialogs::info(&self.window, "Shortcut", &e.to_string());
            }
        }
    }
    fn import_bookmarks(&self) {
        if let Some(path) = Self::pick_bookmark_source(&self.window) {
            self.import_source(Path::new(&path));
        }
    }
    fn pick_bookmark_source(owner: &nwg::Window) -> Option<std::path::PathBuf> {
        let mut sources = bookmarks::firefox_profiles();
        sources.extend(bookmarks::chrome_profiles());
        if !sources.is_empty() {
            match dialogs::import_browser_data(owner, sources) {
                Ok(Some(dialogs::ImportChoice::Profile(path))) if !path.is_empty() => {
                    return Some(path.into());
                }
                Ok(Some(dialogs::ImportChoice::ChooseFile)) | Ok(Some(dialogs::ImportChoice::Profile(_))) => {}
                Ok(None) => return None,
                Err(err) => {
                    dialogs::info(owner, "Import bookmarks", &err.to_string());
                    return None;
                }
            }
        }
        let mut file = nwg::FileDialog::default();
        let mut builder = nwg::FileDialog::builder()
            .title("Import Bookmarks — Choose a File")
            .action(nwg::FileDialogAction::Open)
            .filters("Bookmarks (places.sqlite;Bookmarks;*.html;*.htm;*.json)|All files (*.*)");
        if let Some(dir) = std::env::var_os("APPDATA")
            .map(std::path::PathBuf::from)
            .map(|d| d.join("Mozilla/Firefox/Profiles"))
            .filter(|d| d.is_dir())
        {
            builder = builder.default_folder(dir.to_string_lossy());
        }
        if let Err(e) = builder.build(&mut file) {
            dialogs::info(owner, "Import bookmarks", &e.to_string());
            return None;
        }
        file.run(Some(owner))
            .then(|| file.get_selected_item().ok().map(std::path::PathBuf::from))
            .flatten()
    }
    fn import_source(&self, source: &Path) {
        let result = std::env::current_exe()
            .and_then(|exe| bookmarks::import(exe.parent().unwrap(), source));
        match result {
            Ok((entries, n)) => match self.show_bookmarks(entries) {
                Ok(()) => {
                    self.resize();
                    dialogs::info(&self.window,"Import complete",&format!("{n} new HTTPS bookmarks imported. Titles and folder paths are in the Bookmark Library."));
                }
                Err(e) => {
                    dialogs::info(&self.window, "Bookmarks", &e.to_string());
                }
            },
            Err(e) => {
                dialogs::info(&self.window, "Import bookmarks", &e.to_string());
            }
        }
    }
    fn library(&self, history: bool) {
        if !history {
            if let Err(error) = bookmark_library::open(self) {
                dialogs::info(&self.window, "Bookmark Library", &error.to_string());
            }
            return;
        }
        self.flush_bg_store();
        let rows = self
            .history_db
            .as_ref()
            .and_then(|db| history::rows(db).ok())
            .unwrap_or_else(|| {
                self.recent
                    .borrow()
                    .iter()
                    .map(|u| history::Record {
                        url: u.to_string(),
                        title: self
                            .recent_titles
                            .borrow()
                            .get(u.as_str())
                            .cloned()
                            .unwrap_or_default(),
                        age: 0,
                        date: String::new(),
                    })
                    .collect()
            });
        let hist_dir = self.history_dir();
        let web = self.any_web();
        let profile = proxy_switch::web_profile().ok();
        let deleted_urls = Rc::new(RefCell::new(Vec::<String>::new()));
        let forgotten_sites = Rc::new(RefCell::new(Vec::<String>::new()));

        let dir_del = hist_dir.clone();
        let urls_cb = deleted_urls.clone();
        let dir_forget = hist_dir;
        let sites_cb = forgotten_sites.clone();

        let outcome = history_library::open(
            &self.window,
            rows,
            move |url| {
                if let Some(d) = dir_del.as_ref() {
                    if let Ok(db) = history::open(d) {
                        let _ = history::delete_url(&db, url);
                    }
                }
                urls_cb.borrow_mut().push(url.to_owned());
                true
            },
            move |site| {
                if let Some(w) = web.as_ref() {
                    let _ = w.clear_site_data(site, true, true);
                } else if let Some(p) = profile.as_ref() {
                    let _ = cookies::delete_site_offline(p, site);
                }
                if let Some(d) = dir_forget.as_ref() {
                    if let Ok(db) = history::open(d) {
                        let _ = history::delete_site(&db, site);
                    }
                }
                sites_cb.borrow_mut().push(site.to_owned());
                true
            },
        );
        for url in deleted_urls.borrow().iter() {
            self.purge_url_from_memory(url);
        }
        for site in forgotten_sites.borrow().iter() {
            self.purge_site_from_memory(site);
        }
        match outcome {
            Ok(Some(history_library::Outcome::Open(url))) => {
                if let Ok(u) = Url::parse(&url) {
                    self.navigate(u, None, false)
                }
            }
            Ok(Some(history_library::Outcome::OpenTab(url))) => {
                if let Ok(u) = Url::parse(&url) {
                    self.open_link_tab(u, true);
                }
            }
            Ok(Some(history_library::Outcome::OpenWindow(url))) => {
                if let Ok(exe) = std::env::current_exe() {
                    let mut command = std::process::Command::new(exe);
                    if private_window() {
                        command.arg("--private-window");
                    }
                    if silentfox::proxy::enabled() {
                        command.arg(proxy_switch::VPN_WINDOW);
                    }
                    let _ = command.arg(&url).spawn();
                }
            }
            Ok(Some(history_library::Outcome::OpenPrivateWindow(url))) => {
                if let Ok(exe) = std::env::current_exe() {
                    let mut command = std::process::Command::new(exe);
                    command.arg("--private-window");
                    if silentfox::proxy::enabled() {
                        command.arg(proxy_switch::VPN_WINDOW);
                    }
                    let _ = command.arg(&url).spawn();
                }
            }
            Ok(Some(history_library::Outcome::ClearHistory)) => self.clear_data(),
            Ok(Some(history_library::Outcome::ManageSites)) => self.manage_site_data(),
            Ok(None) => {}
            Err(e) => {
                dialogs::info(&self.window, "Library", &e.to_string());
            }
        }
    }
    fn maximize_restore(&self) {
        if self.fullscreen.get().is_some() {
            self.toggle_fullscreen();
        }
        unsafe {
            let h = self.window.handle.hwnd().unwrap() as isize;
            ShowWindow(
                h,
                if IsZoomed(h) != 0 {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                },
            );
        }
    }
    fn close_at(&self, index: usize) {
        if self.busy.get() || index >= self.tabs.borrow().len() {
            return;
        }
        if index == self.active.get() {
            self.close_active_tab()
        } else {
            self.record_closed_tab(index);
            if index < self.active.get() {
                self.active.set(self.active.get() - 1);
            }
            self.refresh_tab_strip();
        }
    }
    fn show_bookmarks(&self, entries: Vec<bookmarks::Bookmark>) -> Result<(), nwg::NwgError> {
        let mut folders = self.prefs.borrow().toolbar_folders.clone();
        if let Ok(exe) = std::env::current_exe() {
            if let Ok(library) = bookmarks::library(exe.parent().unwrap()) {
                for path in library
                    .folders
                    .iter()
                    .filter(|path| path.first().is_some_and(|name| name == bookmarks::ROOTS[0]))
                {
                    if let Some(name) = path.get(1).filter(|name| !folders.contains(name)) {
                        folders.push(name.clone());
                    }
                }
            }
        }
        for name in entries
            .iter()
            .filter_map(bookmarks::Bookmark::toolbar_folder)
        {
            if !folders.iter().any(|folder| folder == name) {
                folders.push(name.to_owned());
            }
        }
        let mut folder_buttons = Vec::new();
        for name in folders.into_iter().take(24) {
            let button = chrome::button(&self.window, &name)?;
            folder_buttons.push((name, button));
        }
        let mut buttons = Vec::new();
        for item in entries
            .iter()
            .filter(|bookmark| bookmark.on_toolbar())
            .take(24)
        {
            let Ok(url) = Url::parse(&item.url) else {
                continue;
            };
            let b = chrome::button(&self.window, &item.title)?;
            buttons.push((url, b));
        }
        self.bookmarks.replace(buttons);
        self.bookmark_folders.replace(folder_buttons);
        self.saved.replace(entries);
        self.update_completion();
        Ok(())
    }
    fn drop_url(&self, target: url_drop::Destination, url: Url) {
        match target {
            url_drop::Destination::Home => {
                if dialogs::confirm(
                    &self.window,
                    "Set Home Page",
                    &format!("Make this your home page?\r\n\r\n{url}"),
                ) {
                    self.edit_pref(|prefs| prefs.home_url = Some(url.to_string()));
                }
            }
            url_drop::Destination::Bookmarks(before) => {
                let new = !self
                    .saved
                    .borrow()
                    .iter()
                    .any(|mark| mark.on_toolbar() && mark.url == url.as_str());
                let draft = self.bookmark_draft(&url);
                let items = std::env::current_exe()
                    .and_then(|exe| {
                        bookmarks::insert(exe.parent().unwrap(), draft.clone(), before.as_ref())
                    })
                    .map_err(|error| error.to_string())
                    .and_then(|items| {
                        self.show_bookmarks(items)
                            .map_err(|error| error.to_string())
                    });
                match items {
                    Ok(()) => {
                        self.resize();
                        if new {
                            self.resolve_bookmark_title(draft);
                        }
                    }
                    Err(error) => {
                        dialogs::info(&self.window, "Add bookmark", &error);
                    }
                }
            }
        }
    }
    fn toggle_bookmark(&self) {
        let Some(url) = self.history.borrow().get(self.position.get()).cloned() else {
            return;
        };
        self.toggle_bookmark_for(url);
    }
    pub(crate) fn toggle_bookmark_for(&self, url: Url) {
        let saved = self.saved.borrow();
        let old = saved.iter().find(|item| item.url == url.as_str()).cloned();
        let mut locations = vec![vec![], vec!["Other Bookmarks".into()]];
        locations.extend(
            self.prefs
                .borrow()
                .toolbar_folders
                .iter()
                .map(|name| vec!["Bookmarks Toolbar".into(), name.clone()]),
        );
        for item in saved.iter() {
            if !item.on_toolbar() && !locations.contains(&item.folders) {
                locations.push(item.folders.clone());
            }
        }
        drop(saved);
        let mut bookmark = old.clone().unwrap_or_else(|| self.bookmark_draft(&url));
        let items = locations
            .iter()
            .enumerate()
            .map(|(index, folder)| {
                (
                    if folder.is_empty() {
                        "Bookmarks Toolbar".into()
                    } else {
                        folder.join(" › ")
                    },
                    index.to_string(),
                )
            })
            .chain(std::iter::once(("New Folder…".into(), "new".into())))
            .chain(
                old.iter()
                    .map(|_| ("Remove Bookmark".into(), "remove".into())),
            )
            .collect();
        let choice = match dialogs::choose(
            &self.window,
            "Save Bookmark — Choose a Folder",
            items,
            "Save",
        ) {
            Ok(Some(choice)) => choice,
            Ok(None) => return,
            Err(error) => {
                dialogs::info(&self.window, "Bookmark", &error.to_string());
                return;
            }
        };
        let new = if choice == "remove" {
            None
        } else if choice == "new" {
            let name = dialogs::text_entry(
                &self.window,
                "New Bookmark Folder",
                "Folder name",
                "",
                "Save",
                |name| {
                    let name: String = name.chars().filter(|c| !c.is_control()).take(100).collect();
                    if name.is_empty() {
                        Err("Enter a folder name.")
                    } else {
                        Ok(name)
                    }
                },
            );
            match name {
                Ok(Some(name)) => {
                    bookmark.folders = vec![name];
                    Some(bookmark)
                }
                Ok(None) => return,
                Err(error) => {
                    dialogs::info(&self.window, "Bookmark", &error.to_string());
                    return;
                }
            }
        } else {
            let Some(folders) = choice
                .parse::<usize>()
                .ok()
                .and_then(|index| locations.get(index))
            else {
                return;
            };
            bookmark.folders = folders.clone();
            Some(bookmark)
        };
        if self.save_toolbar_bookmark(old.as_ref(), new.clone()) && old.is_none() {
            if let Some(mark) = new {
                self.resolve_bookmark_title(mark);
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
        if index >= self.tabs.borrow().len() {
            return;
        }
        self.select_tab(index);
    }
    fn select_tab(&self, index: usize) {
        self.allow_page_focus.set(true);
        self.stop_video();
        let previous = self.current_web();
        let next = {
            let mut tabs = self.tabs.borrow_mut();
            let mut view = self.view.borrow_mut();
            tabs[self.active.get()].state = TabState {
                address: self.address.text(),
                title: self.window.text(),
                history: self.history.take(),
                position: self.position.get(),
                page: std::mem::take(&mut view.page),
                offset: view.offset,
            };
            let old_index = self.active.replace(index);
            let now = Instant::now();
            tabs[old_index].last_active = now;
            tabs[index].last_active = now;
            chrome::invalidate_tab(&tabs[old_index].button);
            chrome::invalidate_tab(&tabs[index].button);
            std::mem::take(&mut tabs[index].state)
        };
        self.restore_tab_state(next);
        let recover = self.tabs.borrow_mut()[index].restore_url.take();
        if let Some(url) = recover {
            self.queue_web_at(index, Destination::Address(url));
        }
        self.finish_web_handoff();
        if let Some(web) = previous {
            // The incoming page and the native canvas both present asynchronously.
            // Keep the current WebView around until the new surface can composite.
            let defer = !self.is_minimized()
                && unsafe {
                    SetTimer(
                        self.window.handle.hwnd().unwrap() as _,
                        WEB_HANDOFF_TIMER,
                        64,
                        None,
                    ) != 0
                };
            if defer {
                self.outgoing_web.replace(Some(web));
            } else {
                web.visible(false);
            }
        }
        self.focus_active_page();
    }
    fn sleeping_tab_count(&self) -> usize {
        self.tabs
            .borrow()
            .iter()
            .filter(|t| t.web.as_ref().is_some_and(|w| w.is_suspended()))
            .count()
    }
    fn sleep_idle_tabs(&self) {
        let (enabled, minutes) = {
            let p = self.prefs.borrow();
            (p.sleep_tabs, p.sleep_tabs_minutes)
        };
        if !enabled {
            return;
        }
        let idle_limit = std::time::Duration::from_secs(u64::from(minutes.max(1)) * 60);
        let active = self.active.get();
        let tabs = self.tabs.borrow();
        let mut slept_any = false;
        for (i, tab) in tabs.iter().enumerate() {
            if i == active
                || tab.pinned
                || tab.manager
                || tab.internal.is_some()
                || tab.pending.is_some()
            {
                continue;
            }
            if tab.last_active.elapsed() >= idle_limit {
                if let Some(web) = &tab.web {
                    if !web.is_suspended() && !web.is_playing_audio() {
                        web.suspend();
                        chrome::invalidate_tab(&tab.button);
                        slept_any = true;
                    }
                }
            }
        }
        drop(tabs);
        if slept_any {
            trim_process_working_set();
            self.push_internal_pages_state();
        }
    }
    fn sleep_inactive_tabs_now(&self) -> usize {
        let active = self.active.get();
        let tabs = self.tabs.borrow();
        let mut count = 0usize;
        for (i, tab) in tabs.iter().enumerate() {
            if i == active
                || tab.pinned
                || tab.manager
                || tab.internal.is_some()
                || tab.pending.is_some()
            {
                continue;
            }
            if let Some(web) = &tab.web {
                if !web.is_suspended() && !web.is_playing_audio() {
                    web.suspend();
                    chrome::invalidate_tab(&tab.button);
                    count += 1;
                }
            }
        }
        drop(tabs);
        if count > 0 {
            trim_process_working_set();
        }
        self.push_internal_pages_state();
        count
    }
    fn focus_active_page(&self) {
        self.video_focus_until.set(Some(Instant::now() + std::time::Duration::from_secs(2)));
        unsafe {
            SetTimer(self.window.handle.hwnd().unwrap() as _, VIDEO_FOCUS_TIMER, 160, None);
        }
        self.probe_video_focus();
    }
    fn video_focus_candidate(&self) -> Option<Rc<engine::Tab>> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
        let editing_address = !self.allow_page_focus.get()
            && unsafe { GetFocus() } == self.address.handle.hwnd().unwrap() as isize;
        if editing_address || self.is_minimized()
            || self.http_prompt_open.get()
            || unsafe { GetForegroundWindow() } != self.window.handle.hwnd().unwrap() as isize
            || self.video_focus_until.get().is_none_or(|until| Instant::now() >= until)
        {
            return None;
        }
        self.current_web().filter(|web| web.is_presentable())
    }
    fn probe_video_focus(&self) {
        if let Some(web) = self.video_focus_candidate() {
            web.probe_video_focus();
        } else {
            self.stop_video_focus();
        }
    }
    fn stop_video_focus(&self) {
        self.video_focus_until.set(None);
        unsafe {
            KillTimer(self.window.handle.hwnd().unwrap() as _, VIDEO_FOCUS_TIMER);
        }
    }
    fn finish_web_handoff(&self) {
        let outgoing = self.outgoing_web.borrow_mut().take();
        if let Some(web) = outgoing {
            unsafe {
                KillTimer(self.window.handle.hwnd().unwrap() as _, WEB_HANDOFF_TIMER);
            }
            if self.current_web().is_none_or(|active| active.id != web.id) {
                web.visible(false);
            }
        }
    }
    fn restore_tab_state(&self, next: TabState) {
        if let Some(completion) = &self.completion {
            completion.hide();
        }
        let live = self.current_web().filter(|web| web.is_presentable());
        if let Some(web) = &live {
            web.visible(!self.is_minimized());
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
        self.nav_buttons();
        if live.is_none() {
            // Native pages can be fully painted before the old WebView is hidden.
            unsafe {
                windows_sys::Win32::Graphics::Gdi::UpdateWindow(
                    self.canvas.handle.hwnd().unwrap() as _
                );
            }
        }
    }
    fn add_tab(&self) {
        self.new_tab(Screen::Home)
    }
    pub(crate) fn add_tab_after(&self, index: usize) {
        if self.busy.get() {
            return;
        }
        match self.append_tab(Screen::Home) {
            Ok(end) => {
                let target = {
                    let mut tabs = self.tabs.borrow_mut();
                    let pinned_count = tabs.iter().filter(|t| t.pinned).count();
                    let insert_at = (index + 1).max(pinned_count).min(end);
                    if insert_at < end {
                        let tab = tabs.remove(end);
                        tabs.insert(insert_at, tab);
                    }
                    insert_at
                };
                if target <= self.active.get() {
                    self.active.set(self.active.get() + 1);
                }
                self.select_tab(target);
                self.address.set_focus();
            }
            Err(err) => self.message(&err.to_string()),
        }
    }
    fn open_link_tab(&self, url: Url, activate: bool) {
        self.open_web_tab(Destination::Address(url), activate);
    }
    fn open_web_tab(&self, target: Destination, activate: bool) {
        if self.busy.get() {
            return;
        }
        let index = match self.append_tab(Screen::Web) {
            Ok(index) => index,
            Err(error) => {
                self.message(&error.to_string());
                return;
            }
        };
        if let Destination::Address(url) = &target {
            self.tabs.borrow_mut()[index].state.address = url.to_string();
        }
        if activate {
            self.switch_tab(index);
        } else {
            self.refresh_tab_strip();
        }
        self.queue_web_at(index, target);
    }
    fn new_tab(&self, screen: Screen) {
        if self.busy.get() {
            return;
        }
        match self.append_tab(screen) {
            Ok(index) => {
                self.select_tab(index);
                if screen == Screen::Home {
                    self.address.set_focus();
                }
            }
            Err(err) => self.message(&err.to_string()),
        }
    }
    fn append_tab(&self, screen: Screen) -> Result<usize, nwg::NwgError> {
        let button = chrome::hidden_button(&self.window, "Start page")?;
        let close = chrome::hidden_button(&self.window, "Close tab")?;
        chrome::pair_hover(&button, &close);
        let mut tabs = self.tabs.borrow_mut();
        tabs.push(Tab {
            pending: None,
            restore_url: None,
            screen,
            internal: None,
            web: None,
            manager: false,
            pinned: false,
            last_active: Instant::now(),
            button,
            close,
            state: TabState {
                title: "SilentFox".into(),
                page: if screen == Screen::Web {
                    Page::loading()
                } else {
                    Page::message("Enter an HTTPS address to browse.")
                },
                ..Default::default()
            },
        });
        Ok(tabs.len() - 1)
    }
    fn close_active_tab(&self) {
        if self.busy.get() {
            return;
        }
        let index = self.active.get();
        if self.tabs.borrow().len() == 1 {
            unsafe {
                PostMessageW(self.window.handle.hwnd().unwrap() as _, WM_CLOSE, 0, 0);
            }
            return;
        }
        self.select_tab(if index == 0 { 1 } else { index - 1 });
        self.record_closed_tab(index);
        if index < self.active.get() {
            self.active.set(self.active.get() - 1);
        }
        self.refresh_tab_strip();
    }
    fn record_closed_tab(&self, index: usize) {
        let tab = self.tabs.borrow_mut().remove(index);
        let address = tab
            .web
            .as_ref()
            .and_then(|web| url_drop::parse(&web.state().0))
            .or(match tab.pending {
                Some((_, Destination::Address(url))) => Some(url),
                _ => None,
            });
        let mut closed = self.closed_tabs.borrow_mut();
        if closed.len() >= 20 {
            closed.remove(0);
        }
        let label = tab.button.text();
        closed.push(ClosedTab {
            state: tab.state,
            screen: tab.screen,
            label: label.clone(),
            manager: tab.manager,
            index,
            address,
        });
        self.tab_motion.borrow_mut().retire(
            tab.button,
            tab.close,
            label,
            tab.web.as_ref().and_then(|web| web.favicon()),
        );
    }
    fn reopen_tab(&self) {
        if self.busy.get() || self.closed_tabs.borrow().is_empty() {
            return;
        }
        let Ok(end) = self.append_tab(Screen::Home) else {
            return;
        };
        let Some(saved) = self.closed_tabs.borrow_mut().pop() else {
            return;
        };
        let index = saved.index.min(end);
        {
            let mut tabs = self.tabs.borrow_mut();
            let mut tab = tabs.pop().unwrap();
            tab.screen = saved.screen;
            tab.manager = saved.manager;
            tab.state = saved.state;
            tab.button.set_text(&saved.label);
            tabs.insert(index, tab);
        }
        if index <= self.active.get() {
            self.active.set(self.active.get() + 1);
        }
        self.select_tab(index);
        if let Some(url) = saved.address {
            self.navigate(url, None, false);
        }
    }
    fn open_menu(self: &Rc<Self>) {
        let ready = !self.busy.get();
        let caption = |name: &str, action| {
            let shortcut = self.prefs.borrow().keyboard.label(action);
            if shortcut.is_empty() {
                name.into()
            } else {
                format!("{name}\t{shortcut}")
            }
        };
        let web_open = self.current_web().is_some();
        let zoom_pct = self.current_web().map_or(100, |w| w.zoom_percent());
        let current_url = self.history.borrow().get(self.position.get()).cloned();
        let is_bookmarked = current_url.as_ref().is_some_and(|u| {
            self.saved.borrow().iter().any(|item| item.url == u.as_str())
        });
        let bm_bar_visible = self.bookmarks_bar_shown();
        let in_fullscreen = self.fullscreen.get().is_some();
        let mut items = vec![
            (1, caption("New Tab", shortcuts::Action::NewTab), ready),
            (7, caption("New Window", shortcuts::Action::NewWindow), true),
            (
                22,
                caption("New Private Window", shortcuts::Action::NewPrivateWindow),
                true,
            ),
            (0, String::new(), false),
            (
                80,
                caption("Reopen Closed Tab", shortcuts::Action::ReopenTab),
                ready && !self.closed_tabs.borrow().is_empty(),
            ),
            (88, String::new(), false),
            (
                81,
                caption("Clear Recent History…", shortcuts::Action::ClearData),
                ready,
            ),
            (82, "Manage Site Cookies && Data…".into(), ready),
            (89, String::new(), false),
            (
                83,
                caption("Manage History", shortcuts::Action::History),
                ready,
            ),
            (
                90,
                caption(
                    if is_bookmarked {
                        "Edit This Bookmark…"
                    } else {
                        "Bookmark Current Tab…"
                    },
                    shortcuts::Action::Bookmark,
                ),
                ready && current_url.is_some(),
            ),
            (
                91,
                caption(
                    if bm_bar_visible {
                        "Hide Bookmarks Toolbar"
                    } else {
                        "Show Bookmarks Toolbar"
                    },
                    shortcuts::Action::BookmarksToolbar,
                ),
                true,
            ),
            (99, String::new(), false),
            (92, "Import Bookmarks…".into(), true),
            (
                93,
                caption("Manage Bookmarks", shortcuts::Action::Bookmarks),
                ready,
            ),
            (11, caption("Downloads", shortcuts::Action::Downloads), true),
            (31, "Passwords".into(), !private_window()),
            (
                3,
                caption("Extensions and Themes", shortcuts::Action::Extensions),
                ready,
            ),
            (0, String::new(), false),
            (15, caption("Print…", shortcuts::Action::Print), web_open),
            (
                18,
                caption("Save Page As…", shortcuts::Action::SavePage),
                web_open,
            ),
            (
                34,
                "Translate Page…".into(),
                self.translation_source().is_some(),
            ),
            (
                19,
                caption("Find in Page…", shortcuts::Action::Find),
                web_open,
            ),
            (44, "Zoom In\tCtrl++".into(), web_open),
            (45, "Zoom Out\tCtrl+-".into(), web_open),
            (
                46,
                caption(&format!("Actual Size ({zoom_pct}%)"), shortcuts::Action::ZoomReset),
                web_open,
            ),
            (
                16,
                caption(
                    if in_fullscreen {
                        "Exit Full Screen"
                    } else {
                        "Full Screen"
                    },
                    shortcuts::Action::Fullscreen,
                ),
                true,
            ),
            (0, String::new(), false),
            (17, "Settings".into(), ready),
            (43, "Customize Toolbar…".into(), true),
            (48, String::new(), false),
            (
                20,
                caption("Web Developer Tools", shortcuts::Action::DevTools),
                web_open,
            ),
            (21, "Task Manager".into(), web_open),
        ];
        if self.tabs.borrow().len() > 1 {
            items.push((26, "List All Tabs…".into(), ready));
        }
        let listing = self
            .current_web()
            .and_then(|w| Url::parse(&w.state().0).ok())
            .filter(silentfox::catalog::is_listing);
        if listing.is_some() {
            items.push((6, "Add to SilentFox…".into(), ready));
        }
        if (webpackages::bundled_enabled() || webpackages::managed_ubo().is_some())
            && self.current_web().is_some_and(|w| w.full_ubo)
        {
            items.push((5, "uBlock Origin Settings".into(), ready));
        }
        if proxy_switch::available() {
            items.push((49, String::new(), false));
            items.push((
                28,
                if silentfox::proxy::enabled() {
                    "Close VPN Window"
                } else {
                    "Open VPN Window"
                }
                .into(),
                ready && !private_window(),
            ));
            items.push((
                29,
                "Configure Browser Proxy…".into(),
                ready && !private_window() && !silentfox::proxy::enabled(),
            ));
        }
        items.extend([
            (40, "Keyboard Shortcuts…".into(), true),
            (41, "Check for Updates…".into(), ready),
            (47, String::new(), false),
            (42, "About SilentFox".into(), true),
            (0, String::new(), false),
            (24, caption("Exit", shortcuts::Action::Exit), true),
        ]);
        let id = unsafe {
            chrome::browser_menu(
                self.menu.handle.hwnd().unwrap() as isize,
                self.window.handle.hwnd().unwrap() as isize,
                &items,
            )
        };
        match id {
            1 => self.add_tab(),
            7 if !private_window() => {
                self.new_window_requested.set(true);
                unsafe {
                    PostMessageW(self.window.handle.hwnd().unwrap() as _, WM_NULL, 0, 0);
                }
            }
            7 | 22 => {
                if let Ok(exe) = std::env::current_exe() {
                    let mut command = std::process::Command::new(exe);
                    if id == 22 {
                        command.arg("--private-window");
                    }
                    if silentfox::proxy::enabled() {
                        command.arg(proxy_switch::VPN_WINDOW);
                    }
                    if let Err(e) = command.spawn() {
                        self.message(&e.to_string())
                    }
                }
            }
            90 => self.toggle_bookmark(),
            91 => self.edit_pref(|p| {
                let next = if p.bookmarks_bar_mode == 1 { 0 } else { 1 };
                p.set_bookmarks_bar_mode(next);
            }),
            92 => self.import_bookmarks(),
            93 => self.library(false),
            80 => self.reopen_tab(),
            81 => self.clear_data(),
            82 => self.manage_site_data(),
            83 => self.library(true),
            11 => self.show_downloads_library(),
            31 => logins::show(self),
            3 => self.open_extensions(),
            34 => self.translate_page(),
            19 => self.open_find_bar(),
            44 => {
                if let Some(w) = self.current_web() {
                    let _ = w.menu_action(12);
                }
            }
            45 => {
                if let Some(w) = self.current_web() {
                    let _ = w.menu_action(13);
                }
            }
            46 => {
                if let Some(w) = self.current_web() {
                    let _ = w.menu_action(14);
                }
            }
            15 | 18 | 20 | 21 => {
                if let Some(w) = self.current_web() {
                    if let Err(e) = w.menu_action(id) {
                        dialogs::info(&self.window, "Browser", &e.to_string());
                    }
                }
            }
            16 => self.toggle_fullscreen(),
            17 => self.open_settings(),
            43 => self.open_customize_toolbar(),
            28 => self.proxy_action(false),
            29 => self.proxy_action(true),
            6 => {
                if let Some(url) = listing {
                    if let Some(web) = self.current_web() {
                        self.request_install(web.id, url);
                    }
                }
            }
            5 => {
                if let Some(url) = self.current_web().and_then(|w| w.dashboard()) {
                    self.navigate(url, None, false)
                }
            }
            26 => {
                let tabs = self
                    .tabs
                    .borrow()
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (t.button.text(), i.to_string()))
                    .collect();
                if let Ok(Some(i)) = dialogs::library(&self.window, "Open tabs", tabs) {
                    if let Ok(index) = i.parse() {
                        self.switch_tab(index)
                    }
                }
            }
            40 => shortcuts::settings(self),
            41 => {
                self.open_settings_at("general");
                self.focus_settings_updates();
                self.check_for_updates_async();
            }
            42 => dialogs::about(&self.window),
            24 => {
                self.exit_requested.set(true);
                unsafe {
                    PostMessageW(self.window.handle.hwnd().unwrap() as _, WM_NULL, 0, 0);
                }
            }
            _ => {}
        }
    }
    fn is_manager(&self) -> bool {
        self.tabs
            .try_borrow()
            .ok()
            .and_then(|tabs| tabs.get(self.active.get()).map(|tab| tab.manager))
            .unwrap_or(self.surface.screen.get() == Screen::Extensions)
    }
    fn refresh_extensions(&self) -> Result<(), String> {
        let engine = self.packages.borrow_mut().refresh()?;
        self.addons.replace(engine);
        self.refresh_rows();
        Ok(())
    }
    fn refresh_rows(&self) {
        let mut rows = self.packages.borrow().entries.clone();
        for e in &mut rows {
            if !e.status.starts_with("Inactive:") {
                e.status = "SilentFox reader".into()
            }
        }
        if let Ok(path) = std::env::current_exe() {
            if let Some(root) = path.parent() {
                rows.extend(packages::bundled_entries(root));
                rows.extend(webpackages::entries());
            }
        }
        self.panel.animate(
            self.window.handle.hwnd().unwrap() as _,
            &self.extension_rows.borrow(),
            &rows,
        );
        self.extension_rows.replace(rows);
    }
    fn update_extension_switches(&self) {
        self.panel.update_switches(
            &self.extension_rows.borrow(),
            self.installing.get(),
            private_window(),
        );
    }
    fn open_extensions(&self) {
        self.open_extensions_at("extensions");
    }
    fn open_extensions_at(&self, view: &str) {
        if self.busy.get() {
            return;
        }
        if let Err(error) = self.refresh_extensions() {
            dialogs::info(&self.window, "Extensions", &error);
        }
        let detail_key = view.strip_prefix("detail:");
        let section = if detail_key.is_some() {
            "extensions"
        } else {
            match view {
                "themes" | "recommendations" => view,
                _ => "extensions",
            }
        };
        let addr = if section == "extensions" {
            "about:addons".to_owned()
        } else {
            format!("about:addons#{section}")
        };
        let existing = self
            .tabs
            .borrow()
            .iter()
            .position(|t| t.internal == Some(internal_pages::InternalPage::Addons));
        if let Some(index) = existing {
            let web = self.tabs.borrow()[index].web.clone();
            if let Some(web) = web {
                let data = self.addons_state_json(section, None);
                let msg = if let Some(dk) = detail_key {
                    let dk_json = serde_json::to_string(dk).unwrap_or_else(|_| "\"\"".into());
                    format!(
                        r#"{{"type":"state","select_view":"extensions","select_detail":{dk_json},"data":{data}}}"#
                    )
                } else {
                    format!(
                        r#"{{"type":"state","select_view":"{section}","data":{data}}}"#
                    )
                };
                web.post_internal_state(&msg);
            }
            {
                let mut tabs = self.tabs.borrow_mut();
                tabs[index].button.set_text("Add-ons Manager");
                tabs[index].state.address = addr.clone();
                tabs[index].state.title = format!("Add-ons Manager — {}", browser_name());
            }
            if index == self.active.get() {
                self.address.set_text(&addr);
                self.window
                    .set_text(&format!("Add-ons Manager — {}", browser_name()));
            } else {
                self.select_tab(index);
            }
            return;
        }
        let index = match self.append_tab(Screen::Web) {
            Ok(index) => index,
            Err(error) => {
                self.message(&error.to_string());
                return;
            }
        };
        {
            let mut tabs = self.tabs.borrow_mut();
            let tab = &mut tabs[index];
            tab.internal = Some(internal_pages::InternalPage::Addons);
            tab.button.set_text("Add-ons Manager");
            tab.state.address = addr.clone();
            tab.state.title = format!("Add-ons Manager — {}", browser_name());
        }
        self.select_tab(index);
        self.address.set_text(&addr);
        self.window
            .set_text(&format!("Add-ons Manager — {}", browser_name()));
        self.queue_web_at(
            index,
            Destination::Internal(
                internal_pages::InternalPage::Addons,
                if detail_key.is_some() {
                    view.into()
                } else {
                    section.into()
                },
            ),
        );
    }
    fn preferences_state_json(&self, category: &str, toast: Option<&str>) -> String {
        let prefs = self.prefs.borrow();
        let update = self.update_status.borrow();
        internal_pages::preferences_state_json(
            &prefs,
            category,
            self.sleeping_tab_count(),
            &update,
            toast,
        )
    }
    fn addons_state_json(&self, view: &str, toast: Option<&str>) -> String {
        let prefs = self.prefs.borrow();
        let rows = self.extension_rows.borrow();
        let status = self.panel.status.borrow();
        internal_pages::addons_state_json(
            &prefs,
            &rows,
            view,
            &status,
            self.installing.get(),
            toast,
        )
    }
    fn render_internal_page(
        &self,
        page: internal_pages::InternalPage,
        section: &str,
        nonce: &str,
    ) -> String {
        match page {
            internal_pages::InternalPage::Preferences => {
                let prefs = self.prefs.borrow();
                let update = self.update_status.borrow();
                internal_pages::render_preferences_html(
                    nonce,
                    &prefs,
                    section,
                    self.sleeping_tab_count(),
                    &update,
                )
            }
            internal_pages::InternalPage::Addons => {
                let prefs = self.prefs.borrow();
                let rows = self.extension_rows.borrow();
                let status = self.panel.status.borrow();
                internal_pages::render_addons_html(
                    nonce,
                    &prefs,
                    &rows,
                    section,
                    &status,
                    self.installing.get(),
                )
            }
        }
    }
    pub(crate) fn push_internal_pages_state(&self) {
        let targets: Vec<(internal_pages::InternalPage, Rc<engine::Tab>)> = self
            .tabs
            .borrow()
            .iter()
            .filter_map(|t| Some((t.internal?, t.web.clone()?)))
            .collect();
        for (page, web) in targets {
            let data = match page {
                internal_pages::InternalPage::Preferences => {
                    self.preferences_state_json("general", None)
                }
                internal_pages::InternalPage::Addons => {
                    self.addons_state_json("extensions", None)
                }
            };
            let msg = format!(r#"{{"type":"state","data":{data}}}"#);
            web.post_internal_state(&msg);
        }
    }
    fn push_internal_toast(&self, tab_id: u64, message: &str) {
        let web = self
            .tabs
            .borrow()
            .iter()
            .find(|t| t.web.as_ref().is_some_and(|w| w.id == tab_id))
            .and_then(|t| t.web.clone());
        if let Some(web) = web {
            let payload = serde_json::json!({ "type": "toast", "message": message }).to_string();
            web.post_internal_state(&payload);
        }
    }
    fn focus_settings_updates(&self) {
        let targets: Vec<Rc<engine::Tab>> = self
            .tabs
            .borrow()
            .iter()
            .filter_map(|t| {
                (t.internal == Some(internal_pages::InternalPage::Preferences))
                    .then(|| t.web.clone())
                    .flatten()
            })
            .collect();
        let data = self.preferences_state_json("general", None);
        let msg = format!(
            r#"{{"type":"state","select_category":"general","focus_section":"updates","data":{data}}}"#
        );
        for web in targets {
            web.post_internal_state(&msg);
        }
    }
    fn check_for_updates_async(&self) {
        {
            let mut st = self.update_status.borrow_mut();
            if matches!(st.state.as_str(), "checking" | "downloading") {
                return;
            }
            st.state = "checking".into();
            st.progress = None;
            st.message = "Checking GitHub for the latest SilentFox release…".into();
        }
        self.push_internal_pages_state();
        let tx = self.update_tx.clone();
        let notice = self.notice.sender();
        std::thread::spawn(move || {
            let result = updater::check_latest();
            if tx.send(result).is_ok() {
                notice.notice();
            }
        });
    }
    fn handle_internal_message(&self, tab_id: u64, raw: &str) {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(raw) else {
            return;
        };
        let action = msg["action"].as_str().unwrap_or("");
        let payload = &msg["payload"];
        match action {
            "set_url_hash" => {
                let page = payload["page"].as_str().unwrap_or("");
                let hash = payload["hash"].as_str().unwrap_or("");
                let addr = if hash.is_empty() {
                    format!("about:{page}")
                } else {
                    format!("about:{page}#{hash}")
                };
                let found = self
                    .tabs
                    .borrow()
                    .iter()
                    .position(|t| t.web.as_ref().is_some_and(|w| w.id == tab_id));
                if let Some(i) = found {
                    self.tabs.borrow_mut()[i].state.address = addr.clone();
                    if i == self.active.get() {
                        self.address.set_text(&addr);
                    }
                }
            }
            "set_pref" => {
                let key = payload["key"].as_str().unwrap_or("");
                let val = &payload["value"];
                let mut restart_note: Option<&str> = None;
                let mut prune_history = false;
                self.edit_pref(|p| match key {
                    "restore_sessions" => if let Some(b) = val.as_bool() { p.restore_sessions = b; },
                    "open_links_in_tabs" => if let Some(b) = val.as_bool() { p.open_links_in_tabs = b; },
                    "warn_close_multiple_tabs" => if let Some(b) = val.as_bool() { p.warn_close_multiple_tabs = b; },
                    "bookmarks_bar_mode" => if let Some(n) = val.as_u64() { p.set_bookmarks_bar_mode(n as usize); },
                    "sleep_tabs" => if let Some(b) = val.as_bool() { p.sleep_tabs = b; },
                    "sleep_tabs_minutes" => if let Some(n) = val.as_u64() { p.sleep_tabs_minutes = (n as u32).clamp(1, 240); },
                    "appearance" => if let Some(n) = val.as_u64() { p.appearance = (n as usize).min(2); },
                    "toolbar_theme" => if let Some(n) = val.as_u64() { p.toolbar_theme = n as usize; },
                    "show_theme_banners" => if let Some(b) = val.as_bool() { p.show_theme_banners = b; },
                    "zoom" => if let Some(n) = val.as_u64() { p.zoom = (n as usize).min(personalize::ZOOMS.len() - 1); },
                    "ask_download_location" => if let Some(b) = val.as_bool() { p.ask_download_location = b; },
                    "auto_check_updates" => if let Some(b) = val.as_bool() { p.auto_check_updates = b; },
                    "smooth_scroll" => if let Some(b) = val.as_bool() { p.smooth_scroll = b; },
                    "pinch_zoom" => if let Some(b) = val.as_bool() { p.pinch_zoom = b; },
                    "swipe_navigation" => if let Some(b) = val.as_bool() { p.swipe_navigation = b; },
                    "rivatuner_compatibility" => if let Some(b) = val.as_bool() {
                        if p.rivatuner_compatibility != b { restart_note = Some("Restart SilentFox to apply RivaTuner compatibility."); }
                        p.rivatuner_compatibility = b;
                    },
                    "shortcut_rows" => if let Some(n) = val.as_u64() { p.shortcut_rows = (n as usize).min(1); },
                    "recent_tiles" => if let Some(b) = val.as_bool() { p.recent_tiles = b; },
                    "show_weather" => if let Some(b) = val.as_bool() { p.show_weather = b; },
                    "show_wallpaper" => if let Some(b) = val.as_bool() { p.show_wallpaper = b; },
                    "search" => if let Some(n) = val.as_u64() { p.search = (n as usize).min(3); },
                    "suggestions" => if let Some(b) = val.as_bool() { p.suggestions = b; },
                    "inline_completion" => if let Some(b) = val.as_bool() { p.inline_completion = b; },
                    "tracking" => if let Some(n) = val.as_u64() { p.tracking = (n as usize).min(2); },
                    "send_dnt" => if let Some(b) = val.as_bool() { p.send_dnt = b; },
                    "isolate_sites" => if let Some(b) = val.as_bool() {
                        if p.isolate_sites != b { restart_note = Some("Restart SilentFox to apply third-party cookie isolation."); }
                        p.isolate_sites = b;
                    },
                    "passwords" => if let Some(b) = val.as_bool() { p.passwords = b; },
                    "autofill" => if let Some(b) = val.as_bool() { p.autofill = b; },
                    "history_mode" => if let Some(n) = val.as_u64() {
                        p.history_mode = (n as usize).min(2);
                        if p.history_mode == 0 { p.remember_browsing_history = true; }
                    },
                    "history_retention" => if let Some(n) = val.as_u64() {
                        p.history_retention = (n as usize).min(4);
                        prune_history = true;
                    },
                    "https_only" => if let Some(b) = val.as_bool() { p.https_only = b; },
                    "secure_dns" => if let Some(n) = val.as_u64() {
                        let next = (n as usize).min(5);
                        if p.secure_dns != next { restart_note = Some("Restart SilentFox to apply Secure DNS to web tabs."); }
                        p.secure_dns = next;
                    },
                    "show_vpn_button" => if let Some(b) = val.as_bool() { p.show_vpn_button = b; },
                    _ => {}
                });
                if prune_history {
                    let days = self.prefs.borrow().retention_days();
                    if days > 0 {
                        if let Some(db) = &self.history_db {
                            let _ = history::prune_older_than_days(db, days);
                        }
                    }
                }
                if let Some(note) = restart_note {
                    self.push_internal_toast(tab_id, note);
                }
            }
            "set_permission" => {
                if let (Some(idx), Some(block)) = (
                    payload["index"].as_u64().map(|n| n as usize),
                    payload["block"].as_bool(),
                ) {
                    if idx < 4 {
                        self.edit_pref(|p| p.blocked_permissions[idx] = block);
                    }
                }
            }
            "set_home_url" => {
                let raw_url = payload["url"].as_str().unwrap_or("").trim();
                if raw_url.is_empty() {
                    self.edit_pref(|p| p.home_url = None);
                    self.push_internal_toast(tab_id, "Homepage reset to SilentFox Home.");
                } else if let Some(parsed) = crate::url_drop::parse(raw_url) {
                    self.edit_pref(|p| p.home_url = Some(parsed.to_string()));
                    self.push_internal_toast(tab_id, "Custom homepage saved.");
                } else {
                    self.push_internal_toast(tab_id, "Enter a valid https:// address.");
                }
            }
            "sleep_inactive_now" => {
                let n = self.sleep_inactive_tabs_now();
                let msg = if n == 0 {
                    "No idle background tabs needed sleep right now.".into()
                } else if n == 1 {
                    "Put 1 background tab to sleep.".into()
                } else {
                    format!("Put {n} background tabs to sleep.")
                };
                self.push_internal_toast(tab_id, &msg);
            }
            "open_addons" => {
                let view = payload["view"].as_str().unwrap_or("extensions");
                self.open_extensions_at(view);
            }
            "open_settings" => {
                let cat = payload["category"].as_str().unwrap_or("general");
                self.open_settings_at(cat);
            }
            "open_shortcuts" => shortcuts::settings(self),
            "open_about" => dialogs::about(&self.window),
            "customize_toolbar" => {
                let current = {
                    let p = self.prefs.borrow();
                    dialogs::ToolbarConfig {
                        show_home: p.show_home_button,
                        show_extensions: p.show_extensions_button,
                        show_vpn: p.show_vpn_button,
                        auto_hide_downloads: p.auto_hide_downloads_button,
                        bookmarks_mode: p.bookmarks_bar_mode,
                    }
                };
                if let Ok(updated) = dialogs::customize_toolbar(
                    &self.window,
                    current,
                    proxy_switch::available(),
                    |_| {},
                ) {
                    self.edit_pref(|p| {
                        p.show_home_button = updated.show_home;
                        p.show_extensions_button = updated.show_extensions;
                        p.show_vpn_button = updated.show_vpn;
                        p.auto_hide_downloads_button = updated.auto_hide_downloads;
                        p.set_bookmarks_bar_mode(updated.bookmarks_mode);
                    });
                    self.repaint_chrome();
                }
            }
            "import_browser_data" => self.import_bookmarks(),
            "clear_data" => self.clear_data(),
            "manage_site_data" => self.manage_site_data(),
            "saved_logins" => logins::show(self),
            "configure_clear_on_close" => {
                self.configure_clear_on_close();
                self.push_internal_pages_state();
            }
            "import_theme" => self.import_theme(),
            "browse_themes" => {
                self.open_catalog(silentfox::catalog::theme_search_url("dark"));
            }
            "browse_addons" => self.open_catalog(silentfox::catalog::home()),
            "search_amo" => {
                let q = payload["query"].as_str().unwrap_or("").trim();
                self.open_catalog(silentfox::catalog::search_url(q, 1));
            }
            "open_catalog_url" => {
                if let Some(u) = payload["url"].as_str().and_then(|s| Url::parse(s).ok()) {
                    self.open_catalog(u);
                }
            }
            "browse_downloads_dir" => {
                match backup::pick_downloads_folder(&self.window) {
                    Ok(Some(folder)) => {
                        self.edit_pref(|p| p.downloads_dir = Some(folder));
                        self.push_internal_toast(tab_id, "Downloads folder updated.");
                    }
                    Ok(None) => {}
                    Err(e) => self.push_internal_toast(tab_id, &e),
                }
            }
            "open_downloads_dir" => {
                let folder = self
                    .prefs
                    .borrow()
                    .downloads_dir
                    .clone()
                    .or_else(|| {
                        std::env::var_os("USERPROFILE").map(|u| {
                            std::path::PathBuf::from(u)
                                .join("Downloads")
                                .to_string_lossy()
                                .into_owned()
                        })
                    })
                    .unwrap_or_else(|| ".".into());
                let _ = std::process::Command::new("explorer").arg(folder).spawn();
            }
            "check_updates" => self.check_for_updates_async(),
            "open_releases" => {
                if let Ok(url) = Url::parse(updater::RELEASES_PAGE) {
                    self.open_link_tab(url, true);
                }
            }
            "install_update" => {
                let snapshot = self.update_status.borrow().clone();
                if snapshot.state == "downloading" {
                    return;
                }
                let Some(url) = snapshot.download_url.clone() else {
                    if let Ok(url) = Url::parse(updater::RELEASES_PAGE) {
                        self.open_link_tab(url, true);
                    }
                    return;
                };
                {
                    let mut st = self.update_status.borrow_mut();
                    st.state = "downloading".into();
                    st.progress = Some(0);
                    st.message = "Downloading SilentFox update…".into();
                }
                self.push_internal_pages_state();
                self.push_internal_toast(tab_id, "Downloading SilentFox update…");
                let tx = self.update_tx.clone();
                let notice = self.notice.sender();
                std::thread::spawn(move || {
                    let base = snapshot;
                    let result = updater::download_and_run_with_progress(&url, |pct| {
                        let mut progress_status = base.clone();
                        progress_status.state = "downloading".into();
                        progress_status.progress = pct;
                        progress_status.message = match pct {
                            Some(p) if p >= 100 => "Launching SilentFox installer…".into(),
                            Some(p) => format!("Downloading SilentFox update ({p}%)…"),
                            None => "Downloading SilentFox update…".into(),
                        };
                        if tx.send(progress_status).is_ok() {
                            notice.notice();
                        }
                    });
                    let final_status = match result {
                        Ok(msg) => updater::UpdateStatus {
                            state: "installed".into(),
                            progress: Some(100),
                            message: msg,
                            checked_at: Some(updater::local_time_label()),
                            ..base
                        },
                        Err(err) => updater::UpdateStatus {
                            state: "error".into(),
                            progress: None,
                            message: format!("Could not install update: {err}"),
                            checked_at: Some(updater::local_time_label()),
                            ..base
                        },
                    };
                    if tx.send(final_status).is_ok() {
                        notice.notice();
                    }
                });
            }
            "reset_privacy_stats" => {
                privacy_stats::reset();
                self.push_internal_pages_state();
                self.push_internal_toast(tab_id, "Privacy protection counter reset.");
            }
            "export_backup" => {
                if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
                    match backup::export_dialog(&self.window, &dir) {
                        Ok(Some(msg)) => self.push_internal_toast(tab_id, &msg),
                        Ok(None) => {}
                        Err(e) => dialogs::info(&self.window, "Export Backup", &e),
                    }
                }
            }
            "import_backup" => {
                if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
                    match backup::import_dialog(&self.window, &dir) {
                        Ok(Some((restored, count))) => {
                            theme::apply(&restored);
                            self.prefs.replace(restored);
                            if let Ok(marks) = bookmarks::read(&dir) {
                                let _ = self.show_bookmarks(marks);
                            }
                            self.repaint_chrome();
                            self.push_internal_pages_state();
                            self.push_internal_toast(
                                tab_id,
                                &format!("Restored {count} bookmarks and all settings!"),
                            );
                        }
                        Ok(None) => {}
                        Err(e) => dialogs::info(&self.window, "Import Backup", &e),
                    }
                }
            }
            "toggle_extension" => {
                let key = payload["key"].as_str().unwrap_or("");
                let row = self.extension_rows.borrow().iter().find(|r| r.key == key).cloned();
                if let Some(row) = row {
                    if row.key == "web:ubo" || row.key.starts_with("engine:") {
                        self.web_switch(
                            row.key.trim_start_matches("engine:").into(),
                            Some(!row.enabled),
                        );
                    } else {
                        let result = self.packages.borrow_mut().set_enabled(&row.key, !row.enabled);
                        self.package_result(result);
                    }
                }
            }
            "extension_options" => {
                let key = payload["key"].as_str().unwrap_or("");
                let row = self.extension_rows.borrow().iter().find(|r| r.key == key).cloned();
                if let Some(row) = row {
                    if let Some(page) = webpackages::options_page(&row) {
                        self.new_tab(Screen::Web);
                        self.queue_web(Destination::ExtensionOptions(page));
                    }
                }
            }
            "extension_amo" => {
                let key = payload["key"].as_str().unwrap_or("");
                let row = self.extension_rows.borrow().iter().find(|r| r.key == key).cloned();
                if let Some(row) = row {
                    self.finding_listing.set(true);
                    let id = if row.key == "web:ubo" {
                        webpackages::UBO.to_owned()
                    } else {
                        row.id
                    };
                    let tx = self.listing_tx.clone();
                    let n = self.notice.sender();
                    let addons = self.addons.borrow().clone();
                    std::thread::spawn(move || {
                        let result = silentfox::catalog::listing_for_id(&id, &addons);
                        if tx.send(result).is_ok() {
                            n.notice();
                        }
                    });
                }
            }
            "remove_extension" => {
                let key = payload["key"].as_str().unwrap_or("");
                let row = self.extension_rows.borrow().iter().find(|r| r.key == key).cloned();
                if let Some(row) = row {
                    self.remove_extension(&row);
                }
            }
            "set_private_addon" => {
                let key = payload["key"].as_str().unwrap_or("").to_owned();
                let allow = payload["allow"].as_bool().unwrap_or(false);
                if !key.is_empty() {
                    self.edit_pref(|p| {
                        p.private_addons.retain(|k| k != &key);
                        if allow {
                            p.private_addons.push(key.clone());
                        }
                    });
                    self.push_internal_toast(
                        tab_id,
                        if allow {
                            "Extension allowed in Private Windows."
                        } else {
                            "Extension restricted to regular windows."
                        },
                    );
                }
            }
            "select_theme" => {
                if let Some(idx) = payload["index"].as_u64() {
                    self.edit_pref(|p| p.toolbar_theme = idx as usize);
                }
            }
            "remove_theme_index" => {
                if let Some(idx) = payload["index"].as_u64().map(|n| n as usize) {
                    if idx >= 3
                        && dialogs::confirm(
                            &self.window,
                            "Remove theme",
                            "Remove this theme from SilentFox?",
                        )
                    {
                        self.edit_pref(|p| {
                            if p.toolbar_theme == idx {
                                p.remove_active_theme();
                            } else if let Some(pos) = idx.checked_sub(3) {
                                if let Some(old) = p.imported_theme.take() {
                                    p.theme_library.insert(0, old);
                                }
                                if pos < p.theme_library.len() {
                                    p.theme_library.remove(pos);
                                    if p.toolbar_theme > idx {
                                        p.toolbar_theme -= 1;
                                    }
                                }
                            }
                        });
                    }
                }
            }
            _ => {}
        }
    }
    fn web_switch(&self, id: String, on: Option<bool>) {
        if private_window() || self.installing.replace(true) {
            return;
        }
        self.update_extension_switches();
        let web = self.tabs.borrow().iter().find_map(|t| t.web.clone());
        let result = if let Some(web) = web {
            web.change_package(id, on, self.web_events.clone())
        } else {
            self.switch_job.replace(Some((id, on)));
            self.start_pending();
            Ok(())
        };
        if let Err(e) = result {
            self.installing.set(false);
            self.extension_status(&e)
        }
    }
    fn toggle_entry(&self, index: usize) {
        let row = self
            .extension_rows
            .borrow()
            .get(self.panel.first.get() + index)
            .cloned();
        let Some(row) = row else { return };
        if row.key == "web:ubo" || row.key.starts_with("engine:") {
            self.web_switch(
                row.key.trim_start_matches("engine:").into(),
                Some(!row.enabled),
            );
        } else {
            let result = self
                .packages
                .borrow_mut()
                .set_enabled(&row.key, !row.enabled);
            self.package_result(result);
        }
    }
    fn extension_menu(&self, index: usize) {
        let row = self
            .extension_rows
            .borrow()
            .get(self.panel.first.get() + index)
            .cloned();
        let Some(row) = row else { return };
        let settings = if private_window() {
            None
        } else {
            webpackages::options_page(&row)
        };
        let items = [
            (1, "Settings".into(), settings.is_some()),
            (
                2,
                "View on Firefox Add-ons".into(),
                !self.finding_listing.get(),
            ),
            (0, String::new(), false),
            (
                3,
                "Remove…".into(),
                !private_window() && !self.installing.get(),
            ),
        ];
        let choice = unsafe {
            chrome::menu(
                self.panel.more[index].handle.hwnd().unwrap() as _,
                self.window.handle.hwnd().unwrap() as _,
                &items,
            )
        };
        match choice {
            1 => {
                if let Some(page) = settings {
                    self.new_tab(Screen::Web);
                    self.queue_web(Destination::ExtensionOptions(page));
                }
            }
            2 => {
                self.finding_listing.set(true);
                let id = if row.key == "web:ubo" {
                    webpackages::UBO.to_owned()
                } else {
                    row.id
                };
                let tx = self.listing_tx.clone();
                let n = self.notice.sender();
                let addons = self.addons.borrow().clone();
                std::thread::spawn(move || {
                    let result = silentfox::catalog::listing_for_id(&id, &addons);
                    if tx.send(result).is_ok() {
                        n.notice()
                    }
                });
            }
            3 => self.remove_extension(&row),
            _ => {}
        }
    }
    fn remove_extension(&self, row: &packages::Entry) {
        if private_window() || self.installing.get() {
            return;
        }
        if !dialogs::confirm(
            &self.window,
            "Remove add-on",
            &format!("Remove {} from {}?", row.name, row.status),
        ) {
            return;
        }
        if row.key == "web:ubo" || row.key.starts_with("engine:") {
            self.web_switch(row.key.trim_start_matches("engine:").into(), None)
        } else {
            let result = self.packages.borrow_mut().change(&row.key, true);
            self.package_result(result);
        }
    }
    fn package_result(&self, result: Result<Addons, String>) {
        let count = self.extension_rows.borrow().len();
        match result {
            Ok(engine) => {
                self.addons.replace(engine);
                self.refresh_rows();
            }
            Err(error) => {
                self.panel.status.replace(error);
            }
        }
        self.repaint_addons(count);
    }
    fn repaint_addons(&self, previous_count: usize) {
        if previous_count == self.extension_rows.borrow().len() {
            self.update_extension_switches();
            self.redraw();
        } else {
            self.resize();
        }
    }

    fn proxy_action(&self, configure: bool) {
        let result = if configure {
            proxy_switch::configure(self)
        } else {
            proxy_switch::request(self)
        };
        if let Err(error) = result {
            dialogs::info(&self.window, "Browser proxy", &error.to_string());
        }
    }
}
struct BrowserWindow {
    app: Rc<Browser>,
    events: nwg::EventHandler,
    paint: nwg::RawEventHandler,
    native_page_paint: nwg::RawEventHandler,
    toolbar: nwg::RawEventHandler,
    edit_frame: nwg::RawEventHandler,
    addon_search_frame: nwg::RawEventHandler,
    addon_search_clip: nwg::RawEventHandler,
    drop_registration: Option<url_drop::Registration>,
}
impl Drop for BrowserWindow {
    fn drop(&mut self) {
        self.drop_registration.take();
        nwg::unbind_event_handler(&self.events);
        for handler in [
            &self.paint,
            &self.native_page_paint,
            &self.toolbar,
            &self.edit_frame,
            &self.addon_search_frame,
            &self.addon_search_clip,
        ] {
            let _ = nwg::unbind_raw_event_handler(handler);
        }
    }
}
fn create_window(source: Option<&Browser>) -> Result<BrowserWindow, nwg::NwgError> {
    create_window_with_prefs(source, None)
}
fn create_window_with_prefs(
    source: Option<&Browser>,
    initial_prefs: Option<Prefs>,
) -> Result<BrowserWindow, nwg::NwgError> {
    let app = Rc::new(Browser::new(source, initial_prefs)?);
    unsafe {
        tab_drag::register(&app);
        SetTimer(
            app.window.handle.hwnd().unwrap() as _,
            TAB_SLEEP_TIMER,
            TAB_SLEEP_CHECK_MS,
            None,
        );
    }
    let drop_registration = url_drop::register(&app);
    let addon_search_clip = nwg::bind_raw_event_handler(
        &app.panel.search_clip.handle,
        0x10005,
        |raw, msg, w, _| unsafe {
            match msg {
                WM_ERASEBKGND => {
                    let mut rect: RECT = zeroed();
                    GetClientRect(raw as _, &mut rect);
                    chrome::fill(w as isize, &rect, chrome::edit_background());
                    Some(1)
                }
                WM_CTLCOLOREDIT => Some(paint_edit(w as isize)),
                _ => None,
            }
        },
    )?;
    let addon_search_frame = nwg::bind_raw_event_handler(
        &app.panel.search_host.handle,
        0x10004,
        move |raw, msg, w, _| unsafe {
            use windows_sys::Win32::Graphics::Gdi::*;
            match msg {
                WM_ERASEBKGND => Some(1),
                WM_CTLCOLOREDIT => Some(paint_edit(w as isize)),
                WM_PAINT | WM_PRINTCLIENT => {
                    let hwnd = raw as isize;
                    let mut paint = zeroed();
                    let dc = if msg == WM_PAINT {
                        BeginPaint(hwnd, &mut paint)
                    } else {
                        w as isize
                    };
                    let mut rect = zeroed();
                    GetClientRect(hwnd, &mut rect);
                    let palette = theme::current();
                    chrome::fill(dc, &rect, palette.panel);
                    chrome::capsule(dc, 0, 0, rect.right, rect.bottom, chrome::edit_background());
                    chrome::rounded_stroke(
                        dc,
                        (0.5, 0.5, (rect.right - 1).max(1) as f32, (rect.bottom - 1).max(1) as f32),
                        rect.bottom as f32,
                        1.0,
                        theme::outline(palette.panel),
                        255,
                    );
                    if msg == WM_PAINT {
                        EndPaint(hwnd, &paint);
                    }
                    Some(0)
                }
                _ => None,
            }
        },
    )?;
    let a = app.clone();
    let edit_frame = nwg::bind_raw_event_handler(
        &app.address_host.handle,
        0x10003,
        move |_, msg, w, l| match msg {
            WM_ERASEBKGND => Some(1),
            WM_CTLCOLOREDIT => Some(unsafe {
                chrome::EditBackdrop::paint(
                    &mut a.address_brush.borrow_mut(),
                    l,
                    a.window.handle.hwnd().unwrap() as isize,
                    w as isize,
                    |dc, rect| {
                        chrome::address_surface(dc, l, rect);
                    },
                )
            }),
            _ => None,
        },
    )?;
    let a = app.clone();
    let repaint_pending = Cell::new(false);
    let last_artwork_frame = Cell::new(None);
    let minimized = Cell::new(false);
    let drag_pacer = window_drag::DragPacer::new();
    let last_max_rgn: Cell<Option<(i32, i32, i32, i32)>> = Cell::new(None);
    let toolbar =
        nwg::bind_raw_event_handler(&app.window.handle, 0x10002, move |raw, msg, w, l| {
            use windows_sys::Win32::{Graphics::Gdi::*, UI::Controls::DRAWITEMSTRUCT};
            unsafe {
                if let Some(result) = tab_drag::receive(&a, msg, w, l) {
                    return Some(result);
                }
                let finish_drag_ui = || {
                    theme::arm_animation(raw as _);
                    if private_window() && a.fullscreen.get().is_none() {
                        chrome::paint_private_outline(raw as _, private_border_width());
                    }
                    if let Some(web) = a.current_web() {
                        web.notify_position_changed();
                    }
                };
                let sync_maximized_region = || {
                    if IsZoomed(raw as _) != 0 && a.fullscreen.get().is_none() {
                        let mut wr: RECT = zeroed();
                        let mut monitor: MONITORINFO = zeroed();
                        monitor.cbSize = size_of::<MONITORINFO>() as u32;
                        if GetWindowRect(raw as _, &mut wr) != 0
                            && GetMonitorInfoW(
                                MonitorFromWindow(raw as _, MONITOR_DEFAULTTONEAREST),
                                &mut monitor,
                            ) != 0
                        {
                            let w_total = wr.right - wr.left;
                            let h_total = wr.bottom - wr.top;
                            let work = monitor.rcWork;
                            let rl = (work.left - wr.left).max(0);
                            let rt = (work.top - wr.top).max(0);
                            let rr = (work.right - wr.left).min(w_total);
                            let rb = (work.bottom - wr.top).min(h_total);
                            if rr > rl && rb > rt && (rl, rt, rr, rb) != (0, 0, w_total, h_total) {
                                if last_max_rgn.get() != Some((rl, rt, rr, rb)) {
                                    let rgn = CreateRectRgn(rl, rt, rr, rb);
                                    if rgn != 0 {
                                        if SetWindowRgn(raw as _, rgn, 1) == 0 {
                                            DeleteObject(rgn);
                                        } else {
                                            last_max_rgn.set(Some((rl, rt, rr, rb)));
                                        }
                                    }
                                }
                                return;
                            }
                        }
                    }
                    if IsZoomed(raw as _) == 0
                        && a.fullscreen.get().is_none()
                        && IsIconic(raw as _) == 0
                    {
                        let mut wr: RECT = zeroed();
                        if GetWindowRect(raw as _, &mut wr) != 0 {
                            let w_total = wr.right - wr.left;
                            let h_total = wr.bottom - wr.top;
                            if w_total > 0 && h_total > 0 {
                                if last_max_rgn.get() != Some((-1, -1, w_total, h_total)) {
                                    let rgn = CreateRoundRectRgn(0, 0, w_total + 1, h_total + 1, 20, 20);
                                    if rgn != 0 {
                                        if SetWindowRgn(raw as _, rgn, 1) == 0 {
                                            DeleteObject(rgn);
                                        } else {
                                            last_max_rgn.set(Some((-1, -1, w_total, h_total)));
                                        }
                                    }
                                }
                                return;
                            }
                        }
                    }
                    if last_max_rgn.take().is_some() {
                        SetWindowRgn(raw as _, 0, 1);
                    }
                };
                match msg {
                    WM_TIMER if w == window_drag::FLUSH_TIMER => {
                        drag_pacer.on_flush_timer(raw as _);
                        Some(0)
                    }
                    WM_TIMER if w == manager::SWITCH_TIMER => {
                        a.panel.tick(raw as _);
                        Some(0)
                    }
                    WM_TIMER if w == WEB_HANDOFF_TIMER => {
                        a.finish_web_handoff();
                        Some(0)
                    }
                    WM_TIMER if w == VIDEO_FOCUS_TIMER => {
                        if !drag_pacer.is_active() {
                            a.probe_video_focus();
                        }
                        Some(0)
                    }
                    WM_TIMER if w == TAB_SLEEP_TIMER => {
                        a.sleep_idle_tabs();
                        Some(0)
                    }
                    WM_TIMER if w == STARTUP_UPDATE_TIMER => {
                        KillTimer(raw as _, STARTUP_UPDATE_TIMER);
                        if a.prefs.borrow().auto_check_updates && !private_window() {
                            a.check_for_updates_async();
                        }
                        Some(0)
                    }
                    WM_TIMER if w == WARM_TAB_TIMER => {
                        KillTimer(raw as _, WARM_TAB_TIMER);
                        a.warm_web.borrow_mut().take();
                        if a.tabs.borrow().iter().all(|tab| tab.web.is_none()) {
                            a.shared_runtime.borrow_mut().take();
                        }
                        Some(0)
                    }
                    WM_TIMER if w == motion::TAB_TIMER => {
                        a.tab_motion.borrow_mut().tick(raw as _);
                        Some(0)
                    }
                    autocomplete::ACCEPT => {
                        a.enter(false);
                        Some(0)
                    }
                    autocomplete::ROW_MENU => {
                        a.open_suggestion_menu();
                        Some(0)
                    }
                    WM_TIMER if w == theme::ARTWORK_TIMER => {
                        if drag_pacer.is_active() {
                            return Some(0);
                        }
                        let hwnd = raw as isize;
                        let stamp = theme::animation_stamp();
                        if stamp.is_none() || IsIconic(hwnd) != 0 || IsWindowVisible(hwnd) == 0 {
                            KillTimer(hwnd, theme::ARTWORK_TIMER);
                        } else {
                            if last_artwork_frame.replace(stamp) != stamp {
                                a.address_brush.borrow_mut().take();
                                let mut rect: RECT = zeroed();
                                GetClientRect(hwnd, &mut rect);
                                rect.bottom = rect.bottom.min(theme::toolbar_bottom(hwnd));
                                RedrawWindow(
                                    hwnd,
                                    &rect,
                                    0,
                                    RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
                                );
                            }
                            theme::arm_animation(hwnd);
                        }
                        Some(0)
                    }
                    url_drop::DROPPED_URL => {
                        let pending = a.dropped_url.borrow_mut().take();
                        if let Some((target, url)) = pending {
                            a.drop_url(target, url);
                        }
                        Some(0)
                    }
                    WM_ERASEBKGND => Some(1),
                    WM_PAINT => {
                        let mut paint = zeroed();
                        let dc = BeginPaint(raw as _, &mut paint);
                        if dc != 0 {
                            a.paint_frame(raw as _, dc, Some(paint.rcPaint));
                            EndPaint(raw as _, &paint);
                        }
                        Some(0)
                    }
                    WM_PRINTCLIENT => {
                        a.paint_frame(raw as _, w as _, None);
                        Some(0)
                    }
                    WM_NCCALCSIZE if a.fullscreen.get().is_some() => Some(0),
                    WM_NCHITTEST if a.fullscreen.get().is_some() => Some(HTCLIENT as isize),
                    WM_NCHITTEST => {
                        let point = windows_sys::Win32::Foundation::POINT {
                            x: l as i16 as i32,
                            y: (l >> 16) as i16 as i32,
                        };
                        let mut client = point;
                        ScreenToClient(raw as _, &mut client);
                        let mut tab = zeroed();
                        GetWindowRect(a.new_tab.handle.hwnd().unwrap() as isize, &mut tab);
                        if point.y < tab.bottom + 4
                            && ChildWindowFromPointEx(raw as _, client, CWP_SKIPINVISIBLE)
                                != raw as isize
                        {
                            return Some(HTCLIENT as isize);
                        }
                        let mut outer: RECT = zeroed();
                        GetWindowRect(raw as _, &mut outer);
                        if IsZoomed(raw as _) == 0 {
                            let grip = GetSystemMetrics(SM_CXSIZEFRAME).max(5);
                            let left = point.x < outer.left + grip;
                            let right = point.x >= outer.right - grip;
                            let top = point.y < outer.top + grip;
                            let bottom = point.y >= outer.bottom - grip;
                            let resize = match (left, right, top, bottom) {
                                (true, _, true, _) => HTTOPLEFT,
                                (_, true, true, _) => HTTOPRIGHT,
                                (true, _, _, true) => HTBOTTOMLEFT,
                                (_, true, _, true) => HTBOTTOMRIGHT,
                                (true, _, _, _) => HTLEFT,
                                (_, true, _, _) => HTRIGHT,
                                (_, _, true, _) => HTTOP,
                                (_, _, _, true) => HTBOTTOM,
                                _ => HTCLIENT,
                            };
                            if resize != HTCLIENT {
                                return Some(resize as isize);
                            }
                        }
                        if point.y < tab.bottom + 4 {
                            return Some(HTCAPTION as isize);
                        }
                        Some(HTCLIENT as isize)
                    }
                    WM_NCLBUTTONDBLCLK if w == HTCAPTION as usize => {
                        a.maximize_restore();
                        Some(0)
                    }
                    WM_SETTEXT | WM_SETICON => {
                        // Keep WS_CAPTION for native Aero Snap, but hide it briefly during
                        // DefWindowProcW so Windows never paints a classic title bar over tabs.
                        let style = GetWindowLongW(raw as _, GWL_STYLE);
                        if style & WS_CAPTION as i32 != 0 {
                            SetWindowLongW(raw as _, GWL_STYLE, style & !(WS_CAPTION as i32));
                            let res = DefWindowProcW(raw as _, msg, w, l);
                            SetWindowLongW(raw as _, GWL_STYLE, style);
                            Some(res)
                        } else {
                            None
                        }
                    }
                    WM_NCACTIVATE => Some(DefWindowProcW(raw as _, msg, w, -1)),
                    WM_NCPAINT if private_window() && a.fullscreen.get().is_none() => {
                        if !drag_pacer.is_moving() {
                            chrome::paint_private_outline(raw as _, private_border_width());
                        }
                        Some(0)
                    }
                    WM_NCPAINT => Some(0),
                    WM_NCCALCSIZE if IsIconic(raw as _) == 0 && w != 0 && l != 0 => {
                        // Match Firefox on Windows 10: keep the full client area while clamping
                        // maximized bounds to the monitor work area so native Aero Snap never
                        // clips the custom titlebar off-screen.
                        let bounds = &mut *(l as *mut RECT);
                        if IsZoomed(raw as _) != 0 {
                            let mut monitor: MONITORINFO = zeroed();
                            monitor.cbSize = size_of::<MONITORINFO>() as u32;
                            if GetMonitorInfoW(
                                MonitorFromRect(bounds, MONITOR_DEFAULTTONEAREST),
                                &mut monitor,
                            ) != 0
                            {
                                let work = monitor.rcWork;
                                bounds.left = bounds.left.max(work.left);
                                bounds.top = bounds.top.max(work.top);
                                bounds.right = bounds.right.min(work.right);
                                bounds.bottom = bounds.bottom.min(work.bottom);
                            }
                        } else if private_window() {
                            let width = private_border_width();
                            if bounds.right - bounds.left > 2 * width
                                && bounds.bottom - bounds.top > 2 * width
                            {
                                InflateRect(bounds, -width, -width);
                            }
                        }
                        Some(0)
                    }
                    WM_NCCALCSIZE if IsIconic(raw as _) == 0 => Some(0),
                    WM_GETMINMAXINFO => {
                        let info = &mut *(l as *mut MINMAXINFO);
                        DefWindowProcW(raw as isize, msg, w, l);
                        use windows_sys::Win32::Graphics::Gdi::*;
                        let mut monitor: MONITORINFO = zeroed();
                        monitor.cbSize = size_of::<MONITORINFO>() as u32;
                        if a.fullscreen.get().is_none()
                            && GetMonitorInfoW(
                                MonitorFromWindow(raw as _, MONITOR_DEFAULTTONEAREST),
                                &mut monitor,
                            ) != 0
                        {
                            let work = monitor.rcWork;
                            info.ptMaxPosition.x = work.left - monitor.rcMonitor.left;
                            info.ptMaxPosition.y = work.top - monitor.rcMonitor.top;
                            info.ptMaxSize.x = work.right - work.left;
                            info.ptMaxSize.y = work.bottom - work.top;
                        }
                        info.ptMinTrackSize.x = 400;
                        info.ptMinTrackSize.y = 230;
                        Some(0)
                    }
                    WM_CONTEXTMENU
                        if a.tab_context(w as isize, l)
                            || a.bookmark_toolbar_context(w as isize, l)
                            || a.toolbar_context(w as isize, l) =>
                    {
                        Some(0)
                    }
                    WM_LBUTTONDOWN => {
                        let point = windows_sys::Win32::Foundation::POINT {
                            x: l as i16 as i32,
                            y: (l >> 16) as i16 as i32,
                        };
                        if PtInRect(&a.address_pill_bounds(raw as _), point) != 0 {
                            a.address.set_focus();
                            return Some(0);
                        }
                        None
                    }
                    WM_CTLCOLOREDIT if a.surface.filter.handle.hwnd() == Some(l as _) => {
                        Some(chrome::settings_edit_color(w as isize))
                    }
                    WM_CTLCOLOREDIT => Some(paint_edit(w as isize)),
                    WM_ENTERSIZEMOVE => {
                        KillTimer(raw as _, theme::ARTWORK_TIMER);
                        drag_pacer.on_enter(raw as _);
                        None
                    }
                    WM_EXITSIZEMOVE => {
                        drag_pacer.on_exit(raw as _);
                        sync_maximized_region();
                        finish_drag_ui();
                        None
                    }
                    WM_WINDOWPOSCHANGING if drag_pacer.is_active() && l != 0 => {
                        let pos = &mut *(l as *mut WINDOWPOS);
                        drag_pacer.on_pos_changing(raw as _, pos).then_some(0)
                    }
                    WM_WINDOWPOSCHANGED if drag_pacer.is_active() => {
                        drag_pacer.on_pos_changed(raw as _);
                        None
                    }
                    WM_ACTIVATE | WM_SIZE | WM_SHOWWINDOW => {
                        let returned = match msg {
                            WM_ACTIVATE => {
                                if w as u16 == WA_INACTIVE as u16 {
                                    if let Some(completion) = &a.completion {
                                        completion.hide();
                                    }
                                } else if w as u16 == WA_ACTIVE as u16 {
                                    engine::drain_middle_button();
                                }
                                a.address_brush.borrow_mut().take();
                                RedrawWindow(
                                    raw as _,
                                    ptr::null(),
                                    0,
                                    RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
                                );
                                (w as u16) != WA_INACTIVE as u16 && (w >> 16) == 0
                            }
                            WM_SIZE if w == SIZE_MINIMIZED as usize => {
                                minimized.set(true);
                                if let Ok(tabs) = a.tabs.try_borrow() {
                                    if let Some(web) =
                                        tabs.get(a.active.get()).and_then(|t| t.web.clone())
                                    {
                                        drop(tabs);
                                        web.visible(false);
                                    }
                                }
                                false
                            }
                            WM_SIZE => {
                                sync_maximized_region();
                                minimized.replace(false)
                            }
                            _ => {
                                if w != 0 {
                                    sync_maximized_region();
                                }
                                w != 0
                            }
                        };
                        // Wait for activation and restore messages to finish before touching the controller.
                        if returned && !repaint_pending.get() {
                            theme::arm_animation(raw as _);
                            repaint_pending
                                .set(PostMessageW(raw as _, WM_REPAINT_RETURNED_WINDOW, 0, 0) != 0);
                        }
                        None
                    }
                    WM_CONFIRM_HTTP => {
                        let prompt = a.pending_http_prompts.borrow_mut().pop_front();
                        if let Some((id, navigation, address)) = prompt {
                            a.confirm_http(id, navigation, address);
                        }
                        Some(0)
                    }
                    WM_SHORTCUT_ACTION => {
                        if let Some((action, _, _)) = shortcuts::ACTIONS.iter().find(|(action, _, _)| *action as usize == w) {
                            a.keyboard_action(*action);
                        }
                        Some(0)
                    }
                    WM_REPAINT_RETURNED_WINDOW => {
                        repaint_pending.set(false);
                        if IsWindowVisible(raw as _) != 0 && IsIconic(raw as _) == 0 {
                            if a.is_manager() {
                                a.refresh_rows();
                                a.resize();
                            }
                            if let Some(web) = a.current_web() {
                                web.restore_surface(a.canvas.handle.hwnd().unwrap() as _);
                            }
                            RedrawWindow(
                                raw as _,
                                ptr::null(),
                                0,
                                RDW_INVALIDATE | RDW_ALLCHILDREN,
                            );
                        }
                        Some(0)
                    }
                    WM_MEASUREITEM if chrome::measure_menu(l) => Some(1),
                    WM_DRAWITEM if l != 0 => {
                        let item = &*(l as *const DRAWITEMSTRUCT);
                        if chrome::draw_menu(item) {
                            return Some(1);
                        }
                        let home_background = |dc, rect| {
                            a.surface.paint_home_behind(item.hwndItem, dc, rect);
                        };
                        if a.panel
                            .more
                            .iter()
                            .any(|b| b.handle.hwnd().unwrap() as isize == item.hwndItem)
                        {
                            chrome::draw(item, chrome::Face::More);
                            return Some(1);
                        }
                        for (index, b) in a
                            .surface
                            .tiles
                            .borrow()
                            .iter()
                            .chain([&a.surface.add])
                            .enumerate()
                        {
                            if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                let text = b.text();
                                let tile = if b.handle == a.surface.add.handle {
                                    None
                                } else {
                                    a.tiles().get(index).cloned()
                                };
                                a.home_data.with_icon(
                                    tile.as_ref().map_or("", |tile| tile.url.as_str()),
                                    |icon| {
                                        chrome::draw_home(
                                            item,
                                            chrome::Face::Tile(&text, icon),
                                            home_background,
                                        );
                                    },
                                );
                                return Some(1);
                            }
                        }
                        if a.surface.weather.handle.hwnd().unwrap() as isize == item.hwndItem {
                            chrome::draw_home(
                                item,
                                chrome::Face::Weather(&a.surface.weather.text()),
                                home_background,
                            );
                            return Some(1);
                        }
                        if a.surface.customize.handle.hwnd().unwrap() as isize == item.hwndItem {
                            chrome::draw_home(item, chrome::Face::Customize, home_background);
                            return Some(1);
                        }
                        for (i, b) in a.surface.categories.iter().enumerate() {
                            if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                chrome::draw(
                                    item,
                                    chrome::Face::Category(
                                        &b.text(),
                                        a.surface.category.get() == i
                                            && a.surface.filter.text().is_empty(),
                                    ),
                                );
                                return Some(1);
                            }
                        }
                        for (index, b) in a.surface.fields.iter().enumerate() {
                            if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                let text = b.text();
                                let face = if index == personalize::SHORTCUT_SETTINGS {
                                    chrome::Face::SettingsAction(&text)
                                } else {
                                    chrome::Face::Preference(&text)
                                };
                                chrome::draw(item, face);
                                return Some(1);
                            }
                        }
                        let b = &a.surface.import;
                        if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                            chrome::draw(item, chrome::Face::SettingsAction(&b.text()));
                            return Some(1);
                        }
                        let add_label = a.panel.add.text();
                        for (b, face) in [
                            (
                                &a.proxy_button,
                                chrome::Face::Vpn(silentfox::proxy::enabled()),
                            ),
                            (&a.panel.add, chrome::Face::Action(&add_label)),
                            (
                                &a.panel.submit,
                                if a.surface.screen.get() == Screen::Extensions {
                                    chrome::Face::Glyph("🔍")
                                } else {
                                    chrome::Face::CenteredAction("Search")
                                },
                            ),
                            (
                                &a.panel.installed,
                                chrome::Face::AddonCategory("Extensions", true),
                            ),
                            (
                                &a.panel.browse,
                                chrome::Face::AddonCategory("Browse extensions", false),
                            ),
                            (
                                &a.panel.themes,
                                chrome::Face::AddonCategory("Themes", false),
                            ),
                            (&a.panel.previous, chrome::Face::Glyph("←")),
                            (&a.panel.next, chrome::Face::Glyph("→")),
                            (&a.find_bar.prev, chrome::Face::Glyph("▲")),
                            (&a.find_bar.next, chrome::Face::Glyph("▼")),
                            (
                                &a.find_bar.match_case,
                                chrome::Face::PillToggle(
                                    "Match case",
                                    a.find_bar.case_sensitive.get(),
                                ),
                            ),
                            (
                                &a.find_bar.whole_word,
                                chrome::Face::PillToggle(
                                    "Whole words",
                                    a.find_bar.whole_words.get(),
                                ),
                            ),
                            (
                                &a.find_bar.highlight,
                                chrome::Face::PillToggle(
                                    "Highlight all",
                                    a.find_bar.highlight_all.get(),
                                ),
                            ),
                            (&a.find_bar.close, chrome::Face::Glyph("✕")),
                        ] {
                            if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                chrome::draw(item, face);
                                return Some(1);
                            }
                        }
                        if let Some(i) = a
                            .panel
                            .switches
                            .iter()
                            .position(|b| b.handle.hwnd().unwrap() as isize == item.hwndItem)
                        {
                            if let Ok(rows) = a.extension_rows.try_borrow() {
                                if let Some(row) = rows.get(a.panel.first.get() + i) {
                                    chrome::draw_switch(item, a.panel.slide_position(row));
                                }
                            }
                            return Some(1);
                        }
                        if let Some(pin_idx) = a
                            .pinned_buttons
                            .iter()
                            .position(|b| b.handle.hwnd().unwrap() as isize == item.hwndItem)
                        {
                            let icons = a.pinned_icons.try_borrow().ok();
                            let icon = icons.as_ref().and_then(|arr| arr[pin_idx].as_ref());
                            chrome::draw(item, chrome::Face::ToolbarIcon(icon));
                            return Some(1);
                        }
                        for (b, g) in [
                            (&a.back, "←"),
                            (&a.forward, "→"),
                            (&a.reload, if a.reload_is_stop.get() { "×" } else { "↻" }),
                            (&a.home, "⌂"),
                            (
                                &a.downloads_button,
                                if a.downloads.active_count() > 0 || a.downloads.has_attention() {
                                    "⭳"
                                } else {
                                    "↓"
                                },
                            ),
                            (&a.extensions, "⊞"),
                            (&a.menu, "☰"),
                        ] {
                            if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                let navigation = [&a.back, &a.forward, &a.reload]
                                    .iter().any(|control| control.handle == b.handle);
                                chrome::draw(item, if navigation { chrome::Face::Navigation(g) } else { chrome::Face::Glyph(g) });
                                return Some(1);
                            }
                        }
                        for (b, face) in [
                            (&a.new_tab, chrome::Face::NewTab),
                            (&a.minimize, chrome::Face::Caption("−", false)),
                            (
                                &a.maximize,
                                chrome::Face::Caption(
                                    if a.fullscreen.get().is_some() || IsZoomed(raw as isize) != 0 {
                                        "❐"
                                    } else {
                                        "□"
                                    },
                                    false,
                                ),
                            ),
                            (&a.quit, chrome::Face::Caption("×", true)),
                            (&a.go, chrome::Face::FieldGlyph("→")),
                            (&a.translate, chrome::Face::FieldGlyph("文")),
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
                                    a.saved.try_borrow().is_ok_and(|entries| {
                                        entries.iter().any(|b| b.url == u.as_str())
                                    })
                                });
                            chrome::draw(
                                item,
                                chrome::Face::FieldGlyph(if marked { "★" } else { "☆" }),
                            );
                            return Some(1);
                        }
                        if let Ok(entries) = a.bookmarks.try_borrow() {
                            for (url, b) in entries.iter() {
                                if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                    a.home_data.with_icon(url.as_str(), |icon| {
                                        chrome::draw(item, chrome::Face::Bookmark(&b.text(), icon));
                                    });
                                    return Some(1);
                                }
                            }
                        }
                        if let Ok(folders) = a.bookmark_folders.try_borrow() {
                            for (_, b) in folders.iter() {
                                if b.handle.hwnd().unwrap() as isize == item.hwndItem {
                                    chrome::draw(item, chrome::Face::BookmarkFolder(&b.text()));
                                    return Some(1);
                                }
                            }
                        }
                        if let Ok(tabs) = a.tabs.try_borrow() {
                            for (i, t) in tabs.iter().enumerate() {
                                let active = i == a.active.get();
                                if t.close.handle.hwnd().unwrap() as isize == item.hwndItem {
                                    chrome::draw(
                                        item,
                                        chrome::Face::CloseTab(
                                            active,
                                            t.button.handle.hwnd().unwrap() as isize,
                                        ),
                                    );
                                    return Some(1);
                                }
                                if t.button.handle.hwnd().unwrap() as isize == item.hwndItem {
                                    let favicon = t.web.as_ref().and_then(|web| web.favicon());
                                    let audio = t.web.as_ref().and_then(|web| web.audio_indicator());
                                    let sleeping = !active
                                        && t.web.as_ref().is_some_and(|web| web.is_suspended());
                                    let raw_title = t.button.text();
                                    let display_title = if sleeping {
                                        format!("☾ {raw_title}")
                                    } else {
                                        raw_title
                                    };
                                    chrome::draw(
                                        item,
                                        chrome::Face::Tab(
                                            &display_title,
                                            active,
                                            t.close.handle.hwnd().unwrap() as isize,
                                            favicon.as_deref(),
                                            audio,
                                        ),
                                    );
                                    return Some(1);
                                }
                            }
                        }
                        if let Ok(motion) = a.tab_motion.try_borrow() {
                            if let Some(face) = motion.retired_face(item.hwndItem) {
                                chrome::draw(item, face);
                                return Some(1);
                            }
                        }
                        None
                    }
                    _ => None,
                }
            }
        })?;
    let a = app.clone();
    let native_page_paint = nwg::bind_raw_event_handler(
        &app.surface.native_page.handle,
        0x10006,
        move |raw, msg, w, l| match msg {
            WM_PAINT if a.surface.screen.get() == Screen::Extensions => {
                unsafe {
                    a.panel
                        .paint(raw as isize, a.window.size().0, &a.extension_rows.borrow())
                };
                Some(0)
            }
            WM_PAINT => {
                unsafe { a.surface.paint(raw as isize, a.window.size().0) };
                Some(0)
            }
            WM_ERASEBKGND => Some(1),
            WM_COMMAND | WM_DRAWITEM | WM_CTLCOLOREDIT => {
                Some(unsafe { SendMessageW(a.window.handle.hwnd().unwrap() as isize, msg, w, l) })
            }
            WM_LBUTTONDOWN if a.surface.screen.get() == Screen::Settings => {
                let point = windows_sys::Win32::Foundation::POINT {
                    x: l as i16 as i32,
                    y: (l >> 16) as i16 as i32,
                };
                unsafe {
                    a.surface
                        .focus_search_at(raw as isize, a.window.size().0, point)
                }
                .then_some(0)
            }
            WM_MOUSEWHEEL if a.surface.screen.get() == Screen::Extensions => {
                a.panel.shift(((w >> 16) as i16) < 0);
                a.resize();
                a.redraw();
                Some(0)
            }
            _ => None,
        },
    )?;
    let a = app.clone();
    let loading_since = Cell::new(None);
    let paint = nwg::bind_raw_event_handler(&app.canvas.handle, 0x10001, move |raw, msg, w, _| {
        let hwnd = raw as isize;
        match msg {
            WM_PAINT => {
                if a.surface.screen.get() != Screen::Web {
                    unsafe {
                        scrollbar::set_enabled(hwnd, false);
                        windows_sys::Win32::Graphics::Gdi::ValidateRect(hwnd, ptr::null());
                    }
                    return Some(0);
                }
                if a.has_presented_web() {
                    let palette = theme::current();
                    unsafe {
                        scrollbar::set_enabled(hwnd, false);
                        let mut ps: windows_sys::Win32::Graphics::Gdi::PAINTSTRUCT = zeroed();
                        let dc = windows_sys::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
                        if dc != 0 {
                            chrome::fill(dc, &ps.rcPaint, palette.panel);
                            windows_sys::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
                        }
                    }
                    return Some(0);
                }
                let loading = a.displays_loader();
                unsafe { scrollbar::set_enabled(hwnd, false); }
                if let Ok(mut v) = a.view.try_borrow_mut() {
                    let elapsed_ms = if loading {
                        let since = loading_since.get().unwrap_or_else(|| {
                            let now = Instant::now();
                            if motion::enabled() {
                                unsafe {
                                    if SetTimer(hwnd, LOADING_TIMER, view::LOADING_STEP_MS, None) != 0 {
                                        loading_since.set(Some(now));
                                    }
                                }
                            } else {
                                loading_since.set(Some(now));
                            }
                            now
                        });
                        since.elapsed().as_millis() as u64
                    } else {
                        0
                    };
                    let palette = theme::current();
                    unsafe {
                        let mut ps: windows_sys::Win32::Graphics::Gdi::PAINTSTRUCT = zeroed();
                        let dc = windows_sys::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
                        v.paint(hwnd, dc, ps.rcPaint, palette, elapsed_ms);
                        windows_sys::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
                    }
                    return Some(0);
                }
                None
            }
            WM_TIMER if w == LOADING_TIMER => {
                unsafe {
                    if a.displays_loader() && motion::enabled() {
                        InvalidateRect(hwnd, &view::loading_area(hwnd), 0);
                    } else {
                        KillTimer(hwnd, LOADING_TIMER);
                        loading_since.set(None);
                    }
                }
                Some(0)
            }
            WM_ERASEBKGND => Some(1),
            _ => None,
        }
    })?;
    let a = app.clone();
    let events = nwg::bind_event_handler(
        &app.address_host.handle,
        &app.window.handle,
        move |event, _, handle| {
            use nwg::Event::*;
            match event {
                OnWindowClose if handle == a.window => {
                    a.save_window_state();
                    a.stop_video();
                    a.closing.set(true);
                    unsafe {
                        PostMessageW(a.window.handle.hwnd().unwrap() as _, WM_NULL, 0, 0);
                    }
                }
                OnResize | OnWindowMaximize if handle == a.window => a.resize(),
                OnNotice if handle == a.notice => a.arrived(),

                OnButtonClick if handle == a.go => a.enter(false),
                OnButtonClick if handle == a.forward => a.history_step(1),
                OnButtonClick if handle == a.reload => a.reload_or_stop(),
                OnButtonClick if handle == a.new_tab => a.add_tab(),
                OnKeyEnter if handle == a.address => a.enter(false),
                OnButtonClick if handle == a.menu => a.open_menu(),
                OnButtonClick if handle == a.star => a.toggle_bookmark(),
                OnButtonClick if handle == a.translate => a.translate_page(),
                OnButtonClick if handle == a.downloads_button => a.toggle_downloads_popup(),
                OnButtonClick if handle == a.extensions => a.toggle_extensions_popup(),
                OnButtonClick if a.pinned_buttons.iter().any(|b| b.handle == handle) => {
                    a.click_pinned_extension(handle)
                }
                OnButtonClick if handle == a.find_bar.close => a.close_find_bar(),
                OnButtonClick if handle == a.find_bar.next => {
                    if let Some(web) = a.current_web() {
                        let _ = web.find_next();
                    }
                    a.find_bar.input.set_focus();
                }
                OnButtonClick if handle == a.find_bar.prev => {
                    if let Some(web) = a.current_web() {
                        let _ = web.find_previous();
                    }
                    a.find_bar.input.set_focus();
                }
                OnButtonClick if handle == a.find_bar.match_case => {
                    a.find_bar
                        .case_sensitive
                        .set(!a.find_bar.case_sensitive.get());
                    a.run_find();
                    a.find_bar.input.set_focus();
                    unsafe {
                        if let Some(h) = a.find_bar.match_case.handle.hwnd() {
                            InvalidateRect(h as _, ptr::null(), 0);
                        }
                    }
                    a.redraw();
                }
                OnButtonClick if handle == a.find_bar.whole_word => {
                    a.find_bar
                        .whole_words
                        .set(!a.find_bar.whole_words.get());
                    a.run_find();
                    a.find_bar.input.set_focus();
                    unsafe {
                        if let Some(h) = a.find_bar.whole_word.handle.hwnd() {
                            InvalidateRect(h as _, ptr::null(), 0);
                        }
                    }
                    a.redraw();
                }
                OnButtonClick if handle == a.find_bar.highlight => {
                    a.find_bar
                        .highlight_all
                        .set(!a.find_bar.highlight_all.get());
                    a.run_find();
                    a.find_bar.input.set_focus();
                    unsafe {
                        if let Some(h) = a.find_bar.highlight.handle.hwnd() {
                            InvalidateRect(h as _, ptr::null(), 0);
                        }
                    }
                    a.redraw();
                }
                OnTextInput if handle == a.find_bar.input => a.run_find(),
                OnButtonClick if handle == a.proxy_button => a.proxy_action(false),
                OnButtonClick if handle == a.panel.submit => a.search_catalog(),
                OnButtonClick if handle == a.panel.add => {}
                OnButtonClick if handle == a.panel.installed => a.open_extensions(),
                OnButtonClick if handle == a.panel.themes => a.open_theme_settings(),
                OnButtonClick if handle == a.panel.browse => {
                    a.open_catalog(silentfox::catalog::home())
                }
                OnButtonClick if handle == a.panel.previous || handle == a.panel.next => {
                    a.panel.shift(handle == a.panel.next);
                    a.resize();
                    a.redraw();
                }
                OnButtonClick if handle == a.home => {
                    let home = a
                        .prefs
                        .borrow()
                        .home_url
                        .as_deref()
                        .and_then(url_drop::parse);
                    if let Some(url) = home {
                        a.navigate(url, None, false);
                    } else if !a.address.text().is_empty() {
                        a.add_tab()
                    }
                }
                OnButtonClick if handle == a.minimize => unsafe {
                    ShowWindow(a.window.handle.hwnd().unwrap() as isize, SW_MINIMIZE);
                },
                OnButtonClick if handle == a.maximize => a.maximize_restore(),
                OnButtonClick if handle == a.quit => unsafe {
                    PostMessageW(a.window.handle.hwnd().unwrap() as isize, WM_CLOSE, 0, 0);
                },
                OnButtonClick if handle == a.back => a.history_step(-1),
                OnTextInput if handle == a.surface.filter => {
                    a.surface.settings_offset.set(0);
                    a.resize();
                    a.redraw();
                }
                OnButtonClick if handle == a.surface.import => a.import_bookmarks(),
                OnButtonClick if handle == a.surface.add => a.edit_shortcut(None),
                OnButtonClick if handle == a.surface.customize => a.customize_home(),
                OnButtonClick if handle == a.surface.weather => {
                    a.open_weather();
                    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
                    unsafe {
                        let weather = a.surface.weather.handle.hwnd().unwrap() as isize;
                        if GetFocus() == weather {
                            SetFocus(a.surface.native_page.handle.hwnd().unwrap() as isize);
                        }
                        InvalidateRect(weather, ptr::null(), 0);
                    }
                }
                OnButtonClick => {
                    let close = a
                        .tabs
                        .borrow()
                        .iter()
                        .position(|tab| tab.close.handle == handle);
                    if let Some(index) = close {
                        a.close_at(index);
                        return;
                    }
                    if let Some(i) = a.surface.categories.iter().position(|b| b.handle == handle) {
                        let previous = a.surface.category.replace(i);
                        a.surface.settings_offset.set(0);
                        if !a.surface.filter.text().is_empty() {
                            a.surface.filter.set_text("")
                        }
                        a.resize();
                        a.redraw();
                        for category in [previous, i] {
                            unsafe {
                                InvalidateRect(
                                    a.surface.categories[category].handle.hwnd().unwrap() as _,
                                    ptr::null(),
                                    0,
                                );
                            }
                        }
                        return;
                    }
                    if let Some(i) = a.surface.fields.iter().position(|b| b.handle == handle) {
                        a.choose_setting(i);
                        return;
                    }
                    let tile = a
                        .surface
                        .tiles
                        .borrow()
                        .iter()
                        .position(|b| b.handle == handle);
                    if let Some(i) = tile {
                        if let Some(url) = a.shortcut_url(i) {
                            a.navigate(url, None, false)
                        }
                        return;
                    }
                    if let Some(i) = a.panel.more.iter().position(|b| b.handle == handle) {
                        a.extension_menu(i);
                        return;
                    }
                    if let Some(i) = a.panel.switches.iter().position(|b| b.handle == handle) {
                        a.toggle_entry(i);
                        return;
                    }
                    let bookmark = a
                        .bookmarks
                        .borrow()
                        .iter()
                        .find(|(_, b)| b.handle == handle)
                        .map(|(u, _)| u.clone());
                    if let Some(url) = bookmark {
                        if unsafe {
                            windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11)
                        } < 0
                        {
                            a.open_link_tab(url, true);
                        } else {
                            a.navigate(url, None, false);
                        }
                        return;
                    }
                    let folder = a
                        .bookmark_folders
                        .borrow()
                        .iter()
                        .find(|(_, b)| b.handle == handle)
                        .map(|(name, b)| (name.clone(), b.handle.hwnd().unwrap() as isize));
                    if let Some((name, anchor)) = folder {
                        a.open_toolbar_folder(&name, anchor);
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
        },
    );
    unsafe {
        SetWindowPos(
            app.window.handle.hwnd().unwrap() as _,
            0,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
    // Keep the newly created window hidden until startup/session restore finishes
    // so reveal_window_cleanly() can show it in a single flicker-free frame.
    let _ = source;
    unsafe {
        theme::arm_animation(app.window.handle.hwnd().unwrap() as _);
        scrollbar::install(app.canvas.handle.hwnd().unwrap() as isize, theme::current().panel);
    }
    if private_window() {
        app.window.set_text(&format!("Private window — {}", browser_name()));
    }
    Ok(BrowserWindow {
        app,
        events,
        paint,
        native_page_paint,
        toolbar,
        edit_frame,
        addon_search_frame,
        addon_search_clip,
        drop_registration,
    })
}

fn reveal_window_cleanly(app: &Browser, placement: Option<window_state::WindowState>) {
    use windows_sys::Win32::Graphics::{
        Dwm::{DwmFlush, DwmSetWindowAttribute},
        Gdi::*,
    };
    const DWMWA_CLOAK: u32 = 13;
    let hwnd = app.window.handle.hwnd().unwrap() as isize;
    unsafe {
        let cloak: i32 = 1;
        let cloaked = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            (&cloak as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        ) == 0;
        if !placement.is_some_and(|state| state.show(hwnd)) {
            app.window.set_visible(true);
        }
        app.resize();
        RedrawWindow(
            hwnd,
            ptr::null(),
            0,
            RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        );
        if cloaked {
            let _ = DwmFlush();
            let uncloak: i32 = 0;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CLOAK,
                (&uncloak as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
        theme::arm_animation(hwnd);
    }
}
unsafe fn paint_edit(dc: isize) -> isize {
    use windows_sys::Win32::Graphics::Gdi::*;
    let background = chrome::edit_background();
    SetTextColor(dc, 0x00ffffff);
    SetBkColor(dc, background);
    SetDCBrushColor(dc, background);
    GetStockObject(DC_BRUSH)
}
fn run() -> Result<(), nwg::NwgError> {
    startup_timing::start();
    profile_migration::run().map_err(|error| nwg::NwgError::control_create(error.to_string()))?;
    let executable = std::env::current_exe()
        .map_err(|error| nwg::NwgError::control_create(error.to_string()))?;
    let root = executable.parent().unwrap();
    let startup_prefs = Prefs::load(root).unwrap_or_default();
    #[cfg(target_env = "msvc")]
    RTSS_HOOKS_COMPATIBILITY.store(
        u32::from(startup_prefs.rivatuner_compatibility),
        Ordering::Relaxed,
    );
    let session = proxy_switch::startup()
        .map_err(|error| nwg::NwgError::control_create(error.to_string()))?;
    let filter_root = root.to_owned();
    let filters = std::thread::Builder::new()
        .name("SilentFox startup filters".into())
        .spawn(move || packages::load_startup(&filter_root));
    nwg::init()?;
    let _ole = url_drop::OleRuntime::init();
    let _icons = icons::GraphicsRuntime::start();
    privacy_stats::init(root);
    nwg::Font::set_global_family("Segoe UI")?;
    silentfox::secure_dns::select(startup_prefs.secure_dns);
    if let Ok(profile) = proxy_switch::web_profile() {
        let _ = silentfox::secure_dns::sync_webview_local_state(&profile, startup_prefs.secure_dns);
    }
    engine::configure_cookie_policy(startup_prefs.isolate_sites)
        .map_err(nwg::NwgError::control_create)?;
    let first = create_window_with_prefs(None, Some(startup_prefs))?;
    startup_timing::mark("window_ready");
    first.app.start_pending();
    // Navigation callbacks run on this Windows thread. Publish the loaded
    // filters before it processes the first WebView event or user input.
    let (packages, addons, errors) = filters
        .ok()
        .and_then(|task| task.join().ok())
        .unwrap_or_else(|| packages::load_startup(root));
    first.app.packages.replace(packages);
    first.app.addons.replace(addons);
    first.app.refresh_rows();
    for error in errors {
        first.app.message(&error);
    }
    let mut windows = vec![first];
    silentfox::secure_dns::select(windows[0].app.prefs.borrow().secure_dns);
    let mut journal = if private_window() || silentfox::proxy::enabled() {
        None
    } else {
        std::env::current_exe().ok().and_then(|exe| recovery::Journal::open(exe.parent()?).ok())
    };
    if journal.is_some() {
        recovery::enable();
    }
    let ordinary = session.is_none();
    let saved = session.map(|session| session.windows).unwrap_or_else(|| {
        if windows[0].app.prefs.borrow().restore_sessions {
            if let Some(journal) = &journal {
                return journal.previous().unwrap_or_default();
            }
        }
        Vec::new()
    });
    let restored = !saved.is_empty();
    let mut restored_placements: Vec<Option<window_state::WindowState>> = Vec::new();
    for (index, saved) in saved.into_iter().enumerate() {
        if index != 0 {
            windows.push(create_window(Some(&windows[0].app))?);
        }
        let placement = saved.restore(&windows[index].app);
        restored_placements.push(placement);
    }
    if ordinary {
        if let Some(arg) = std::env::args().skip(1)
            .find(|s| !matches!(s.as_str(), "--private-window" | proxy_switch::VPN_WINDOW))
        {
            let app = &windows[0].app;
            if restored {
                app.add_tab();
            }
            app.address.set_text(&arg);
            app.enter(false);
        }
    }
    for (index, window) in windows.iter().enumerate() {
        let placement = restored_placements
            .get(index)
            .copied()
            .flatten()
            .or_else(|| (index == 0).then(|| window.app.prefs.borrow().window_state).flatten());
        reveal_window_cleanly(&window.app, placement);
    }
    if let Some(first) = windows.first() {
        first.app.address.set_focus();
        if first.app.prefs.borrow().auto_check_updates && !private_window() {
            unsafe {
                SetTimer(
                    first.app.window.handle.hwnd().unwrap() as _,
                    STARTUP_UPDATE_TIMER,
                    STARTUP_UPDATE_DELAY_MS,
                    None,
                );
            }
        }
    }
    recovery::changed();
    startup_timing::mark("message_loop");
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            GetCapture, GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL,
        };
        let mut middle_down = 0;
        let mut audio_down: isize = 0;
        let mut shortcuts = shortcut_drag::Gesture::default();
        let mut drag = tab_drag::Gesture::default();
        let mut address_drag = url_drop::AddressDrag::default();
        let mut msg: MSG = zeroed();
        loop {
            if windows.iter().any(|window| window.app.exit_requested.get()) {
                if let Some(journal) = &mut journal {
                    let _ = journal.checkpoint(&windows);
                    journal.flush();
                }
                for window in &windows {
                    window.app.flush_bg_store();
                    window.app.save_window_state();
                    window.app.stop_video();
                }
                privacy_stats::flush();
                break;
            }
            if windows.iter().any(|window| window.app.closing.get()) {
                let exit = windows.iter().all(|window| window.app.closing.get());
                if exit {
                    if let Some(journal) = &mut journal {
                        let _ = journal.checkpoint(&windows);
                        journal.flush();
                    }
                    for window in &windows {
                        window.app.flush_bg_store();
                    }
                    privacy_stats::flush();
                    break;
                }
                windows.retain(|window| !window.app.closing.get());
                recovery::changed();
            }
            if let Some(app) = windows.iter().find_map(|window| {
                window.app.new_window_requested.replace(false).then(|| window.app.clone())
            }) {
                match create_window(Some(&app)) {
                    Ok(window) => {
                        reveal_window_cleanly(&window.app, None);
                        window.app.address.set_focus();
                        windows.push(window);
                    }
                    Err(error) => dialogs::info(&app.window, "New window", &error.to_string()),
                }
            }
            drag.finish_deferred(&mut windows);
            if windows.is_empty() || GetMessageW(&mut msg, 0, 0, 0) <= 0 {
                break;
            }
            if let Some(result) = proxy_switch::installed(&msg) {
                match result {
                    Ok(true) => {
                        for window in &windows {
                            window.app.resize();
                            window.app.repaint_chrome();
                        }
                    }
                    Ok(false) => {}
                    Err(error) => dialogs::info(&windows[0].app.window, "Install 1-Click VPN", &error.to_string()),
                }
                continue;
            }
            if recovery::consume(&msg) {
                if let Some(journal) = &mut journal {
                    let _ = journal.checkpoint(&windows);
                }
                continue;
            }
            address_drag.reconcile();
            drag.reconcile(&windows);
            shortcuts.reconcile();
            let root = GetAncestor(msg.hwnd, GA_ROOT);
            if windows
                .iter()
                .any(|window| bookmark_library::dispatch(&window.app, root, &mut msg))
            {
                continue;
            }
            let Some(app) = windows
                .iter()
                .find(|w| w.app.window.handle.hwnd().unwrap() as isize == root)
                .map(|w| w.app.clone())
            else {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                continue;
            };
            let address_edit = msg.hwnd == app.address.handle.hwnd().unwrap() as isize;
            let address_padding = msg.hwnd == root
                && msg.message == WM_LBUTTONDOWN
                && windows_sys::Win32::Graphics::Gdi::PtInRect(
                    &app.address_pill_bounds(root),
                    windows_sys::Win32::Foundation::POINT {
                        x: msg.lParam as i16 as i32,
                        y: (msg.lParam >> 16) as i16 as i32,
                    },
                ) != 0;
            if address_padding || address_edit && matches!(
                msg.message, WM_LBUTTONDOWN | WM_KEYDOWN | WM_CHAR | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO | WM_IME_COMPOSITION
            ) {
                app.allow_page_focus.set(false);
            }
            if !address_padding {
                chrome::blur_text_on_click(root, &msg);
                if !address_edit
                    && msg.hwnd != app.go.handle.hwnd().unwrap() as isize
                    && matches!(
                        msg.message,
                        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN
                    )
                {
                    if let Some(completion) = &app.completion {
                        completion.hide();
                    }
                }
            }
            if audio_down != 0 {
                if GetCapture() != audio_down
                    || matches!(msg.message, WM_CAPTURECHANGED | WM_CANCELMODE)
                    || (msg.message == WM_KEYDOWN && msg.wParam == 0x1b)
                {
                    let hwnd = std::mem::take(&mut audio_down);
                    chrome::set_tab_audio_pressed(hwnd, false);
                    if GetCapture() == hwnd {
                        ReleaseCapture();
                    }
                    if msg.message == WM_KEYDOWN && msg.wParam == 0x1b {
                        continue;
                    }
                } else if msg.message == WM_MOUSEMOVE {
                    let inside = chrome::point_in_tab_audio(audio_down, msg.lParam);
                    chrome::set_tab_audio_pressed(audio_down, inside);
                    continue;
                } else if msg.message == WM_LBUTTONUP {
                    let hwnd = std::mem::take(&mut audio_down);
                    chrome::set_tab_audio_pressed(hwnd, false);
                    if GetCapture() == hwnd {
                        ReleaseCapture();
                    }
                    if chrome::point_in_tab_audio(hwnd, msg.lParam) {
                        let target = app.tabs.borrow().iter().find_map(|tab| {
                            (tab.button.handle.hwnd() == Some(hwnd as _))
                                .then(|| tab.web.clone())
                                .flatten()
                        });
                        if let Some(web) = target {
                            if let Some(muted) = web.muted() {
                                web.set_muted(!muted);
                                if let Some(tab) = app
                                    .tabs
                                    .borrow()
                                    .iter()
                                    .find(|tab| tab.button.handle.hwnd() == Some(hwnd as _))
                                {
                                    chrome::invalidate_tab(&tab.button);
                                }
                            }
                        }
                    }
                    continue;
                }
            }
            if matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
                let has_audio = app.tabs.borrow().iter().any(|tab| {
                    tab.button.handle.hwnd() == Some(msg.hwnd as _)
                        && tab
                            .web
                            .as_ref()
                            .and_then(|web| web.audio_indicator())
                            .is_some()
                });
                if has_audio && chrome::point_in_tab_audio(msg.hwnd, msg.lParam) {
                    engine::drain_middle_button();
                    audio_down = msg.hwnd;
                    chrome::set_tab_audio_pressed(msg.hwnd, true);
                    SetCapture(msg.hwnd);
                    continue;
                }
            }
            if address_drag.handle(&app, &msg)
                || drag.handle(&app, &msg, &mut windows)
                || shortcuts.handle(&app, &msg)
            {
                continue;
            }
            if root == app.window.handle.hwnd().unwrap() as isize
                && app.surface.screen.get() == Screen::Settings
                && msg.message == WM_MOUSEWHEEL
            {
                let offset = app.surface.settings_offset.get();
                let next = if (msg.wParam >> 16) as i16 > 0 {
                    offset.saturating_sub(1)
                } else {
                    (offset + 1).min(app.surface.max_offset.get())
                };
                if next != offset {
                    app.surface.settings_offset.set(next);
                    app.resize();
                    app.redraw();
                }
                continue;
            }
            if matches!(msg.message, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
                engine::drain_middle_button();
            }
            if root == app.window.handle.hwnd().unwrap() as isize
                && matches!(msg.message, WM_MBUTTONDOWN | WM_MBUTTONUP)
            {
                let idx = app.tabs.borrow().iter().position(|t| {
                    [t.button.handle, t.close.handle]
                        .iter()
                        .any(|handle| handle.hwnd() == Some(msg.hwnd as _))
                });
                if msg.message == WM_MBUTTONDOWN {
                    middle_down = msg.hwnd;
                } else if std::mem::take(&mut middle_down) == msg.hwnd {
                    engine::drain_middle_button();
                    if let Some(i) = idx {
                        if !app.tabs.borrow().get(i).is_some_and(|t| t.pinned) {
                            app.close_at(i);
                        }
                        continue;
                    }
                    let bookmark = app.bookmarks.borrow().iter().find_map(|(url, button)| {
                        (button.handle.hwnd() == Some(msg.hwnd as _)).then(|| url.clone())
                    });
                    if let Some(url) = bookmark {
                        app.open_link_tab(url, false);
                        continue;
                    }
                    let folder = app
                        .bookmark_folders
                        .borrow()
                        .iter()
                        .find_map(|(name, button)| {
                            (button.handle.hwnd() == Some(msg.hwnd as _)).then(|| name.clone())
                        });
                    if let Some(name) = folder {
                        app.open_toolbar_folder_tabs(&name);
                        continue;
                    }
                    if app.surface.screen.get() == Screen::Home {
                        let shortcut = app
                            .surface
                            .tiles
                            .borrow()
                            .iter()
                            .position(|b| b.handle.hwnd() == Some(msg.hwnd as _) && b.visible())
                            .and_then(|index| app.shortcut_url(index));
                        if let Some(url) = shortcut {
                            app.open_link_tab(url, false);
                            continue;
                        }
                    }
                }
            }
            if root == app.window.handle.hwnd().unwrap() as isize
                && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
            {
                let key = msg.wParam as u16;
                if key == 13 && msg.hwnd == app.panel.search.handle.hwnd().unwrap() as isize {
                    app.search_catalog();
                    continue;
                }
                if app.find_bar.owns_hwnd(msg.hwnd) {
                    if key == 0x1b {
                        app.close_find_bar();
                        continue;
                    }
                    if key == 13 && msg.hwnd == app.find_bar.input.handle.hwnd().unwrap() as isize {
                        if let Some(web) = app.current_web() {
                            if GetKeyState(0x10) < 0 {
                                let _ = web.find_previous();
                            } else {
                                let _ = web.find_next();
                            }
                        }
                        continue;
                    }
                }
                if key == 13 && address_edit {
                    app.enter(false);
                    continue;
                }
                if address_edit && msg.message == WM_KEYDOWN {
                    if let Some(completion) = &app.completion {
                        if key == 0x1b && completion.hide() {
                            continue;
                        }
                        if matches!(key, 0x26 | 0x28) && GetKeyState(VK_CONTROL as i32) >= 0 {
                            if completion.step(key == 0x28) {
                                continue;
                            }
                            app.refresh_address_suggestions(false, true);
                            if completion.step(key == 0x28) {
                                continue;
                            }
                        }
                    }
                }
                if key == 0x1b && app.fullscreen.get().is_some() && (msg.lParam & (1 << 30)) == 0 {
                    app.toggle_fullscreen();
                    continue;
                }
                let modifiers = shortcuts::modifiers();
                if address_edit && key == 0x41 && GetKeyState(VK_CONTROL as i32) < 0 {
                    SendMessageW(msg.hwnd, 0x00b1, 0, -1);
                    continue;
                }
                // Firefox tab-jump shortcuts: Ctrl+1..8 jump to tab N, Ctrl+9 jumps to last tab.
                if modifiers == 1 && (0x31..=0x39).contains(&key) {
                    if msg.lParam & (1 << 30) == 0 {
                        let count = app.tabs.borrow().len();
                        if count > 0 {
                            let target = if key == 0x39 {
                                count - 1
                            } else {
                                ((key - 0x31) as usize).min(count - 1)
                            };
                            app.switch_tab(target);
                        }
                    }
                    continue;
                }
                // Firefox zoom shortcuts: Ctrl+= (zoom in) and Ctrl+- (zoom out).
                if modifiers == 1 && matches!(key, 0xbb | 0x6b | 0xbd | 0x6d) {
                    if msg.lParam & (1 << 30) == 0 {
                        if let Some(w) = app.current_web() {
                            let id = if matches!(key, 0xbb | 0x6b) { 12 } else { 13 };
                            let _ = w.menu_action(id);
                        }
                    }
                    continue;
                }
                let action = app.prefs.borrow().keyboard.action(key, modifiers);
                if let Some(action) = action {
                    if msg.lParam & (1 << 30) == 0 {
                        app.keyboard_action(action);
                    }
                    continue;
                }
            }
            if IsDialogMessageW(root, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if address_padding || (address_edit && msg.message == WM_LBUTTONUP) {
                app.refresh_address_suggestions(false, true);
            }
            if address_edit
                && (matches!(
                    msg.message,
                    WM_CHAR | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO
                ) || msg.message == WM_KEYDOWN && msg.wParam == 0x2e
                    || msg.message == WM_IME_COMPOSITION && msg.lParam & 0x800 != 0)
            {
                app.refresh_address_suggestions(msg.message == WM_CHAR && msg.wParam >= 0x20, false);
            }
        }
    }
    window_state::flush_saves();
    if !private_window() {
        let close_cleanup = windows
            .first()
            .map(|w| w.app.prefs.borrow().close_cleanup())
            .unwrap_or((false, false, false, false));
        let (cl_hist, cl_cook, cl_cache, cl_dl) = close_cleanup;
        if cl_hist || cl_cook || cl_cache || cl_dl {
            if let Some(web) = windows.iter().find_map(|w| w.app.any_web()) {
                let _ = web.clear_data(cl_hist, cl_cook, cl_cache, false, cl_dl, None);
            }
            if cl_hist {
                if let Some(first) = windows.first() {
                    if let Some(db) = &first.app.history_db {
                        let _ = history::delete_since(db, None);
                    }
                    first.app.edit_pref(|p| {
                        p.address_choices.clear();
                        p.address_titles.clear();
                    });
                }
            }
        }
        drop(windows);
        if let Ok(profile) = proxy_switch::web_profile() {
            if cl_cook {
                let _ = cookies::clear_all_offline(&profile);
            } else if let Err(error) = cookies::clear_tracking(&profile) {
                eprintln!("Could not clear SilentFox tracking cookies: {error}");
            }
        }
    } else {
        drop(windows);
        proxy_switch::cleanup_private_profile();
    }
    Ok(())
}
fn main() {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().as_deref() == Some(std::ffi::OsStr::new("--convert-addon")) {
        let result = match (arguments.next(), arguments.next(), arguments.next(), arguments.next()) {
            (Some(source), Some(output), companion, None) => webpackages::convert_package(
                Path::new(&source), Path::new(&output), companion.as_deref().map(Path::new),
            ),
            _ => Err("Usage: --convert-addon <source.xpi> <output.xpi> [chromium.zip]".into()),
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(error) = run() {
        nwg::error_message("SilentFox", &error.to_string());
    }
}
