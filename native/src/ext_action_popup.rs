use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    rc::Rc,
    sync::Once,
    time::{Duration, Instant},
};
use url::Url;
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, FocusChangedEventHandler,
    Microsoft::Web::WebView2::Win32::*, NewWindowRequestedEventHandler,
    WebMessageReceivedEventHandler,
};
use windows::{
    core::{Interface, HSTRING, PWSTR},
    Win32::Foundation::{HWND as WHWND, RECT as WRECT},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::{
        Dwm::DwmSetWindowAttribute,
        Gdi::{
            BeginPaint, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, EndPaint, FillRect,
            SetWindowRgn, PAINTSTRUCT,
        },
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetAncestor, GetClientRect,
        GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsChild, RegisterClassExW,
        SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, GA_ROOT, GWLP_USERDATA,
        SWP_NOZORDER, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_ERASEBKGND, WM_KEYDOWN, WM_NCDESTROY,
        WM_PAINT, WM_SIZE, WNDCLASSEXW, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_POPUP,
    },
};

use crate::{
    engine::{Event, Events},
    extensions_popup::ExtPopupAction,
    theme,
};

const DEFAULT_W: i32 = 264;
const DEFAULT_H: i32 = 380;
const MIN_W: i32 = 248;
const MAX_W: i32 = 700;
const MIN_H: i32 = 200;
const MAX_H: i32 = 660;
const BORDER_PAD: i32 = 2;

