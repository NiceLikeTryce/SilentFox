use cove_native::extensions::Addons;
use std::result::Result;
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};
use url::Url;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, BOOL, HSTRING, PCWSTR, PWSTR},
    Win32::Foundation::{HWND, RECT},
};

static NEXT: AtomicU64 = AtomicU64::new(1);
pub enum Event {
    Changed(u64),
    Fullscreen(u64, bool),
    Popup(
        u64,
        ICoreWebView2NewWindowRequestedEventArgs,
        ICoreWebView2Deferral,
    ),
    Key(u64, u32),
}
#[derive(Clone)]
pub struct Events(
    pub mpsc::Sender<Event>,
    pub native_windows_gui::NoticeSender,
);
impl Events {
    fn post(&self, event: Event) {
        if self.0.send(event).is_ok() {
            self.1.notice()
        }
    }
}

pub struct Tab {
    pub id: u64,
    pub env: ICoreWebView2Environment,
    pub core: ICoreWebView2,
    controller: ICoreWebView2Controller,
    pub full_ubo: bool,
    pub extension_id: Option<String>,
}
impl Drop for Tab {
    fn drop(&mut self) {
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
fn https(s: &str) -> Option<Url> {
    let u = Url::parse(s).ok()?;
    (u.scheme() == "https"
        && u.host().is_some()
        && u.username().is_empty()
        && u.password().is_none())
    .then_some(u)
}
fn environment(folder: &Path) -> Result<ICoreWebView2Environment, String> {
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_is_custom_crash_reporting_enabled(true);
        options.set_are_browser_extensions_enabled(true);
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let folder = HSTRING::from(folder.as_os_str());
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |h| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &options, &h)
                .map_err(Into::into)
        }),
        Box::new(move |hr, value| {
            hr?;
            let _ = tx.send(value);
            Ok(())
        }),
    )
    .map_err(|e| format!("WebView2 could not start: {e}"))?;
    rx.recv()
        .ok()
        .flatten()
        .ok_or_else(|| "WebView2 returned no environment.".into())
}
impl Tab {
    pub fn create(
        parent: isize,
        folder: &Path,
        shared: Option<(ICoreWebView2Environment, Option<String>)>,
        addons: Rc<RefCell<Addons>>,
        events: Events,
    ) -> Result<Rc<Self>, String> {
        let already_loaded = shared.as_ref().map(|(_, loaded)| loaded.clone());
        let env = match shared {
            Some((e, _)) => e,
            None => environment(folder)?,
        };
        let e = env.clone();
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |h| unsafe {
                e.CreateCoreWebView2Controller(HWND(parent as _), &h)
                    .map_err(Into::into)
            }),
            Box::new(move |hr, value| {
                hr?;
                let _ = tx.send(value);
                Ok(())
            }),
        )
        .map_err(|e| format!("Could not create a web tab: {e}"))?;
        let controller = rx
            .recv()
            .ok()
            .flatten()
            .ok_or("WebView2 returned no controller.")?;
        let core = result(unsafe { controller.CoreWebView2() })?;
        let mut tab = Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            env,
            core,
            controller,
            full_ubo: false,
            extension_id: None,
        };
        let package = folder
            .with_file_name("full-extensions")
            .join("uBlock0.chromium");
        tab.extension_id = if let Some(loaded) = already_loaded {
            loaded
        } else if package.exists() {
            let profile =
                result(unsafe { result(tab.core.cast::<ICoreWebView2_13>())?.Profile() })?;
            let profile = result(profile.cast::<ICoreWebView2Profile7>())?;
            let path = HSTRING::from(package.as_os_str());
            let (tx, rx) = mpsc::channel();
            ProfileAddBrowserExtensionCompletedHandler::wait_for_async_operation(
                Box::new(move |h| unsafe {
                    profile.AddBrowserExtension(&path, &h).map_err(Into::into)
                }),
                Box::new(move |hr, extension| unsafe {
                    hr?;
                    let ext = extension.ok_or_else(|| {
                        windows::core::Error::from(windows::Win32::Foundation::E_FAIL)
                    })?;
                    let mut enabled = BOOL::default();
                    ext.IsEnabled(&mut enabled)?;
                    if !enabled.as_bool() || text(|p| ext.Name(p)) != "uBlock Origin" {
                        return Err(windows::core::Error::new(
                            windows::Win32::Foundation::E_FAIL,
                            "uBlock Origin is missing or disabled",
                        ));
                    }
                    let _ = tx.send(text(|p| ext.Id(p)));
                    Ok(())
                }),
            )
            .map_err(|e| format!("WebView2 could not enable full uBlock Origin: {e}"))?;
            Some(rx.recv().map_err(|e| e.to_string())?)
        } else {
            None
        };
        tab.full_ubo = tab.extension_id.is_some();
        let tab = Rc::new(tab);
        result(unsafe { tab.configure(addons, events) })?;
        tab.resize(parent);
        Ok(tab)
    }
    unsafe fn configure(
        &self,
        addons: Rc<RefCell<Addons>>,
        events: Events,
    ) -> windows::core::Result<()> {
        let core = &self.core;
        let id = self.id;
        let settings = core.Settings()?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
            s.SetIsPasswordAutosaveEnabled(false)?;
            s.SetIsGeneralAutofillEnabled(false)?;
        }
        let mut token = 0;
        let signal = events.clone();
        core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |_, _| {
                signal.post(Event::Changed(id));
                Ok(())
            })),
            &mut token,
        )?;
        let signal = events.clone();
        core.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |_, _| {
                signal.post(Event::Changed(id));
                Ok(())
            })),
            &mut token,
        )?;
        let signal = events.clone();
        core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                signal.post(Event::Changed(id));
                Ok(())
            })),
            &mut token,
        )?;
        let signal = events.clone();
        core.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |v, _| {
                if let Some(v) = v {
                    let mut full = BOOL::default();
                    v.ContainsFullScreenElement(&mut full)?;
                    signal.post(Event::Fullscreen(id, full.as_bool()));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let filters = addons.clone();
        let native_filtering = !self.full_ubo;
        let dashboard = self.dashboard();
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, a| {
                if let Some(a) = a {
                    let s = text(|p| a.Uri(p));
                    if s != "about:blank"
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
            })),
            &mut token,
        )?;
        let signal = events.clone();
        core.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, a| {
                if let Some(a) = a {
                    a.SetHandled(true)?;
                    let mut user = BOOL::default();
                    a.IsUserInitiated(&mut user)?;
                    let s = text(|p| a.Uri(p));
                    if user.as_bool() && (s.is_empty() || s == "about:blank" || https(&s).is_some())
                    {
                        let d = a.GetDeferral()?;
                        signal.post(Event::Popup(id, a, d));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        self.controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, a| {
                if let Some(a) = a {
                    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                    a.KeyEventKind(&mut kind)?;
                    let mut key = 0;
                    a.VirtualKey(&mut key)?;
                    let ctrl =
                        windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) < 0;
                    if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                        && (key == 0x7a || ctrl && matches!(key, 0x4c | 0x54 | 0x57))
                    {
                        a.SetHandled(true)?;
                        events.post(Event::Key(id, key));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        if self.full_ubo {
            return Ok(());
        }
        core.AddWebResourceRequestedFilter(
            windows::core::w!("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        )?;
        let env = self.env.clone();
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |v, a| {
                if let (Some(v), Some(a)) = (v, a) {
                    let req = a.Request()?;
                    let uri = text(|p| req.Uri(p));
                    let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_OTHER;
                    a.ResourceContext(&mut context)?;
                    let blocked = if let Some(u) = https(&uri) {
                        let src = https(&text(|p| v.Source(p))).unwrap_or_else(|| u.clone());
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
                        let f = addons.borrow();
                        f.host_blocked(&u) || f.network_blocked(&u, &src, kind)
                    } else {
                        uri.starts_with("http:")
                    };
                    if blocked {
                        let denied = env.CreateWebResourceResponse(
                            None,
                            403,
                            windows::core::w!("Blocked by Cove"),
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
    pub fn navigate(&self, url: &Url) -> Result<(), String> {
        result(unsafe { self.core.Navigate(&HSTRING::from(url.as_str())) })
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
    pub fn visible(&self, show: bool) {
        unsafe {
            let _ = self.controller.SetIsVisible(show);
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
    pub fn step(&self, d: isize) {
        unsafe {
            let _ = match d {
                -1 => self.core.GoBack(),
                1 => self.core.GoForward(),
                _ => self.core.Reload(),
            };
        }
    }
}
