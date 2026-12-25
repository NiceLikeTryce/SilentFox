use crate::home_page::Bitmap;
use silentfox::extensions::Addons;
use std::result::Result;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::Path,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use url::Url;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, BOOL, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{HWND, RECT},
        System::Com::IStream,
    },
};

static NEXT: AtomicU64 = AtomicU64::new(1);
static UBO_READY: AtomicBool = AtomicBool::new(false);
static BLOCK_THIRD_PARTY_COOKIES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub(super) fn configure_cookie_policy(block: bool) -> Result<(), &'static str> {
    if block && std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_some_and(|value| !value.is_empty()) {
        return Err("Clear the WebView2 browser-argument override to use SilentFox’s third-party cookie protection.");
    }
    BLOCK_THIRD_PARTY_COOKIES.set(block).map_err(|_| "Cookie protection is already initialized.")
}
pub type SharedRuntime = (ICoreWebView2Environment, Option<String>);
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DownloadState {
    InProgress,
    Interrupted,
    Completed,
}

#[derive(Clone, Debug)]
pub struct DownloadInfo {
    pub id: u64,
    pub filename: String,
    pub path: String,
    pub uri: String,
    pub received: i64,
    pub total: i64,
    pub state: DownloadState,
    pub paused: bool,
    pub operation: Option<ICoreWebView2DownloadOperation>,
}

static NEXT_DOWNLOAD_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub enum Event {
    ExtensionResult(Result<String, String>),
    Ready(u64, Result<Rc<Tab>, String>),
    Listing(u64, Url),
    Changed(u64),
    Loading(u64),
    Favicon(u64, Option<(Url, Rc<Bitmap>)>),
    Audio(u64),
    DocumentReady(u64),
    PageFocus(u64),
    VideoFocus(u64, String),
    InsecureNavigation(u64, u64, Url),
    Popup(
        u64,
        ICoreWebView2NewWindowRequestedEventArgs,
        ICoreWebView2Deferral,
        bool,
    ),
    OpenLink(u64, Url, bool),
    WaitForUbo(u64, Url),
    ExtensionPopup(crate::extensions_popup::ExtPopupAction),
    OpenImage(u64, Url),
    Key(u64, crate::shortcuts::Action),
    FindMatches(u64, i32, i32),
    Download(DownloadInfo),
    RetryDownload(String),
    ShowDownloads,
    InternalMessage(u64, String),
}
#[derive(Clone)]
pub struct Events(
    pub mpsc::Sender<Event>,
    pub native_windows_gui::NoticeSender,
);
impl Events {
    pub fn post(&self, event: Event) {
        if self.0.send(event).is_ok() {
            self.1.notice()
        }
    }
}

pub struct Tab {
    pub id: u64,
    events: Rc<RefCell<Events>>,
    pub env: ICoreWebView2Environment,
    pub core: ICoreWebView2,
    controller: ICoreWebView2Controller,
    presentable: std::cell::Cell<bool>,
    suspended: Rc<Cell<bool>>,
    favicon: Rc<RefCell<Option<Rc<Bitmap>>>>,
    favicon_revision: Rc<Cell<u64>>,
    playing_audio: Rc<Cell<bool>>,
    muted_state: Rc<Cell<bool>>,
    options_url: Rc<RefCell<Option<String>>>,
    ubo_start: Rc<RefCell<Option<(String, Url)>>>,
    ubo_gated: Rc<Cell<bool>>,
    from_popup: Rc<Cell<bool>>,
    loading: Rc<Cell<Option<u64>>>,
    permission_blocks: Rc<std::cell::Cell<[bool; 4]>>,
    shortcut_keys: Rc<RefCell<crate::shortcuts::Bindings>>,
    http: Rc<RefCell<HttpNavigation>>,
    pub full_ubo: bool,
    youtube_startup_check: bool,
    pub extension_id: Option<String>,
    internal_mode: Rc<Cell<bool>>,
    internal_nonce: RefCell<String>,
}
impl Drop for Tab {
    fn drop(&mut self) {
        self.http.borrow_mut().visit.take();
        let _ = unsafe { self.controller.Close() };
    }
}

fn result<T>(r: windows::core::Result<T>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}
fn text(get: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = PWSTR::null();
    if get(&mut p).is_ok() && !p.is_null() {
        CoTaskMemPWSTR::from(p).to_string()
    } else {
        String::new()
    }
}

type MiddleClickState = Rc<Cell<(bool, Option<std::time::Instant>)>>;

const VK_LBUTTON: i32 = 0x01;
const VK_RBUTTON: i32 = 0x02;
const VK_MBUTTON: i32 = 0x04;
const MIDDLE_CLICK_WINDOW: std::time::Duration = std::time::Duration::from_millis(500);

pub(crate) fn drain_middle_button() {
    unsafe {
        let _ = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(VK_MBUTTON);
    }
}

fn is_middle_click_popup(
    js_state: (bool, Option<std::time::Instant>),
    mbutton: i16,
    lbutton: i16,
    rbutton: i16,
) -> bool {
    let (down, last) = js_state;
    let js_middle = down || last.is_some_and(|at| at.elapsed() <= MIDDLE_CLICK_WINDOW);
    let os_middle = mbutton < 0 || ((mbutton & 1) != 0 && lbutton >= 0 && rbutton >= 0);
    js_middle || os_middle
}

fn middle_click_nonce() -> Rc<str> {
    use ring::rand::{SecureRandom, SystemRandom};
    use std::fmt::Write;
    let mut bytes = [0u8; 16];
    let _ = SystemRandom::new().fill(&mut bytes);
    let mut hex = String::with_capacity(32);
    for b in bytes {
        let _ = write!(&mut hex, "{b:02x}");
    }
    Rc::from(hex)
}

fn handle_middle_click_message(message: &str, nonce: &str, state: &Cell<(bool, Option<std::time::Instant>)>) {
    let Some(action) = message
        .strip_prefix(nonce)
        .and_then(|rest| rest.strip_prefix(':'))
    else {
        return;
    };
    match action {
        "down" => state.set((true, Some(std::time::Instant::now()))),
        "up" => state.set((false, Some(std::time::Instant::now()))),
        "clear" => {
            state.set((false, None));
            drain_middle_button();
        }
        "ubo-ready" => UBO_READY.store(true, Ordering::Relaxed),
        _ => {}
    }
}

fn is_youtube_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(|h| {
            matches!(
                h,
                "youtube.com"
                    | "www.youtube.com"
                    | "m.youtube.com"
                    | "music.youtube.com"
                    | "youtu.be"
                    | "youtube-nocookie.com"
                    | "www.youtube-nocookie.com"
            ) || h.ends_with(".youtube.com")
                || h.ends_with(".youtube-nocookie.com")
        })
}

fn canonicalize_youtube_url(url: &Url) -> Url {
    if url.scheme() == "https" && url.host_str() == Some("youtu.be") {
        let video_id = url.path().trim_matches('/');
        if !video_id.is_empty() && !video_id.contains('/') {
            if let Ok(mut canonical) = Url::parse("https://www.youtube.com/watch") {
                {
                    let mut pairs = canonical.query_pairs_mut();
                    pairs.append_pair("v", video_id);
                    for (k, v) in url.query_pairs() {
                        if k != "v" {
                            pairs.append_pair(&k, &v);
                        }
                    }
                }
                canonical.set_fragment(url.fragment());
                return canonical;
            }
        }
    }
    url.clone()
}

fn should_open_clean_tab(url: &Url) -> bool {
    if is_youtube_url(url) {
        return true;
    }
    url.host_str().is_some_and(|h| {
        matches!(
            h,
            "t.co"
                | "bit.ly"
                | "tinyurl.com"
                | "l.facebook.com"
                | "lm.facebook.com"
                | "l.instagram.com"
                | "out.reddit.com"
                | "redd.it"
                | "lnkd.in"
                | "buff.ly"
                | "ow.ly"
                | "rb.gy"
                | "shorturl.at"
                | "cutt.ly"
        )
    })
}

unsafe fn track_frame_middle_click(
    frame: &ICoreWebView2Frame,
    nonce: Rc<str>,
    state: MiddleClickState,
) {
    if let Ok(frame2) = frame.cast::<ICoreWebView2Frame2>() {
        let nonce_msg = nonce.clone();
        let state_msg = state.clone();
        let _ = frame2.add_WebMessageReceived(
            &FrameWebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let message = text(|p| args.TryGetWebMessageAsString(p));
                    handle_middle_click_message(&message, &nonce_msg, &state_msg);
                }
                Ok(())
            })),
            &mut 0,
        );
    }
    if let Ok(frame7) = frame.cast::<ICoreWebView2Frame7>() {
        let _ = frame7.add_FrameCreated(
            &FrameChildFrameCreatedEventHandler::create(Box::new(move |_, args| {
                if let Some(child) = args.and_then(|a| a.Frame().ok()) {
                    track_frame_middle_click(&child, nonce.clone(), state.clone());
                }
                Ok(())
            })),
            &mut 0,
        );
    }
}

unsafe fn image_context_menu(
    core: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    events: Rc<RefCell<Events>>,
    id: u64,
    middle_click: MiddleClickState,
) -> windows::core::Result<()> {
    let (Ok(core), Ok(env)) = (
        core.cast::<ICoreWebView2_11>(),
        env.cast::<ICoreWebView2Environment9>(),
    ) else {
        return Ok(());
    };
    let image = Rc::new(RefCell::new(None));
    let selected_image = image.clone();
    let item = env.CreateContextMenuItem(
        windows::core::w!("Open Image in New Tab"),
        None::<&IStream>,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
    )?;
    item.add_CustomItemSelected(
        &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
            if let Some(url) = selected_image.borrow_mut().take() {
                events.borrow().post(Event::OpenImage(id, url));
            }
            Ok(())
        })),
        &mut 0,
    )?;
    core.add_ContextMenuRequested(
        &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
            middle_click.set((false, None));
            drain_middle_button();
            image.borrow_mut().take();
            let Some(args) = args else { return Ok(()) };
            let target = args.ContextMenuTarget()?;
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE;
            target.Kind(&mut kind)?;
            if kind != COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE {
                return Ok(());
            }
            let Some(url) = crate::url_drop::parse(&text(|p| target.SourceUri(p))) else {
                return Ok(());
            };
            let items = args.MenuItems()?;
            let mut count = 0;
            items.Count(&mut count)?;
            let mut index = count;
            let mut replace = false;
            for i in 0..count {
                let old = items.GetValueAtIndex(i)?;
                match text(|p| old.Name(p)).as_str() {
                    "openImageInNewTab" | "openImageInNewWindow" => {
                        index = i;
                        replace = true;
                        break;
                    }
                    "saveImageAs" => index = index.min(i),
                    _ => {}
                }
            }
            items.InsertValueAtIndex(index, &item)?;
            *image.borrow_mut() = Some(url);
            if replace {
                items.RemoveValueAtIndex(index + 1)?;
            }
            Ok(())
        })),
        &mut 0,
    )
}

fn read_favicon_bytes(stream: &IStream) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let mut count = 0;
        unsafe {
            stream.Read(
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                Some(&mut count),
            )
        }
        .ok()
        .ok()?;
        if count == 0 {
            return (!bytes.is_empty()).then_some(bytes);
        }
        if bytes.len() + count as usize > 128 * 1024 {
            return None;
        }
        bytes.extend_from_slice(buffer.get(..count as usize)?);
    }
}

