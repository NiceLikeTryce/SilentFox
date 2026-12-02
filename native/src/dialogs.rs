use crate::personalize::Shortcut;
use native_windows_gui as nwg;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
const PROMPT_TEXT: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxPromptText");

pub fn pick_color(owner: &nwg::Window, initial: u32) -> Option<u32> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        ChooseColorW, CommDlgExtendedError, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW,
    };

    let mut custom = [0x00ffffff; 16];
    let mut picker = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner.handle.hwnd().unwrap() as isize,
        rgbResult: initial,
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..unsafe { std::mem::zeroed() }
    };
    if unsafe { ChooseColorW(&mut picker) } != 0 {
        return Some(picker.rgbResult);
    }
    if unsafe { CommDlgExtendedError() } != 0 {
        info(
            owner,
            "New Tab background color",
            "The color picker could not be opened.",
        );
    }
    None
}

fn modal(owner: &nwg::Window, win: &nwg::Window, done: &Cell<bool>, primary: isize) {
    modal_with_entry(owner, win, done, None, primary);
}
pub(super) fn modal_with_entry(
    owner: &nwg::Window,
    win: &nwg::Window,
    done: &Cell<bool>,
    entry: Option<(&[isize], isize)>,
    primary: isize,
) {
    let paint = themed_popup(win, primary).ok();
    unsafe {
        let parent = owner.handle.hwnd().unwrap() as isize;
        let h = win.handle.hwnd().unwrap() as isize;
        windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(parent, 0);
        crate::motion::show_popup(h, true);
        if let Some(input) = entry.and_then(|(inputs, _)| inputs.first()) {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(*input);
        }
        let mut msg: MSG = std::mem::zeroed();
        while !done.get() {
            let r = GetMessageW(&mut msg, 0, 0, 0);
            if r <= 0 {
                if r == 0 {
                    PostQuitMessage(msg.wParam as i32)
                }
                break;
            }
            crate::chrome::blur_text_on_click(h, &msg);
            if msg.message == WM_KEYDOWN && msg.wParam == 27 {
                break;
            }
            if msg.message == WM_KEYDOWN && msg.wParam == 13 {
                if let Some((inputs, button)) = entry {
                    if inputs.contains(&msg.hwnd) {
                        SendMessageW(button, BM_CLICK, 0, 0);
                        continue;
                    }
                }
            }
            if IsDialogMessageW(h, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(parent, 1);
        win.set_visible(false);
        SetForegroundWindow(parent);
    }
    if let Some(paint) = paint {
        let _ = nwg::unbind_raw_event_handler(&paint);
    }
}
pub(super) fn window(
    owner: &nwg::Window,
    title: &str,
    size: (i32, i32),
) -> Result<nwg::Window, nwg::NwgError> {
    popup_window(owner, title, size, nwg::WindowFlags::WINDOW)
}
fn popup_window(
    owner: &nwg::Window,
    title: &str,
    size: (i32, i32),
    flags: nwg::WindowFlags,
) -> Result<nwg::Window, nwg::NwgError> {
    let mut w = nwg::Window::default();
    nwg::Window::builder()
        .parent(Some(owner))
        .title(title)
        .size(size)
        .center(true)
        .flags(flags)
        .build(&mut w)?;
    Ok(w)
}
pub(super) fn button(w: &nwg::Window, label: &str, x: i32, y: i32) -> Result<nwg::Button, nwg::NwgError> {
    let b = crate::chrome::button(w, label)?;
    b.set_position(x, y);
    b.set_size(92, 30);
    Ok(b)
}
pub(super) fn themed_popup(
    win: &nwg::Window,
    primary: isize,
) -> Result<nwg::RawEventHandler, nwg::NwgError> {
    use crate::{chrome, theme};
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
        UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED, ODT_BUTTON},
    };
    let hwnd = win.handle.hwnd().unwrap() as isize;
    unsafe {
        let disabled = 1i32;
        let _ = DwmSetWindowAttribute(hwnd, 2, (&disabled as *const i32).cast(), 4);
        let no_border = 0xffff_fffeu32;
        let _ = DwmSetWindowAttribute(hwnd, 34, (&no_border as *const u32).cast(), 4);
        SetWindowLongW(
            hwnd,
            GWL_STYLE,
            GetWindowLongW(hwnd, GWL_STYLE) | WS_CLIPCHILDREN as i32,
        );
        EnumChildWindows(hwnd, Some(flatten_popup_input), 0);
    }
    nwg::bind_raw_event_handler(&win.handle, 0x10010, move |raw, message, w, l| unsafe {
        let hwnd = raw as isize;
        let palette = theme::current();
        match message {
            WM_NCPAINT | WM_NCACTIVATE => {
                let dc = GetWindowDC(hwnd);
                if dc != 0 {
                    let mut outer: RECT = std::mem::zeroed();
                    let mut inner: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut outer);
                    GetClientRect(hwnd, &mut inner);
                    MapWindowPoints(hwnd, 0, (&mut inner as *mut RECT).cast(), 2);
                    let width = outer.right - outer.left;
                    let title_bottom = inner.top - outer.top;
                    ExcludeClipRect(
                        dc,
                        inner.left - outer.left,
                        title_bottom,
                        inner.right - outer.left,
                        inner.bottom - outer.top,
                    );
                    chrome::fill(
                        dc,
                        &RECT {
                            left: 0,
                            top: 0,
                            right: width,
                            bottom: outer.bottom - outer.top,
                        },
                        palette.panel,
                    );
                    let font = CreateFontW(
                        -15,
                        0,
                        0,
                        0,
                        600,
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        5,
                        0,
                        chrome::wide("Segoe UI").as_ptr(),
                    );
                    let old = SelectObject(dc, font);
                    SetBkMode(dc, TRANSPARENT as i32);
                    SetTextColor(dc, palette.panel_ink);
                    let mut title = [0u16; 256];
                    let length = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
                    DrawTextW(
                        dc,
                        title.as_ptr(),
                        length,
                        &mut RECT {
                            left: 16,
                            top: 0,
                            right: width - 48,
                            bottom: title_bottom,
                        },
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                    DrawTextW(
                        dc,
                        chrome::wide("×").as_ptr(),
                        -1,
                        &mut RECT {
                            left: width - 42,
                            top: 0,
                            right: width,
                            bottom: title_bottom,
                        },
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    SelectObject(dc, old);
                    DeleteObject(font);
                    ReleaseDC(hwnd, dc);
                }
                Some(if message == WM_NCACTIVATE { 1 } else { 0 })
            }
            WM_NCHITTEST => {
                let mut outer: RECT = std::mem::zeroed();
                let mut origin: POINT = std::mem::zeroed();
                GetWindowRect(hwnd, &mut outer);
                ClientToScreen(hwnd, &mut origin);
                let x = l as i16 as i32;
                let y = (l >> 16) as i16 as i32;
                if (outer.top..origin.y).contains(&y)
                    && ((outer.right - 42)..outer.right).contains(&x)
                {
                    Some(HTCLOSE as isize)
                } else {
                    None
                }
            }
            WM_NCLBUTTONDOWN if w == HTCLOSE as usize => Some(0),
            WM_NCLBUTTONUP if w == HTCLOSE as usize => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
                Some(0)
            }
            WM_ERASEBKGND | WM_PRINTCLIENT => {
                let mut rect: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rect);
                chrome::fill(w as isize, &rect, palette.panel);
                Some(if message == WM_ERASEBKGND { 1 } else { 0 })
            }
            WM_CTLCOLOREDIT => Some(crate::paint_edit(w as isize)),
            WM_MOUSEWHEEL => {
                let child = WindowFromPoint(POINT {
                    x: l as i16 as i32,
                    y: (l >> 16) as i16 as i32,
                });
                if GetParent(child) == hwnd && GetPropW(child, PROMPT_TEXT) != 0 {
                    SendMessageW(child, message, w, l);
                    Some(0)
                } else {
                    None
                }
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN | WM_CTLCOLORDLG => {
                let dc = w as isize;
                SetTextColor(dc, palette.panel_ink);
                SetBkColor(dc, palette.panel);
                SetDCBrushColor(dc, palette.panel);
                Some(GetStockObject(DC_BRUSH))
            }
            WM_MEASUREITEM if chrome::measure_menu(l) => Some(1),
            WM_DRAWITEM if l != 0 => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                if chrome::draw_menu(item) {
                    return Some(1);
                }
                if item.CtlType != ODT_BUTTON {
                    return None;
                }
                let dc = item.hDC;
                let mut rect = item.rcItem;
                let saved = SaveDC(dc);
                let mut point: POINT = std::mem::zeroed();
                GetCursorPos(&mut point);
                ScreenToClient(item.hwndItem, &mut point);
                let hover = PtInRect(&rect, point) != 0 || item.itemState & ODS_FOCUS != 0;
                let pressed = item.itemState & ODS_SELECTED != 0;
                let primary = item.hwndItem == primary;
                let strength = if pressed {
                    34
                } else if hover {
                    24
                } else {
                    12
                };
                let base = if primary {
                    palette.accent
                } else {
                    palette.panel
                };
                let surface = theme::mix(
                    base,
                    if primary {
                        palette.panel
                    } else {
                        palette.panel_ink
                    },
                    strength,
                );
                let luminance = (surface & 255) * 3 + ((surface >> 8) & 255) * 6 + (surface >> 16);
                let ink = if !primary {
                    palette.panel_ink
                } else if luminance >= 1450 {
                    0x00141414
                } else {
                    0x00ffffff
                };
                chrome::fill(dc, &rect, palette.panel);
                chrome::capsule(
                    dc,
                    rect.left,
                    rect.top + 1,
                    rect.right - rect.left,
                    rect.bottom - rect.top - 2,
                    surface,
                );
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, ink);
                let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0);
                if font != 0 {
                    SelectObject(dc, font);
                }
                let mut label = [0u16; 96];
                let length = GetWindowTextW(item.hwndItem, label.as_mut_ptr(), label.len() as i32);
                DrawTextW(
                    dc,
                    label.as_ptr(),
                    length,
                    &mut rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                RestoreDC(dc, saved);
                Some(1)
            }
            _ => None,
        }
    })
}