fn build_popup_script(active_url: Option<&str>) -> String {
    let active_json = serde_json::to_string(active_url.unwrap_or("")).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(function(){{
  if (location.protocol !== 'chrome-extension:') return;
  window.__sf_is_action_popup = true;
  const ACTIVE_URL = {active_json};

  function post(obj) {{
    try {{
      if (window.chrome && window.chrome.webview) {{
        window.chrome.webview.postMessage(JSON.stringify(obj));
      }}
    }} catch (_) {{}}
  }}

  function pickRealTab(tabs) {{
    if (!Array.isArray(tabs)) return null;
    const webTabs = tabs.filter(t => t && typeof t.url === 'string' && !t.url.startsWith('chrome-extension:') && t.url !== 'about:blank');
    if (!webTabs.length) return null;
    if (ACTIVE_URL) {{
      const exact = webTabs.find(t => t.url === ACTIVE_URL);
      if (exact) return exact;
      const base = ACTIVE_URL.split('#')[0];
      const byBase = webTabs.find(t => t.url.split('#')[0] === base);
      if (byBase) return byBase;
      try {{
        const host = new URL(ACTIVE_URL).host;
        const byHost = webTabs.find(t => {{ try {{ return new URL(t.url).host === host; }} catch {{ return false; }} }});
        if (byHost) return byHost;
      }} catch (_) {{}}
    }}
    return webTabs.find(t => t.url.startsWith('https://') || t.url.startsWith('http://')) || webTabs[0];
  }}

  // For uBlock Origin's popup-fenix.html, pass the real active webpage's tabId so uBO loads
  // full site stats, power switch, firewall matrix, and tools for the active webpage!
  try {{
    if (
      location.pathname.endsWith('/popup-fenix.html') &&
      !location.search.includes('tabId=') &&
      typeof chrome !== 'undefined' && chrome.tabs && typeof chrome.tabs.query === 'function'
    ) {{
      chrome.tabs.query({{}}, tabs => {{
        const real = pickRealTab(tabs);
        if (real && typeof real.id === 'number' && real.id > 0) {{
          location.replace(location.pathname + '?tabId=' + real.id);
        }}
      }});
    }}
  }} catch (_) {{}}

  // Patch chrome.tabs.query / chrome.tabs.create / chrome.runtime.openOptionsPage inside popup
  try {{
    if (typeof chrome !== 'undefined' && chrome.tabs) {{
      const origQuery = chrome.tabs.query.bind(chrome.tabs);
      chrome.tabs.query = function(queryInfo, cb) {{
        if (queryInfo && queryInfo.active) {{
          const handle = (allTabs) => {{
            const real = pickRealTab(allTabs);
            const result = real ? [Object.assign({{}}, real, {{ active: true }})] : [];
            if (typeof cb === 'function') cb(result);
            return result;
          }};
          if (typeof cb === 'function') {{
            origQuery({{}}, handle);
            return;
          }}
          return new Promise(resolve => origQuery({{}}, all => resolve(handle(all))));
        }}
        return origQuery(queryInfo, cb);
      }};
      chrome.tabs.create = function(props, cb) {{
        const raw = props && props.url;
        if (typeof raw === 'string' && raw) {{
          try {{
            const resolved = new URL(raw, location.href).href;
            post({{ sf_popup_open_url: true, url: resolved }});
          }} catch (_) {{}}
        }}
        if (typeof cb === 'function') cb({{ id: 0, url: raw || '' }});
        return Promise.resolve({{ id: 0, url: raw || '' }});
      }};
    }}
    if (typeof chrome !== 'undefined' && chrome.runtime) {{
      chrome.runtime.openOptionsPage = function(cb) {{
        try {{
          const mf = chrome.runtime.getManifest ? chrome.runtime.getManifest() : null;
          const page = (mf && mf.options_ui && mf.options_ui.page) || (mf && mf.options_page) || 'dashboard.html';
          const resolved = new URL(page, location.origin + '/').href;
          post({{ sf_popup_open_url: true, url: resolved }});
        }} catch (_) {{}}
        if (typeof cb === 'function') cb();
        return Promise.resolve();
      }};
    }}
    const origOpen = window.open;
    window.open = function(u) {{
      if (typeof u === 'string' && u) {{
        try {{
          const resolved = new URL(u, location.href).href;
          post({{ sf_popup_open_url: true, url: resolved }});
          return null;
        }} catch (_) {{}}
      }}
      return origOpen ? origOpen.apply(window, arguments) : null;
    }};
  }} catch (_) {{}}

  // Capture-phase click handler intercepts links like uBO's Settings (dashboard.html),
  // Logger (logger-ui.html), and external links so they open cleanly in a SilentFox tab!
  document.addEventListener('click', ev => {{
    const anchor = ev.target && ev.target.closest ? ev.target.closest('a[href]') : null;
    if (!anchor) return;
    const rawHref = anchor.getAttribute('href');
    if (!rawHref || rawHref.startsWith('#') || rawHref.startsWith('javascript:')) return;
    try {{
      const resolved = new URL(rawHref, location.href);
      if (resolved.href === location.href) return;
      if (resolved.protocol === 'chrome-extension:' || resolved.protocol === 'https:' || resolved.protocol === 'http:') {{
        ev.preventDefault();
        ev.stopImmediatePropagation();
        post({{ sf_popup_open_url: true, url: resolved.href }});
      }}
    }} catch (_) {{}}
  }}, true);

  function sendSize() {{
    try {{
      const b = document.body;
      const d = document.documentElement;
      if (!b || !d) return;
      if (b.classList && b.classList.contains('loading')) return;
      let w = 0;
      let h = 0;
      const panes = document.getElementById('panes');
      if (panes) {{
        for (const ch of panes.children) {{
          const cs = getComputedStyle(ch);
          if (cs.display === 'none' || cs.visibility === 'hidden') continue;
          const r = ch.getBoundingClientRect();
          if (r.width > 1 && r.height > 1) {{
            w += Math.ceil(r.width);
            h = Math.max(h, Math.ceil(ch.scrollHeight || r.height));
          }}
        }}
      }}
      if (w < 60 || h < 60) {{
        const br = b.getBoundingClientRect();
        w = Math.ceil(Math.max(br.width, b.scrollWidth));
        h = Math.ceil(Math.max(br.height, b.scrollHeight));
      }}
      if (w > 60 && h > 60) {{
        post({{ sf_popup_size: true, w, h }});
      }}
    }} catch (_) {{}}
  }}

  window.addEventListener('keydown', e => {{
    if (e.key === 'Escape') post({{ sf_popup_close: true }});
  }});

  window.addEventListener('DOMContentLoaded', () => {{
    sendSize();
    setTimeout(sendSize, 90);
    setTimeout(sendSize, 260);
    setTimeout(sendSize, 550);
    if (document.body) {{
      if (typeof ResizeObserver !== 'undefined') {{
        new ResizeObserver(() => sendSize()).observe(document.body);
      }}
      if (typeof MutationObserver !== 'undefined') {{
        new MutationObserver(() => sendSize()).observe(document.body, {{
          attributes: true,
          childList: true,
          subtree: true
        }});
      }}
    }}
  }});
  window.addEventListener('load', () => {{ sendSize(); setTimeout(sendSize, 150); }});
}})();"#
    )
}

fn clamp_pos(anchor: RECT, bounds: RECT, width: i32, height: i32) -> (i32, i32) {
    let min_x = bounds.left + 8;
    let max_x = (bounds.right - width - 8).max(min_x);
    let x = (anchor.right - width).clamp(min_x, max_x);
    let min_y = bounds.top + 8;
    let max_y = (bounds.bottom - height - 8).max(min_y);
    let y = (anchor.bottom + 4).clamp(min_y, max_y);
    (x, y)
}