struct FaviconJob {
    tab_id: u64,
    rev: u64,
    digest: [u8; 32],
    bytes: Vec<u8>,
    source: Option<Url>,
    notice: native_windows_gui::NoticeSender,
}

struct DecodedFavicon {
    tab_id: u64,
    rev: u64,
    source: Option<Url>,
    bitmap: Option<Bitmap>,
    at: Instant,
}

const MAX_FAVICON_DECODE_CACHE: usize = 64;

fn favicon_cache() -> &'static Mutex<HashMap<[u8; 32], Bitmap>> {
    static CACHE: OnceLock<Mutex<HashMap<[u8; 32], Bitmap>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn decoded_favicons() -> &'static Mutex<Vec<DecodedFavicon>> {
    static RESULTS: OnceLock<Mutex<Vec<DecodedFavicon>>> = OnceLock::new();
    RESULTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn favicon_worker() -> &'static mpsc::Sender<FaviconJob> {
    static TX: OnceLock<mpsc::Sender<FaviconJob>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<FaviconJob>();
        let _ = std::thread::Builder::new()
            .name("SilentFox favicon decoder".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let bitmap = Bitmap::tab_favicon(&job.bytes);
                    if let Some(bmp) = &bitmap {
                        if let Ok(mut cache) = favicon_cache().lock() {
                            if cache.len() >= MAX_FAVICON_DECODE_CACHE {
                                cache.clear();
                            }
                            cache.insert(job.digest, bmp.clone());
                        }
                    }
                    if let Ok(mut out) = decoded_favicons().lock() {
                        if out.len() >= 64 {
                            out.retain(|item| item.at.elapsed() < Duration::from_secs(10));
                        }
                        out.push(DecodedFavicon {
                            tab_id: job.tab_id,
                            rev: job.rev,
                            source: job.source,
                            bitmap,
                            at: Instant::now(),
                        });
                    }
                    job.notice.notice();
                }
            });
        tx
    })
}

pub fn take_decoded_favicons(
    matches: impl Fn(u64) -> bool,
) -> Vec<(u64, u64, Option<Url>, Option<Bitmap>)> {
    let Ok(mut list) = decoded_favicons().lock() else {
        return Vec::new();
    };
    let mut ready = Vec::new();
    let mut i = 0;
    while i < list.len() {
        if matches(list[i].tab_id) {
            let item = list.swap_remove(i);
            ready.push((item.tab_id, item.rev, item.source, item.bitmap));
        } else if list[i].at.elapsed() > Duration::from_secs(10) {
            list.swap_remove(i);
        } else {
            i += 1;
        }
    }
    ready
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    out
}
fn https(s: &str) -> Option<Url> {
    let u = Url::parse(s).ok()?;
    (u.scheme() == "https"
        && u.host().is_some()
        && u.username().is_empty()
        && u.password().is_none())
    .then_some(u)
}

#[derive(Default)]
struct HttpNavigation {
    visit: Option<HttpVisit>,
    allowed_origin: Option<url::Origin>,
    step: Option<isize>,
    retry_url: Option<Url>,
}

struct HttpVisit {
    id: u64,
    address: Url,
    request_url: Url,
    allowed: bool,
    retry: Option<isize>,
    requests: Vec<HeldRequest>,
}

struct HeldRequest {
    args: ICoreWebView2WebResourceRequestedEventArgs,
    defer: ICoreWebView2Deferral,
    deny: Option<ICoreWebView2WebResourceResponse>,
}

impl HeldRequest {
    fn allow(mut self) {
        self.deny = None;
    }
}

impl Drop for HeldRequest {
    fn drop(&mut self) {
        unsafe {
            if let Some(response) = self.deny.take() {
                let _ = self.args.SetResponse(&response);
            }
            let _ = self.defer.Complete();
        }
    }
}
// On a cold profile, YouTube can receive its first player response before uBO
// registers its document-start filters. Wait on the extension's own page and
// replace that history entry. Never hold up navigation indefinitely.
unsafe fn wait_for_ubo(
    core: &ICoreWebView2,
    page: &str,
    target: &Url,
    nonce: &str,
) -> windows::core::Result<()> {
    let page = serde_json::json!(page);
    let target = serde_json::json!(target.as_str());
    let ready_msg = serde_json::json!(format!("{nonce}:ubo-ready"));
    let script = format!(
        r#"if (location.href === {page}) {{
        const deadline = performance.now() + 8000;
        (function check() {{
            if (window.silentfoxStopLoading) return;
            let ready = false;
            try {{
                const readyAfter = chrome.extension.getBackgroundPage()?.µBlock?.supportStats?.allReadyAfter;
                ready = typeof readyAfter === "string" && readyAfter !== "?" && /\d/.test(readyAfter);
            }} catch {{}}
            if (ready) {{
                try {{ window.chrome?.webview?.postMessage?.({ready_msg}); }} catch {{}}
            }}
            if (ready || performance.now() >= deadline) location.replace({target});
            else setTimeout(check, 40);
        }})();
    }}"#
    );
    core.ExecuteScript(&HSTRING::from(script), None)
}
/// WebView2 completes all three steps on the UI thread. Return to its message loop between them.
struct Opening {
    token: u64,
    parent: isize,
    package: std::path::PathBuf,
    addons: Rc<RefCell<Addons>>,
    events: Events,
}
impl Opening {
    fn fail(&self, e: impl std::fmt::Display) {
        crate::startup_timing::mark("webview_failed");
        self.events
            .post(Event::Ready(self.token, Err(e.to_string())))
    }
    fn controller(
        self: Rc<Self>,
        env: ICoreWebView2Environment,
        loaded: Option<Option<String>>,
    ) -> windows::core::Result<()> {
        let request = self.clone();
        let shared = env.clone();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |hr, controller| {
                let result = (|| {
                    hr?;
                    crate::startup_timing::mark("controller_ready");

                    let controller = controller.ok_or_else(|| {
                        windows::core::Error::from(windows::Win32::Foundation::E_FAIL)
                    })?;
                    unsafe {
                        controller.SetIsVisible(false)?;
                        if let Ok(v) = controller.cast::<ICoreWebView2Controller2>() {
                            let _ = v.SetDefaultBackgroundColor(SURFACE_COLOR);
                        }
                    }
                    let core = unsafe { controller.CoreWebView2()? };
                    let tab = Tab {
                        id: NEXT.fetch_add(1, Ordering::Relaxed),
                        events: Rc::new(RefCell::new(request.events.clone())),
                        env: shared,
                        core,
                        controller,
                        presentable: std::cell::Cell::new(false),
                        suspended: Rc::new(Cell::new(false)),
                        favicon: Default::default(),
                        favicon_revision: Default::default(),
                        playing_audio: Default::default(),
                        muted_state: Default::default(),
                        options_url: Default::default(),
                        ubo_start: Default::default(),
                        ubo_gated: Default::default(),
                        from_popup: Default::default(),
                        loading: Default::default(),
                        permission_blocks: Default::default(),
                        shortcut_keys: Default::default(),
                        http: Default::default(),
                        full_ubo: false,
                        youtube_startup_check: false,
                        extension_id: None,
                        internal_mode: Rc::new(Cell::new(false)),
                        internal_nonce: RefCell::new(String::new()),
                    };
                    request.finish_extension(tab, loaded)
                })();
                if let Err(err) = result {
                    request.fail(err)
                }
                Ok(())
            },
        ));
        unsafe {
            if let Ok(environment) = env.cast::<ICoreWebView2Environment10>() {
                let options = environment.CreateCoreWebView2ControllerOptions()?;
                // Private windows use a dedicated ephemeral profile folder deleted on exit
                // instead of WebView2 InPrivate mode so uBlock Origin runs normally.
                if let Ok(early) = options.cast::<ICoreWebView2ControllerOptions3>() {
                    let _ = early.SetDefaultBackgroundColor(SURFACE_COLOR);
                }
                environment.CreateCoreWebView2ControllerWithOptions(
                    HWND(self.parent as _),
                    &options,
                    &handler,
                )
            } else {
                env.CreateCoreWebView2Controller(HWND(self.parent as _), &handler)
            }
        }
    }
    fn finish_extension(
        self: &Rc<Self>,
        tab: Tab,
        loaded: Option<Option<String>>,
    ) -> windows::core::Result<()> {
        if loaded.is_none() && !crate::private_window() {
            let moved = crate::webpackages::moved_packages();
            if !moved.is_empty() {
                if let Ok(profile) = unsafe {
                    tab.core
                        .cast::<ICoreWebView2_13>()
                        .and_then(|core| core.Profile())
                        .and_then(|profile| profile.cast::<ICoreWebView2Profile7>())
                } {
                    return self.restore_packages(tab, profile, moved);
                }
            }
        }
        self.finish_registered(tab, loaded)
    }

    fn restore_packages(
        self: &Rc<Self>,
        tab: Tab,
        profile: ICoreWebView2Profile7,
        mut moved: Vec<(crate::webpackages::Installed, std::path::PathBuf)>,
    ) -> windows::core::Result<()> {
        let Some((mut record, path)) = moved.pop() else {
            return self.finish_registered(tab, None);
        };
        let _ = crate::webpackages::adapt_package(&record.guid, &record.version, &path);
        let slot = Rc::new(RefCell::new(Some((tab, moved))));
        let continuation = slot.clone();
        let opening = self.clone();
        let next_profile = profile.clone();
        let folder = HSTRING::from(path.as_os_str());
        let callback =
            ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, ext| {
                let Some((tab, moved)) = continuation.borrow_mut().take() else {
                    return Ok(());
                };
                if let Some(ext) = ext.filter(|_| hr.is_ok()) {
                    let previous =
                        std::mem::replace(&mut record.id, unsafe { text(|p| ext.Id(p)) });
                    record.registered_path = Some(path);
                    let mut enabled = BOOL::default();
                    let _ = unsafe { ext.IsEnabled(&mut enabled) };
                    if enabled.as_bool() {
                        let _ = crate::webpackages::remember_move(&record, &previous);
                    }
                }
                if let Err(error) = opening.restore_packages(tab, next_profile, moved) {
                    opening.fail(error);
                }
                Ok(())
            }));
        if unsafe { profile.AddBrowserExtension(&folder, &callback) }.is_err() {
            if let Some((tab, moved)) = slot.borrow_mut().take() {
                return self.restore_packages(tab, profile, moved);
            }
        }
        Ok(())
    }

    fn finish_registered(
        self: &Rc<Self>,
        tab: Tab,
        loaded: Option<Option<String>>,
    ) -> windows::core::Result<()> {
        if let Some(Some(id)) = loaded {
            return self.finish(tab, Some(id));
        }
        let bundled = self.package.is_dir() && !crate::webpackages::bundled_removed();
        let (folder, enabled) = if bundled {
            (self.package.clone(), crate::webpackages::bundled_enabled())
        } else if let Some(folder) = crate::webpackages::managed_ubo() {
            (folder, true)
        } else {
            return self.finish(tab, None);
        };
        let _ = crate::webpackages::adapt_ubo_folder(&folder);
        unsafe {
            let Ok(profile) = tab
                .core
                .cast::<ICoreWebView2_13>()
                .and_then(|core| core.Profile())
                .and_then(|profile| profile.cast::<ICoreWebView2Profile7>())
            else {
                return self.finish(tab, None);
            };
            // Extensions are registered per WebView2 profile, including the separate VPN profile.
            let pending = Rc::new(RefCell::new(Some(tab)));
            let continuation = pending.clone();
            let request = self.clone();
            let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(
                move |hr, extension| {
                    let Some(tab) = continuation.borrow_mut().take() else {
                        return Ok(());
                    };
                    let extension = extension
                        .filter(|_| hr.is_ok())
                        .filter(|ext| text(|p| ext.Name(p)) == "uBlock Origin");
                    if let Err(error) = request.finish_ubo(tab, extension, enabled) {
                        request.fail(error);
                    }
                    Ok(())
                },
            ));
            if profile.AddBrowserExtension(&HSTRING::from(folder.as_os_str()), &handler).is_err() {
                if let Some(tab) = pending.borrow_mut().take() {
                    return self.finish(tab, None);
                }
            }
            Ok(())
        }
    }
    fn finish_ubo(
        self: &Rc<Self>,
        tab: Tab,
        extension: Option<ICoreWebView2BrowserExtension>,
        enabled: bool,
    ) -> windows::core::Result<()> {
        let Some(ext) = extension else { return self.finish(tab, None) };
        let id = text(|p| unsafe { ext.Id(p) });
        let mut active = BOOL::default();
        if id.is_empty() || unsafe { ext.IsEnabled(&mut active) }.is_err() {
            return self.finish(tab, None);
        }
        if active.as_bool() == enabled {
            return self.finish(tab, Some(id));
        }
        let pending = Rc::new(RefCell::new(Some(tab)));
        let continuation = pending.clone();
        let request = self.clone();
        let handler = BrowserExtensionEnableCompletedHandler::create(Box::new(move |hr| {
            if let Some(tab) = continuation.borrow_mut().take() {
                if let Err(error) = request.finish(tab, hr.is_ok().then_some(id)) {
                    request.fail(error);
                }
            }
            Ok(())
        }));
        if unsafe { ext.Enable(enabled, &handler) }.is_err() {
            if let Some(tab) = pending.borrow_mut().take() {
                return self.finish(tab, None);
            }
        }
        Ok(())
    }
    fn finish(&self, mut tab: Tab, id: Option<String>) -> windows::core::Result<()> {
        crate::startup_timing::mark("extensions_ready");
        tab.full_ubo = id.is_some()
            && (!self.package.exists()
                || crate::webpackages::bundled_removed()
                || crate::webpackages::bundled_enabled());
        tab.youtube_startup_check = tab.full_ubo;
        tab.extension_id = id;
        let nonce = middle_click_nonce();
        unsafe {
            tab.configure(self.addons.clone(), nonce.clone())?;
        }

        let tab = Rc::new(tab);
        let middle_script = include_str!("middle-click.js").replace("__NONCE__", &nonce);
        let document_script = if tab.full_ubo {
            format!(
                "{}\n{}\n{}",
                include_str!("youtube-ubo.js"),
                include_str!("scrollbar.js"),
                include_str!("extension-center.js"),
            )
        } else {
            format!(
                "{}\n{}\n{}",
                include_str!("youtube-adblock.js"),
                include_str!("scrollbar.js"),
                include_str!("extension-center.js"),
            )
        };
        let ready = tab.clone();
        let events = self.events.clone();
        let token = self.token;
        let registered = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, _| {
            events.post(Event::Ready(token, Ok(ready.clone())));
            crate::startup_timing::mark("tab_ready");
            Ok(())
        }));
        unsafe {
            let _ = tab.core.AddScriptToExecuteOnDocumentCreated(
                &HSTRING::from(middle_script),
                None,
            );
        }
        if unsafe {
            tab.core.AddScriptToExecuteOnDocumentCreated(
                &HSTRING::from(document_script),
                &registered,
            )
        }.is_err() {
            self.events.post(Event::Ready(self.token, Ok(tab)));
        }
        Ok(())
    }
}
const PRIVACY_BROWSER_ARGUMENTS: &str = concat!(
    "--disable-background-networking",
    " --disable-component-update",
    " --disable-domain-reliability",
    " --disable-client-side-phishing-detection",
    " --disable-sync",
    " --metrics-recording-only",
    " --no-pings",
    " --disable-speech-api",
    " --disable-breakpad",
    " --disable-direct-composition",
    " --disable-features=msSmartScreenProtection,OptimizationHints,AutofillServerCommunication,MediaRouter,EdgeFeedback,LensStandalone,Translate,DirectCompositionLetterboxVideoOptimization,DirectCompositionSoftwareOverlays,DirectCompositionUnlimitedOverlays,DelegatedCompositing",
);