unsafe fn remove_field_outline(hwnd: isize) {
    use windows_sys::Win32::UI::Controls::SetWindowTheme;
    let empty = windows_sys::w!("");
    let _ = SetWindowTheme(hwnd, empty, empty);
    SetWindowLongW(hwnd, GWL_STYLE, GetWindowLongW(hwnd, GWL_STYLE) & !(WS_BORDER as i32));
    SetWindowLongW(
        hwnd,
        GWL_EXSTYLE,
        GetWindowLongW(hwnd, GWL_EXSTYLE)
            & !(WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_WINDOWEDGE) as i32,
    );
    SetWindowPos(hwnd, 0, 0, 0, 0, 0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED);
}

unsafe extern "system" fn flatten_popup_input(hwnd: isize, _: isize) -> i32 {
    let mut class = [0u16; 32];
    let length = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
    if length > 0 {
        let class = String::from_utf16_lossy(&class[..length as usize]).to_ascii_lowercase();
        if class == "edit" || class.starts_with("richedit") {
            remove_field_outline(hwnd);
        }
    }
    1
}

fn style_rich_text(input: &nwg::TextBox) {
    #[repr(C)]
    struct CharFormat {
        size: u32,
        mask: u32,
        effects: u32,
        height: i32,
        offset: i32,
        color: u32,
        charset: u8,
        pitch: u8,
        font: [u16; 32],
    }
    let hwnd = input.handle.hwnd().unwrap() as isize;
    let palette = crate::theme::current();
    let format = CharFormat {
        size: std::mem::size_of::<CharFormat>() as u32,
        mask: 0x40000000, // CFM_COLOR
        color: palette.panel_ink,
        effects: 0,
        height: 0,
        offset: 0,
        charset: 0,
        pitch: 0,
        font: [0; 32],
    };
    unsafe {
        remove_field_outline(hwnd);
        SetWindowLongW(
            hwnd,
            GWL_STYLE,
            GetWindowLongW(hwnd, GWL_STYLE) & !(WS_BORDER | WS_VSCROLL | WS_HSCROLL) as i32,
        );
        SetWindowPos(
            hwnd,
            0,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
        SetPropW(hwnd, PROMPT_TEXT, 1);
        windows_sys::Win32::UI::Shell::SetWindowSubclass(hwnd, Some(prompt_wheel), 0x31, 0);
        SendMessageW(hwnd, WM_USER + 67, 0, palette.panel as isize); // EM_SETBKGNDCOLOR
        SendMessageW(
            hwnd,
            WM_USER + 68,
            4,
            (&format as *const CharFormat) as isize,
        ); // EM_SETCHARFORMAT, SCF_ALL
    }
}
unsafe extern "system" fn prompt_wheel(
    hwnd: isize,
    message: u32,
    w: usize,
    l: isize,
    id: usize,
    remainder: usize,
) -> isize {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    if message == WM_NCPAINT {
        return 0;
    }
    if message == WM_MOUSEWHEEL {
        let delta = (w >> 16) as i16 as isize + remainder as isize;
        let lines = -(delta / 120) * 3;
        if lines != 0 {
            SendMessageW(hwnd, 0x00b6, 0, lines); // EM_LINESCROLL
        }
        SetWindowSubclass(hwnd, Some(prompt_wheel), id, (delta % 120) as usize);
        return 0;
    }
    if message == WM_NCDESTROY {
        RemovePropW(hwnd, PROMPT_TEXT);
        RemoveWindowSubclass(hwnd, Some(prompt_wheel), id);
    }
    DefSubclassProc(hwnd, message, w, l)
}
fn prompt_area(owner: isize) -> RECT {
    use windows_sys::Win32::Graphics::Gdi::*;
    unsafe {
        let mut monitor: MONITORINFO = std::mem::zeroed();
        monitor.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        ) != 0
        {
            monitor.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        }
    }
}
fn size_prompt(owner: isize, window: &nwg::Window, width: u32, height: u32) {
    window.set_size(width, height);
    let area = prompt_area(owner);
    unsafe {
        let hwnd = window.handle.hwnd().unwrap() as isize;
        let mut bounds: RECT = std::mem::zeroed();
        let mut parent = area;
        GetWindowRect(hwnd, &mut bounds);
        GetWindowRect(owner, &mut parent);
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let x = ((parent.left + parent.right - width) / 2)
            .clamp(area.left, (area.right - width).max(area.left));
        let y = ((parent.top + parent.bottom - height) / 2)
            .clamp(area.top, (area.bottom - height).max(area.top));
        SetWindowPos(
            hwnd,
            0,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}
fn prompt_text_height(
    owner: &nwg::Window,
    control: &nwg::TextBox,
    width: i32,
    reserved: i32,
    minimum: i32,
) -> i32 {
    use windows_sys::Win32::Graphics::Gdi::*;
    let area = prompt_area(owner.handle.hwnd().unwrap() as isize);
    let hwnd = control.handle.hwnd().unwrap() as isize;
    unsafe {
        let mut bounds: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut bounds);
        let pixels = (bounds.right - bounds.left).max(1);
        let dc = GetDC(hwnd);
        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
        let previous = if font != 0 { SelectObject(dc, font) } else { 0 };
        let mut metrics: TEXTMETRICW = std::mem::zeroed();
        GetTextMetricsW(dc, &mut metrics);
        if previous != 0 {
            SelectObject(dc, previous);
        }
        ReleaseDC(hwnd, dc);
        let line_height = (metrics.tmHeight + metrics.tmExternalLeading).max(16);
        let lines = SendMessageW(hwnd, 0x00ba, 0, 0).max(1) as i32; // EM_GETLINECOUNT
        let height = lines.saturating_mul(line_height).saturating_mul(width) / pixels + 12;
        let maximum = (area.bottom - area.top) * width / pixels - reserved;
        height.clamp(minimum, maximum.max(minimum))
    }
}

fn prompt_label_height(
    owner: &nwg::Window,
    label: &nwg::Label,
    text: &str,
    width: i32,
    reserved: i32,
) -> Option<i32> {
    use windows_sys::Win32::Graphics::Gdi::*;
    let area = prompt_area(owner.handle.hwnd().unwrap() as isize);
    let hwnd = label.handle.hwnd().unwrap() as isize;
    let text = crate::chrome::wide(text);
    unsafe {
        let mut bounds: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut bounds);
        let pixels = (bounds.right - bounds.left).max(1);
        let dc = GetDC(hwnd);
        if dc == 0 {
            return None;
        }
        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
        let previous = if font != 0 { SelectObject(dc, font) } else { 0 };
        let height = DrawTextW(
            dc,
            text.as_ptr(),
            -1,
            &mut bounds,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        if previous != 0 {
            SelectObject(dc, previous);
        }
        ReleaseDC(hwnd, dc);
        let height = ((height * width + pixels - 1) / pixels + 4).max(24);
        let maximum = (area.bottom - area.top) * width / pixels - reserved;
        (height <= maximum).then_some(height)
    }
}

pub fn info(owner: &nwg::Window, title: &str, text: &str) {
    if message(owner, title, text, MessageKind::Info).is_err() {
        nwg::modal_info_message(owner, title, text);
    }
}
pub fn confirm(owner: &nwg::Window, title: &str, text: &str) -> bool {
    message(owner, title, text, MessageKind::Confirm).unwrap_or(false)
}
pub fn confirm_bookmark_delete(owner: &nwg::Window, name: &str) -> bool {
    message(
        owner,
        "Delete bookmark",
        &format!("Delete “{name}”?"),
        MessageKind::BookmarkDelete,
    )
    .unwrap_or(false)
}
pub fn confirm_http(owner: &nwg::Window, address: &url::Url) -> bool {
    message(
        owner,
        "Unencrypted HTTP page",
        &format!(
            "Are you sure you want to proceed?\r\n{address}\r\nThis connection is not encrypted."
        ),
        MessageKind::Http,
    )
    .unwrap_or(false)
}

enum MessageKind {
    Info,
    Confirm,
    BookmarkDelete,
    Http,
}

fn message(
    owner: &nwg::Window,
    title: &str,
    text: &str,
    kind: MessageKind,
) -> Result<bool, nwg::NwgError> {
    let http = matches!(kind, MessageKind::Http);
    let bookmark = matches!(kind, MessageKind::BookmarkDelete);
    let confirm = !matches!(kind, MessageKind::Info);
    let (width, text_left, text_width, text_top, reserved, button_gap) = match kind {
        MessageKind::Http => (360, 16, 328, 14, 63, 7),
        MessageKind::BookmarkDelete => (350, 16, 318, 10, 59, 7),
        _ => (495, 16, 447, 14, 118, 14),
    };
    let w = popup_window(
        owner,
        title,
        (width, 160),
        if http {
            nwg::WindowFlags::POPUP
        } else {
            nwg::WindowFlags::WINDOW
        },
    )?;
    let mut label = nwg::Label::default();
    let mut label_frame = None;
    let mut rich_text = nwg::TextBox::default();
    let label_height = if bookmark {
        nwg::Label::builder()
            .parent(&w)
            .position((text_left, text_top))
            .size((text_width, 24))
            .v_align(nwg::VTextAlign::Top)
            .text(text)
            .build(&mut label)?;
        // NWG reserves non-client space for label alignment and paints it with
        // the system window brush. Let the themed label use its whole area.
        label_frame = Some(nwg::bind_raw_event_handler(&label.handle, 0x10012, |_, msg, _, _| {
            matches!(msg, WM_NCCALCSIZE | WM_NCPAINT).then_some(0)
        })?);
        unsafe {
            SetWindowPos(
                label.handle.hwnd().unwrap() as isize,
                0, 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
        let height = prompt_label_height(owner, &label, text, text_width, reserved);
        if height.is_none() {
            label.set_visible(false);
        }
        height
    } else {
        None
    };
    let body_height = if let Some(height) = label_height {
        label.set_size(text_width as u32, height as u32);
        height
    } else {
        let mut flags =
            nwg::TextBoxFlags::VISIBLE | nwg::TextBoxFlags::AUTOVSCROLL | nwg::TextBoxFlags::TAB_STOP;
        if http {
            // NWG's multiline textbox uses a Win32 EDIT control but omits ES_CENTER.
            flags = unsafe { nwg::TextBoxFlags::from_bits_unchecked(flags.bits() | ES_CENTER as u32) };
        }
        nwg::TextBox::builder()
            .parent(&w)
            .position((text_left, text_top))
            .size((text_width, 42))
            .readonly(true)
            .flags(flags)
            .text(text)
            .build(&mut rich_text)?;
        style_rich_text(&rich_text);
        let height = prompt_text_height(owner, &rich_text, text_width, reserved, 42);
        rich_text.set_size(text_width as u32, height as u32);
        height
    };
    size_prompt(
        owner.handle.hwnd().unwrap() as isize,
        &w,
        width as u32,
        (body_height + reserved) as u32,
    );
    if http || bookmark {
        round_window(&w);
    }
    let (yes_x, no_x) = match kind {
        MessageKind::Http => (width / 2 + 5, width / 2 - 97),
        MessageKind::BookmarkDelete => (text_left + text_width - 92, text_left + text_width - 195),
        _ => (371, 268),
    };
    let buttons_y = text_top + body_height + button_gap;
    let yes = button(&w, if confirm { "Yes" } else { "OK" }, yes_x, buttons_y)?;
    let no = if confirm {
        Some(button(&w, "No", no_x, buttons_y)?)
    } else {
        None
    };
    let primary = yes.handle.hwnd().unwrap() as isize;
    let default = no
        .as_ref()
        .map_or(primary, |button| button.handle.hwnd().unwrap() as isize);
    let done = Rc::new(Cell::new(false));
    let accepted = Rc::new(Cell::new(false));
    let finished = done.clone();
    let outcome = accepted.clone();
    let handler = nwg::full_bind_event_handler(&w.handle, move |event, _, item| match event {
        nwg::Event::OnWindowClose => finished.set(true),
        nwg::Event::OnButtonClick if item == yes => {
            outcome.set(true);
            finished.set(true);
        }
        nwg::Event::OnButtonClick if no.as_ref().is_some_and(|button| item == *button) => {
            finished.set(true)
        }
        _ => {}
    });
    modal_with_entry(owner, &w, &done, Some((&[default], default)), primary);
    nwg::unbind_event_handler(&handler);
    if let Some(frame) = label_frame {
        let _ = nwg::unbind_raw_event_handler(&frame);
    }
    Ok(accepted.get())
}
pub fn install(
    owner: &nwg::Window,
    name: &str,
    build: &str,
    permissions: &[String],
) -> Result<bool, nwg::NwgError> {
    const WIDTH: u32 = 480;
    const COLLAPSED_HEIGHT: u32 = 146;
    const FOOTER_SPACE: i32 = 30 + 14;
    let w = window(
        owner,
        "Add to SilentFox",
        (WIDTH as i32, COLLAPSED_HEIGHT as i32),
    )?;
    // The builder sizes the outer frame; the controls use client-area coordinates.
    w.set_size(WIDTH, COLLAPSED_HEIGHT);
    let footer_y = w.size().1 as i32 - FOOTER_SPACE;
    let mut question = nwg::Label::default();
    nwg::Label::builder()
        .parent(&w)
        .position((18, 15))
        .size((444, 45))
        .text(&format!("Add {name} to SilentFox web tabs?\r\n{build}"))
        .build(&mut question)?;
    let mut details = nwg::TextBox::default();
    nwg::TextBox::builder()
        .readonly(true)
        .flags(
            nwg::TextBoxFlags::VISIBLE
                | nwg::TextBoxFlags::AUTOVSCROLL
                | nwg::TextBoxFlags::TAB_STOP,
        )
        .parent(&w)
        .position((18, 61))
        .size((444, 97))
        .text(&permissions.join("\r\n"))
        .build(&mut details)?;
    details.set_visible(false);
    let cancel = button(&w, "Cancel", 367, footer_y)?;
    let primary = button(&w, "Add to SilentFox", 226, footer_y)?;
    primary.set_size(130, 30);
    let more = button(&w, "Permissions", 18, 62)?;
    more.set_visible(!permissions.is_empty());
    more.set_size(134, 30);
    let height = Cell::new(false);
    let result = Cell::new(false);
    let done = Cell::new(false);
    let primary_hwnd = primary.handle.hwnd().unwrap() as isize;
    style_rich_text(&details);
    let details_height = prompt_text_height(owner, &details, 444, 180, 58) as u32;
    let owner_handle = owner.handle.hwnd().unwrap() as isize;
    let result = Rc::new(result);
    let done = Rc::new(done);
    let outcome = result.clone();
    let finished = done.clone();
    let w = Rc::new(w);
    let dialog = Rc::clone(&w);
    let events = nwg::full_bind_event_handler(&w.handle, move |ev, _, id| {
        if ev == nwg::Event::OnWindowClose || (ev == nwg::Event::OnButtonClick && id == cancel) {
            finished.set(true)
        } else if ev == nwg::Event::OnButtonClick && id == primary {
            outcome.set(true);
            finished.set(true)
        } else if ev == nwg::Event::OnButtonClick && id == more {
            let open = !height.get();
            height.set(open);
            size_prompt(
                owner_handle,
                &dialog,
                WIDTH,
                COLLAPSED_HEIGHT + if open { details_height + 28 } else { 0 },
            );
            let footer_y = dialog.size().1 as i32 - FOOTER_SPACE;
            details.set_position(18, 99);
            details.set_size(444, (footer_y - 107).max(1) as u32);
            details.set_visible(open);
            for b in [&primary, &cancel] {
                let (x, _) = b.position();
                b.set_position(x, footer_y);
            }
            more.set_text(if open {
                "Hide permissions"
            } else {
                "Permissions"
            });
        }
    });
    modal(owner, &w, &done, primary_hwnd);
    nwg::unbind_event_handler(&events);
    Ok(result.get())
}

#[cfg(test)]
#[test]
fn confirmation_and_install_details_are_borderless_and_can_scroll() {
    use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    thread_local! {
        static PROBE: Cell<bool> = const { Cell::new(false) };
    }
    unsafe extern "system" fn inspect(_: isize, _: u32, timer: usize, _: u32) {
        KillTimer(0, timer);
        let dialog = GetActiveWindow();
        let mut child = GetWindow(dialog, GW_CHILD);
        let mut text = 0;
        while child != 0 {
            if GetPropW(child, PROMPT_TEXT) != 0 {
                text = child;
            }
            let mut caption = [0u16; 24];
            let count = GetWindowTextW(child, caption.as_mut_ptr(), caption.len() as i32);
            if String::from_utf16_lossy(&caption[..count as usize]) == "Permissions" {
                SendMessageW(child, BM_CLICK, 0, 0);
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
        let before = SendMessageW(text, 0x00ce, 0, 0); // EM_GETFIRSTVISIBLELINE
        SendMessageW(text, WM_MOUSEWHEEL, usize::from((-120i16) as u16) << 16, 0);
        let after = SendMessageW(text, 0x00ce, 0, 0);
        PROBE.set(
            text != 0
                && IsWindowVisible(text) != 0
                && GetWindowLongW(text, GWL_STYLE) & (WS_BORDER | WS_HSCROLL | WS_VSCROLL) as i32
                    == 0
                && GetWindowLongW(text, GWL_EXSTYLE)
                    & (WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_WINDOWEDGE) as i32
                    == 0
                && SendMessageW(text, 0x00ba, 0, 0) >= 240
                && after > before,
        );
        PostMessageW(dialog, WM_CLOSE, 0, 0);
    }
    unsafe extern "system" fn inspect_http(_: isize, _: u32, timer: usize, _: u32) {
        KillTimer(0, timer);
        let dialog = GetActiveWindow();
        let mut body = GetWindow(dialog, GW_CHILD);
        while body != 0 && GetPropW(body, PROMPT_TEXT) == 0 {
            body = GetWindow(body, GW_HWNDNEXT);
        }
        let mut bounds: RECT = std::mem::zeroed();
        GetWindowRect(dialog, &mut bounds);
        let scale = nwg::scale_factor();
        PROBE.set(
            body != 0
                && windows_sys::Win32::UI::Controls::GetWindowTheme(body) == 0
                && GetWindowLongW(body, GWL_STYLE) & WS_BORDER as i32 == 0
                && GetWindowLongW(body, GWL_STYLE) & ES_CENTER as i32 != 0
                && GetWindowLongW(dialog, GWL_STYLE) & (WS_CAPTION | WS_THICKFRAME) as i32 == 0
                && (bounds.right - bounds.left) as f64 <= 362. * scale as f64
                && (bounds.bottom - bounds.top) as f64 <= 145. * scale as f64,
        );
        PostMessageW(dialog, WM_CLOSE, 0, 0);
    }
    unsafe extern "system" fn inspect_bookmark(_: isize, _: u32, timer: usize, _: u32) {
        KillTimer(0, timer);
        let dialog = GetActiveWindow();
        let mut child = GetWindow(dialog, GW_CHILD);
        let mut body = 0;
        let mut has_edit = false;
        while child != 0 {
            has_edit |= GetPropW(child, PROMPT_TEXT) != 0;
            let mut class = [0; 32];
            let class_len = GetClassNameW(child, class.as_mut_ptr(), class.len() as i32) as usize;
            let mut text = [0; 32];
            let text_len = GetWindowTextW(child, text.as_mut_ptr(), text.len() as i32) as usize;
            if String::from_utf16_lossy(&class[..class_len]).eq_ignore_ascii_case("static")
                && String::from_utf16_lossy(&text[..text_len]) == "Delete “YouTube”?"
            {
                body = child;
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
        let mut bounds: RECT = std::mem::zeroed();
        GetWindowRect(dialog, &mut bounds);
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let region = CreateRectRgn(0, 0, 0, 0);
        let rounded_bottom = region != 0
            && GetWindowRgn(dialog, region) != 0
            && PtInRegion(region, width / 2, height - 1) != 0
            && PtInRegion(region, 0, height - 1) == 0
            && PtInRegion(region, width - 1, height - 1) == 0;
        DeleteObject(region);
        let scale = nwg::scale_factor() as f64;
        let mut body_window: RECT = std::mem::zeroed();
        let mut body_client: RECT = std::mem::zeroed();
        let body_has_no_frame = GetWindowRect(body, &mut body_window) != 0
            && GetClientRect(body, &mut body_client) != 0
            && body_window.right - body_window.left == body_client.right
            && body_window.bottom - body_window.top == body_client.bottom;
        PROBE.set(
            body != 0
                && !has_edit
                && body_has_no_frame
                && GetWindowLongW(body, GWL_STYLE) & (WS_BORDER | WS_HSCROLL | WS_VSCROLL) as i32
                    == 0
                && GetWindowLongW(body, GWL_EXSTYLE)
                    & (WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_WINDOWEDGE) as i32
                    == 0
                && width as f64 <= 375. * scale
                && height as f64 <= 144. * scale
                && rounded_bottom,
        );
        PostMessageW(dialog, WM_CLOSE, 0, 0);
    }
    nwg::init().unwrap();
    nwg::Font::set_global_family("Segoe UI").unwrap();
    let mut owner = nwg::Window::default();
    nwg::Window::builder()
        .title("SilentFox prompt test")
        .size((540, 320))
        .build(&mut owner)
        .unwrap();
    let permissions = (0..240)
        .map(|line| format!("Read permission line {line}"))
        .collect::<Vec<_>>();
    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect)) }, 0);
    assert!(!confirm(
        &owner,
        "Long confirmation",
        &permissions.join("\r\n")
    ));
    assert!(PROBE.replace(false));
    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect)) }, 0);
    assert!(!install(&owner, "Preview extension", "Local test", &permissions).unwrap());
    assert!(PROBE.replace(false));
    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect_http)) }, 0);
    assert!(!confirm_http(
        &owner,
        &url::Url::parse("http://localhost/").unwrap()
    ));
    assert!(PROBE.replace(false));
    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect_bookmark)) }, 0);
    assert!(!confirm_bookmark_delete(&owner, "YouTube"));
    assert!(PROBE.get());
}
pub(super) fn round_window(window: &nwg::Window) {
    unsafe {
        use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn};
        let hwnd = window.handle.hwnd().unwrap() as isize;
        let mut bounds: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut bounds) != 0 {
            let diameter = (14. * nwg::scale_factor()).round() as i32;
            let rounded = CreateRoundRectRgn(
                0,
                0,
                bounds.right - bounds.left + 1,
                bounds.bottom - bounds.top + 1,
                diameter,
                diameter,
            );
            if rounded != 0 && SetWindowRgn(hwnd, rounded, 0) == 0 {
                DeleteObject(rounded);
            }
        }
    }
}