unsafe fn apply_round(hwnd: HWND, width: i32, height: i32) {
    let pref: u32 = 2; // DWMWCP_ROUND
    let _ = DwmSetWindowAttribute(
        hwnd,
        33,
        (&pref as *const u32).cast(),
        size_of::<u32>() as u32,
    );
    let rgn = CreateRoundRectRgn(0, 0, width + 1, height + 1, 20, 20);
    if rgn != 0 {
        let _ = SetWindowRgn(hwnd, rgn, 1);
    }
}

pub struct ExtActionPopup {
    hwnd: Cell<HWND>,
    owner: Cell<HWND>,
    anchor: Cell<RECT>,
    active_key: RefCell<Option<String>>,
    controller: RefCell<Option<ICoreWebView2Controller>>,
    closed_at: Cell<Option<(String, Instant)>>,
    size: Cell<(i32, i32)>,
    events: RefCell<Option<Events>>,
}

impl ExtActionPopup {
    pub fn new() -> Self {
        Self {
            hwnd: Cell::new(0),
            owner: Cell::new(0),
            anchor: Cell::new(unsafe { zeroed() }),
            active_key: RefCell::new(None),
            controller: RefCell::new(None),
            closed_at: Cell::new(None),
            size: Cell::new((DEFAULT_W, DEFAULT_H)),
            events: RefCell::new(None),
        }
    }

    pub fn set_events(&self, events: Events) {
        self.events.replace(Some(events));
    }

    pub fn is_open(&self) -> bool {
        self.hwnd.get() != 0
    }

    pub fn hide(&self) {
        if let Some(ctrl) = self.controller.borrow_mut().take() {
            unsafe {
                let _ = ctrl.Close();
            }
        }
        let prev_key = self.active_key.borrow_mut().take();
        let hwnd = self.hwnd.replace(0);
        if let Some(key) = prev_key {
            self.closed_at.set(Some((key, Instant::now())));
        }
        if hwnd != 0 {
            unsafe {
                DestroyWindow(hwnd);
            }
        }
    }

    fn post_open_url(&self, url: String) {
        self.hide();
        if let Some(events) = self.events.borrow().as_ref() {
            events.post(Event::ExtensionPopup(ExtPopupAction::OpenUrl(url)));
        }
    }

    pub fn open_or_toggle(
        self: &Rc<Self>,
        owner: HWND,
        anchor: RECT,
        key: String,
        url: Url,
        active_url: Option<String>,
        env: &ICoreWebView2Environment,
    ) {
        if self.is_open() {
            let same = self.active_key.borrow().as_deref() == Some(key.as_str());
            self.hide();
            if same {
                return;
            }
        } else if let Some((prev, at)) = self.closed_at.take() {
            if prev == key && at.elapsed() < Duration::from_millis(240) {
                return;
            }
        }

        self.owner.set(owner);
        self.anchor.set(anchor);
        self.active_key.replace(Some(key));
        self.size.set((DEFAULT_W, DEFAULT_H));

        let hwnd = unsafe {
            let mut owner_rect: RECT = zeroed();
            let (x, y) = if GetWindowRect(owner, &mut owner_rect) != 0 {
                clamp_pos(anchor, owner_rect, DEFAULT_W, DEFAULT_H)
            } else {
                (anchor.right - DEFAULT_W, anchor.bottom + 4)
            };
            let raw = Rc::into_raw(self.clone()) as isize;
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                action_popup_class(),
                [0u16].as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                x,
                y,
                DEFAULT_W,
                DEFAULT_H,
                owner,
                0,
                0,
                raw as _,
            );
            if h == 0 {
                let _ = Rc::from_raw(raw as *const Self);
                return;
            }
            apply_round(h, DEFAULT_W, DEFAULT_H);
            self.hwnd.set(h);
            ShowWindow(h, SW_SHOW);
            SetForegroundWindow(h);
            h
        };