fn build_browser_arguments(
    proxy_args: Option<String>,
    smooth_scrolling: bool,
    block_third_party_cookies: bool,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(proxy) = proxy_args {
        let trimmed = proxy.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed.to_owned());
        }
    }
    parts.push(PRIVACY_BROWSER_ARGUMENTS.to_owned());
    if smooth_scrolling {
        parts.push("--enable-smooth-scrolling".to_owned());
    }
    let mut enable_features = vec![
        "ThrottleDisplayNoneAndVisibilityHiddenCrossOriginIframes",
        "BackForwardCache",
    ];
    if block_third_party_cookies {
        enable_features.push("ForceThirdPartyCookieBlocking");
        enable_features.push("ThirdPartyStoragePartitioning");
        parts.push("--test-third-party-cookie-phaseout".to_owned());
    }
    parts.push(format!("--enable-features={}", enable_features.join(",")));
    parts.join(" ")
}

fn environment_options() -> ICoreWebView2EnvironmentOptions {
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_is_custom_crash_reporting_enabled(true);
        options.set_allow_single_sign_on_using_os_primary_account(false);
        options.set_are_browser_extensions_enabled(true);
        let arguments = build_browser_arguments(
            silentfox::proxy::webview_arguments(),
            crate::motion::enabled(),
            BLOCK_THIRD_PARTY_COOKIES.get() == Some(&true),
        );
        if !arguments.is_empty() {
            options.set_additional_browser_arguments(arguments);
        }
    }
    options.into()
}