pub fn shortcut(
    owner: &nwg::Window,
    title: &str,
    old: Option<&Shortcut>,
    use_host_default: bool,
) -> Result<Option<Shortcut>, nwg::NwgError> {
    let w = window(owner, title, (420, 214))?;
    round_window(&w);
    let mut name = nwg::TextInput::default();
    let mut url = nwg::TextInput::default();
    let mut labels = Vec::new();
    for (i, (caption, field, value)) in [
        (
            "Title",
            &mut name,
            old.map(|s| s.name.as_str()).unwrap_or(""),
        ),
        (
            "Address",
            &mut url,
            old.map(|s| s.url.as_str()).unwrap_or(""),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 8 + i as i32 * 54;
        let mut label = nwg::Label::default();
        nwg::Label::builder()
            .parent(&w)
            .position((16, y))
            .size((380, 20))
            .text(caption)
            .build(&mut label)?;
        labels.push(label);
        nwg::TextInput::builder()
            .parent(&w)
            .position((16, y + 20))
            .size((385, 26))
            .text(value)
            .build(field)?;
    }
    let ok = button(&w, "Save", 308, 138)?;
    let cancel = button(&w, "Cancel", 208, 138)?;
    let primary = ok.handle.hwnd().unwrap() as isize;
    let fields = [
        name.handle.hwnd().unwrap() as isize,
        url.handle.hwnd().unwrap() as isize,
    ];
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let d = done.clone();
    let r = result.clone();
    let h = nwg::full_bind_event_handler(&w.handle, move |ev, _, c| match ev {
        nwg::Event::OnWindowClose => d.set(true),
        nwg::Event::OnButtonClick if c == cancel => d.set(true),
        nwg::Event::OnButtonClick if c == ok => match silentfox::web_destination(&url.text(), None) {
            Ok(u) => {
                let n = name.text();
                *r.borrow_mut() = Some(Shortcut {
                    name: if use_host_default && n.trim().is_empty() {
                        u.host_str().unwrap_or("").to_owned()
                    } else {
                        n.trim().chars().take(100).collect()
                    },
                    url: u.to_string(),
                });
                d.set(true)
            }
            Err(e) => {
                nwg::error_message("Invalid address", e);
            }
        },
        _ => {}
    });
    modal_with_entry(owner, &w, &done, Some((&fields, primary)), primary);
    nwg::unbind_event_handler(&h);
    let value = result.borrow_mut().take();
    Ok(value)
}
pub fn homepage(owner: &nwg::Window, current: &str) -> Result<Option<url::Url>, nwg::NwgError> {
    text_entry(owner, "Homepage URL", "https://", current, "Save", |text| {
        crate::url_drop::parse(text).ok_or("Enter a valid HTTP or HTTPS URL.")
    })
}
pub fn text_entry<T: 'static>(
    owner: &nwg::Window,
    title: &str,
    hint: &str,
    current: &str,
    action: &str,
    validate: impl Fn(&str) -> Result<T, &'static str> + 'static,
) -> Result<Option<T>, nwg::NwgError> {
    text_entry_impl(
        owner,
        title,
        hint,
        current,
        action,
        if action == "Search" { EntryStyle::Search } else { EntryStyle::Plain },
        validate,
    )
}
enum EntryStyle {
    Plain,
    Search,
    Secret,
    Shortcut,
}

