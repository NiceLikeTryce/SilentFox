use crate::{drag_preview::Preview, Browser};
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
    Foundation::{HWND as RawHwnd, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture, SetFocus},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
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
    if !text.contains("://") {
        return None;
    }
    silentfox::web_destination(text, None).ok()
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
    }
    toolbar_position(app, point).map(Destination::Bookmarks)
}

pub(super) fn toolbar_position(app: &Browser, point: POINT) -> Option<Option<Url>> {
    unsafe {
        if PtInRect(&app.bookmark_toolbar_bounds()?, point) == 0 {
            return None;
        }
        let mut rect: RECT = std::mem::zeroed();
        Some(app.bookmarks.borrow().iter().find_map(|(url, button)| {
            let hwnd = button.handle.hwnd()? as isize;
            (IsWindowVisible(hwnd) != 0
                && GetWindowRect(hwnd, &mut rect) != 0
                && point.x < rect.left + (rect.right - rect.left) / 2)
                .then(|| url.clone())
        }))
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
    pending: Option<AddressPress>,
}
struct AddressPress {
    edit: RawHwnd,
    start: POINT,
    click: (u32, WPARAM, LPARAM),
    text: String,
    dragging: bool,
    preview: Option<Preview>,
}
impl Drop for AddressPress {
    fn drop(&mut self) {
        self.preview.take();
        unsafe {
            RemoveWindowSubclass(self.edit, Some(wake_drag_loop), 9);
            if GetCapture() == self.edit {
                ReleaseCapture();
            }
        }
    }
}
unsafe extern "system" fn wake_drag_loop(
    hwnd: RawHwnd,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    owner: usize,
) -> LRESULT {
    if matches!(message, WM_CANCELMODE | WM_CAPTURECHANGED | WM_NCDESTROY) {
        PostMessageW(owner as RawHwnd, WM_NULL, 0, 0);
    }
    if message == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(wake_drag_loop), id);
    }
    DefSubclassProc(hwnd, message, w, l)
}
unsafe fn text_preview(edit: RawHwnd, text: &str) -> Option<Preview> {
    let words = crate::chrome::wide(text);
    let font = SendMessageW(edit, WM_GETFONT, 0, 0);
    let dc = GetDC(edit);
    if dc == 0 {
        return None;
    }
    let previous = if font != 0 { SelectObject(dc, font) } else { 0 };
    let mut measured: SIZE = std::mem::zeroed();
    GetTextExtentPoint32W(dc, words.as_ptr(), (words.len() - 1) as i32, &mut measured);
    if previous != 0 {
        SelectObject(dc, previous);
    }
    ReleaseDC(edit, dc);
    let width = (measured.cx + 16).clamp(26, 500);
    let height = (measured.cy + 8).max(23);
    Preview::new(edit, width, height, 250, |dc| {
        crate::chrome::fill(
            dc,
            &RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            GetSysColor(COLOR_HIGHLIGHT),
        );
        let previous = if font != 0 { SelectObject(dc, font) } else { 0 };
        SetTextColor(dc, GetSysColor(COLOR_HIGHLIGHTTEXT));
        SetBkMode(dc, TRANSPARENT as i32);
        DrawTextW(
            dc,
            words.as_ptr(),
            -1,
            &mut RECT {
                left: 8,
                top: 0,
                right: width - 8,
                bottom: height,
            },
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        if previous != 0 {
            SelectObject(dc, previous);
        }
    })
}
impl AddressDrag {
    pub unsafe fn reconcile(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|press| press.edit != GetCapture())
        {
            self.pending.take();
        }
    }
    pub unsafe fn handle(&mut self, app: &Browser, msg: &MSG) -> bool {
        let edit = app.address.handle.hwnd().unwrap() as isize;
        if matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
            self.pending.take();
            if msg.hwnd == edit && msg.wParam & (4 | 8) == 0 {
                let mut start = 0u32;
                let mut end = 0u32;
                SendMessageW(
                    edit,
                    0x00b0,
                    (&mut start as *mut u32) as _,
                    (&mut end as *mut u32) as _,
                ); // EM_GETSEL
                let hit = SendMessageW(edit, 0x00d7, 0, msg.lParam) as u16 as usize; // EM_CHARFROMPOS
                if (start as usize..end as usize).contains(&hit) {
                    let wide: Vec<_> = app.address.text().encode_utf16().collect();
                    if let Some(text) = wide
                        .get(start as usize..end as usize)
                        .and_then(|words| String::from_utf16(words).ok())
                    {
                        let mut start = POINT {
                            x: msg.lParam as i16 as i32,
                            y: (msg.lParam >> 16) as i16 as i32,
                        };
                        ClientToScreen(edit, &mut start);
                        SetFocus(edit);
                        SetCapture(edit);
                        if GetCapture() == edit {
                            SetWindowSubclass(
                                edit,
                                Some(wake_drag_loop),
                                9,
                                GetAncestor(edit, GA_ROOT) as usize,
                            );
                            self.pending = Some(AddressPress {
                                edit,
                                start,
                                click: (msg.message, msg.wParam, msg.lParam),
                                text,
                                dragging: false,
                                preview: None,
                            });
                            // Letting EDIT see the press would collapse the selection.
                            return true;
                        }
                    }
                }
            }
            return false;
        }
        let Some(press) = &mut self.pending else {
            return false;
        };
        if msg.message == WM_KEYDOWN && msg.wParam == 0x1b {
            self.pending.take();
            return true;
        }
        if msg.hwnd != press.edit {
            return false;
        }
        let mut point = POINT {
            x: msg.lParam as i16 as i32,
            y: (msg.lParam >> 16) as i16 as i32,
        };
        if msg.message == WM_MOUSEMOVE && msg.wParam & 1 != 0 {
            ClientToScreen(edit, &mut point);
            if !press.dragging
                && ((point.x - press.start.x).abs() >= GetSystemMetrics(SM_CXDRAG)
                    || (point.y - press.start.y).abs() >= GetSystemMetrics(SM_CYDRAG))
            {
                press.dragging = true;
                if let Some(completion) = &app.completion {
                    completion.hide();
                }
                press.preview = text_preview(edit, &press.text);
            }
            if let Some(preview) = &press.preview {
                preview.follow(point);
            }
            return true;
        }
        if msg.message == WM_LBUTTONUP {
            ClientToScreen(edit, &mut point);
            let press = self.pending.take().unwrap();
            if press.dragging {
                if let Some((target, url)) = position(app, point).zip(parse(&press.text)) {
                    queue(app, target, url);
                }
            } else {
                let (message, w, l) = press.click;
                drop(press);
                SendMessageW(edit, message, w, l);
                SendMessageW(edit, WM_LBUTTONUP, msg.wParam, msg.lParam);
            }
            return true;
        }
        false
    }
}