        let weak = Rc::downgrade(self);
        let url_str = url.to_string();
        let popup_script = build_popup_script(active_url.as_deref());
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |hr, controller| {
                let Some(this) = weak.upgrade() else {
                    return Ok(());
                };
                if hr.is_err() || this.hwnd.get() != hwnd {
                    if let Some(ctrl) = controller {
                        unsafe {
                            let _ = ctrl.Close();
                        }
                    }
                    return Ok(());
                }
                let Some(ctrl) = controller else {
                    return Ok(());
                };
                unsafe {
                    if let Ok(ctrl2) = ctrl.cast::<ICoreWebView2Controller2>() {
                        let p = theme::current();
                        let bg = COREWEBVIEW2_COLOR {
                            A: 255,
                            R: (p.panel & 0xff) as u8,
                            G: ((p.panel >> 8) & 0xff) as u8,
                            B: ((p.panel >> 16) & 0xff) as u8,
                        };
                        let _ = ctrl2.SetDefaultBackgroundColor(bg);
                    }
                    let (w, h) = this.size.get();
                    let _ = ctrl.SetBounds(WRECT {
                        left: BORDER_PAD,
                        top: BORDER_PAD,
                        right: (w - BORDER_PAD).max(BORDER_PAD + 1),
                        bottom: (h - BORDER_PAD).max(BORDER_PAD + 1),
                    });
                    let _ = ctrl.SetIsVisible(true);

                    // Close popup when focus leaves the popup window entirely
                    let weak_blur = Rc::downgrade(&this);
                    let mut focus_tok = 0i64;
                    let _ = ctrl.add_LostFocus(
                        &FocusChangedEventHandler::create(Box::new(move |_, _| {
                            if let Some(st) = weak_blur.upgrade() {
                                let pop = st.hwnd.get();
                                if pop != 0 {
                                    let fg = GetForegroundWindow();
                                    let inside = fg == pop
                                        || IsChild(pop, fg) != 0
                                        || GetAncestor(fg, GA_ROOT) == pop;
                                    if !inside {
                                        st.hide();
                                    }
                                }
                            }
                            Ok(())
                        })),
                        &mut focus_tok,
                    );

                    if let Ok(core) = ctrl.CoreWebView2() {
                        if let Ok(settings) = core.Settings() {
                            let _ = settings.SetAreDefaultContextMenusEnabled(true);
                            let _ = settings.SetAreDevToolsEnabled(false);
                            let _ = settings.SetIsStatusBarEnabled(false);
                        }
                        let _ = core.AddScriptToExecuteOnDocumentCreated(
                            &HSTRING::from(popup_script.as_str()),
                            None,
                        );

                        // Intercept NewWindowRequested so settings/dashboard links open in a SilentFox tab
                        let weak_nw = Rc::downgrade(&this);
                        let mut nw_tok = 0i64;
                        let _ = core.add_NewWindowRequested(
                            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                                let Some(args) = args else {
                                    return Ok(());
                                };
                                let _ = args.SetHandled(true);
                                let mut uri_raw = PWSTR::null();
                                if args.Uri(&mut uri_raw).is_ok() && !uri_raw.is_null() {
                                    let target = uri_raw.to_string().unwrap_or_default();
                                    windows::Win32::System::Com::CoTaskMemFree(Some(
                                        uri_raw.0.cast(),
                                    ));
                                    if !target.is_empty() {
                                        if let Some(st) = weak_nw.upgrade() {
                                            st.post_open_url(target);
                                        }
                                    }
                                }
                                Ok(())
                            })),
                            &mut nw_tok,
                        );