pub fn shortcut_entry<T: 'static>(
    owner: &nwg::Window,
    title: &str,
    hint: &str,
    current: &str,
    action: &str,
    validate: impl Fn(&str) -> Result<T, &'static str> + 'static,
) -> Result<Option<T>, nwg::NwgError> {
    text_entry_impl(owner, title, hint, current, action, EntryStyle::Shortcut, validate)
}

pub fn secret(
    owner: &nwg::Window,
    title: &str,
    hint: &str,
    action: &str,
    allow_empty: bool,
) -> Result<Option<zeroize::Zeroizing<String>>, nwg::NwgError> {
    text_entry_impl(owner, title, hint, "", action, EntryStyle::Secret, move |value| {
        if value.is_empty() && !allow_empty {
            return Err("Enter a password.");
        }
        if value.len() > 4096 {
            return Err("The password is too long.");
        }
        Ok(zeroize::Zeroizing::new(value.to_owned()))
    })
}
pub fn theme_search(owner: &nwg::Window) -> Result<Option<String>, nwg::NwgError> {
    text_entry_impl(
        owner,
        "Search Firefox themes",
        "Search themes",
        "",
        "Search",
        EntryStyle::Search,
        |text| Ok(text.chars().take(100).collect()),
    )
}
fn text_entry_impl<T: 'static>(
    owner: &nwg::Window,
    title: &str,
    hint: &str,
    current: &str,
    action: &str,
    style: EntryStyle,
    validate: impl Fn(&str) -> Result<T, &'static str> + 'static,
) -> Result<Option<T>, nwg::NwgError> {
    let w = window(owner, title, (490, 144))?;
    let secret = matches!(style, EntryStyle::Secret);
    let shortcut = matches!(style, EntryStyle::Shortcut);
    let clip = if matches!(style, EntryStyle::Search) {
        Some(crate::chrome::SearchClip::new(&w, true)?)
    } else {
        None
    };
    let mut input = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(clip.as_ref().map_or(w.handle, |clip| clip.handle()))
        .position((16, 18))
        .size((458, 30))
        .placeholder_text(Some(hint))
        .text(current)
        .build(&mut input)?;
    if let Some(clip) = &clip {
        crate::chrome::style_edit(&input, 9);
        clip.place(
            &input,
            RECT {
                left: 16,
                top: 18,
                right: 474,
                bottom: 48,
            },
        );
    }
    let save = button(&w, action, 376, 66)?;
    let cancel = button(&w, "Cancel", 267, 66)?;
    let field = input.handle.hwnd().unwrap() as isize;
    let capture = if shortcut {
        Some(nwg::bind_raw_event_handler(&input.handle, 0x10103, |hwnd, message, w, _| {
            if matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN) {
                if let Some(label) = crate::shortcuts::capture(w as u16) {
                    unsafe {
                        SetWindowTextW(hwnd as isize, crate::chrome::wide(&label).as_ptr());
                    }
                    return Some(0);
                }
            }
            None
        })?)
    } else {
        None
    };
    if secret {
        unsafe { SendMessageW(field, 0x00cc, 0x25cf, 0); } // EM_SETPASSWORDCHAR
    }
    let primary = save.handle.hwnd().unwrap() as isize;
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let finished = done.clone();
    let output = result.clone();
    let handler = nwg::full_bind_event_handler(&w.handle, move |event, _, control| match event {
        nwg::Event::OnWindowClose => finished.set(true),
        nwg::Event::OnButtonClick if control == cancel => finished.set(true),
        nwg::Event::OnButtonClick if control == save => {
            let value = zeroize::Zeroizing::new(input.text());
            match validate(if secret { &value } else { value.trim() }) {
            Ok(value) => {
                if secret {
                    input.set_text("");
                }
                output.replace(Some(value));
                finished.set(true);
            }
            Err(message) => {
                nwg::error_message("Invalid entry", message);
            }
            }
        }
        _ => {}
    });
    modal_with_entry(owner, &w, &done, Some((&[field], primary)), primary);
    nwg::unbind_event_handler(&handler);
    if let Some(capture) = capture {
        let _ = nwg::unbind_raw_event_handler(&capture);
    }
    Ok(result.take())
}
pub fn library(
    owner: &nwg::Window,
    title: &str,
    items: Vec<(String, String)>,
) -> Result<Option<String>, nwg::NwgError> {
    choose(owner, title, items, "Open")
}