const SURFACE_COLOR: COREWEBVIEW2_COLOR = COREWEBVIEW2_COLOR {
    A: 255,
    R: 36,
    G: 36,
    B: 36,
};
impl Tab {
    pub fn start(
        token: u64,
        parent: isize,
        folder: &Path,
        shared: Option<SharedRuntime>,
        addons: Rc<RefCell<Addons>>,
        events: Events,
    ) {
        let request = Rc::new(Opening {
            token,
            parent,
            package: std::env::current_exe()
                .ok()
                .map(|exe| exe.with_file_name("full-extensions").join("uBlock0.chromium"))
                .unwrap_or_else(|| {
                    folder
                        .with_file_name("full-extensions")
                        .join("uBlock0.chromium")
                }),
            addons,
            events,
        });
        let result = if let Some((env, id)) = shared {
            request.clone().controller(env, Some(id))
        } else {
            unsafe {
                crate::startup_timing::mark("runtime_requested");
                let options = environment_options();
                let open = request.clone();
                let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                    move |hr, env| {
                        crate::startup_timing::mark("environment_ready");
                        let result = hr
                            .and_then(|_| {
                                env.ok_or_else(|| {
                                    windows::core::Error::from(windows::Win32::Foundation::E_FAIL)
                                })
                            })
                            .and_then(|env| open.clone().controller(env, None));
                        if let Err(e) = result {
                            open.fail(e)
                        }
                        Ok(())
                    },
                ));
                CreateCoreWebView2EnvironmentWithOptions(
                    PCWSTR::null(),
                    &HSTRING::from(folder.as_os_str()),
                    &options,
                    &handler,
                )
            }
        };
        if let Err(e) = result {
            request.fail(e)
        }
    }
    unsafe fn configure(
        &self,
        addons: Rc<RefCell<Addons>>,
        nonce: Rc<str>,
    ) -> windows::core::Result<()> {
        let events = self.events.clone();
        let core = &self.core;
        let id = self.id;
        let settings = core.Settings()?;
        settings.SetIsWebMessageEnabled(true)?;
        settings.SetAreHostObjectsAllowed(false)?;
        if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
            s.SetIsPasswordAutosaveEnabled(false)?;
            s.SetIsGeneralAutofillEnabled(false)?;
        }
        if let Ok(s) = settings.cast::<ICoreWebView2Settings8>() {
            let _ = s.SetIsReputationCheckingRequired(false);
        }
        let mut token = 0;
        self.internal_nonce.replace(nonce.to_string());
        let middle_click: MiddleClickState = Rc::new(Cell::new((false, None)));
        {
            let nonce_msg = nonce.clone();
            let state_msg = middle_click.clone();
            let internal_flag = self.internal_mode.clone();
            let internal_events = events.clone();
            let _ = core.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |view, args| {
                    if let Some(args) = args {
                        let message = text(|p| args.TryGetWebMessageAsString(p));
                        if internal_flag.get()
                            && view.as_ref().is_some_and(|v| {
                                let src = text(|p| v.Source(p));
                                src.is_empty()
                                    || src == "about:blank"
                                    || src.starts_with("data:text/html")
                            })
                            && message.starts_with('{')
                        {
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&message) {
                                if v["sf_internal"].as_bool() == Some(true)
                                    && v["nonce"].as_str() == Some(nonce_msg.as_ref())
                                {
                                    internal_events
                                        .borrow()
                                        .post(Event::InternalMessage(id, message));
                                    return Ok(());
                                }
                            }
                        }
                        handle_middle_click_message(&message, &nonce_msg, &state_msg);
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
        if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
            let nonce_frame = nonce.clone();
            let state_frame = middle_click.clone();
            let _ = core4.add_FrameCreated(
                &FrameCreatedEventHandler::create(Box::new(move |_, args| {
                    if let Some(frame) = args.and_then(|a| a.Frame().ok()) {
                        track_frame_middle_click(&frame, nonce_frame.clone(), state_frame.clone());
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
        image_context_menu(core, &self.env, events.clone(), id, middle_click.clone())?;
        self.track_favicon();
        self.track_audio();
        let blocks = self.permission_blocks.clone();
        core.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
                    a.PermissionKind(&mut kind)?;
                    let kinds = [
                        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION,
                        COREWEBVIEW2_PERMISSION_KIND_CAMERA,
                        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
                        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
                    ];
                    if kinds
                        .iter()
                        .position(|k| *k == kind)
                        .is_some_and(|i| blocks.get()[i])
                    {
                        if let Ok(v) = a.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
                            v.SetSavesInProfile(false)?;
                        }
                        a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Keep SilentFox's native loading surface visible until this controller has a document.
        // Older runtimes and error pages can deliver NavigationCompleted without DOMContentLoaded.
        let first = Rc::new(std::cell::Cell::new(true));
        let present = {
            let events = events.clone();
            let startup = self.ubo_start.clone();
            let internal_flag = self.internal_mode.clone();
            move |v: &ICoreWebView2| {
                if first.get()
                    && startup.borrow().is_none()
                    && (internal_flag.get()
                        || !matches!(text(|p| v.Source(p)).as_str(), "" | "about:blank"))
                {
                    first.set(false);
                    events.borrow().post(Event::DocumentReady(id));
                }
            }
        };
        let focus_ready = {
            let signal = events.clone();
            let last = Cell::new(None);
            move |navigation| {
                if last.replace(Some(navigation)) != Some(navigation) {
                    signal.borrow().post(Event::PageFocus(id));
                }
            }
        };
        let focus_ready = Rc::new(focus_ready);
        if let Ok(web) = core.cast::<ICoreWebView2_2>() {
            let present = present.clone();
            let loading = self.loading.clone();
            let focus_ready = focus_ready.clone();
            web.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |v, args| {
                    if let Some(v) = v {
                        present(&v);
                    }
                    if let Some(args) = args {
                        let mut navigation = 0;
                        args.NavigationId(&mut navigation)?;
                        if loading.get() == Some(navigation) {
                            focus_ready(navigation);
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        let startup = self.ubo_start.clone();
        let ubo_gated_completed = self.ubo_gated.clone();
        let ubo_nonce = nonce;
        let loading = self.loading.clone();
        let signal = events.clone();
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |v, args| {
                let mut navigation = 0;
                if let Some(args) = &args {
                    args.NavigationId(&mut navigation)?;
                }
                let current = loading.get() == Some(navigation);
                if current {
                    loading.set(None);
                    signal.borrow().post(Event::Loading(id));
                }
                if let Some(v) = v {
                    let source = text(|p| v.Source(p));
                    let gate = startup
                        .borrow()
                        .as_ref()
                        .filter(|(page, _)| page == &source)
                        .cloned();
                    if let Some((page, target)) = gate {
                        let mut success = BOOL::default();
                        if let Some(args) = args {
                            args.IsSuccess(&mut success)?;
                        }
                        ubo_gated_completed.set(true);
                        if !success.as_bool() || wait_for_ubo(&v, &page, &target, &ubo_nonce).is_err() {
                            startup.borrow_mut().take();
                            v.Navigate(&HSTRING::from(target.as_str()))?;
                        }
                        return Ok(());
                    }
                    ubo_gated_completed.set(false);
                    present(&v);
                    if current {
                        let mut success = BOOL::default();
                        if let Some(args) = &args {
                            args.IsSuccess(&mut success)?;
                        }
                        if success.as_bool() {
                            focus_ready(navigation);
                        }
                    }
                    if https(&source).is_some_and(|u| {
                        u.host_str() == Some("addons.mozilla.org") && u.port().is_none()
                    }) {
                        let script = HSTRING::from(include_str!("amo-install.js"));
                        v.ExecuteScript(&script, None)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        let signal = events.clone();
        let committed_source = Rc::new(RefCell::new(None));
        let source_at_change = committed_source.clone();
        core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |view, args| {
                if let Some(view) = view {
                    let source = crate::url_drop::parse(&text(|p| view.Source(p)));
                    let prior = source_at_change.replace(source.clone());
                    let mut new_document = BOOL::default();
                    if let Some(args) = args {
                        args.IsNewDocument(&mut new_document)?;
                        if !new_document.as_bool() && source.zip(prior).is_some_and(|(url, prior)| {
                            url.host_str().is_some_and(|h| h == "youtube.com" || h.ends_with(".youtube.com"))
                                && (url.path(), url.query()) != (prior.path(), prior.query())
                        }) {
                            signal.borrow().post(Event::PageFocus(id));
                        }
                    }
                }
                signal.borrow().post(Event::Changed(id));
                Ok(())
            })),
            &mut token,
        )?;
        let signal = events.clone();
        core.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |_, _| {
                signal.borrow().post(Event::Changed(id));
                Ok(())
            })),
            &mut token,
        )?;
        let signal = events.clone();
        core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                signal.borrow().post(Event::Changed(id));
                Ok(())
            })),
            &mut token,
        )?;
        let filters = addons.clone();
        let native_filtering = !self.full_ubo;
        let dashboard = self.dashboard();
        let options_url = self.options_url.clone();
        let startup = self.ubo_start.clone();
        let ubo_gated_starting = self.ubo_gated.clone();
        let from_popup_starting = self.from_popup.clone();
        let youtube_check_starting = self.youtube_startup_check && self.extension_id.is_some();
        let last_clean_yt: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let http_navigation = self.http.clone();
        let loading = self.loading.clone();
        let internal_starting = self.internal_mode.clone();
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new({
                let action_events = events.clone();
                move |v, a| {
                    if let Some(a) = a {
                        let mut navigation_id = 0;
                        a.NavigationId(&mut navigation_id)?;
                        let s = text(|p| a.Uri(p));
                        if internal_starting.get()
                            && (s == "about:blank" || s.starts_with("data:text/html"))
                        {
                            return Ok(());
                        }
                        if loading.replace(Some(navigation_id)) != Some(navigation_id) {
                            action_events.borrow().post(Event::Loading(id));
                        }
                        if startup
                            .borrow()
                            .as_ref()
                            .is_some_and(|(page, _)| page == &s)
                        {
                            return Ok(());
                        }
                        startup.borrow_mut().take();
                        if let Some(target) = https(&s).filter(|u| is_youtube_url(u)) {
                            let canonical = canonicalize_youtube_url(&target);
                            let mut redirected = BOOL::default();
                            let _ = a.IsRedirected(&mut redirected);
                            let popup_handoff = from_popup_starting.replace(false);
                            let needs_ubo_wait = youtube_check_starting
                                && !UBO_READY.load(Ordering::Relaxed)
                                && !ubo_gated_starting.get();
                            let redirected_to_yt = youtube_check_starting
                                && (redirected.as_bool() || canonical.as_str() != target.as_str())
                                && last_clean_yt.borrow().as_deref() != Some(canonical.as_str());
                            if popup_handoff || needs_ubo_wait || redirected_to_yt {
                                if redirected_to_yt {
                                    last_clean_yt.replace(Some(canonical.as_str().to_owned()));
                                }
                                a.SetCancel(true)?;
                                action_events.borrow().post(Event::WaitForUbo(id, canonical));
                                return Ok(());
                            }
                            last_clean_yt.borrow_mut().take();
                        } else {
                            last_clean_yt.borrow_mut().take();
                        }
                        let mut http = http_navigation.borrow_mut();
                        let step = http.step.take();
                        let retry_url = http.retry_url.take();
                        http.visit.take();
                        if let Some(target) = https(&s).filter(|u| {
                            silentfox::catalog::is_listing(u)
                                && u.query() == Some("silentfox-action=install")
                        }) {
                            a.SetCancel(true)?;
                            let mut user = BOOL::default();
                            a.IsUserInitiated(&mut user)?;
                            if user.as_bool() {
                                if let Some(mut current) =
                                    v.and_then(|v| https(&text(|p| v.Source(p)))).filter(|u| {
                                        silentfox::catalog::is_listing(u)
                                            && u.path() == target.path()
                                    })
                                {
                                    current.set_query(None);
                                    current.set_fragment(None);
                                    action_events.borrow().post(Event::Listing(id, current));
                                }
                            }
                            return Ok(());
                        }
                        if let Some(address) =
                            crate::url_drop::parse(&s).filter(|url| url.scheme() == "http")
                        {
                            if native_filtering && filters.borrow().blocked(&address) {
                                a.SetCancel(true)?;
                                return Ok(());
                            }
                            let allowed = retry_url.as_ref() == Some(&address);
                            let retry = if allowed { None } else { step };
                            if !allowed {
                                // Block unconfirmed HTTP navigations before any fetch or cache read.
                                a.SetCancel(true)?;
                            }
                            let mut request_url = address.clone();
                            request_url.set_fragment(None);
                            http.visit = Some(HttpVisit {
                                id: navigation_id,
                                address: address.clone(),
                                request_url,
                                allowed,
                                retry,
                                requests: Vec::new(),
                            });
                            if !allowed {
                                action_events.borrow().post(Event::InsecureNavigation(
                                    id,
                                    navigation_id,
                                    address,
                                ));
                            }
                            return Ok(());
                        }
                        if s != "about:blank"
                            && !options_url.borrow().as_ref().is_some_and(|u| {
                                if s.split('#').next() == Some(u.as_str()) {
                                    return true;
                                }
                                // Allow same-extension sub-pages (e.g. uBO dashboard tabs, logger, settings)
                                if let Some(rest) = u.strip_prefix("chrome-extension://") {
                                    if let Some(ext_id) = rest.split('/').next() {
                                        let prefix = format!("chrome-extension://{ext_id}/");
                                        return s.starts_with(&prefix);
                                    }
                                }
                                false
                            })
                            && dashboard
                                .as_ref()
                                .is_none_or(|u| s.split('#').next() != Some(u.as_str()))
                            && https(&s)
                                .is_none_or(|u| native_filtering && filters.borrow().blocked(&u))
                        {
                            a.SetCancel(true)?;
                        }
                    }
                    Ok(())
                }
            })),
            &mut token,
        )?;
        let signal = events.clone();
        let middle_popup = middle_click.clone();
        core.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, a| {
                if let Some(a) = a {
                    a.SetHandled(true)?;
                    let mut user = BOOL::default();
                    a.IsUserInitiated(&mut user)?;
                    let s = text(|p| a.Uri(p));
                    if user.as_bool() {
                        let mbutton = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(VK_MBUTTON);
                        let lbutton = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(VK_LBUTTON);
                        let rbutton = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(VK_RBUTTON);
                        let middle = is_middle_click_popup(middle_popup.get(), mbutton, lbutton, rbutton);
                        if let Some(url) = crate::url_drop::parse(&s) {
                            if middle || should_open_clean_tab(&url) {
                                signal.borrow().post(Event::OpenLink(id, url, !middle));
                            } else {
                                let d = a.GetDeferral()?;
                                signal.borrow().post(Event::Popup(id, a, d, true));
                            }
                        } else if s.is_empty() || s == "about:blank" {
                            let d = a.GetDeferral()?;
                            signal.borrow().post(Event::Popup(id, a, d, !middle));
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        let dl_events = events.clone();
        if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
            let _ = core4.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, a| {
                    let Some(a) = a else { return Ok(()) };
                    let _ = a.SetHandled(true);
                    let op = a.DownloadOperation()?;
                    let path = text(|p| a.ResultFilePath(p));
                    let uri = text(|p| op.Uri(p));
                    let filename = std::path::Path::new(&path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .filter(|n| !n.is_empty())
                        .unwrap_or("Download")
                        .to_string();
                    let mut total = 0i64;
                    let _ = op.TotalBytesToReceive(&mut total);
                    let mut received = 0i64;
                    let _ = op.BytesReceived(&mut received);
                    let dl_id = NEXT_DOWNLOAD_ID
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let info = DownloadInfo {
                        id: dl_id,
                        filename: filename.clone(),
                        path: path.clone(),
                        uri,
                        received,
                        total,
                        state: DownloadState::InProgress,
                        paused: false,
                        operation: Some(op.clone()),
                    };
                    dl_events.borrow().post(Event::Download(info.clone()));
                    let ev_bytes = dl_events.clone();
                    let info_bytes = info.clone();
                    let _ = op.add_BytesReceivedChanged(
                        &BytesReceivedChangedEventHandler::create(Box::new(move |sender, _| {
                            if let Some(op) = sender {
                                let mut rec = 0i64;
                                let mut tot = 0i64;
                                let _ = op.BytesReceived(&mut rec);
                                let _ = op.TotalBytesToReceive(&mut tot);
                                let mut updated = info_bytes.clone();
                                updated.received = rec;
                                updated.total = tot;
                                ev_bytes.borrow().post(Event::Download(updated));
                            }
                            Ok(())
                        })),
                        &mut 0,
                    );
                    let ev_state = dl_events.clone();
                    let info_state = info;
                    let _ = op.add_StateChanged(
                        &StateChangedEventHandler::create(Box::new(move |sender, _| {
                            if let Some(op) = sender {
                                let mut st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                                let _ = op.State(&mut st);
                                let mut rec = 0i64;
                                let mut tot = 0i64;
                                let mut can_resume = BOOL(0);
                                let _ = op.BytesReceived(&mut rec);
                                let _ = op.TotalBytesToReceive(&mut tot);
                                let _ = op.CanResume(&mut can_resume);
                                let mut updated = info_state.clone();
                                updated.received = rec;
                                updated.total = tot;
                                if st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                                    updated.state = DownloadState::Completed;
                                    updated.paused = false;
                                } else if st == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED
                                    && can_resume.as_bool()
                                {
                                    updated.state = DownloadState::InProgress;
                                    updated.paused = true;
                                } else if st == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                                    updated.state = DownloadState::Interrupted;
                                    updated.paused = false;
                                } else {
                                    updated.state = DownloadState::InProgress;
                                    updated.paused = false;
                                }
                                ev_state.borrow().post(Event::Download(updated));
                            }
                            Ok(())
                        })),
                        &mut 0,
                    );
                    Ok(())
                })),
                &mut token,
            );
        }
        let find_events = events.clone();
        if let Ok(core28) = core.cast::<ICoreWebView2_28>() {
            if let Ok(find) = core28.Find() {
                let ev1 = find_events.clone();
                let _ = find.add_ActiveMatchIndexChanged(
                    &FindActiveMatchIndexChangedEventHandler::create(Box::new(move |f, _| {
                        if let Some(f) = f {
                            let mut active = 0i32;
                            let mut count = 0i32;
                            let _ = f.ActiveMatchIndex(&mut active);
                            let _ = f.MatchCount(&mut count);
                            ev1.borrow().post(Event::FindMatches(id, active, count));
                        }
                        Ok(())
                    })),
                    &mut 0,
                );
                let ev2 = find_events;
                let _ = find.add_MatchCountChanged(
                    &FindMatchCountChangedEventHandler::create(Box::new(move |f, _| {
                        if let Some(f) = f {
                            let mut active = 0i32;
                            let mut count = 0i32;
                            let _ = f.ActiveMatchIndex(&mut active);
                            let _ = f.MatchCount(&mut count);
                            ev2.borrow().post(Event::FindMatches(id, active, count));
                        }
                        Ok(())
                    })),
                    &mut 0,
                );
            }
        }
        let shortcut_keys = self.shortcut_keys.clone();
        self.controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, a| {
                if let Some(a) = a {
                    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                    a.KeyEventKind(&mut kind)?;
                    let mut key = 0;
                    a.VirtualKey(&mut key)?;
                    if matches!(kind, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN | COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN)
                        && !matches!(key as u16, 0x10..=0x12 | 0x5B | 0x5C)
                    {
                        middle_click.set((false, None));
                        drain_middle_button();
                    }
                    let modifiers = crate::shortcuts::modifiers();
                    let action = shortcut_keys.borrow().action(key as u16, modifiers);
                    if matches!(kind, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN | COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN)
                        && (action.is_some() || crate::shortcuts::Bindings::owns_default(key as u16, modifiers))
                    {
                        a.SetHandled(true)?;
                        let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                        a.PhysicalKeyStatus(&mut status)?;
                        if let Some(action) = action.filter(|_| !status.WasKeyDown.as_bool()) {
                            events.borrow().post(Event::Key(id, action));
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        let native_filtering = !self.full_ubo;
        core.AddWebResourceRequestedFilter(
            windows::core::w!("http://*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        )?;
        if native_filtering {
            core.AddWebResourceRequestedFilter(
                windows::core::w!("https://*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            )?;
        }
        let env = self.env.clone();
        let http = self.http.clone();
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |v, a| {
                if let (Some(v), Some(a)) = (v, a) {
                    let req = a.Request()?;
                    let uri = text(|p| req.Uri(p));
                    let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_OTHER;
                    a.ResourceContext(&mut context)?;
                    let address = crate::url_drop::parse(&uri);
                    if uri.starts_with("http:") {
                        let mut http = http.borrow_mut();
                        let document = context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT;
                        let nested_frame = document
                            && req.Headers().is_ok_and(|headers| {
                                matches!(
                                    text(|p| headers
                                        .GetHeader(windows::core::w!("Sec-Fetch-Dest"), p))
                                    .as_str(),
                                    "iframe" | "frame"
                                )
                            });
                        let top_document = document && !nested_frame;
                        let permitted = address.as_ref().is_some_and(|u| {
                            if top_document {
                                http.visit
                                    .as_ref()
                                    .is_some_and(|visit| visit.allowed && visit.request_url == *u)
                            } else {
                                crate::url_drop::parse(&text(|p| v.Source(p))).is_some_and(
                                    |source| http.allowed_origin.as_ref() == Some(&source.origin()),
                                )
                            }
                        });
                        if !permitted {
                            let deny = env.CreateWebResourceResponse(
                                None,
                                204,
                                windows::core::w!("No Content"),
                                windows::core::w!("Cache-Control: no-store\r\nContent-Length: 0"),
                            )?;
                            if let Some(visit) = http.visit.as_mut().filter(|visit| {
                                !visit.allowed
                                    && visit.retry.is_none()
                                    && top_document
                                    && address.as_ref() == Some(&visit.request_url)
                            }) {
                                visit.requests.push(HeldRequest {
                                    args: a.clone(),
                                    defer: a.GetDeferral()?,
                                    deny: Some(deny),
                                });
                            } else {
                                a.SetResponse(&deny)?;
                            }
                            return Ok(());
                        }
                    }
                    let mut blocked_host: Option<(String, bool)> = None;
                    let blocked = native_filtering
                        && address.is_some_and(|u| {
                            if context != COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
                                && u.host_str()
                                    .is_some_and(silentfox::tracker_block::is_blocked)
                            {
                                blocked_host = Some((
                                    u.host_str().unwrap_or_default().to_owned(),
                                    true,
                                ));
                                return true;
                            }
                            let f = addons.borrow();
                            if f.host_blocked(&u) {
                                blocked_host = Some((
                                    u.host_str().unwrap_or_default().to_owned(),
                                    false,
                                ));
                                return true;
                            }
                            let source = committed_source.borrow();
                            let fallback;
                            let src = if let Some(src) = source.as_ref() {
                                src
                            } else {
                                fallback = crate::url_drop::parse(&text(|p| v.Source(p)));
                                fallback.as_ref().unwrap_or(&u)
                            };
                            let kind = match context {
                                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "document",
                                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
                                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
                                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
                                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
                                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
                                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
                                | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
                                _ => "other",
                            };
                            if f.network_blocked(&u, src, kind) {
                                blocked_host = Some((
                                    u.host_str().unwrap_or_default().to_owned(),
                                    false,
                                ));
                                true
                            } else {
                                false
                            }
                        });
                    if blocked {
                        if let Some((host, is_tracker)) = blocked_host {
                            crate::privacy_stats::record_block(&host, is_tracker);
                        }
                        let denied = env.CreateWebResourceResponse(
                            None,
                            403,
                            windows::core::w!("Blocked by SilentFox"),
                            windows::core::w!("Content-Length: 0"),
                        )?;
                        a.SetResponse(&denied)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        Ok(())
    }
    pub fn runtime_version(&self) -> String {
        unsafe { text(|p| self.env.BrowserVersionString(p)) }
    }
    fn track_favicon(&self) {
        let Ok(core) = self.core.cast::<ICoreWebView2_15>() else {
            return;
        };
        let favicon = self.favicon.clone();
        let events = self.events.clone();
        let revision = self.favicon_revision.clone();
        let id = self.id;
        let handler = FaviconChangedEventHandler::create(Box::new(move |core, _| {
            let Some(core) = core.and_then(|core| core.cast::<ICoreWebView2_15>().ok()) else {
                return Ok(());
            };
            let current = revision.get().wrapping_add(1);
            revision.set(current);
            if text(|p| unsafe { core.FaviconUri(p) }).is_empty() {
                if favicon.borrow_mut().take().is_some() {
                    events.borrow().post(Event::Favicon(id, None));
                }
                return Ok(());
            }
            let favicon = favicon.clone();
            let events = events.clone();
            let revision = revision.clone();
            let source = crate::url_drop::parse(&text(|p| unsafe { core.Source(p) }));
            let callback = GetFaviconCompletedHandler::create(Box::new(move |status, stream| {
                if revision.get() == current {
                    let bytes = status.ok().and(stream).as_ref().and_then(read_favicon_bytes);
                    let Some(bytes) = bytes else {
                        favicon.replace(None);
                        events.borrow().post(Event::Favicon(id, None));
                        return Ok(());
                    };
                    let digest = sha256_bytes(&bytes);
                    let cached = favicon_cache()
                        .lock()
                        .ok()
                        .and_then(|cache| cache.get(&digest).cloned());
                    if let Some(bmp) = cached {
                        let rc = Rc::new(bmp);
                        favicon.replace(Some(rc.clone()));
                        events.borrow().post(Event::Favicon(id, source.clone().zip(Some(rc))));
                    } else {
                        let notice = events.borrow().1;
                        let _ = favicon_worker().send(FaviconJob {
                            tab_id: id,
                            rev: current,
                            digest,
                            bytes,
                            source: source.clone(),
                            notice,
                        });
                    }
                }
                Ok(())
            }));
            let _ = unsafe { core.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &callback) };
            Ok(())
        }));
        let _ = unsafe { core.add_FaviconChanged(&handler, &mut 0) };
    }

    pub fn apply_decoded_favicon(
        &self,
        rev: u64,
        bitmap: Option<Bitmap>,
    ) -> Option<Option<Rc<Bitmap>>> {
        if self.favicon_revision.get() != rev {
            return None;
        }
        let icon = bitmap.map(Rc::new);
        self.favicon.replace(icon.clone());
        Some(icon)
    }

    pub fn favicon(&self) -> Option<Rc<Bitmap>> {
        self.favicon.borrow().clone()
    }

    pub fn move_to_window(&self, parent: isize, events: &Events) -> Result<(), String> {
        self.set_parent(parent)?;
        self.events.replace(events.clone());
        self.restore_surface(parent);
        Ok(())
    }
    pub fn set_parent(&self, parent: isize) -> Result<(), String> {
        result(unsafe { self.controller.SetParentWindow(HWND(parent as _)) })
    }
    pub fn listing_progress(&self, listing: &Url, busy: bool) {
        let detail = serde_json::json!({"path": listing.path(), "busy": busy});
        let script = format!("if(location.origin==='https://addons.mozilla.org')window.dispatchEvent(new CustomEvent('silentfox-install-progress',{{detail:{detail}}}))");
        let _ = unsafe { self.core.ExecuteScript(&HSTRING::from(script), None) };
    }
    pub fn open_options(&self, page: &crate::webpackages::OptionsPage) -> Result<(), String> {
        let url = page
            .url(self.extension_id.as_deref())
            .ok_or("Extension settings unavailable.")?;
        self.open_extension_url(&url)
    }
    pub fn open_extension_url(&self, url: &Url) -> Result<(), String> {
        if url.scheme() != "chrome-extension" {
            return Err("Invalid extension URL.".into());
        }
        let Some(host) = url.host_str() else {
            return Err("Invalid extension URL.".into());
        };
        if host.len() != 32 || !host.bytes().all(|c| (b'a'..=b'p').contains(&c)) {
            return Err("Invalid extension URL.".into());
        }
        let mut allowed = url.clone();
        allowed.set_fragment(None);
        self.options_url.replace(Some(allowed.into()));
        self.navigate(url)
    }
    pub fn internal_nonce(&self) -> String {
        self.internal_nonce.borrow().clone()
    }
    pub fn load_internal_html(&self, html: &str, show: bool) -> Result<(), String> {
        self.wake();
        self.internal_mode.set(true);
        self.http.borrow_mut().step = None;
        self.ubo_start.borrow_mut().take();
        self.from_popup.set(false);
        self.presentable.set(true);
        let outcome = result(unsafe { self.core.NavigateToString(&HSTRING::from(html)) });
        if outcome.is_ok() {
            self.visible(show);
        }
        outcome
    }
    pub fn post_internal_state(&self, json: &str) {
        if self.internal_mode.get() {
            let _ = unsafe { self.core.PostWebMessageAsString(&HSTRING::from(json)) };
        }
    }
    pub fn navigate(&self, url: &Url) -> Result<(), String> {
        let url = canonicalize_youtube_url(url);
        self.wake();
        self.internal_mode.set(false);
        self.http.borrow_mut().step = None;
        self.ubo_start.borrow_mut().take();
        self.from_popup.set(false);
        if self.youtube_startup_check
            && !UBO_READY.load(Ordering::Relaxed)
            && !self.ubo_gated.get()
            && should_open_clean_tab(&url)
        {
            if let Some(id) = &self.extension_id {
                let page = format!("chrome-extension://{id}/blank.html");
                self.ubo_start.replace(Some((page.clone(), url.clone())));
                if unsafe { self.core.Navigate(&HSTRING::from(page)) }.is_ok() {
                    return Ok(());
                }
                self.ubo_start.borrow_mut().take();
            }
        }
        result(unsafe { self.core.Navigate(&HSTRING::from(url.as_str())) })
    }
    pub fn is_loading(&self) -> bool {
        self.loading.get().is_some() || self.ubo_start.borrow().is_some()
    }
    pub fn stop_loading(&self) {
        let startup = self.ubo_start.borrow_mut().take();
        self.loading.set(None);
        self.http.borrow_mut().visit.take();
        unsafe {
            if startup.is_some() {
                let script = HSTRING::from("window.silentfoxStopLoading = true");
                let _ = self.core.ExecuteScript(&script, None);
            }
            let _ = self.core.Stop();
        }
    }
    pub(super) fn fill_login(&self, login: &crate::logins::Login) -> Result<(), &'static str> {
        let source = unsafe { text(|value| self.core.Source(value)) };
        let url = https(&source).ok_or("Open the saved login's HTTPS website first.")?;
        if url.origin().ascii_serialization() != login.origin {
            return Err("Open the saved login's HTTPS website first.");
        }
        let payload = zeroize::Zeroizing::new(serde_json::to_string(login).map_err(|_| "Could not prepare the login.")?);
        let script = zeroize::Zeroizing::new(format!(r#"
            ((login) => {{
              if (!isSecureContext || location.origin !== login.origin) return;
              const fields = [...document.querySelectorAll('input[type="password"]')].filter(
                el => !el.disabled && !el.readOnly && el.getClientRects().length
              );
              const password = fields.includes(document.activeElement) ? document.activeElement :
                fields.length === 1 ? fields[0] : null;
              if (!password) return;
              const form = password.form;
              if (form && new URL(form.action, location.href).origin !== login.origin) return;
              const user = (form || document).querySelector('input[autocomplete="username"], input[type="email"], input[name="username"], input[name="login"]');
              const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
              if (user && !user.disabled && !user.readOnly && user.getClientRects().length) {{
                set.call(user, login.username);
                user.dispatchEvent(new Event("input", {{bubbles:true}}));
              }}
              set.call(password, login.password);
              password.dispatchEvent(new Event("input", {{bubbles:true}}));
            }})({});"#, payload.as_str()));
        unsafe { self.core.ExecuteScript(&HSTRING::from(script.as_str()), None) }.map_err(|_| "Could not fill the login.")
    }
    pub fn attach_popup(
        &self,
        request: &ICoreWebView2NewWindowRequestedEventArgs,
        active: bool,
    ) -> Result<(), String> {
        unsafe {
            self.from_popup.set(true);
            let mut address = PWSTR::null();
            result(request.Uri(&mut address))?;
            let address = CoTaskMemPWSTR::from(address).to_string();
            result(request.SetNewWindow(&self.core))?;
            if matches!(address.as_str(), "" | "about:blank") {
                self.present(active);
            } else {
                // Attaching a link popup starts navigation when its deferral
                // completes. Keep the native loading page until DocumentReady.
                self.visible(active);
            }
            Ok(())
        }
    }
    pub fn install_package(
        &self,
        folder: tempfile::TempDir,
        mut record: crate::webpackages::Installed,
        events: Events,
    ) -> Result<(), String> {
        unsafe {
            let profile = result(
                self.core
                    .cast::<ICoreWebView2_13>()
                    .and_then(|c| c.Profile())
                    .and_then(|p| p.cast::<ICoreWebView2Profile7>()),
            )?;
            let lock = crate::webpackages::install_lock(&record.guid)?;
            let path = HSTRING::from(folder.path().as_os_str());
            result(profile.AddBrowserExtension(
                &path,
                &ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, ext| {
                    let status = (|| {
                        result(hr)?;
                        let ext = ext.ok_or("WebView2 did not return the extension.")?;
                        record.id = text(|p| ext.Id(p));
                        let mut enabled = BOOL::default();
                        result(ext.IsEnabled(&mut enabled))?;
                        record.enabled = enabled.as_bool();
                        let installed = folder.keep();
                        record.registered_path = Some(installed.clone());
                        record.folder = installed
                            .file_name()
                            .unwrap()
                            .to_string_lossy()
                            .into_owned();
                        crate::webpackages::remember(&record)?;
                        Ok(format!("{} installed in SilentFox web tabs.", record.name))
                    })();
                    drop(lock);
                    events.post(Event::ExtensionResult(status));
                    Ok(())
                })),
            ))
        }
    }
    pub fn change_package(
        &self,
        id: String,
        enabled: Option<bool>,
        events: Events,
    ) -> Result<(), String> {
        unsafe {
            let profile = result(
                self.core
                    .cast::<ICoreWebView2_13>()
                    .and_then(|c| c.Profile())
                    .and_then(|p| p.cast::<ICoreWebView2Profile7>()),
            )?;
            let bundled = id == "web:ubo";
            if bundled || self.extension_id.as_deref() == Some(id.as_str()) {
                UBO_READY.store(false, Ordering::Relaxed);
            }
            let id = if bundled {
                self.extension_id
                    .clone()
                    .ok_or("Bundled extension unavailable.")?
            } else {
                id
            };
            result(profile.GetBrowserExtensions(
                &ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
                    let start = (|| {
                        result(hr)?;
                        let list = list.ok_or("Extension inventory unavailable.")?;
                        let mut count = 0;
                        result(list.Count(&mut count))?;
                        for i in 0..count {
                            let ext = result(list.GetValueAtIndex(i))?;
                            if text(|p| ext.Id(p)) == id {
                                let complete = events.clone();
                                let key = id.clone();
                                let done = move |hr: windows::core::Result<()>| {
                                    let status = result(hr)
                                        .and_then(|_| {
                                            if bundled {
                                                if let Some(on) = enabled {
                                                    crate::webpackages::set_bundled(on)
                                                } else {
                                                    crate::webpackages::remove_bundled()
                                                }
                                            } else {
                                                crate::webpackages::changed(&key, enabled)
                                            }
                                        })
                                        .map(|_| "Extension updated.".into());
                                    complete.post(Event::ExtensionResult(status));
                                    Ok(())
                                };
                                return result(if let Some(on) = enabled {
                                    ext.Enable(
                                        on,
                                        &BrowserExtensionEnableCompletedHandler::create(Box::new(
                                            done,
                                        )),
                                    )
                                } else {
                                    ext.Remove(&BrowserExtensionRemoveCompletedHandler::create(
                                        Box::new(done),
                                    ))
                                });
                            }
                        }
                        Err("Extension not found in this profile.".into())
                    })();
                    if let Err(e) = start {
                        events.post(Event::ExtensionResult(Err(e)))
                    }
                    Ok(())
                })),
            ))
        }
    }
    pub fn dashboard(&self) -> Option<Url> {
        Url::parse(&format!(
            "chrome-extension://{}/dashboard.html",
            self.extension_id.as_ref()?
        ))
        .ok()
    }
    pub fn resize(&self, parent: isize) {
        unsafe {
            let mut r = RECT::default();
            if windows::Win32::UI::WindowsAndMessaging::GetClientRect(HWND(parent as _), &mut r)
                .is_ok()
            {
                let _ = self.controller.SetBounds(r);
            }
        }
    }
    pub fn notify_position_changed(&self) {
        unsafe {
            let _ = self.controller.NotifyParentWindowPositionChanged();
        }
    }
    pub fn restore_surface(&self, parent: isize) {
        self.resize(parent);
        self.notify_position_changed();
        self.visible(true);
    }
    pub fn present(&self, show: bool) {
        self.presentable.set(true);
        // Restore WebView2's regular document backdrop for pages without an explicit CSS color.
        unsafe {
            if let Ok(c) = self.controller.cast::<ICoreWebView2Controller2>() {
                let _ = c.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 255,
                    R: 255,
                    G: 255,
                    B: 255,
                });
            }
        }
        self.visible(show);
    }
    pub fn is_presentable(&self) -> bool {
        self.presentable.get()
    }
    pub fn probe_video_focus(&self) {
        if !self.is_presentable() || self.ubo_start.borrow().is_some() {
            return;
        }
        let source = text(|value| unsafe { self.core.Source(value) });
        if !matches!(Url::parse(&source).ok().as_ref().map(Url::scheme), Some("http" | "https")) {
            return;
        }
        let id = self.id;
        let events = self.events.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |status, output| {
            if status.is_ok() && output == "true" {
                events.borrow().post(Event::VideoFocus(id, source));
            }
            Ok(())
        }));
        let script = HSTRING::from(concat!("(", include_str!("page-focus.js"), ")(false)"));
        let _ = unsafe { self.core.ExecuteScript(&script, &handler) };
    }
    pub fn focus_video(&self) {
        unsafe {
            if self.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC).is_ok() {
                let script = HSTRING::from(concat!("(", include_str!("page-focus.js"), ")(true)"));
                let _ = self.core.ExecuteScript(&script, None);
            }
        }
    }
    pub fn is_suspended(&self) -> bool {
        self.suspended.get()
    }
    pub fn is_playing_audio(&self) -> bool {
        self.playing_audio.get()
    }
    pub fn suspend(&self) {
        if self.suspended.get()
            || self.playing_audio.get()
            || self.ubo_start.borrow().is_some()
            || self.loading.get().is_some()
        {
            return;
        }
        let Ok(core3) = self.core.cast::<ICoreWebView2_3>() else {
            return;
        };
        unsafe {
            let _ = self.controller.SetIsVisible(false);
            let flag = self.suspended.clone();
            let handler = TrySuspendCompletedHandler::create(Box::new(move |status, ok| {
                if status.is_ok() && ok {
                    flag.set(true);
                }
                Ok(())
            }));
            let _ = core3.TrySuspend(&handler);
        }
    }
    pub fn wake(&self) {
        if self.suspended.replace(false) {
            if let Ok(core3) = self.core.cast::<ICoreWebView2_3>() {
                let _ = unsafe { core3.Resume() };
            }
        }
    }
    pub fn visible(&self, show: bool) {
        if show {
            self.wake();
        }
        unsafe {
            let _ = self.controller.SetIsVisible(show && self.presentable.get());
            if let Ok(v) = self.core.cast::<ICoreWebView2_19>() {
                let _ = v.SetMemoryUsageTargetLevel(if show {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                });
            }
        }
    }
    pub fn state(&self) -> (String, String, bool, bool) {
        if let Some((_, target)) = self.ubo_start.borrow().as_ref() {
            return (target.to_string(), crate::LOADING.into(), false, false);
        }
        unsafe {
            let mut back = BOOL::default();
            let mut forward = BOOL::default();
            let _ = self.core.CanGoBack(&mut back);
            let _ = self.core.CanGoForward(&mut forward);
            (
                text(|p| self.core.Source(p)),
                text(|p| self.core.DocumentTitle(p)),
                back.as_bool(),
                forward.as_bool(),
            )
        }
    }
    pub fn apply_prefs(&self, p: &crate::personalize::Prefs) {
        self.shortcut_keys.replace(p.keyboard.clone());
        self.permission_blocks.set(p.blocked_permissions);
        unsafe {
            if let Ok(settings) = self.core.Settings() {
                if let Ok(s) = settings.cast::<ICoreWebView2Settings5>() {
                    let _ = s.SetIsPinchZoomEnabled(p.pinch_zoom);
                }
                if let Ok(s) = settings.cast::<ICoreWebView2Settings6>() {
                    let _ = s.SetIsSwipeNavigationEnabled(p.swipe_navigation);
                }
            }
            let _ = self
                .controller
                .SetZoomFactor(crate::personalize::ZOOMS[p.zoom] as f64 / 100.);
            if let Ok(s) = self
                .core
                .Settings()
                .and_then(|v| v.cast::<ICoreWebView2Settings4>())
            {
                let _ = s.SetIsPasswordAutosaveEnabled(p.passwords);
                let _ = s.SetIsGeneralAutofillEnabled(p.autofill);
            }
            if let Ok(profile) = self
                .core
                .cast::<ICoreWebView2_13>()
                .and_then(|c| c.Profile())
            {
                let _ = profile.SetPreferredColorScheme(
                    [
                        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
                        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
                        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
                    ][p.appearance],
                );
                if let Ok(profile) = profile.cast::<ICoreWebView2Profile3>() {
                    let _ = profile.SetPreferredTrackingPreventionLevel(
                        [
                            COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BASIC,
                            COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED,
                            COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT,
                        ][p.tracking],
                    );
                }
            }
        }
    }

    pub(super) fn clear_data(
        &self,
        history: bool,
        cookies: bool,
        cache: bool,
        autofill: bool,
        downloads: bool,
        since_epoch_secs: Option<f64>,
    ) -> Result<(), String> {
        let profile = result(self.core.cast::<ICoreWebView2_13>()
            .and_then(|core| unsafe { core.Profile() })
            .and_then(|profile| profile.cast::<ICoreWebView2Profile2>()))?;
        let mut flags = 0;
        if history {
            flags |= COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY.0;
        }
        if downloads {
            flags |= COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY.0;
        }
        if cookies {
            flags |= COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0;
        }
        if cache {
            flags |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0;
        }
        if autofill {
            flags |= COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL.0;
        }
        if flags == 0 {
            return Ok(());
        }
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        ClearBrowsingDataCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                if let Some(start) = since_epoch_secs {
                    profile
                        .ClearBrowsingDataInTimeRange(
                            COREWEBVIEW2_BROWSING_DATA_KINDS(flags),
                            start,
                            now_secs,
                            &handler,
                        )
                        .map_err(webview2_com::Error::WindowsError)
                } else {
                    profile
                        .ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS(flags), &handler)
                        .map_err(webview2_com::Error::WindowsError)
                }
            }),
            Box::new(|status| status),
        )
        .map_err(|error| error.to_string())
    }

    pub(super) fn list_cookies(&self) -> Result<Vec<crate::cookies::CookieRecord>, String> {
        let manager = result(
            self.core
                .cast::<ICoreWebView2_2>()
                .and_then(|core| unsafe { core.CookieManager() }),
        )?;
        let out = Rc::new(RefCell::new(Vec::new()));
        let out_cb = out.clone();
        GetCookiesCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                manager
                    .GetCookies(PCWSTR::null(), &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |status, list| {
                status?;
                let mut rows = out_cb.borrow_mut();
                if let Some(list) = list {
                    let mut count = 0u32;
                    unsafe { list.Count(&mut count)? };
                    for i in 0..count {
                        let cookie = unsafe { list.GetValueAtIndex(i)? };
                        let domain = text(|p| unsafe { cookie.Domain(p) });
                        let name = text(|p| unsafe { cookie.Name(p) });
                        let path = text(|p| unsafe { cookie.Path(p) });
                        let mut session = BOOL::default();
                        let mut secure = BOOL::default();
                        let mut http_only = BOOL::default();
                        let mut expires = 0.0f64;
                        unsafe {
                            let _ = cookie.IsSession(&mut session);
                            let _ = cookie.IsSecure(&mut secure);
                            let _ = cookie.IsHttpOnly(&mut http_only);
                            let _ = cookie.Expires(&mut expires);
                        }
                        let expires_unix = if !session.as_bool() && expires > 0.0 {
                            Some(expires as i64)
                        } else {
                            None
                        };
                        rows.push(crate::cookies::CookieRecord {
                            domain,
                            name,
                            path,
                            is_session: session.as_bool(),
                            is_secure: secure.as_bool(),
                            is_http_only: http_only.as_bool(),
                            expires_unix,
                        });
                    }
                }
                Ok(())
            }),
        )
        .map_err(|error| error.to_string())?;
        let collected = out.borrow_mut().drain(..).collect();
        Ok(collected)
    }

    pub(super) fn delete_cookie(&self, name: &str, domain: &str, path: &str) -> Result<(), String> {
        let manager = result(
            self.core
                .cast::<ICoreWebView2_2>()
                .and_then(|core| unsafe { core.CookieManager() }),
        )?;
        unsafe {
            result(manager.DeleteCookiesWithDomainAndPath(
                &HSTRING::from(name),
                &HSTRING::from(domain),
                &HSTRING::from(path),
            ))
        }
    }

    pub(super) fn clear_site_data(
        &self,
        site: &str,
        clear_cookies: bool,
        clear_cache_and_storage: bool,
    ) -> Result<usize, String> {
        let target = site.trim().trim_matches('.').to_ascii_lowercase();
        if target.is_empty() {
            return Ok(0);
        }
        let mut matched_hosts = std::collections::BTreeSet::new();
        matched_hosts.insert(target.clone());
        matched_hosts.insert(format!("www.{target}"));

        let mut deleted_cookies = 0usize;
        if let Ok(manager) = self
            .core
            .cast::<ICoreWebView2_2>()
            .and_then(|core| unsafe { core.CookieManager() })
        {
            let m2 = manager.clone();
            let t2 = target.clone();
            let collected = Rc::new(RefCell::new((Vec::<String>::new(), 0usize)));
            let collected_cb = collected.clone();
            if GetCookiesCompletedHandler::wait_for_async_operation(
                Box::new(move |handler| unsafe {
                    m2.GetCookies(PCWSTR::null(), &handler)
                        .map_err(webview2_com::Error::WindowsError)
                }),
                Box::new(move |status, list| {
                    status?;
                    let mut guard = collected_cb.borrow_mut();
                    if let Some(list) = list {
                        let mut count = 0u32;
                        unsafe { list.Count(&mut count)? };
                        for i in 0..count {
                            let cookie = unsafe { list.GetValueAtIndex(i)? };
                            let domain = text(|p| unsafe { cookie.Domain(p) });
                            if crate::history::host_matches_site(&domain, &t2) {
                                let clean = domain.trim().trim_matches('.').to_ascii_lowercase();
                                if !clean.is_empty() {
                                    guard.0.push(clean);
                                }
                                if clear_cookies && unsafe { manager.DeleteCookie(&cookie) }.is_ok()
                                {
                                    guard.1 += 1;
                                }
                            }
                        }
                    }
                    Ok(())
                }),
            )
            .is_ok()
            {
                let guard = collected.borrow();
                for h in &guard.0 {
                    matched_hosts.insert(h.clone());
                }
                deleted_cookies = guard.1;
            }
        }

        if clear_cache_and_storage || clear_cookies {
            let storage_types = match (clear_cookies, clear_cache_and_storage) {
                (true, true) => {
                    "cookies,cache_storage,local_storage,indexeddb,service_workers,websql,file_systems"
                }
                (true, false) => "cookies",
                (false, true) => {
                    "cache_storage,local_storage,indexeddb,service_workers,websql,file_systems"
                }
                (false, false) => "",
            };
            if !storage_types.is_empty() {
                for host in matched_hosts.iter().take(12) {
                    for scheme in ["https", "http"] {
                        let origin = format!("{scheme}://{host}");
                        let params = serde_json::json!({
                            "origin": origin,
                            "storageTypes": storage_types,
                        })
                        .to_string();
                        let core = self.core.clone();
                        let _ = CallDevToolsProtocolMethodCompletedHandler::wait_for_async_operation(
                            Box::new(move |handler| unsafe {
                                core.CallDevToolsProtocolMethod(
                                    &HSTRING::from("Storage.clearDataForOrigin"),
                                    &HSTRING::from(&params),
                                    &handler,
                                )
                                .map_err(webview2_com::Error::WindowsError)
                            }),
                            Box::new(|status, _| status),
                        );
                    }
                }
            }
        }
        Ok(deleted_cookies)
    }
    pub fn find_start(
        &self,
        query: &str,
        case_sensitive: bool,
        whole_words: bool,
        highlight_all: bool,
    ) -> windows::core::Result<()> {
        unsafe {
            let options = self
                .env
                .cast::<ICoreWebView2Environment15>()?
                .CreateFindOptions()?;
            options.SetSuppressDefaultFindDialog(true)?;
            options.SetFindTerm(&HSTRING::from(query))?;
            options.SetIsCaseSensitive(case_sensitive)?;
            options.SetShouldMatchWord(whole_words)?;
            options.SetShouldHighlightAllMatches(highlight_all)?;
            self.core.cast::<ICoreWebView2_28>()?.Find()?.Start(
                &options,
                &FindStartCompletedHandler::create(Box::new(|hr| hr)),
            )
        }
    }
    pub fn find_next(&self) -> windows::core::Result<()> {
        unsafe { self.core.cast::<ICoreWebView2_28>()?.Find()?.FindNext() }
    }
    pub fn find_previous(&self) -> windows::core::Result<()> {
        unsafe { self.core.cast::<ICoreWebView2_28>()?.Find()?.FindPrevious() }
    }
    pub fn find_stop(&self) -> windows::core::Result<()> {
        unsafe { self.core.cast::<ICoreWebView2_28>()?.Find()?.Stop() }
    }
    pub fn zoom_percent(&self) -> u32 {
        let mut factor = 1.0;
        if unsafe { self.controller.ZoomFactor(&mut factor) }.is_ok() && factor > 0.0 {
            (factor * 100.0).round() as u32
        } else {
            100
        }
    }
    pub fn menu_action(&self, action: usize) -> windows::core::Result<()> {
        unsafe {
            match action {
                11 => self
                    .core
                    .cast::<ICoreWebView2_9>()?
                    .OpenDefaultDownloadDialog(),
                18 => self
                    .core
                    .cast::<ICoreWebView2_25>()?
                    .ShowSaveAsUI(&ShowSaveAsUICompletedHandler::create(Box::new(|hr, _| hr))),
                19 => {
                    let options = self
                        .env
                        .cast::<ICoreWebView2Environment15>()?
                        .CreateFindOptions()?;
                    options.SetSuppressDefaultFindDialog(false)?;
                    self.core.cast::<ICoreWebView2_28>()?.Find()?.Start(
                        &options,
                        &FindStartCompletedHandler::create(Box::new(|hr| hr)),
                    )
                }
                20 => self.core.OpenDevToolsWindow(),
                21 => self.core.cast::<ICoreWebView2_6>()?.OpenTaskManagerWindow(),
                15 => self
                    .core
                    .cast::<ICoreWebView2_16>()?
                    .ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER),
                _ => {
                    let mut factor = 1.;
                    self.controller.ZoomFactor(&mut factor)?;
                    self.controller.SetZoomFactor(match action {
                        12 => (factor + 0.1).min(5.),
                        13 => (factor - 0.1).max(0.25),
                        _ => 1.,
                    })
                }
            }
        }
    }
    fn track_audio(&self) {
        let Ok(core) = self.core.cast::<ICoreWebView2_8>() else {
            return;
        };
        let mut playing = BOOL::default();
        if unsafe { core.IsDocumentPlayingAudio(&mut playing) }.is_ok() {
            self.playing_audio.set(playing.as_bool());
        }
        let mut muted = BOOL::default();
        if unsafe { core.IsMuted(&mut muted) }.is_ok() {
            self.muted_state.set(muted.as_bool());
        }
        let playing_flag = self.playing_audio.clone();
        let events = self.events.clone();
        let id = self.id;
        let playing_handler =
            IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |core, _| {
                if let Some(core) = core.and_then(|c| c.cast::<ICoreWebView2_8>().ok()) {
                    let mut value = BOOL::default();
                    if unsafe { core.IsDocumentPlayingAudio(&mut value) }.is_ok() {
                        let next = value.as_bool();
                        if playing_flag.replace(next) != next {
                            events.borrow().post(Event::Audio(id));
                        }
                    }
                }
                Ok(())
            }));
        let _ = unsafe { core.add_IsDocumentPlayingAudioChanged(&playing_handler, &mut 0) };

        let muted_flag = self.muted_state.clone();
        let events = self.events.clone();
        let muted_handler = IsMutedChangedEventHandler::create(Box::new(move |core, _| {
            if let Some(core) = core.and_then(|c| c.cast::<ICoreWebView2_8>().ok()) {
                let mut value = BOOL::default();
                if unsafe { core.IsMuted(&mut value) }.is_ok() {
                    let next = value.as_bool();
                    if muted_flag.replace(next) != next {
                        events.borrow().post(Event::Audio(id));
                    }
                }
            }
            Ok(())
        }));
        let _ = unsafe { core.add_IsMutedChanged(&muted_handler, &mut 0) };
    }
    pub fn audio_indicator(&self) -> Option<bool> {
        if self.muted_state.get() {
            Some(true)
        } else if self.playing_audio.get() {
            Some(false)
        } else {
            None
        }
    }
    pub fn muted(&self) -> Option<bool> {
        let core = self.core.cast::<ICoreWebView2_8>().ok()?;
        let mut muted = BOOL::default();
        unsafe { core.IsMuted(&mut muted).ok()? };
        let value = muted.as_bool();
        self.muted_state.set(value);
        Some(value)
    }
    pub fn set_muted(&self, muted: bool) {
        if let Ok(core) = self.core.cast::<ICoreWebView2_8>() {
            if unsafe { core.SetIsMuted(muted) }.is_ok() {
                self.muted_state.set(muted);
            }
        }
    }
    pub fn step(&self, d: isize) {
        self.http.borrow_mut().step = Some(d);
        if self.perform_step(d).is_err() {
            self.http.borrow_mut().step = None;
        }
    }
    pub fn hard_reload(&self) {
        self.http.borrow_mut().step = Some(0);
        let ok = unsafe {
            self.core
                .CallDevToolsProtocolMethod(
                    &HSTRING::from("Page.reload"),
                    &HSTRING::from("{\"ignoreCache\":true}"),
                    &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(()))),
                )
                .is_ok()
        };
        if !ok && unsafe { self.core.Reload() }.is_err() {
            self.http.borrow_mut().step = None;
        }
    }
    fn perform_step(&self, d: isize) -> windows::core::Result<()> {
        unsafe {
            match d {
                -1 => self.core.GoBack(),
                1 => self.core.GoForward(),
                _ => self.core.Reload(),
            }
        }
    }
    pub fn awaiting_insecure(&self, id: u64, address: &Url) -> bool {
        self.http
            .borrow()
            .visit
            .as_ref()
            .is_some_and(|visit| !visit.allowed && visit.id == id && &visit.address == address)
    }
    pub fn resolve_insecure(&self, id: u64, address: &Url, allow: bool) -> bool {
        let retry;
        let requests;
        {
            let mut http = self.http.borrow_mut();
            let Some(visit) = http
                .visit
                .as_mut()
                .filter(|visit| visit.id == id && &visit.address == address)
            else {
                return false;
            };
            if !allow {
                let rejected = http.visit.take();
                drop(http);
                let _ = unsafe { self.core.Stop() };
                drop(rejected);
                return true;
            }
            visit.allowed = true;
            requests = std::mem::take(&mut visit.requests);
            retry = visit.retry.take();
            http.allowed_origin = Some(address.origin());
            http.retry_url = Some(address.clone());
        }
        for request in requests {
            request.allow();
        }
        if let Some(step) = retry {
            if self.perform_step(step).is_err() {
                self.http.borrow_mut().retry_url.take();
            }
        } else if self.navigate(address).is_err() {
            self.http.borrow_mut().retry_url.take();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn middle_click_messages_track_state() {
        let state = Cell::new((false, None));
        handle_middle_click_message("wrong:down", "nonce", &state);
        assert_eq!(state.get().0, false);
        assert!(state.get().1.is_none());

        handle_middle_click_message("nonce:down", "nonce", &state);
        assert!(state.get().0);
        assert!(state.get().1.is_some());

        handle_middle_click_message("nonce:up", "nonce", &state);
        assert!(!state.get().0);
        assert!(state.get().1.is_some());

        handle_middle_click_message("nonce:clear", "nonce", &state);
        assert!(!state.get().0);
        assert!(state.get().1.is_none());
    }

    #[test]
    fn middle_click_popup_combines_js_and_os_state() {
        let now = Instant::now();
        let stale = now - Duration::from_secs(2);

        // JS says middle click down or recent up
        assert!(is_middle_click_popup((true, Some(stale)), 0, 0, 0));
        assert!(is_middle_click_popup((false, Some(now)), 0, 0, 0));
        assert!(!is_middle_click_popup((false, Some(stale)), 0, 0, 0));

        // OS says middle button currently held or pressed since last check (even if JS raced)
        assert!(is_middle_click_popup((false, None), i16::MIN, 0, 0));
        assert!(is_middle_click_popup((false, None), 1, 0, 0));

        // Stale OS bit ignored while left/right button is physically down
        assert!(!is_middle_click_popup((false, None), 1, i16::MIN, 0));
        assert!(!is_middle_click_popup((false, None), 1, 0, i16::MIN));

        // Plain left click does not trigger middle-click background mode
        assert!(!is_middle_click_popup((false, None), 0, i16::MIN, 0));
        assert!(!is_middle_click_popup((false, None), 0, 1, 0));
    }

    #[test]
    fn browser_arguments_disable_smartscreen_and_background_telemetry() {
        let args = build_browser_arguments(Some("--proxy-server=http://127.0.0.1:8080".into()), true, true);
        assert!(args.starts_with("--proxy-server=http://127.0.0.1:8080 "));
        assert!(args.contains("--disable-background-networking"));
        assert!(args.contains("--disable-component-update"));
        assert!(args.contains("--disable-domain-reliability"));
        assert!(args.contains("msSmartScreenProtection"));
        assert!(args.contains("--no-pings"));
        assert!(args.contains("--disable-direct-composition"));
        assert!(args.contains("DelegatedCompositing"));
        assert!(args.contains("--enable-smooth-scrolling"));
        assert!(args.contains("ForceThirdPartyCookieBlocking"));
    }

    #[test]
    fn youtube_and_clean_tab_link_classification() {
        for yt in [
            "https://www.youtube.com/watch?v=abc",
            "https://m.youtube.com/watch?v=abc",
            "https://music.youtube.com/watch?v=abc",
            "https://youtube.com/watch?v=abc",
            "https://youtu.be/abc",
            "https://www.youtube-nocookie.com/embed/abc",
        ] {
            let url = Url::parse(yt).unwrap();
            assert!(is_youtube_url(&url), "expected YouTube URL: {yt}");
            assert!(should_open_clean_tab(&url), "expected clean tab for: {yt}");
        }
        assert!(!is_youtube_url(&Url::parse("https://x.com/home").unwrap()));
        assert!(should_open_clean_tab(&Url::parse("https://t.co/abc123").unwrap()));
        assert!(should_open_clean_tab(&Url::parse("https://out.reddit.com/t3_1").unwrap()));
        assert!(!should_open_clean_tab(&Url::parse("https://accounts.google.com/o/oauth2/auth").unwrap()));
        assert_eq!(
            canonicalize_youtube_url(&Url::parse("https://youtu.be/J64RgnVYU48?t=15").unwrap()).as_str(),
            "https://www.youtube.com/watch?v=J64RgnVYU48&t=15"
        );
        assert_eq!(
            canonicalize_youtube_url(&Url::parse("https://www.youtube.com/watch?v=J64RgnVYU48").unwrap()).as_str(),
            "https://www.youtube.com/watch?v=J64RgnVYU48"
        );
    }
}