                        let weak_msg = Rc::downgrade(&this);
                        let mut msg_tok = 0i64;
                        let _ = core.add_WebMessageReceived(
                            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                                let Some(st) = weak_msg.upgrade() else {
                                    return Ok(());
                                };
                                let Some(args) = args else {
                                    return Ok(());
                                };
                                let mut raw_str = PWSTR::null();
                                if args.TryGetWebMessageAsString(&mut raw_str).is_ok()
                                    && !raw_str.is_null()
                                {
                                    let text = raw_str.to_string().unwrap_or_default();
                                    windows::Win32::System::Com::CoTaskMemFree(Some(
                                        raw_str.0.cast(),
                                    ));
                                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
                                    {
                                        if v["sf_popup_close"].as_bool() == Some(true) {
                                            st.hide();
                                        } else if v["sf_popup_open_url"].as_bool() == Some(true) {
                                            if let Some(target) = v["url"].as_str() {
                                                st.post_open_url(target.to_owned());
                                            }
                                        } else if v["sf_popup_size"].as_bool() == Some(true) {
                                            if let (Some(cw), Some(ch)) =
                                                (v["w"].as_i64(), v["h"].as_i64())
                                            {
                                                st.resize_to(cw as i32, ch as i32);
                                            }
                                        }
                                    }
                                }
                                Ok(())
                            })),
                            &mut msg_tok,
                        );
                        let _ = core.Navigate(&HSTRING::from(url_str.as_str()));
                    }
                }
                this.controller.replace(Some(ctrl));
                Ok(())
            },
        ));

        unsafe {
            let _ = env.CreateCoreWebView2Controller(WHWND(hwnd as _), &handler);
        }
    }

    fn resize_to(&self, content_w: i32, content_h: i32) {
        let hwnd = self.hwnd.get();
        if hwnd == 0 {
            return;
        }
        let w = (content_w + BORDER_PAD * 2 + 6).clamp(MIN_W, MAX_W);
        let h = (content_h + BORDER_PAD * 2 + 6).clamp(MIN_H, MAX_H);
        let (prev_w, prev_h) = self.size.get();
        if (w - prev_w).abs() < 4 && (h - prev_h).abs() < 4 {
            return;
        }
        self.size.set((w, h));
        unsafe {
            let mut owner_rect: RECT = zeroed();
            let (x, y) = if GetWindowRect(self.owner.get(), &mut owner_rect) != 0 {
                clamp_pos(self.anchor.get(), owner_rect, w, h)
            } else {
                (self.anchor.get().right - w, self.anchor.get().bottom + 4)
            };
            SetWindowPos(hwnd, 0, x, y, w, h, SWP_NOZORDER);
            apply_round(hwnd, w, h);
            if let Some(ctrl) = self.controller.borrow().as_ref() {
                let _ = ctrl.SetBounds(WRECT {
                    left: BORDER_PAD,
                    top: BORDER_PAD,
                    right: (w - BORDER_PAD).max(BORDER_PAD + 1),
                    bottom: (h - BORDER_PAD).max(BORDER_PAD + 1),
                });
            }
        }
    }

    unsafe fn paint(&self, hwnd: HWND) {
        let mut ps: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        if dc == 0 {
            return;
        }
        let mut r: RECT = zeroed();
        GetClientRect(hwnd, &mut r);
        let p = theme::current();
        let bg = p.panel;
        let border = theme::mix(p.panel, p.panel_ink, 24);
        let br = CreateSolidBrush(bg);
        FillRect(dc, &r, br);
        DeleteObject(br);
        crate::chrome::rounded_stroke(
            dc,
            (
                0.5,
                0.5,
                (r.right - 2).max(1) as f32,
                (r.bottom - 2).max(1) as f32,
            ),
            19.0,
            1.5,
            border,
            255,
        );
        EndPaint(hwnd, &ps);
    }
}

fn action_popup_class() -> *const u16 {
    static CLASS: Once = Once::new();
    static NAME: &[u16] = &[
        b'S' as u16, b'i' as u16, b'l' as u16, b'e' as u16, b'n' as u16, b't' as u16, b'F' as u16,
        b'o' as u16, b'x' as u16, b'A' as u16, b'c' as u16, b't' as u16, b'P' as u16, b'o' as u16,
        b'p' as u16, 0,
    ];
    CLASS.call_once(|| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(action_popup_proc),
            lpszClassName: NAME.as_ptr(),
            ..zeroed()
        };
        RegisterClassExW(&wc);
    });
    NAME.as_ptr()
}

unsafe extern "system" fn action_popup_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == windows_sys::Win32::UI::WindowsAndMessaging::WM_NCCREATE {
        let cs = &*(lparam as *const windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ExtActionPopup;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &*ptr;

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            st.paint(hwnd);
            0
        }
        WM_SIZE => {
            let w = (lparam & 0xffff) as i32;
            let h = ((lparam >> 16) & 0xffff) as i32;
            if let Some(ctrl) = st.controller.borrow().as_ref() {
                let _ = ctrl.SetBounds(WRECT {
                    left: BORDER_PAD,
                    top: BORDER_PAD,
                    right: (w - BORDER_PAD).max(BORDER_PAD + 1),
                    bottom: (h - BORDER_PAD).max(BORDER_PAD + 1),
                });
            }
            0
        }
        WM_KEYDOWN if wparam == 0x1B => {
            st.hide();
            0
        }
        WM_ACTIVATE if (wparam as u16) == WA_INACTIVE as u16 => {
            let target = lparam as HWND;
            let inside = target != 0
                && (target == hwnd
                    || IsChild(hwnd, target) != 0
                    || GetAncestor(target, GA_ROOT) == hwnd);
            if !inside {
                st.hide();
            }
            0
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if st.hwnd.get() == hwnd {
                st.hwnd.set(0);
            }
            let _ = Rc::from_raw(ptr);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