pub enum VaultCommand {
    Add, Edit(usize), Fill(usize), Delete(usize), Primary, Import, Export,
}

pub fn saved_logins(
    owner: &nwg::Window,
    logins: &[crate::logins::Login],
) -> Result<Option<VaultCommand>, nwg::NwgError> {
    let win = window(owner, "Saved passwords", (840, 465))?;
    let mut search = nwg::TextInput::default();
    nwg::TextInput::builder().parent(&win).position((16, 15)).size((282, 30))
        .placeholder_text(Some("Search passwords")).build(&mut search)?;
    let rows = Rc::new(logins.iter().map(|entry| (entry.origin.clone(), entry.username.clone())).collect::<Vec<_>>());
    let labels = |indices: &[usize], rows: &[(String, String)]| indices.iter()
        .map(|&index| format!("{}   ·   {}", rows[index].0, rows[index].1)).collect::<Vec<_>>();
    let indices = RefCell::new((0..rows.len()).collect::<Vec<_>>());
    let mut list = nwg::ListBox::<String>::default();
    nwg::ListBox::builder().parent(&win).position((16, 56)).size((282, 296))
        .collection(labels(&indices.borrow(), &rows)).build(&mut list)?;
    unsafe { crate::scrollbar::install(list.handle.hwnd().unwrap() as isize, crate::theme::current().panel); }
    let label = |value: &str, y| -> Result<nwg::Label, nwg::NwgError> {
        let mut label = nwg::Label::default();
        nwg::Label::builder().parent(&win).position((330, y)).size((478, 28)).text(value).build(&mut label)?;
        Ok(label)
    };
    let _title = label("Saved passwords", 58)?;
    let website = label("", 122)?;
    let username = label("", 184)?;
    let password = label("", 246)?;
    let add = button(&win, "Add login", 16, 367)?;
    let fill = button(&win, "Fill login", 330, 294)?;
    let edit = button(&win, "Edit", 432, 294)?;
    let delete = button(&win, "Remove", 534, 294)?;
    let primary = button(&win, "Primary password", 330, 367)?;
    primary.set_size(145, 30);
    let import = button(&win, "Import", 487, 367)?;
    let export = button(&win, "Export", 589, 367)?;
    let close = button(&win, "Close", 709, 367)?;
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let finished = done.clone();
    let output = result.clone();
    let detail_rows = rows.clone();
    let fill_handle = fill.handle;
    let edit_handle = edit.handle;
    let delete_handle = delete.handle;
    let main = add.handle.hwnd().unwrap() as isize;
    let refresh = move |index: Option<usize>| {
        if let Some(index) = index {
            password.set_text("Password     ••••••••••••");
            website.set_text(&format!("Website address    {}", detail_rows[index].0));
            username.set_text(&format!("Username    {}", detail_rows[index].1));
        } else {
            website.set_text("Select a login");
            username.set_text("");
            password.set_text("");
        }
        for control in [&fill, &edit, &delete] {
            control.set_enabled(index.is_some());
        }
    };
    refresh(None);
    let handler = nwg::full_bind_event_handler(&win.handle, move |event, _, handle| {
        let selected = || list.selection().and_then(|index| indices.borrow().get(index).copied());
        let command = match event {
            nwg::Event::OnTextInput if handle == search => {
                let query = search.text().to_lowercase();
                let matches = rows.iter().enumerate().filter(|(_, (site, user))|
                    site.to_lowercase().contains(&query) || user.to_lowercase().contains(&query)
                ).map(|(index, _)| index).collect::<Vec<_>>();
                list.set_collection(labels(&matches, &rows));
                indices.replace(matches);
                refresh(None);
                None
            }
            nwg::Event::OnListBoxSelect if handle == list => { refresh(selected()); None }
            nwg::Event::OnWindowClose => { finished.set(true); None }
            nwg::Event::OnButtonClick if handle == close => { finished.set(true); None }
            nwg::Event::OnButtonClick if handle == add => Some(VaultCommand::Add),
            nwg::Event::OnButtonClick if handle == edit_handle => selected().map(VaultCommand::Edit),
            nwg::Event::OnButtonClick if handle == delete_handle => selected().map(VaultCommand::Delete),
            nwg::Event::OnButtonClick if handle == fill_handle => selected().map(VaultCommand::Fill),
            nwg::Event::OnButtonClick if handle == primary => Some(VaultCommand::Primary),
            nwg::Event::OnButtonClick if handle == import => Some(VaultCommand::Import),
            nwg::Event::OnButtonClick if handle == export => Some(VaultCommand::Export),
            _ => None,
        };
        if let Some(command) = command {
            output.replace(Some(command));
            finished.set(true);
        }
    });
    modal(owner, &win, &done, main);
    nwg::unbind_event_handler(&handler);
    Ok(result.take())
}
pub fn choose(
    owner: &nwg::Window,
    title: &str,
    items: Vec<(String, String)>,
    action: &str,
) -> Result<Option<String>, nwg::NwgError> {
    let w = window(owner, title, (700, 460))?;
    w.set_size(700, 460);
    let clip = crate::chrome::SearchClip::new(&w, true)?;
    let mut search = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(clip.handle())
        .placeholder_text(Some(if action == "Select" {
            "Filter these results"
        } else {
            "Search"
        }))
        .build(&mut search)?;
    crate::chrome::style_edit(&search, 9);
    clip.place(
        &search,
        RECT {
            left: 16,
            top: 16,
            right: 682,
            bottom: 46,
        },
    );
    let mut list = nwg::ListBox::<String>::default();
    nwg::ListBox::builder()
        .parent(&w)
        .position((16, 55))
        .size((666, 344))
        .collection(items.iter().map(|(label, _)| label.clone()).collect())
        .build(&mut list)?;
    unsafe { crate::scrollbar::install(list.handle.hwnd().unwrap() as isize, crate::theme::current().panel); }
    let open = button(&w, action, 590, 411)?;
    let primary = open.handle.hwnd().unwrap() as isize;
    let cancel = button(&w, "Close", 490, 411)?;
    let indices = RefCell::new((0..items.len()).collect::<Vec<_>>());
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let d = done.clone();
    let r = result.clone();
    let h = nwg::full_bind_event_handler(&w.handle, move |ev, _, c| match ev {
        nwg::Event::OnTextInput if c == search => {
            let term = search.text().to_lowercase();
            let ix: Vec<_> = items
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    item.0.to_lowercase().contains(&term) || item.1.to_lowercase().contains(&term)
                })
                .map(|(i, _)| i)
                .collect();
            list.set_collection(ix.iter().map(|i| items[*i].0.clone()).collect());
            indices.replace(ix);
        }
        nwg::Event::OnWindowClose => d.set(true),
        nwg::Event::OnButtonClick if c == cancel => d.set(true),
        nwg::Event::OnButtonClick | nwg::Event::OnListBoxDoubleClick if c == open || c == list => {
            if let Some(i) = list.selection() {
                *r.borrow_mut() = Some(items[indices.borrow()[i]].1.clone());
                d.set(true)
            }
        }
        _ => {}
    });
    modal(owner, &w, &done, primary);
    nwg::unbind_event_handler(&h);
    let value = result.borrow_mut().take();
    Ok(value)
}
