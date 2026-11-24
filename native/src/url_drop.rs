use crate::Browser;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};
use url::Url;
use windows::{
    core::{implement, Ref, PCWSTR},
    Win32::{
        Foundation::{HWND, POINTL},
        System::{
            Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
            DataExchange::RegisterClipboardFormatW,
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::*,
            SystemServices::MODIFIERKEYS_FLAGS,
        },
    },
};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::{ClientToScreen, PtInRect},
    UI::{
        Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
        WindowsAndMessaging::*,
    },
};

pub const DROPPED_URL: u32 = WM_APP + 0x33;
pub enum Destination {
    Home,
    Bookmarks(Option<Url>),
}

pub fn parse(text: &str) -> Option<Url> {
    let text = text.trim();
    let url = Url::parse(text).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    cove_native::destination(text, None).ok()
}

fn position(app: &Browser, point: POINT) -> Option<Destination> {
    unsafe {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let home = app.home.handle.hwnd()? as isize;
        if IsWindowVisible(home) != 0
            && GetWindowRect(home, &mut rect) != 0
            && PtInRect(&rect, point) != 0
        {
            return Some(Destination::Home);
        }
        let bar = app.bookmarks_menu.handle.hwnd()? as isize;
        if IsWindowVisible(bar) == 0
            || GetWindowRect(bar, &mut rect) == 0
            || !(rect.top..rect.bottom).contains(&point.y)
        {
            return None;
        }
        let frame = app.window.handle.hwnd()? as isize;
        if GetWindowRect(frame, &mut rect) == 0 || !(rect.left..rect.right).contains(&point.x) {
            return None;
        }
        let before = app.bookmarks.borrow().iter().find_map(|(url, button)| {
            let hwnd = button.handle.hwnd()? as isize;
            (IsWindowVisible(hwnd) != 0
                && GetWindowRect(hwnd, &mut rect) != 0
                && point.x < rect.left + (rect.right - rect.left) / 2)
                .then(|| url.clone())
        });
        Some(Destination::Bookmarks(before))
    }
}

fn queue(app: &Browser, target: Destination, url: Url) {
    app.dropped_url.replace(Some((target, url)));
    unsafe {
        PostMessageW(app.window.handle.hwnd().unwrap() as _, DROPPED_URL, 0, 0);
    }
}

pub struct OleRuntime;
impl OleRuntime {
    pub fn init() -> Option<Self> {
        unsafe { OleInitialize(None).ok().map(|_| Self) }
    }
}
impl Drop for OleRuntime {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}
pub struct Registration(HWND);
impl Drop for Registration {
    fn drop(&mut self) {
        let _ = unsafe { RevokeDragDrop(self.0) };
    }
}
pub fn register(app: &Rc<Browser>) -> Option<Registration> {
    let hwnd = HWND(app.window.handle.hwnd()? as _);
    let target: IDropTarget = DropTarget {
        app: Rc::downgrade(app),
        url: RefCell::new(None),
    }
    .into();
    unsafe {
        RegisterDragDrop(hwnd, &target)
            .ok()
            .map(|_| Registration(hwnd))
    }
}

#[implement(IDropTarget)]
struct DropTarget {
    app: Weak<Browser>,
    url: RefCell<Option<Url>>,
}

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.url.replace(data.as_ref().and_then(read_url));
        self.DragOver(keys, point, effect)
    }
    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        if let Some(effect) = unsafe { effect.as_mut() } {
            let valid = self.url.borrow().is_some()
                && self.app.upgrade().is_some_and(|app| {
                    position(
                        &app,
                        POINT {
                            x: point.x,
                            y: point.y,
                        },
                    )
                    .is_some()
                });
            *effect = if valid && effect.0 & DROPEFFECT_COPY.0 != 0 {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        Ok(())
    }
    fn DragLeave(&self) -> windows::core::Result<()> {
        self.url.borrow_mut().take();
        Ok(())
    }
    fn Drop(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let accepted = self
            .url
            .borrow_mut()
            .take()
            .zip(self.app.upgrade())
            .and_then(|(url, app)| {
                position(
                    &app,
                    POINT {
                        x: point.x,
                        y: point.y,
                    },
                )
                .map(|target| (app, url, target))
            });
        if let Some(effect) = unsafe { effect.as_mut() } {
            if effect.0 & DROPEFFECT_COPY.0 != 0 {
                if let Some((app, url, target)) = accepted {
                    queue(&app, target, url);
                    *effect = DROPEFFECT_COPY;
                    return Ok(());
                }
            }
            *effect = DROPEFFECT_NONE;
        }
        Ok(())
    }
}

fn read_url(data: &IDataObject) -> Option<Url> {
    unsafe {
        let url_format =
            RegisterClipboardFormatW(PCWSTR(windows::core::w!("UniformResourceLocatorW").0));
        for format in [url_format, 13] {
            // CF_UNICODETEXT
            if format == 0 {
                continue;
            }
            let request = FORMATETC {
                cfFormat: format as u16,
                dwAspect: DVASPECT_CONTENT.0 as _,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as _,
                ptd: std::ptr::null_mut(),
            };
            let Ok(mut medium) = data.GetData(&request) else {
                continue;
            };
            let url = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
                let handle = medium.u.hGlobal;
                let size = GlobalSize(handle);
                let address = GlobalLock(handle).cast::<u16>();
                let text = if address.is_null() || size == 0 {
                    None
                } else {
                    let words = std::slice::from_raw_parts(address, (size / 2).min(16385));
                    words
                        .iter()
                        .position(|word| *word == 0)
                        .and_then(|end| String::from_utf16(&words[..end]).ok())
                };
                if !address.is_null() {
                    let _ = GlobalUnlock(handle);
                }
                text.as_deref().and_then(parse)
            } else {
                None
            };
            ReleaseStgMedium(&mut medium);
            if url.is_some() {
                return url;
            }
        }
    }
    None
}

#[derive(Default)]
pub struct AddressDrag {
    pending: Option<(isize, POINT, Url)>,
    dragging: bool,
}
impl AddressDrag {
    pub unsafe fn handle(&mut self, app: &Browser, msg: &MSG) -> bool {
        let edit = app.address.handle.hwnd().unwrap() as isize;
        if msg.message == WM_LBUTTONDOWN {
            self.pending = None;
            self.dragging = false;
            if msg.hwnd == edit {
                let selection = SendMessageW(edit, 0x00b0, 0, 0) as u32; // EM_GETSEL
                let start = selection as u16 as usize;
                let end = (selection >> 16) as usize;
                let hit = SendMessageW(edit, 0x00d7, 0, msg.lParam) as u16 as usize; // EM_CHARFROMPOS
                if (start..end).contains(&hit) {
                    let wide: Vec<_> = app.address.text().encode_utf16().collect();
                    if let Some(url) = wide
                        .get(start..end)
                        .and_then(|words| String::from_utf16(words).ok())
                        .as_deref()
                        .and_then(parse)
                    {
                        let mut start = POINT {
                            x: msg.lParam as i16 as i32,
                            y: (msg.lParam >> 16) as i16 as i32,
                        };
                        ClientToScreen(edit, &mut start);
                        self.pending = Some((edit, start, url));
                    }
                }
            }
            return false;
        }
        let Some((origin, start, url)) = &self.pending else {
            return false;
        };
        if msg.hwnd != *origin {
            return false;
        }
        let mut point = POINT {
            x: msg.lParam as i16 as i32,
            y: (msg.lParam >> 16) as i16 as i32,
        };
        if msg.message == WM_MOUSEMOVE && msg.wParam & 1 != 0 {
            ClientToScreen(edit, &mut point);
            if !self.dragging
                && ((point.x - start.x).abs() >= GetSystemMetrics(SM_CXDRAG)
                    || (point.y - start.y).abs() >= GetSystemMetrics(SM_CYDRAG))
            {
                self.dragging = true;
                if GetCapture() != edit {
                    SetCapture(edit);
                }
            }
            return self.dragging;
        }
        if msg.message == WM_LBUTTONUP {
            ClientToScreen(edit, &mut point);
            let url = url.clone();
            self.pending = None;
            if std::mem::take(&mut self.dragging) {
                SendMessageW(edit, WM_CANCELMODE, 0, 0);
                if GetCapture() == edit {
                    ReleaseCapture();
                }
                if let Some(target) = position(app, point) {
                    queue(app, target, url);
                }
                return true;
            }
        }
        false
    }
}
