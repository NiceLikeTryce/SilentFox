use crate::personalize::Shortcut;
use native_windows_gui as nwg;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
const PROMPT_TEXT: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxPromptText");
const CUSTOM_BUTTON: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxCustomButton");
const WINDOW_OUTLINE: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxWindowOutline");
const LIST_SURFACE: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxListSurface");
const LIST_HOVER: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxListHover");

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
pub(super) fn modal_public(owner: &nwg::Window, win: &nwg::Window, done: &Cell<bool>, primary: isize) {
    modal(owner, win, done, primary);
}
pub(super) unsafe fn mark_custom_button(hwnd: isize) {
    SetPropW(hwnd, CUSTOM_BUTTON, 1);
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
                if windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture() == h {
                    SendMessageW(h, WM_KEYDOWN, 27, msg.lParam);
                    continue;
                }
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
    crate::chrome::apply_app_icon(&w);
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
        UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, ODT_BUTTON},
    };
    let hwnd = win.handle.hwnd().unwrap() as isize;
    outline_window(win);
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
    let titlebar_drag = crate::window_drag::TitlebarDrag::new();
    nwg::bind_raw_event_handler(&win.handle, 0x10010, move |raw, message, w, l| unsafe {
        let hwnd = raw as isize;
        let palette = theme::current();
        match message {
            WM_NCPAINT if titlebar_drag.is_moving() => Some(0),
            WM_WINDOWPOSCHANGED if titlebar_drag.is_moving() => Some(0),
            WM_TIMER if w == crate::window_drag::TITLEBAR_TIMER => {
                titlebar_drag.on_timer(hwnd);
                Some(0)
            }
            WM_NCLBUTTONDOWN if w == HTCAPTION as usize => {
                let point = POINT {
                    x: l as i16 as i32,
                    y: (l >> 16) as i16 as i32,
                };
                titlebar_drag.on_nc_lbutton_down(hwnd, point).then_some(0)
            }
            WM_MOUSEMOVE if titlebar_drag.is_captured() => {
                let mut outer: RECT = std::mem::zeroed();
                let mut origin: POINT = std::mem::zeroed();
                GetWindowRect(hwnd, &mut outer);
                ClientToScreen(hwnd, &mut origin);
                let titlebar_height = (origin.y - outer.top).max(32);
                titlebar_drag.on_mouse_move(hwnd, titlebar_height, 42);
                Some(0)
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE if titlebar_drag.is_captured() => {
                let can_maximize = GetWindowLongW(hwnd, GWL_STYLE) & WS_MAXIMIZEBOX as i32 != 0;
                titlebar_drag.finish(hwnd, message == WM_LBUTTONUP && can_maximize);
                (message == WM_LBUTTONUP).then_some(0)
            }
            WM_KEYDOWN if w == 0x1b && titlebar_drag.is_captured() => {
                titlebar_drag.cancel_and_revert(hwnd);
                Some(0)
            }
            WM_NCLBUTTONDBLCLK if w == HTCAPTION as usize => {
                titlebar_drag.finish(hwnd, false);
                None
            }
            WM_DESTROY | WM_NCDESTROY if titlebar_drag.is_captured() => {
                titlebar_drag.finish(hwnd, false);
                None
            }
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
                    let font = chrome::cached_font(-15, 600);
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
                    let outline = GetPropW(hwnd, WINDOW_OUTLINE) as u32;
                    if outline != 0 {
                        let scale = nwg::scale_factor() as f32;
                        let diameter = (14. * scale).round();
                        chrome::rounded_stroke(
                            dc,
                            (
                                0.5,
                                0.5,
                                (width as f32 - 1.).max(1.),
                                ((outer.bottom - outer.top) as f32 - 1.).max(1.),
                            ),
                            diameter,
                            (1.5 * scale).max(1.5),
                            outline & 0x00ff_ffff,
                            255,
                        );
                    }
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
                let resizable = GetWindowLongW(hwnd, GWL_STYLE) & WS_THICKFRAME as i32 != 0;
                let top_inset = if resizable { 4 } else { 0 };
                if (outer.top..origin.y).contains(&y)
                    && ((outer.right - 42)..outer.right).contains(&x)
                {
                    Some(HTCLOSE as isize)
                } else if ((outer.top + top_inset)..origin.y).contains(&y)
                    && (outer.left..(outer.right - 42)).contains(&x)
                {
                    Some(HTCAPTION as isize)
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
                let outline = GetPropW(hwnd, WINDOW_OUTLINE) as u32;
                if outline != 0 && GetWindowLongW(hwnd, GWL_STYLE) & WS_CAPTION as i32 == 0 {
                    let scale = nwg::scale_factor() as f32;
                    chrome::rounded_stroke(
                        w as isize,
                        (
                            0.5,
                            0.5,
                            ((rect.right - rect.left) as f32 - 1.).max(1.),
                            ((rect.bottom - rect.top) as f32 - 1.).max(1.),
                        ),
                        (14. * scale).round(),
                        (1.5 * scale).max(1.5),
                        outline & 0x00ff_ffff,
                        255,
                    );
                }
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
            WM_CTLCOLORLISTBOX => {
                let dc = w as isize;
                let surface = GetPropW(l, LIST_SURFACE) as u32;
                let bg = if surface != 0 {
                    surface & 0x00ff_ffff
                } else {
                    palette.panel
                };
                SetTextColor(dc, palette.panel_ink);
                SetBkColor(dc, bg);
                SetDCBrushColor(dc, bg);
                Some(GetStockObject(DC_BRUSH))
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORDLG => {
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
                if item.CtlType != ODT_BUTTON || GetPropW(item.hwndItem, CUSTOM_BUTTON) != 0 {
                    return None;
                }
                let dc = item.hDC;
                let mut rect = item.rcItem;
                let saved = SaveDC(dc);
                let mut point: POINT = std::mem::zeroed();
                GetCursorPos(&mut point);
                ScreenToClient(item.hwndItem, &mut point);
                let disabled = item.itemState & ODS_DISABLED != 0;
                let hover =
                    !disabled && (PtInRect(&rect, point) != 0 || item.itemState & ODS_FOCUS != 0);
                let pressed = !disabled && item.itemState & ODS_SELECTED != 0;
                let primary = item.hwndItem == primary;
                let (surface, ink) = if disabled {
                    (
                        theme::mix(palette.panel, palette.panel_ink, 7),
                        theme::mix(palette.panel, palette.panel_ink, 42),
                    )
                } else {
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
                    let luminance =
                        (surface & 255) * 3 + ((surface >> 8) & 255) * 6 + (surface >> 16);
                    let ink = if !primary {
                        palette.panel_ink
                    } else if luminance >= 1450 {
                        0x00141414
                    } else {
                        0x00ffffff
                    };
                    (surface, ink)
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
    round_window(&w);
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
    round_window(&w);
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
            round_window(&dialog);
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
static DIALOG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
#[test]
fn confirmation_and_install_details_are_borderless_and_can_scroll() {
    let _guard = DIALOG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
            if rounded != 0 {
                if SetWindowRgn(hwnd, rounded, 1) == 0 {
                    DeleteObject(rounded);
                } else {
                    windows_sys::Win32::Graphics::Gdi::RedrawWindow(
                        hwnd,
                        std::ptr::null(),
                        0,
                        windows_sys::Win32::Graphics::Gdi::RDW_FRAME
                            | windows_sys::Win32::Graphics::Gdi::RDW_INVALIDATE,
                    );
                }
            }
        }
    }
}

pub(super) fn outline_window(window: &nwg::Window) {
    let outline = crate::theme::outline(crate::theme::current().panel);
    unsafe {
        let hwnd = window.handle.hwnd().unwrap() as isize;
        SetPropW(
            hwnd,
            WINDOW_OUTLINE,
            (0x0100_0000u32 | (outline & 0x00ff_ffff)) as isize,
        );
    }
}

pub(super) fn owner_draw_listbox_flags() -> nwg::ListBoxFlags {
    const LBS_OWNERDRAWFIXED: u32 = 0x0010;
    const LBS_NOINTEGRALHEIGHT: u32 = 0x0100;
    unsafe {
        nwg::ListBoxFlags::from_bits_unchecked(
            (nwg::ListBoxFlags::VISIBLE | nwg::ListBoxFlags::TAB_STOP).bits()
                | LBS_OWNERDRAWFIXED
                | LBS_NOINTEGRALHEIGHT,
        )
    }
}

pub(super) unsafe fn install_modern_list(hwnd: isize, row_height_logical: i32, surface: u32) {
    const LB_SETITEMHEIGHT: u32 = 0x01A0;
    remove_field_outline(hwnd);
    SetPropW(hwnd, LIST_SURFACE, (0x0100_0000u32 | (surface & 0x00ff_ffff)) as isize);
    SetPropW(hwnd, LIST_HOVER, 0);
    let height = (row_height_logical as f32 * nwg::scale_factor() as f32)
        .round()
        .max(24.) as isize;
    SendMessageW(hwnd, LB_SETITEMHEIGHT, 0, height);
    windows_sys::Win32::UI::Shell::SetWindowSubclass(hwnd, Some(modern_list_hover), 0x42, 0);
    crate::scrollbar::install(hwnd, surface);
}

pub(super) unsafe fn list_hovered_index(hwnd: isize) -> Option<usize> {
    let raw = GetPropW(hwnd, LIST_HOVER);
    (raw > 0).then_some((raw - 1) as usize)
}

unsafe extern "system" fn modern_list_hover(
    hwnd: isize,
    message: u32,
    w: usize,
    l: isize,
    id: usize,
    _: usize,
) -> isize {
    use windows_sys::Win32::{
        Graphics::Gdi::InvalidateRect,
        UI::{
            Controls::WM_MOUSELEAVE,
            Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
            Shell::{DefSubclassProc, RemoveWindowSubclass},
        },
    };
    const LB_GETITEMRECT: u32 = 0x0198;
    const LB_ITEMFROMPOINT: u32 = 0x01A9;
    let invalidate_row = |index: isize| {
        if index > 0 {
            let mut rect: RECT = std::mem::zeroed();
            if SendMessageW(
                hwnd,
                LB_GETITEMRECT,
                (index - 1) as usize,
                (&mut rect as *mut RECT) as isize,
            ) != -1
            {
                InvalidateRect(hwnd, &rect, 0);
            }
        }
    };
    match message {
        WM_MOUSEMOVE => {
            let hit = SendMessageW(hwnd, LB_ITEMFROMPOINT, 0, l);
            let next = if (hit >> 16) == 0 {
                ((hit & 0xffff) as isize) + 1
            } else {
                0
            };
            let prev = GetPropW(hwnd, LIST_HOVER);
            if next != prev {
                SetPropW(hwnd, LIST_HOVER, next);
                invalidate_row(prev);
                invalidate_row(next);
            }
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
        }
        WM_MOUSELEAVE => {
            let prev = GetPropW(hwnd, LIST_HOVER);
            if prev != 0 {
                SetPropW(hwnd, LIST_HOVER, 0);
                invalidate_row(prev);
            }
        }
        WM_NCDESTROY => {
            RemovePropW(hwnd, LIST_SURFACE);
            RemovePropW(hwnd, LIST_HOVER);
            RemoveWindowSubclass(hwnd, Some(modern_list_hover), id);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, message, w, l)
}

pub fn about(owner: &nwg::Window) {
    use crate::{chrome, theme};
    use windows_sys::Win32::Graphics::Gdi::*;

    const WIDTH: u32 = 460;
    const HEIGHT: u32 = 228;
    const MARGIN: i32 = 22;
    let Ok(w) = window(owner, "About SilentFox", (WIDTH as i32, HEIGHT as i32)) else {
        return;
    };
    w.set_size(WIDTH, HEIGHT);
    round_window(&w);
    let (client_w, client_h) = w.size();
    let footer_y = (client_h as i32 - 46).max(140);
    let Ok(ok) = button(&w, "OK", client_w as i32 - MARGIN - 92, footer_y) else {
        return;
    };
    ok.set_size(92, 32);
    let primary = ok.handle.hwnd().unwrap() as isize;
    let paint_handler = nwg::bind_raw_event_handler(&w.handle, 0x1001C, move |raw, message, _, _| unsafe {
        if message != WM_PAINT {
            return None;
        }
        let hwnd = raw as isize;
        let palette = theme::current();
        let muted = theme::mix(palette.panel, palette.panel_ink, 64);
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        if dc != 0 {
            let mut client: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut client);
            let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
            let px = |v: i32| (v as f32 * scale).round() as i32;
            chrome::buffered(dc, ps.rcPaint, |buffer| {
                chrome::fill(buffer, &client, palette.panel);
                SetBkMode(buffer, TRANSPARENT as i32);

                let brand_font = chrome::cached_font(-(20.0 * scale).round() as i32, 700);
                let old = SelectObject(buffer, brand_font);
                SetTextColor(buffer, palette.panel_ink);
                let mut brand_r = RECT {
                    left: px(MARGIN),
                    top: px(16),
                    right: px(MARGIN + 130),
                    bottom: px(46),
                };
                DrawTextW(
                    buffer,
                    chrome::wide("SilentFox").as_ptr(),
                    -1,
                    &mut brand_r,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                SelectObject(buffer, old);

                let version = concat!("v", env!("CARGO_PKG_VERSION"));
                let badge_font = chrome::cached_font(-(12.0 * scale).round() as i32, 600);
                let old = SelectObject(buffer, badge_font);
                let mut bm = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                DrawTextW(
                    buffer,
                    chrome::wide(version).as_ptr(),
                    -1,
                    &mut bm,
                    DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
                );
                let bw = (bm.right - bm.left) + px(18);
                let bh = px(22);
                let bx = px(MARGIN + 224);
                let by = px(21);
                chrome::rounded_fill(
                    buffer,
                    (bx as f32, by as f32, bw as f32, bh as f32),
                    Some(bh as f32),
                    theme::mix(palette.panel, palette.accent, 22),
                    255,
                );
                chrome::rounded_stroke(
                    buffer,
                    (bx as f32, by as f32, bw as f32, bh as f32),
                    bh as f32,
                    (1.0 * scale).max(1.0),
                    theme::mix(palette.panel, palette.accent, 52),
                    255,
                );
                SetTextColor(buffer, palette.panel_ink);
                let mut br = RECT {
                    left: bx,
                    top: by,
                    right: bx + bw,
                    bottom: by + bh,
                };
                DrawTextW(
                    buffer,
                    chrome::wide(version).as_ptr(),
                    -1,
                    &mut br,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                SelectObject(buffer, old);

                let card = (
                    px(MARGIN) as f32,
                    px(56) as f32,
                    (client.right - px(MARGIN * 2)) as f32,
                    px(footer_y - 16 - 56) as f32,
                );
                chrome::rounded_fill(
                    buffer,
                    card,
                    Some(18.0 * scale),
                    theme::mix(palette.panel, palette.panel_ink, 5),
                    255,
                );
                chrome::rounded_stroke(
                    buffer,
                    card,
                    18.0 * scale,
                    (1.0 * scale).max(1.0),
                    theme::mix(palette.panel, palette.panel_ink, 14),
                    255,
                );

                let body_font = chrome::cached_font(-(13.0 * scale).round() as i32, 400);
                let old = SelectObject(buffer, body_font);
                SetTextColor(buffer, palette.panel_ink);
                let mut line1 = RECT {
                    left: px(MARGIN + 14),
                    top: px(66),
                    right: client.right - px(MARGIN + 14),
                    bottom: px(88),
                };
                DrawTextW(
                    buffer,
                    chrome::wide("Native Rust interface  ·  Microsoft Edge WebView2").as_ptr(),
                    -1,
                    &mut line1,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                SetTextColor(buffer, muted);
                let mut line2 = RECT {
                    left: px(MARGIN + 14),
                    top: px(90),
                    right: client.right - px(MARGIN + 14),
                    bottom: px(footer_y - 22),
                };
                DrawTextW(
                    buffer,
                    chrome::wide("Firefox-compatible add-ons install directly into SilentFox.").as_ptr(),
                    -1,
                    &mut line2,
                    DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
                );
                SelectObject(buffer, old);

                let divider_y = px(footer_y - 10);
                chrome::fill(
                    buffer,
                    &RECT {
                        left: px(MARGIN),
                        top: divider_y,
                        right: client.right - px(MARGIN),
                        bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                    },
                    theme::mix(palette.panel, palette.panel_ink, 12),
                );
            });
            EndPaint(hwnd, &ps);
        }
        Some(0)
    });
    let done = Rc::new(Cell::new(false));
    let finished = done.clone();
    let handler = nwg::full_bind_event_handler(&w.handle, move |event, _, item| match event {
        nwg::Event::OnWindowClose => finished.set(true),
        nwg::Event::OnButtonClick if item == ok => finished.set(true),
        _ => {}
    });
    modal_with_entry(owner, &w, &done, Some((&[primary], primary)), primary);
    nwg::unbind_event_handler(&handler);
    if let Ok(paint) = paint_handler {
        let _ = nwg::unbind_raw_event_handler(&paint);
    }
}

pub fn shortcut(
    owner: &nwg::Window,
    title: &str,
    old: Option<&Shortcut>,
    use_host_default: bool,
) -> Result<Option<Shortcut>, nwg::NwgError> {
    use crate::{chrome, theme};
    use windows_sys::Win32::Graphics::Gdi::*;

    const WIDTH: u32 = 444;
    const HEIGHT: u32 = 246;
    const MARGIN: i32 = 20;

    let w = window(owner, title, (WIDTH as i32, HEIGHT as i32))?;
    w.set_size(WIDTH, HEIGHT);
    round_window(&w);
    let (client_w, client_h) = w.size();
    let footer_y = (client_h as i32 - 46).max(162);

    let name_clip = chrome::SearchClip::new(&w, true)?;
    let url_clip = chrome::SearchClip::new(&w, true)?;
    let mut name = nwg::TextInput::default();
    let mut url = nwg::TextInput::default();
    for (i, (clip, field, hint, value)) in [
        (
            &name_clip,
            &mut name,
            "Enter a name",
            old.map(|s| s.name.as_str()).unwrap_or(""),
        ),
        (
            &url_clip,
            &mut url,
            "https://example.com",
            old.map(|s| s.url.as_str()).unwrap_or(""),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let top = 36 + i as i32 * 64;
        nwg::TextInput::builder()
            .parent(clip.handle())
            .placeholder_text(Some(hint))
            .text(value)
            .build(field)?;
        chrome::style_edit(field, 9);
        clip.place(
            field,
            RECT {
                left: MARGIN,
                top,
                right: client_w as i32 - MARGIN,
                bottom: top + 32,
            },
        );
    }
    let ok = button(&w, "Save", client_w as i32 - MARGIN - 92, footer_y)?;
    ok.set_size(92, 32);
    let cancel = button(&w, "Cancel", client_w as i32 - MARGIN - 194, footer_y)?;
    cancel.set_size(92, 32);
    let primary = ok.handle.hwnd().unwrap() as isize;
    let fields = [
        name.handle.hwnd().unwrap() as isize,
        url.handle.hwnd().unwrap() as isize,
    ];
    let paint_handler = nwg::bind_raw_event_handler(&w.handle, 0x1001D, move |raw, message, _, _| unsafe {
        if message != WM_PAINT {
            return None;
        }
        let hwnd = raw as isize;
        let palette = theme::current();
        let muted = theme::mix(palette.panel, palette.panel_ink, 64);
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        if dc != 0 {
            let mut client: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut client);
            let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
            let px = |v: i32| (v as f32 * scale).round() as i32;
            chrome::buffered(dc, ps.rcPaint, |buffer| {
                chrome::fill(buffer, &client, palette.panel);
                SetBkMode(buffer, TRANSPARENT as i32);
                let label_font = chrome::cached_font(-(12.5 * scale).round() as i32, 600);
                let old = SelectObject(buffer, label_font);
                SetTextColor(buffer, muted);
                for (i, caption) in ["Title", "Address"].into_iter().enumerate() {
                    let y = 14 + i as i32 * 64;
                    let mut r = RECT {
                        left: px(MARGIN),
                        top: px(y),
                        right: client.right - px(MARGIN),
                        bottom: px(y + 18),
                    };
                    DrawTextW(
                        buffer,
                        chrome::wide(caption).as_ptr(),
                        -1,
                        &mut r,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
                SelectObject(buffer, old);

                let divider_y = px(footer_y - 10);
                chrome::fill(
                    buffer,
                    &RECT {
                        left: px(MARGIN),
                        top: divider_y,
                        right: client.right - px(MARGIN),
                        bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                    },
                    theme::mix(palette.panel, palette.panel_ink, 12),
                );
            });
            EndPaint(hwnd, &ps);
        }
        Some(0)
    })?;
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
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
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
    use crate::{chrome, theme};
    use windows_sys::Win32::Graphics::Gdi::*;

    const WIDTH: u32 = 472;
    const HEIGHT: u32 = 160;
    const MARGIN: i32 = 20;

    let w = window(owner, title, (WIDTH as i32, HEIGHT as i32))?;
    w.set_size(WIDTH, HEIGHT);
    round_window(&w);
    let (client_w, client_h) = w.size();
    let footer_y = (client_h as i32 - 46).max(74);
    let secret = matches!(style, EntryStyle::Secret);
    let shortcut = matches!(style, EntryStyle::Shortcut);
    let clip = chrome::SearchClip::new(&w, true)?;
    let mut input = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(clip.handle())
        .placeholder_text(Some(hint))
        .text(current)
        .build(&mut input)?;
    chrome::style_edit(&input, 9);
    clip.place(
        &input,
        RECT {
            left: MARGIN,
            top: 20,
            right: client_w as i32 - MARGIN,
            bottom: 52,
        },
    );
    let save = button(&w, action, client_w as i32 - MARGIN - 96, footer_y)?;
    save.set_size(96, 32);
    let cancel = button(&w, "Cancel", client_w as i32 - MARGIN - 198, footer_y)?;
    cancel.set_size(92, 32);
    let field = input.handle.hwnd().unwrap() as isize;
    let paint_handler = nwg::bind_raw_event_handler(&w.handle, 0x1001E, move |raw, message, _, _| unsafe {
        if message != WM_PAINT {
            return None;
        }
        let hwnd = raw as isize;
        let palette = theme::current();
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        if dc != 0 {
            let mut client: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut client);
            let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
            let px = |v: i32| (v as f32 * scale).round() as i32;
            chrome::buffered(dc, ps.rcPaint, |buffer| {
                chrome::fill(buffer, &client, palette.panel);
                let divider_y = px(footer_y - 10);
                chrome::fill(
                    buffer,
                    &RECT {
                        left: px(MARGIN),
                        top: divider_y,
                        right: client.right - px(MARGIN),
                        bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                    },
                    theme::mix(palette.panel, palette.panel_ink, 12),
                );
            });
            EndPaint(hwnd, &ps);
        }
        Some(0)
    })?;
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
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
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
    use crate::{chrome, theme};
    use windows_sys::Win32::{
        Graphics::Gdi::*,
        UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED, ODT_LISTBOX},
    };

    const WIDTH: u32 = 820;
    const HEIGHT: u32 = 486;
    const MARGIN: i32 = 18;
    const LEFT_W: i32 = 294;
    const RIGHT_X: i32 = 328;
    const ROW_HEIGHT: i32 = 52;

    let win = window(owner, "Saved passwords", (WIDTH as i32, HEIGHT as i32))?;
    win.set_size(WIDTH, HEIGHT);
    round_window(&win);
    outline_window(&win);
    let (client_w, client_h) = win.size();
    let footer_y = (client_h as i32 - 46).max(388);
    let panel_bottom = footer_y - 20;
    let list_top = 60;
    let list_h = (panel_bottom - list_top - 6).max(160);

    let clip = chrome::SearchClip::new(&win, true)?;
    let mut search = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(clip.handle())
        .placeholder_text(Some("Search passwords"))
        .build(&mut search)?;
    chrome::style_edit(&search, 9);
    clip.place(
        &search,
        RECT {
            left: MARGIN,
            top: 14,
            right: MARGIN + LEFT_W,
            bottom: 46,
        },
    );

    let rows = Rc::new(
        logins
            .iter()
            .map(|entry| (entry.origin.clone(), entry.username.clone()))
            .collect::<Vec<_>>(),
    );
    let labels = |indices: &[usize], rows: &[(String, String)]| {
        indices
            .iter()
            .map(|&index| format!("{} · {}", rows[index].0, rows[index].1))
            .collect::<Vec<_>>()
    };
    let indices = Rc::new(RefCell::new((0..rows.len()).collect::<Vec<_>>()));
    let mut list = nwg::ListBox::<String>::default();
    nwg::ListBox::builder()
        .parent(&win)
        .position((MARGIN + 6, list_top))
        .size((LEFT_W - 12, list_h))
        .flags(owner_draw_listbox_flags())
        .collection(labels(&indices.borrow(), &rows))
        .build(&mut list)?;
    let list_hwnd = list.handle.hwnd().unwrap() as isize;
    let initial_palette = theme::current();
    let list_bg = theme::mix(initial_palette.panel, initial_palette.panel_ink, 4);
    unsafe {
        install_modern_list(list_hwnd, ROW_HEIGHT, list_bg);
    }

    let detail_btn_y = panel_bottom - 48;
    let fill = button(&win, "Fill login", RIGHT_X + 22, detail_btn_y)?;
    fill.set_size(98, 32);
    let edit = button(&win, "Edit", RIGHT_X + 130, detail_btn_y)?;
    edit.set_size(84, 32);
    let delete = button(&win, "Remove", RIGHT_X + 224, detail_btn_y)?;
    delete.set_size(92, 32);

    let add = button(&win, "Add login", MARGIN, footer_y)?;
    add.set_size(104, 32);
    let close = button(&win, "Close", client_w as i32 - MARGIN - 88, footer_y)?;
    close.set_size(88, 32);
    let export = button(&win, "Export", client_w as i32 - MARGIN - 184, footer_y)?;
    export.set_size(86, 32);
    let import = button(&win, "Import", client_w as i32 - MARGIN - 280, footer_y)?;
    import.set_size(86, 32);
    let primary = button(&win, "Primary password", client_w as i32 - MARGIN - 436, footer_y)?;
    primary.set_size(146, 32);

    let selected_index = Rc::new(Cell::new(None::<usize>));
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let win_hwnd = win.handle.hwnd().unwrap() as isize;
    let main = add.handle.hwnd().unwrap() as isize;
    let fill_hwnd = fill.handle.hwnd().unwrap() as isize;
    let edit_hwnd = edit.handle.hwnd().unwrap() as isize;
    let delete_hwnd = delete.handle.hwnd().unwrap() as isize;

    let paint_rows = rows.clone();
    let paint_indices = indices.clone();
    let paint_selected = selected_index.clone();
    let paint_handler = nwg::bind_raw_event_handler(&win.handle, 0x10019, move |raw, message, _, l| unsafe {
        let hwnd = raw as isize;
        let palette = theme::current();
        let card_bg = theme::mix(palette.panel, palette.panel_ink, 4);
        let card_border = theme::mix(palette.panel, palette.panel_ink, 14);
        let muted = theme::mix(palette.panel, palette.panel_ink, 60);
        match message {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                if dc != 0 {
                    let mut client: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut client);
                    let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
                    let px = |v: i32| (v as f32 * scale).round() as i32;
                    let radius = 20.0 * scale;
                    let stroke = (1.0 * scale).max(1.0);
                    chrome::buffered(dc, ps.rcPaint, |buffer| {
                        chrome::fill(buffer, &client, palette.panel);

                        // Left list card container
                        let left_card = (
                            px(MARGIN) as f32,
                            px(list_top - 6) as f32,
                            px(LEFT_W) as f32,
                            px(panel_bottom - (list_top - 6)) as f32,
                        );
                        chrome::rounded_fill(buffer, left_card, Some(radius), card_bg, 255);
                        chrome::rounded_stroke(buffer, left_card, radius, stroke, card_border, 255);

                        // Right detail card container
                        let right_w = (client.right - px(MARGIN) - px(RIGHT_X)).max(120);
                        let right_card = (
                            px(RIGHT_X) as f32,
                            px(14) as f32,
                            right_w as f32,
                            px(panel_bottom - 14) as f32,
                        );
                        chrome::rounded_fill(buffer, right_card, Some(radius), card_bg, 255);
                        chrome::rounded_stroke(buffer, right_card, radius, stroke, card_border, 255);

                        SetBkMode(buffer, TRANSPARENT as i32);
                        let inner_left = px(RIGHT_X + 22);
                        let inner_right = client.right - px(MARGIN + 22);

                        let title_font = chrome::cached_font(-(17.0 * scale).round() as i32, 600);
                        let label_font = chrome::cached_font(-(11.5 * scale).round() as i32, 600);
                        let value_font = chrome::cached_font(-(14.0 * scale).round() as i32, 500);
                        let sub_font = chrome::cached_font(-(12.5 * scale).round() as i32, 400);

                        if let Some(index) = paint_selected.get() {
                            if let Some((site, user)) = paint_rows.get(index) {
                                let old = SelectObject(buffer, title_font);
                                SetTextColor(buffer, palette.panel_ink);
                                let mut r = RECT {
                                    left: inner_left,
                                    top: px(32),
                                    right: inner_right,
                                    bottom: px(58),
                                };
                                DrawTextW(
                                    buffer,
                                    chrome::wide(site).as_ptr(),
                                    -1,
                                    &mut r,
                                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                                );
                                SelectObject(buffer, sub_font);
                                SetTextColor(buffer, muted);
                                let mut sub = RECT {
                                    left: inner_left,
                                    top: px(58),
                                    right: inner_right,
                                    bottom: px(78),
                                };
                                DrawTextW(
                                    buffer,
                                    chrome::wide("Stored in your encrypted SilentFox password vault").as_ptr(),
                                    -1,
                                    &mut sub,
                                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                                );

                                let field_bg = theme::mix(palette.panel, palette.panel_ink, 7);
                                let field_border = theme::mix(palette.panel, palette.panel_ink, 13);
                                let fields = [
                                    ("WEBSITE", site.as_str()),
                                    ("USERNAME", user.as_str()),
                                    ("PASSWORD", "••••••••••••"),
                                ];
                                for (i, (caption, value)) in fields.iter().enumerate() {
                                    let fy = px(94 + i as i32 * 70);
                                    let fh = px(58);
                                    let box_rect = (
                                        inner_left as f32,
                                        fy as f32,
                                        (inner_right - inner_left).max(40) as f32,
                                        fh as f32,
                                    );
                                    chrome::rounded_fill(buffer, box_rect, Some(16.0 * scale), field_bg, 255);
                                    chrome::rounded_stroke(buffer, box_rect, 16.0 * scale, stroke, field_border, 255);

                                    SelectObject(buffer, label_font);
                                    SetTextColor(buffer, muted);
                                    let mut cap_r = RECT {
                                        left: inner_left + px(14),
                                        top: fy + px(8),
                                        right: inner_right - px(14),
                                        bottom: fy + px(24),
                                    };
                                    DrawTextW(
                                        buffer,
                                        chrome::wide(caption).as_ptr(),
                                        -1,
                                        &mut cap_r,
                                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                                    );

                                    SelectObject(buffer, value_font);
                                    SetTextColor(buffer, palette.panel_ink);
                                    let mut val_r = RECT {
                                        left: inner_left + px(14),
                                        top: fy + px(26),
                                        right: inner_right - px(14),
                                        bottom: fy + px(50),
                                    };
                                    DrawTextW(
                                        buffer,
                                        chrome::wide(value).as_ptr(),
                                        -1,
                                        &mut val_r,
                                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                                    );
                                }
                                SelectObject(buffer, old);
                            }
                        } else {
                            let old = SelectObject(buffer, title_font);
                            SetTextColor(buffer, palette.panel_ink);
                            let mid_y = px((14 + panel_bottom) / 2 - 28);
                            let mut heading = RECT {
                                left: inner_left,
                                top: mid_y,
                                right: inner_right,
                                bottom: mid_y + px(28),
                            };
                            let empty_title = if paint_rows.is_empty() {
                                "No saved passwords yet"
                            } else {
                                "Select a saved login"
                            };
                            DrawTextW(
                                buffer,
                                chrome::wide(empty_title).as_ptr(),
                                -1,
                                &mut heading,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                            );
                            SelectObject(buffer, sub_font);
                            SetTextColor(buffer, muted);
                            let mut body = RECT {
                                left: inner_left + px(20),
                                top: mid_y + px(32),
                                right: inner_right - px(20),
                                bottom: mid_y + px(72),
                            };
                            let empty_body = if paint_rows.is_empty() {
                                "Click Add login below to save a website login."
                            } else {
                                "Choose an entry on the left to fill, edit, or remove it."
                            };
                            DrawTextW(
                                buffer,
                                chrome::wide(empty_body).as_ptr(),
                                -1,
                                &mut body,
                                DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
                            );
                            SelectObject(buffer, old);
                        }


                        let divider_y = px(footer_y - 10);
                        chrome::fill(
                            buffer,
                            &RECT {
                                left: px(MARGIN),
                                top: divider_y,
                                right: client.right - px(MARGIN),
                                bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                            },
                            theme::mix(palette.panel, palette.panel_ink, 12),
                        );
                    });
                    EndPaint(hwnd, &ps);
                }
                Some(0)
            }
            WM_DRAWITEM if l != 0 => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                if item.CtlType != ODT_LISTBOX || item.hwndItem != list_hwnd {
                    return None;
                }
                if item.itemID == u32::MAX {
                    return Some(1);
                }
                let rect = item.rcItem;
                let row_pos = item.itemID as usize;
                let selected = item.itemState & ODS_SELECTED != 0;
                let hovered = list_hovered_index(list_hwnd) == Some(row_pos);
                let scale = ((rect.bottom - rect.top) as f32 / ROW_HEIGHT as f32).max(0.75);
                let entry = paint_indices
                    .borrow()
                    .get(row_pos)
                    .and_then(|&idx| paint_rows.get(idx))
                    .cloned();
                chrome::buffered(item.hDC, rect, |dc| {
                    chrome::fill(dc, &rect, card_bg);
                    let pad_x = (4.0 * scale).round();
                    let pad_y = (3.0 * scale).round();
                    let pill = (
                        rect.left as f32 + pad_x,
                        rect.top as f32 + pad_y,
                        ((rect.right - rect.left) as f32 - pad_x * 2.).max(1.),
                        ((rect.bottom - rect.top) as f32 - pad_y * 2.).max(1.),
                    );
                    if selected {
                        let fill = theme::mix(card_bg, palette.accent, 18);
                        chrome::rounded_fill(dc, pill, Some(14.0 * scale), fill, 255);
                        chrome::rounded_stroke(
                            dc,
                            pill,
                            14.0 * scale,
                            (1.0 * scale).max(1.0),
                            theme::mix(card_bg, palette.accent, 52),
                            255,
                        );
                        chrome::rounded_fill(
                            dc,
                            (
                                pill.0 + 3.0 * scale,
                                pill.1 + 10.0 * scale,
                                (3.0 * scale).max(2.0),
                                (pill.3 - 20.0 * scale).max(8.0),
                            ),
                            Some(3.0 * scale),
                            palette.accent,
                            255,
                        );
                    } else if hovered {
                        chrome::rounded_fill(
                            dc,
                            pill,
                            Some(14.0 * scale),
                            theme::mix(card_bg, palette.panel_ink, 8),
                            255,
                        );
                    }
                    if let Some((site, user)) = entry {
                        SetBkMode(dc, TRANSPARENT as i32);
                        let left = rect.left + (16.0 * scale).round() as i32;
                        let right = rect.right - (12.0 * scale).round() as i32;
                        let top_font = chrome::cached_font(-(13.5 * scale).round() as i32, 600);
                        let old = SelectObject(dc, top_font);
                        SetTextColor(dc, palette.panel_ink);
                        let mut r1 = RECT {
                            left,
                            top: rect.top + (8.0 * scale).round() as i32,
                            right,
                            bottom: rect.top + (27.0 * scale).round() as i32,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(&site).as_ptr(),
                            -1,
                            &mut r1,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(dc, old);

                        let bot_font = chrome::cached_font(-(12.0 * scale).round() as i32, 400);
                        let old = SelectObject(dc, bot_font);
                        SetTextColor(dc, muted);
                        let mut r2 = RECT {
                            left,
                            top: rect.top + (27.0 * scale).round() as i32,
                            right,
                            bottom: rect.bottom - (6.0 * scale).round() as i32,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(&user).as_ptr(),
                            -1,
                            &mut r2,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(dc, old);
                    }
                });
                Some(1)
            }
            _ => None,
        }
    })?;

    let finished = done.clone();
    let output = result.clone();
    let fill_handle = fill.handle;
    let edit_handle = edit.handle;
    let delete_handle = delete.handle;
    let sync_selected = selected_index.clone();
    let refresh = move |index: Option<usize>| {
        sync_selected.set(index);
        for (control, hwnd) in [(&fill, fill_hwnd), (&edit, edit_hwnd), (&delete, delete_hwnd)] {
            control.set_visible(index.is_some());
            control.set_enabled(index.is_some());
            unsafe {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
        }
        unsafe {
            InvalidateRect(win_hwnd, std::ptr::null(), 0);
        }
    };
    if !rows.is_empty() {
        list.set_selection(Some(0));
        refresh(Some(0));
    } else {
        refresh(None);
    }

    let handler = nwg::full_bind_event_handler(&win.handle, move |event, _, handle| {
        let selected = || list.selection().and_then(|index| indices.borrow().get(index).copied());
        let command = match event {
            nwg::Event::OnTextInput if handle == search => {
                let query = search.text().to_lowercase();
                let matches = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, (site, user))| {
                        site.to_lowercase().contains(&query) || user.to_lowercase().contains(&query)
                    })
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>();
                list.set_collection(labels(&matches, &rows));
                let first = matches.first().copied();
                indices.replace(matches);
                if first.is_some() {
                    list.set_selection(Some(0));
                }
                refresh(first);
                None
            }
            nwg::Event::OnListBoxSelect if handle == list => {
                refresh(selected());
                None
            }
            nwg::Event::OnWindowClose => {
                finished.set(true);
                None
            }
            nwg::Event::OnButtonClick if handle == close => {
                finished.set(true);
                None
            }
            nwg::Event::OnButtonClick if handle == add => Some(VaultCommand::Add),
            nwg::Event::OnButtonClick if handle == edit_handle => selected().map(VaultCommand::Edit),
            nwg::Event::OnButtonClick if handle == delete_handle => {
                selected().map(VaultCommand::Delete)
            }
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
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
    Ok(result.take())
}

pub enum ShortcutCommand {
    Edit(usize),
    Reset,
}

pub fn keyboard_shortcuts(
    owner: &nwg::Window,
    items: Vec<(String, String)>,
) -> Result<Option<ShortcutCommand>, nwg::NwgError> {
    use crate::{chrome, theme};
    use windows_sys::Win32::{
        Graphics::Gdi::*,
        UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED, ODT_LISTBOX},
    };

    const WIDTH: u32 = 560;
    const HEIGHT: u32 = 500;
    const MARGIN: i32 = 20;
    const ROW_HEIGHT: i32 = 44;

    let w = window(owner, "Keyboard shortcuts", (WIDTH as i32, HEIGHT as i32))?;
    w.set_size(WIDTH, HEIGHT);
    round_window(&w);
    outline_window(&w);
    let (client_w, client_h) = w.size();
    let content_w = (client_w as i32 - MARGIN * 2).max(240);
    let footer_y = (client_h as i32 - 46).max(380);
    let list_card_top = 84;
    let list_card_bottom = footer_y - 18;
    let list_h = (list_card_bottom - list_card_top - 12).max(160);

    let clip = chrome::SearchClip::new(&w, true)?;
    let mut search = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(clip.handle())
        .placeholder_text(Some("Search shortcuts"))
        .build(&mut search)?;
    chrome::style_edit(&search, 9);
    clip.place(
        &search,
        RECT {
            left: MARGIN,
            top: 40,
            right: client_w as i32 - MARGIN,
            bottom: 72,
        },
    );

    let rows = Rc::new(items);
    let indices = Rc::new(RefCell::new((0..rows.len()).collect::<Vec<_>>()));
    let labels = |ix: &[usize], rows: &[(String, String)]| {
        ix.iter().map(|&i| rows[i].0.clone()).collect::<Vec<_>>()
    };
    let mut list = nwg::ListBox::<String>::default();
    nwg::ListBox::builder()
        .parent(&w)
        .position((MARGIN + 6, list_card_top + 6))
        .size((content_w - 12, list_h))
        .flags(owner_draw_listbox_flags())
        .collection(labels(&indices.borrow(), &rows))
        .build(&mut list)?;
    let list_hwnd = list.handle.hwnd().unwrap() as isize;
    let initial_palette = theme::current();
    let list_bg = theme::mix(initial_palette.panel, initial_palette.panel_ink, 4);
    unsafe {
        install_modern_list(list_hwnd, ROW_HEIGHT, list_bg);
    }

    let reset = button(&w, "Restore defaults", MARGIN, footer_y)?;
    reset.set_size(138, 32);
    let cancel = button(&w, "Close", client_w as i32 - MARGIN - 220, footer_y)?;
    cancel.set_size(88, 32);
    let edit = button(&w, "Edit shortcut", client_w as i32 - MARGIN - 122, footer_y)?;
    edit.set_size(122, 32);
    let primary = edit.handle.hwnd().unwrap() as isize;

    if !rows.is_empty() {
        list.set_selection(Some(0));
    } else {
        edit.set_enabled(false);
    }

    let paint_rows = rows.clone();
    let paint_indices = indices.clone();
    let paint_handler = nwg::bind_raw_event_handler(&w.handle, 0x1001A, move |raw, message, _, l| unsafe {
        let hwnd = raw as isize;
        let palette = theme::current();
        let card_bg = theme::mix(palette.panel, palette.panel_ink, 4);
        let card_border = theme::mix(palette.panel, palette.panel_ink, 14);
        let muted = theme::mix(palette.panel, palette.panel_ink, 62);
        match message {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                if dc != 0 {
                    let mut client: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut client);
                    let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
                    let px = |v: i32| (v as f32 * scale).round() as i32;
                    chrome::buffered(dc, ps.rcPaint, |buffer| {
                        chrome::fill(buffer, &client, palette.panel);
                        SetBkMode(buffer, TRANSPARENT as i32);
                        let sub_font = chrome::cached_font(-(13.0 * scale).round() as i32, 400);
                        let old = SelectObject(buffer, sub_font);
                        SetTextColor(buffer, muted);
                        let mut sub = RECT {
                            left: px(MARGIN),
                            top: px(10),
                            right: client.right - px(MARGIN),
                            bottom: px(32),
                        };
                        DrawTextW(
                            buffer,
                            chrome::wide("Select or double-click any action to change its keyboard shortcut.").as_ptr(),
                            -1,
                            &mut sub,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(buffer, old);

                        let card = (
                            px(MARGIN) as f32,
                            px(list_card_top) as f32,
                            (client.right - px(MARGIN * 2)) as f32,
                            px(list_card_bottom - list_card_top) as f32,
                        );
                        chrome::rounded_fill(buffer, card, Some(20.0 * scale), card_bg, 255);
                        chrome::rounded_stroke(
                            buffer,
                            card,
                            20.0 * scale,
                            (1.0 * scale).max(1.0),
                            card_border,
                            255,
                        );

                        let divider_y = px(footer_y - 10);
                        chrome::fill(
                            buffer,
                            &RECT {
                                left: px(MARGIN),
                                top: divider_y,
                                right: client.right - px(MARGIN),
                                bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                            },
                            theme::mix(palette.panel, palette.panel_ink, 12),
                        );
                    });
                    EndPaint(hwnd, &ps);
                }
                Some(0)
            }
            WM_DRAWITEM if l != 0 => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                if item.CtlType != ODT_LISTBOX || item.hwndItem != list_hwnd {
                    return None;
                }
                if item.itemID == u32::MAX {
                    return Some(1);
                }
                let rect = item.rcItem;
                let row_pos = item.itemID as usize;
                let selected = item.itemState & ODS_SELECTED != 0;
                let hovered = list_hovered_index(list_hwnd) == Some(row_pos);
                let scale = ((rect.bottom - rect.top) as f32 / ROW_HEIGHT as f32).max(0.75);
                let entry = paint_indices
                    .borrow()
                    .get(row_pos)
                    .and_then(|&idx| paint_rows.get(idx))
                    .cloned();
                chrome::buffered(item.hDC, rect, |dc| {
                    chrome::fill(dc, &rect, card_bg);
                    let pad_x = (4.0 * scale).round();
                    let pad_y = (3.0 * scale).round();
                    let pill = (
                        rect.left as f32 + pad_x,
                        rect.top as f32 + pad_y,
                        ((rect.right - rect.left) as f32 - pad_x * 2.).max(1.),
                        ((rect.bottom - rect.top) as f32 - pad_y * 2.).max(1.),
                    );
                    if selected {
                        chrome::rounded_fill(
                            dc,
                            pill,
                            Some(14.0 * scale),
                            theme::mix(card_bg, palette.accent, 18),
                            255,
                        );
                        chrome::rounded_stroke(
                            dc,
                            pill,
                            14.0 * scale,
                            (1.0 * scale).max(1.0),
                            theme::mix(card_bg, palette.accent, 52),
                            255,
                        );
                    } else if hovered {
                        chrome::rounded_fill(
                            dc,
                            pill,
                            Some(14.0 * scale),
                            theme::mix(card_bg, palette.panel_ink, 8),
                            255,
                        );
                    }
                    if let Some((label, shortcut)) = entry {
                        SetBkMode(dc, TRANSPARENT as i32);
                        let key_font = chrome::cached_font(-(12.0 * scale).round() as i32, 600);
                        let old = SelectObject(dc, key_font);
                        let display_key = if shortcut.is_empty() { "Unassigned" } else { shortcut.as_str() };
                        let mut key_measure = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                        DrawTextW(
                            dc,
                            chrome::wide(display_key).as_ptr(),
                            -1,
                            &mut key_measure,
                            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        let badge_pad_x = (11.0 * scale).round() as i32;
                        let badge_w = (key_measure.right - key_measure.left + badge_pad_x * 2)
                            .clamp((48.0 * scale).round() as i32, (200.0 * scale).round() as i32);
                        let badge_h = (24.0 * scale).round() as i32;
                        let badge_right = rect.right - (14.0 * scale).round() as i32;
                        let badge_left = badge_right - badge_w;
                        let badge_top = rect.top + ((rect.bottom - rect.top) - badge_h) / 2;

                        if !shortcut.is_empty() {
                            let badge_fill = if selected {
                                theme::mix(card_bg, palette.panel_ink, 14)
                            } else {
                                theme::mix(card_bg, palette.panel_ink, 9)
                            };
                            let badge_border = theme::mix(card_bg, palette.panel_ink, 24);
                            chrome::rounded_fill(
                                dc,
                                (badge_left as f32, badge_top as f32, badge_w as f32, badge_h as f32),
                                Some(12.0 * scale),
                                badge_fill,
                                255,
                            );
                            chrome::rounded_stroke(
                                dc,
                                (badge_left as f32, badge_top as f32, badge_w as f32, badge_h as f32),
                                12.0 * scale,
                                (1.0 * scale).max(1.0),
                                badge_border,
                                255,
                            );
                            SetTextColor(dc, palette.panel_ink);
                        } else {
                            SetTextColor(dc, muted);
                        }
                        let mut badge_r = RECT {
                            left: badge_left,
                            top: badge_top,
                            right: badge_right,
                            bottom: badge_top + badge_h,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(display_key).as_ptr(),
                            -1,
                            &mut badge_r,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(dc, old);

                        let name_font = chrome::cached_font(-(13.5 * scale).round() as i32, 500);
                        let old = SelectObject(dc, name_font);
                        SetTextColor(dc, palette.panel_ink);
                        let mut label_r = RECT {
                            left: rect.left + (16.0 * scale).round() as i32,
                            top: rect.top,
                            right: badge_left - (12.0 * scale).round() as i32,
                            bottom: rect.bottom,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(&label).as_ptr(),
                            -1,
                            &mut label_r,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(dc, old);
                    }
                });
                Some(1)
            }
            _ => None,
        }
    })?;

    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let d = done.clone();
    let r = result.clone();
    let edit_hwnd = primary;
    let handler = nwg::full_bind_event_handler(&w.handle, move |ev, _, c| match ev {
        nwg::Event::OnTextInput if c == search => {
            let term = search.text().to_lowercase();
            let ix: Vec<_> = rows
                .iter()
                .enumerate()
                .filter(|(_, (label, key))| {
                    label.to_lowercase().contains(&term) || key.to_lowercase().contains(&term)
                })
                .map(|(i, _)| i)
                .collect();
            list.set_collection(labels(&ix, &rows));
            let has_any = !ix.is_empty();
            indices.replace(ix);
            if has_any {
                list.set_selection(Some(0));
            }
            edit.set_enabled(has_any);
            unsafe {
                InvalidateRect(edit_hwnd, std::ptr::null(), 0);
            }
        }
        nwg::Event::OnListBoxSelect if c == list => {
            edit.set_enabled(list.selection().is_some());
            unsafe {
                InvalidateRect(edit_hwnd, std::ptr::null(), 0);
            }
        }
        nwg::Event::OnWindowClose => d.set(true),
        nwg::Event::OnButtonClick if c == cancel => d.set(true),
        nwg::Event::OnButtonClick if c == reset => {
            *r.borrow_mut() = Some(ShortcutCommand::Reset);
            d.set(true);
        }
        nwg::Event::OnButtonClick | nwg::Event::OnListBoxDoubleClick if c == edit || c == list => {
            if let Some(i) = list.selection() {
                if let Some(&real) = indices.borrow().get(i) {
                    *r.borrow_mut() = Some(ShortcutCommand::Edit(real));
                    d.set(true);
                }
            }
        }
        _ => {}
    });
    modal(owner, &w, &done, primary);
    nwg::unbind_event_handler(&handler);
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
    let value = result.borrow_mut().take();
    Ok(value)
}

pub enum ImportChoice {
    Profile(String),
    ChooseFile,
}

pub fn import_browser_data(
    owner: &nwg::Window,
    sources: Vec<(String, String)>,
) -> Result<Option<ImportChoice>, nwg::NwgError> {
    use crate::{chrome, theme};
    use windows_sys::Win32::{
        Graphics::Gdi::*,
        UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED, ODT_LISTBOX},
    };

    const WIDTH: u32 = 500;
    const MARGIN: i32 = 20;
    const ROW_HEIGHT: i32 = 70;
    let visible_rows = sources.len().clamp(1, 4) as i32;
    let list_top = 44;
    let list_h = visible_rows * ROW_HEIGHT;
    let height = (list_top + list_h + 98) as u32;

    let w = window(owner, "Import browser data", (WIDTH as i32, height as i32))?;
    w.set_size(WIDTH, height);
    round_window(&w);
    outline_window(&w);
    let (client_w, client_h) = w.size();
    let content_w = (client_w as i32 - MARGIN * 2).max(240);
    let footer_y = (client_h as i32 - 46).max(list_top + list_h + 18);

    let items = Rc::new(sources);
    let mut list = nwg::ListBox::<String>::default();
    nwg::ListBox::builder()
        .parent(&w)
        .position((MARGIN, list_top))
        .size((content_w, (footer_y - list_top - 16).max(ROW_HEIGHT)))
        .flags(owner_draw_listbox_flags())
        .collection(items.iter().map(|(label, _)| label.clone()).collect())
        .build(&mut list)?;
    let list_hwnd = list.handle.hwnd().unwrap() as isize;
    let initial_palette = theme::current();
    unsafe {
        install_modern_list(list_hwnd, ROW_HEIGHT, initial_palette.panel);
    }

    let choose_file = button(&w, "Choose a file...", MARGIN, footer_y)?;
    choose_file.set_size(126, 32);
    let cancel = button(&w, "Cancel", client_w as i32 - MARGIN - 196, footer_y)?;
    cancel.set_size(88, 32);
    let import_btn = button(&w, "Import", client_w as i32 - MARGIN - 98, footer_y)?;
    import_btn.set_size(98, 32);
    let primary = import_btn.handle.hwnd().unwrap() as isize;

    if !items.is_empty() {
        list.set_selection(Some(0));
    } else {
        import_btn.set_enabled(false);
    }

    let paint_items = items.clone();
    let paint_handler = nwg::bind_raw_event_handler(&w.handle, 0x1001B, move |raw, message, _, l| unsafe {
        let hwnd = raw as isize;
        let palette = theme::current();
        let muted = theme::mix(palette.panel, palette.panel_ink, 62);
        match message {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                if dc != 0 {
                    let mut client: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut client);
                    let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
                    let px = |v: i32| (v as f32 * scale).round() as i32;
                    chrome::buffered(dc, ps.rcPaint, |buffer| {
                        chrome::fill(buffer, &client, palette.panel);
                        SetBkMode(buffer, TRANSPARENT as i32);
                        let sub_font = chrome::cached_font(-(13.5 * scale).round() as i32, 400);
                        let old = SelectObject(buffer, sub_font);
                        SetTextColor(buffer, muted);
                        let mut sub = RECT {
                            left: px(MARGIN),
                            top: px(10),
                            right: client.right - px(MARGIN),
                            bottom: px(34),
                        };
                        DrawTextW(
                            buffer,
                            chrome::wide("Choose a browser profile to import your bookmarks from.").as_ptr(),
                            -1,
                            &mut sub,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(buffer, old);

                        let divider_y = px(footer_y - 10);
                        chrome::fill(
                            buffer,
                            &RECT {
                                left: px(MARGIN),
                                top: divider_y,
                                right: client.right - px(MARGIN),
                                bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                            },
                            theme::mix(palette.panel, palette.panel_ink, 12),
                        );
                    });
                    EndPaint(hwnd, &ps);
                }
                Some(0)
            }
            WM_DRAWITEM if l != 0 => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                if item.CtlType != ODT_LISTBOX || item.hwndItem != list_hwnd {
                    return None;
                }
                if item.itemID == u32::MAX {
                    return Some(1);
                }
                let rect = item.rcItem;
                let row_pos = item.itemID as usize;
                let selected = item.itemState & ODS_SELECTED != 0;
                let hovered = list_hovered_index(list_hwnd) == Some(row_pos);
                let scale = ((rect.bottom - rect.top) as f32 / ROW_HEIGHT as f32).max(0.75);
                let entry = paint_items.get(row_pos).cloned();
                chrome::buffered(item.hDC, rect, |dc| {
                    chrome::fill(dc, &rect, palette.panel);
                    let gap_y = (4.0 * scale).round();
                    let card = (
                        rect.left as f32,
                        rect.top as f32 + gap_y,
                        (rect.right - rect.left) as f32,
                        ((rect.bottom - rect.top) as f32 - gap_y * 2.).max(1.),
                    );
                    let base = if hovered {
                        theme::mix(palette.panel, palette.panel_ink, 10)
                    } else {
                        theme::mix(palette.panel, palette.panel_ink, 5)
                    };
                    let fill = if selected {
                        theme::mix(base, palette.accent, if hovered { 16 } else { 11 })
                    } else {
                        base
                    };
                    let border = if selected {
                        theme::mix(palette.panel, palette.accent, if hovered { 72 } else { 52 })
                    } else if hovered {
                        theme::mix(palette.panel, palette.panel_ink, 28)
                    } else {
                        theme::mix(palette.panel, palette.panel_ink, 14)
                    };
                    let diameter = 20.0 * scale;
                    chrome::rounded_fill(dc, card, Some(diameter), fill, 255);
                    chrome::rounded_stroke(dc, card, diameter, (1.0 * scale).max(1.0), border, 255);

                    if let Some((raw_label, _)) = entry {
                        let lower = raw_label.to_lowercase();
                        let (browser_title, profile_sub, badge_text, badge_color) =
                            if let Some((left, right)) = raw_label.split_once('·') {
                                let b = left.trim().trim_end_matches("profile").trim();
                                let p = right.trim();
                                if lower.contains("firefox") {
                                    (b.to_owned(), format!("Profile: {p}  ·  Bookmarks"), "F", 0x001b_66ffu32)
                                } else if lower.contains("chrome") {
                                    (b.to_owned(), format!("Profile: {p}  ·  Bookmarks"), "C", 0x00e8_8a3bu32)
                                } else {
                                    (b.to_owned(), format!("Profile: {p}  ·  Bookmarks"), "B", palette.accent)
                                }
                            } else {
                                (
                                    raw_label.clone(),
                                    "Browser bookmarks".to_owned(),
                                    if lower.contains("firefox") { "F" } else { "B" },
                                    palette.accent,
                                )
                            };

                        // Left monogram badge
                        let badge_size = 34.0 * scale;
                        let badge_x = card.0 + 14.0 * scale;
                        let badge_y = card.1 + (card.3 - badge_size) * 0.5;
                        chrome::rounded_fill(
                            dc,
                            (badge_x, badge_y, badge_size, badge_size),
                            Some(14.0 * scale),
                            theme::mix(palette.panel, badge_color, 26),
                            255,
                        );
                        chrome::rounded_stroke(
                            dc,
                            (badge_x, badge_y, badge_size, badge_size),
                            14.0 * scale,
                            (1.0 * scale).max(1.0),
                            theme::mix(palette.panel, badge_color, 55),
                            255,
                        );
                        SetBkMode(dc, TRANSPARENT as i32);
                        let badge_font = chrome::cached_font(-(15.0 * scale).round() as i32, 700);
                        let old = SelectObject(dc, badge_font);
                        SetTextColor(dc, palette.panel_ink);
                        let mut br = RECT {
                            left: badge_x.round() as i32,
                            top: badge_y.round() as i32,
                            right: (badge_x + badge_size).round() as i32,
                            bottom: (badge_y + badge_size).round() as i32,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(badge_text).as_ptr(),
                            -1,
                            &mut br,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        SelectObject(dc, old);

                        // Right radio indicator
                        let radio_size = 18.0 * scale;
                        let radio_x = card.0 + card.2 - radio_size - 16.0 * scale;
                        let radio_y = card.1 + (card.3 - radio_size) * 0.5;
                        chrome::rounded_stroke(
                            dc,
                            (radio_x, radio_y, radio_size, radio_size),
                            radio_size,
                            (1.6 * scale).max(1.3),
                            if selected {
                                palette.accent
                            } else {
                                theme::mix(palette.panel, palette.panel_ink, 42)
                            },
                            255,
                        );
                        if selected {
                            let dot = 8.0 * scale;
                            chrome::rounded_fill(
                                dc,
                                (
                                    radio_x + (radio_size - dot) * 0.5,
                                    radio_y + (radio_size - dot) * 0.5,
                                    dot,
                                    dot,
                                ),
                                Some(dot),
                                palette.accent,
                                255,
                            );
                        }

                        // Text
                        let text_left = (badge_x + badge_size + 14.0 * scale).round() as i32;
                        let text_right = (radio_x - 12.0 * scale).round() as i32;
                        let title_font = chrome::cached_font(-(14.0 * scale).round() as i32, 600);
                        let old = SelectObject(dc, title_font);
                        SetTextColor(dc, palette.panel_ink);
                        let mut tr = RECT {
                            left: text_left,
                            top: card.1.round() as i32 + (10.0 * scale).round() as i32,
                            right: text_right,
                            bottom: card.1.round() as i32 + (32.0 * scale).round() as i32,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(&browser_title).as_ptr(),
                            -1,
                            &mut tr,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(dc, old);

                        let sub_font = chrome::cached_font(-(12.0 * scale).round() as i32, 400);
                        let old = SelectObject(dc, sub_font);
                        SetTextColor(dc, muted);
                        let mut sr = RECT {
                            left: text_left,
                            top: card.1.round() as i32 + (32.0 * scale).round() as i32,
                            right: text_right,
                            bottom: (card.1 + card.3).round() as i32 - (8.0 * scale).round() as i32,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(&profile_sub).as_ptr(),
                            -1,
                            &mut sr,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(dc, old);
                    }
                });
                Some(1)
            }
            _ => None,
        }
    })?;

    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let d = done.clone();
    let r = result.clone();
    let import_hwnd = primary;
    let handler = nwg::full_bind_event_handler(&w.handle, move |ev, _, c| match ev {
        nwg::Event::OnListBoxSelect if c == list => {
            import_btn.set_enabled(list.selection().is_some());
            unsafe {
                InvalidateRect(import_hwnd, std::ptr::null(), 0);
            }
        }
        nwg::Event::OnWindowClose => d.set(true),
        nwg::Event::OnButtonClick if c == cancel => d.set(true),
        nwg::Event::OnButtonClick if c == choose_file => {
            *r.borrow_mut() = Some(ImportChoice::ChooseFile);
            d.set(true);
        }
        nwg::Event::OnButtonClick | nwg::Event::OnListBoxDoubleClick
            if c == import_btn || c == list =>
        {
            if let Some(i) = list.selection() {
                if let Some((_, path)) = items.get(i) {
                    *r.borrow_mut() = Some(ImportChoice::Profile(path.clone()));
                    d.set(true);
                }
            }
        }
        _ => {}
    });
    modal(owner, &w, &done, primary);
    nwg::unbind_event_handler(&handler);
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
    let value = result.borrow_mut().take();
    Ok(value)
}
pub fn choose(
    owner: &nwg::Window,
    title: &str,
    items: Vec<(String, String)>,
    action: &str,
) -> Result<Option<String>, nwg::NwgError> {
    use crate::{chrome, theme};
    use windows_sys::Win32::{
        Graphics::Gdi::*,
        UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED, ODT_LISTBOX},
    };

    const WIDTH: u32 = 540;
    const HEIGHT: u32 = 460;
    const MARGIN: i32 = 20;
    const ROW_HEIGHT: i32 = 42;

    let w = window(owner, title, (WIDTH as i32, HEIGHT as i32))?;
    w.set_size(WIDTH, HEIGHT);
    round_window(&w);
    let (client_w, client_h) = w.size();
    let content_w = (client_w as i32 - MARGIN * 2).max(240);
    let footer_y = (client_h as i32 - 46).max(340);
    let list_card_top = 60;
    let list_card_bottom = footer_y - 18;
    let list_h = (list_card_bottom - list_card_top - 12).max(160);

    let clip = chrome::SearchClip::new(&w, true)?;
    let mut search = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(clip.handle())
        .placeholder_text(Some(if action == "Select" {
            "Filter these results"
        } else {
            "Search"
        }))
        .build(&mut search)?;
    chrome::style_edit(&search, 9);
    clip.place(
        &search,
        RECT {
            left: MARGIN,
            top: 16,
            right: client_w as i32 - MARGIN,
            bottom: 48,
        },
    );

    let rows = Rc::new(items);
    let indices = Rc::new(RefCell::new((0..rows.len()).collect::<Vec<_>>()));
    let mut list = nwg::ListBox::<String>::default();
    nwg::ListBox::builder()
        .parent(&w)
        .position((MARGIN + 6, list_card_top + 6))
        .size((content_w - 12, list_h))
        .flags(owner_draw_listbox_flags())
        .collection(rows.iter().map(|(label, _)| label.clone()).collect())
        .build(&mut list)?;
    let list_hwnd = list.handle.hwnd().unwrap() as isize;
    let initial_palette = theme::current();
    let list_bg = theme::mix(initial_palette.panel, initial_palette.panel_ink, 4);
    unsafe {
        install_modern_list(list_hwnd, ROW_HEIGHT, list_bg);
    }

    let open = button(&w, action, client_w as i32 - MARGIN - 98, footer_y)?;
    open.set_size(98, 32);
    let primary = open.handle.hwnd().unwrap() as isize;
    let cancel = button(&w, "Close", client_w as i32 - MARGIN - 196, footer_y)?;
    cancel.set_size(88, 32);
    if !rows.is_empty() {
        list.set_selection(Some(0));
    } else {
        open.set_enabled(false);
    }

    let paint_rows = rows.clone();
    let paint_indices = indices.clone();
    let paint_handler = nwg::bind_raw_event_handler(&w.handle, 0x1001F, move |raw, message, _, l| unsafe {
        let hwnd = raw as isize;
        let palette = theme::current();
        let card_bg = theme::mix(palette.panel, palette.panel_ink, 4);
        let card_border = theme::mix(palette.panel, palette.panel_ink, 14);
        match message {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                if dc != 0 {
                    let mut client: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut client);
                    let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
                    let px = |v: i32| (v as f32 * scale).round() as i32;
                    chrome::buffered(dc, ps.rcPaint, |buffer| {
                        chrome::fill(buffer, &client, palette.panel);
                        let card = (
                            px(MARGIN) as f32,
                            px(list_card_top) as f32,
                            (client.right - px(MARGIN * 2)) as f32,
                            px(list_card_bottom - list_card_top) as f32,
                        );
                        chrome::rounded_fill(buffer, card, Some(20.0 * scale), card_bg, 255);
                        chrome::rounded_stroke(
                            buffer,
                            card,
                            20.0 * scale,
                            (1.0 * scale).max(1.0),
                            card_border,
                            255,
                        );
                        let divider_y = px(footer_y - 10);
                        chrome::fill(
                            buffer,
                            &RECT {
                                left: px(MARGIN),
                                top: divider_y,
                                right: client.right - px(MARGIN),
                                bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                            },
                            theme::mix(palette.panel, palette.panel_ink, 12),
                        );
                    });
                    EndPaint(hwnd, &ps);
                }
                Some(0)
            }
            WM_DRAWITEM if l != 0 => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                if item.CtlType != ODT_LISTBOX || item.hwndItem != list_hwnd {
                    return None;
                }
                if item.itemID == u32::MAX {
                    return Some(1);
                }
                let rect = item.rcItem;
                let row_pos = item.itemID as usize;
                let selected = item.itemState & ODS_SELECTED != 0;
                let hovered = list_hovered_index(list_hwnd) == Some(row_pos);
                let scale = ((rect.bottom - rect.top) as f32 / ROW_HEIGHT as f32).max(0.75);
                let label = paint_indices
                    .borrow()
                    .get(row_pos)
                    .and_then(|&idx| paint_rows.get(idx))
                    .map(|(text, _)| text.clone());
                chrome::buffered(item.hDC, rect, |dc| {
                    chrome::fill(dc, &rect, card_bg);
                    let pad_x = (4.0 * scale).round();
                    let pad_y = (3.0 * scale).round();
                    let pill = (
                        rect.left as f32 + pad_x,
                        rect.top as f32 + pad_y,
                        ((rect.right - rect.left) as f32 - pad_x * 2.).max(1.),
                        ((rect.bottom - rect.top) as f32 - pad_y * 2.).max(1.),
                    );
                    if selected {
                        chrome::rounded_fill(
                            dc,
                            pill,
                            Some(14.0 * scale),
                            theme::mix(card_bg, palette.accent, 18),
                            255,
                        );
                        chrome::rounded_stroke(
                            dc,
                            pill,
                            14.0 * scale,
                            (1.0 * scale).max(1.0),
                            theme::mix(card_bg, palette.accent, 52),
                            255,
                        );
                        chrome::rounded_fill(
                            dc,
                            (
                                pill.0 + 3.0 * scale,
                                pill.1 + 8.0 * scale,
                                (3.0 * scale).max(2.0),
                                (pill.3 - 16.0 * scale).max(8.0),
                            ),
                            Some(3.0 * scale),
                            palette.accent,
                            255,
                        );
                    } else if hovered {
                        chrome::rounded_fill(
                            dc,
                            pill,
                            Some(14.0 * scale),
                            theme::mix(card_bg, palette.panel_ink, 8),
                            255,
                        );
                    }
                    if let Some(text) = label {
                        SetBkMode(dc, TRANSPARENT as i32);
                        let font = chrome::cached_font(-(13.5 * scale).round() as i32, if selected { 600 } else { 400 });
                        let old = SelectObject(dc, font);
                        SetTextColor(dc, palette.panel_ink);
                        let mut text_r = RECT {
                            left: rect.left + (16.0 * scale).round() as i32,
                            top: rect.top,
                            right: rect.right - (14.0 * scale).round() as i32,
                            bottom: rect.bottom,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(&text).as_ptr(),
                            -1,
                            &mut text_r,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(dc, old);
                    }
                });
                Some(1)
            }
            _ => None,
        }
    })?;

    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let d = done.clone();
    let r = result.clone();
    let open_hwnd = primary;
    let h = nwg::full_bind_event_handler(&w.handle, move |ev, _, c| match ev {
        nwg::Event::OnTextInput if c == search => {
            let term = search.text().to_lowercase();
            let ix: Vec<_> = rows
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    item.0.to_lowercase().contains(&term) || item.1.to_lowercase().contains(&term)
                })
                .map(|(i, _)| i)
                .collect();
            list.set_collection(ix.iter().map(|i| rows[*i].0.clone()).collect());
            let has_any = !ix.is_empty();
            indices.replace(ix);
            if has_any {
                list.set_selection(Some(0));
            }
            open.set_enabled(has_any);
            unsafe {
                InvalidateRect(open_hwnd, std::ptr::null(), 0);
            }
        }
        nwg::Event::OnListBoxSelect if c == list => {
            open.set_enabled(list.selection().is_some());
            unsafe {
                InvalidateRect(open_hwnd, std::ptr::null(), 0);
            }
        }
        nwg::Event::OnWindowClose => d.set(true),
        nwg::Event::OnButtonClick if c == cancel => d.set(true),
        nwg::Event::OnButtonClick | nwg::Event::OnListBoxDoubleClick if c == open || c == list => {
            if let Some(i) = list.selection() {
                if let Some(&real) = indices.borrow().get(i) {
                    *r.borrow_mut() = Some(rows[real].1.clone());
                    d.set(true);
                }
            }
        }
        _ => {}
    });
    modal(owner, &w, &done, primary);
    nwg::unbind_event_handler(&h);
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
    let value = result.borrow_mut().take();
    Ok(value)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearTimeRange {
    LastHour,
    LastTwoHours,
    LastFourHours,
    Today,
    Last24Hours,
    Last7Days,
    Everything,
}

impl ClearTimeRange {
    const ALL: [Self; 7] = [
        Self::LastHour,
        Self::LastTwoHours,
        Self::LastFourHours,
        Self::Today,
        Self::Last24Hours,
        Self::Last7Days,
        Self::Everything,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::LastHour => "Last hour",
            Self::LastTwoHours => "Last two hours",
            Self::LastFourHours => "Last four hours",
            Self::Today => "Today",
            Self::Last24Hours => "Last 24 hours",
            Self::Last7Days => "Last 7 days",
            Self::Everything => "Everything",
        }
    }

    pub fn since_epoch_secs(self) -> Option<f64> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        let span = match self {
            Self::LastHour => 3600.0,
            Self::LastTwoHours => 7200.0,
            Self::LastFourHours => 14_400.0,
            Self::Today => {
                // Local midnight using Win32 GetLocalTime
                unsafe {
                    use windows_sys::Win32::Foundation::SYSTEMTIME;
                    extern "system" {
                        fn GetLocalTime(lp_system_time: *mut SYSTEMTIME);
                    }
                    let mut st: SYSTEMTIME = std::mem::zeroed();
                    GetLocalTime(&mut st);
                    f64::from(st.wHour) * 3600.0
                        + f64::from(st.wMinute) * 60.0
                        + f64::from(st.wSecond)
                }
            }
            Self::Last24Hours => 86_400.0,
            Self::Last7Days => 7.0 * 86_400.0,
            Self::Everything => return None,
        };
        Some((now - span).max(0.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClearDataSelection {
    pub history: bool,
    pub cookies: bool,
    pub cache: bool,
    pub autofill: bool,
    pub range: ClearTimeRange,
    pub open_manage_sites: bool,
}

pub fn clear_browsing_data(
    owner: &nwg::Window,
) -> Result<Option<ClearDataSelection>, nwg::NwgError> {
    use crate::{chrome, theme};
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::Gdi::*,
        UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED, ODT_BUTTON},
    };

    const OPTIONS: [(&str, &str); 4] = [
        (
            "Browsing & download history",
            "Visited pages, recent sites, address suggestions, and downloads",
        ),
        (
            "Cookies and site data",
            "Site logins and preferences. Signs you out of websites.",
        ),
        (
            "Temporary cached files",
            "Cached images, scripts, and saved page files",
        ),
        (
            "Saved form & autofill data",
            "Text previously entered into website forms",
        ),
    ];
    const WIDTH: u32 = 492;
    const HEIGHT: u32 = 502;
    const MARGIN: i32 = 20;
    const RANGE_TOP: i32 = 40;
    const CARD_TOP: i32 = 84;
    const CARD_HEIGHT: i32 = 62;
    const CARD_GAP: i32 = 9;

    let w = window(
        owner,
        "Clear browsing data and cookies",
        (WIDTH as i32, HEIGHT as i32),
    )?;
    w.set_size(WIDTH, HEIGHT);
    round_window(&w);
    outline_window(&w);
    let (client_w, client_h) = w.size();
    let card_w = (client_w as i32 - MARGIN * 2).max(200) as u32;
    let footer_y = (client_h as i32 - 46).max(CARD_TOP + CARD_HEIGHT * 4 + CARD_GAP * 3 + 42);

    let range_btn = button(&w, "When: Everything  ▾", MARGIN, RANGE_TOP)?;
    range_btn.set_size(card_w, 32);

    let mut cards = Vec::with_capacity(OPTIONS.len());
    let mut card_hwnds = [0isize; 4];
    for (index, (title, _)) in OPTIONS.iter().enumerate() {
        let card = chrome::shortcut_button(&w, title)?;
        let y = CARD_TOP + index as i32 * (CARD_HEIGHT + CARD_GAP);
        card.set_position(MARGIN, y);
        card.set_size(card_w, CARD_HEIGHT as u32);
        let hwnd = card.handle.hwnd().unwrap() as isize;
        unsafe {
            SetPropW(hwnd, CUSTOM_BUTTON, 1);
        }
        card_hwnds[index] = hwnd;
        cards.push(card);
    }

    let manage_sites = button(&w, "Specific sites...", MARGIN, footer_y)?;
    manage_sites.set_size(120, 32);
    let toggle_all = button(&w, "Select all", MARGIN + 128, footer_y)?;
    toggle_all.set_size(94, 32);
    let cancel = button(&w, "Cancel", client_w as i32 - MARGIN - 196, footer_y)?;
    cancel.set_size(84, 32);
    let clear = button(&w, "Clear data", client_w as i32 - MARGIN - 104, footer_y)?;
    clear.set_size(104, 32);

    let primary = clear.handle.hwnd().unwrap() as isize;
    let win_hwnd = w.handle.hwnd().unwrap() as isize;
    let state = Rc::new(Cell::new([true, false, true, false]));
    let range_state = Rc::new(Cell::new(ClearTimeRange::Everything));
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));

    let paint_state = state.clone();
    let paint_handler = nwg::bind_raw_event_handler(&w.handle, 0x10018, move |raw, message, _, l| unsafe {
        let hwnd = raw as isize;
        let palette = theme::current();
        match message {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                if dc != 0 {
                    let mut client: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut client);
                    let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
                    let px = |v: i32| (v as f32 * scale).round() as i32;
                    let bits = paint_state.get();
                    chrome::buffered(dc, ps.rcPaint, |buffer| {
                        chrome::fill(buffer, &client, palette.panel);
                        SetBkMode(buffer, TRANSPARENT as i32);
                        let sub_font = chrome::cached_font(-(13.0 * scale).round() as i32, 400);
                        let old_font = SelectObject(buffer, sub_font);
                        let muted = theme::mix(palette.panel, palette.panel_ink, 62);
                        SetTextColor(buffer, muted);
                        let mut subtitle_rect = RECT {
                            left: px(MARGIN),
                            top: px(10),
                            right: client.right - px(MARGIN),
                            bottom: px(32),
                        };
                        DrawTextW(
                            buffer,
                            chrome::wide("Clear across all sites, or click Specific sites below.").as_ptr(),
                            -1,
                            &mut subtitle_rect,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );

                        let selected_count = bits.iter().filter(|&&v| v).count();
                        let (note, note_color) = if bits[1] {
                            (
                                "Clearing cookies will sign you out of websites.".to_owned(),
                                theme::mix(palette.panel_ink, palette.accent, 48),
                            )
                        } else if selected_count == 0 {
                            ("Select at least one item to clear.".to_owned(), muted)
                        } else if selected_count == 1 {
                            ("1 of 4 items selected".to_owned(), muted)
                        } else {
                            (format!("{selected_count} of 4 items selected"), muted)
                        };
                        SetTextColor(buffer, note_color);
                        let note_top = CARD_TOP + 4 * CARD_HEIGHT + 3 * CARD_GAP + 10;
                        let mut note_rect = RECT {
                            left: px(MARGIN),
                            top: px(note_top),
                            right: client.right - px(MARGIN),
                            bottom: px(note_top + 22),
                        };
                        DrawTextW(
                            buffer,
                            chrome::wide(&note).as_ptr(),
                            -1,
                            &mut note_rect,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(buffer, old_font);

                        let divider_y = px(footer_y - 12);
                        let divider = RECT {
                            left: px(MARGIN),
                            top: divider_y,
                            right: client.right - px(MARGIN),
                            bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                        };
                        chrome::fill(
                            buffer,
                            &divider,
                            theme::mix(palette.panel, palette.panel_ink, 12),
                        );
                    });
                    EndPaint(hwnd, &ps);
                }
                Some(0)
            }
            WM_DRAWITEM if l != 0 => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                if item.CtlType != ODT_BUTTON {
                    return None;
                }
                let Some(index) = card_hwnds.iter().position(|&h| h == item.hwndItem) else {
                    return None;
                };
                let rect = item.rcItem;
                let checked = paint_state.get()[index];
                let mut point: POINT = std::mem::zeroed();
                GetCursorPos(&mut point);
                ScreenToClient(item.hwndItem, &mut point);
                let hover = PtInRect(&rect, point) != 0 || item.itemState & ODS_FOCUS != 0;
                let pressed = item.itemState & ODS_SELECTED != 0;
                let scale = ((rect.bottom - rect.top) as f32 / CARD_HEIGHT as f32).max(0.75);
                let width = (rect.right - rect.left) as f32;
                let height = (rect.bottom - rect.top) as f32;

                chrome::buffered(item.hDC, rect, |dc| {
                    chrome::fill(dc, &rect, palette.panel);
                    let base = if pressed {
                        theme::mix(palette.panel, palette.panel_ink, 14)
                    } else if hover {
                        theme::mix(palette.panel, palette.panel_ink, 10)
                    } else {
                        theme::mix(palette.panel, palette.panel_ink, 5)
                    };
                    let fill = if checked {
                        theme::mix(base, palette.accent, if pressed { 18 } else if hover { 14 } else { 10 })
                    } else {
                        base
                    };
                    let border = if checked {
                        theme::mix(palette.panel, palette.accent, if hover { 72 } else { 52 })
                    } else if hover {
                        theme::mix(palette.panel, palette.panel_ink, 28)
                    } else {
                        theme::mix(palette.panel, palette.panel_ink, 14)
                    };
                    let diameter = 18.0 * scale;
                    chrome::rounded_fill(
                        dc,
                        (rect.left as f32, rect.top as f32, width, height),
                        Some(diameter),
                        fill,
                        255,
                    );
                    chrome::rounded_stroke(
                        dc,
                        (rect.left as f32, rect.top as f32, width, height),
                        diameter,
                        (1.0 * scale).max(1.0),
                        border,
                        255,
                    );

                    let box_size = 19.0 * scale;
                    let box_x = rect.left as f32 + 15.0 * scale;
                    let box_y = rect.top as f32 + (height - box_size) * 0.5;
                    let box_diameter = 9.0 * scale;
                    if checked {
                        chrome::rounded_fill(
                            dc,
                            (box_x, box_y, box_size, box_size),
                            Some(box_diameter),
                            palette.accent,
                            255,
                        );
                        let lum = (palette.accent & 255) * 3
                            + ((palette.accent >> 8) & 255) * 6
                            + (palette.accent >> 16);
                        let check_ink = if lum >= 1450 { 0x00141414 } else { 0x00ffffff };
                        chrome::draw_checkmark(dc, (box_x, box_y, box_size), check_ink);
                    } else {
                        chrome::rounded_fill(
                            dc,
                            (box_x, box_y, box_size, box_size),
                            Some(box_diameter),
                            theme::mix(palette.panel, palette.panel_ink, 3),
                            255,
                        );
                        chrome::rounded_stroke(
                            dc,
                            (box_x, box_y, box_size, box_size),
                            box_diameter,
                            (1.5 * scale).max(1.2),
                            theme::mix(palette.panel, palette.panel_ink, if hover { 62 } else { 42 }),
                            255,
                        );
                    }

                    let text_left = rect.left + (48.0 * scale).round() as i32;
                    let text_right = rect.right - (16.0 * scale).round() as i32;
                    let (title, desc) = OPTIONS[index];
                    SetBkMode(dc, TRANSPARENT as i32);

                    let title_font = chrome::cached_font(-(14.0 * scale).round() as i32, 600);
                    let old_font = SelectObject(dc, title_font);
                    SetTextColor(dc, palette.panel_ink);
                    let mut title_rect = RECT {
                        left: text_left,
                        top: rect.top + (10.0 * scale).round() as i32,
                        right: text_right,
                        bottom: rect.top + (31.0 * scale).round() as i32,
                    };
                    DrawTextW(
                        dc,
                        chrome::wide(title).as_ptr(),
                        -1,
                        &mut title_rect,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                    SelectObject(dc, old_font);

                    let desc_font = chrome::cached_font(-(12.0 * scale).round() as i32, 400);
                    let old_font = SelectObject(dc, desc_font);
                    SetTextColor(dc, theme::mix(palette.panel, palette.panel_ink, 62));
                    let mut desc_rect = RECT {
                        left: text_left,
                        top: rect.top + (32.0 * scale).round() as i32,
                        right: text_right,
                        bottom: rect.bottom - (9.0 * scale).round() as i32,
                    };
                    DrawTextW(
                        dc,
                        chrome::wide(desc).as_ptr(),
                        -1,
                        &mut desc_rect,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                    SelectObject(dc, old_font);
                });
                Some(1)
            }
            _ => None,
        }
    })?;

    let d = done.clone();
    let r = result.clone();
    let click_state = state.clone();
    let click_range = range_state.clone();
    let clear_hwnd = primary;
    let toggle_hwnd = toggle_all.handle.hwnd().unwrap() as isize;
    let range_hwnd = range_btn.handle.hwnd().unwrap() as isize;
    let handler = nwg::full_bind_event_handler(&w.handle, move |ev, _, control| {
        let repaint = |hwnd: isize| unsafe {
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd, std::ptr::null(), 0);
        };
        let sync_controls = |bits: [bool; 4]| {
            let any = bits.iter().any(|&v| v);
            let all = bits.iter().all(|&v| v);
            clear.set_enabled(any);
            toggle_all.set_text(if all { "Clear checks" } else { "Select all" });
            repaint(clear_hwnd);
            repaint(toggle_hwnd);
            repaint(win_hwnd);
        };
        match ev {
            nwg::Event::OnWindowClose => d.set(true),
            nwg::Event::OnButtonClick if control == cancel => d.set(true),
            nwg::Event::OnButtonClick if control == manage_sites => {
                *r.borrow_mut() = Some(ClearDataSelection {
                    history: false,
                    cookies: false,
                    cache: false,
                    autofill: false,
                    range: click_range.get(),
                    open_manage_sites: true,
                });
                d.set(true);
            }
            nwg::Event::OnButtonClick if control == range_btn => {
                let current = click_range.get();
                let menu_items: Vec<(usize, String, bool)> = ClearTimeRange::ALL
                    .iter()
                    .enumerate()
                    .map(|(i, &item)| {
                        let label = if item == current {
                            format!("✓  {}", item.label())
                        } else {
                            item.label().to_string()
                        };
                        (i + 1, label, true)
                    })
                    .collect();
                let choice = unsafe { chrome::settings_menu(range_hwnd, win_hwnd, &menu_items) };
                if let Some(&picked) = choice.checked_sub(1).and_then(|i| ClearTimeRange::ALL.get(i))
                {
                    click_range.set(picked);
                    range_btn.set_text(&format!("When: {}  ▾", picked.label()));
                    repaint(range_hwnd);
                }
            }
            nwg::Event::OnButtonClick if control == toggle_all => {
                let bits = click_state.get();
                let next = if bits.iter().all(|&v| v) {
                    [false, false, false, false]
                } else {
                    [true, true, true, true]
                };
                click_state.set(next);
                for hwnd in card_hwnds {
                    repaint(hwnd);
                }
                sync_controls(next);
            }
            nwg::Event::OnButtonClick if control == clear => {
                let bits = click_state.get();
                if bits.iter().any(|&v| v) {
                    *r.borrow_mut() = Some(ClearDataSelection {
                        history: bits[0],
                        cookies: bits[1],
                        cache: bits[2],
                        autofill: bits[3],
                        range: click_range.get(),
                        open_manage_sites: false,
                    });
                    d.set(true);
                }
            }
            nwg::Event::OnButtonClick => {
                if let Some(index) = cards.iter().position(|card| control == *card) {
                    let mut bits = click_state.get();
                    bits[index] = !bits[index];
                    click_state.set(bits);
                    repaint(card_hwnds[index]);
                    sync_controls(bits);
                }
            }
            _ => {}
        }
    });
    modal(owner, &w, &done, primary);
    nwg::unbind_event_handler(&handler);
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
    let value = result.borrow_mut().take();
    Ok(value)
}

#[derive(Clone, Copy)]
pub struct ToolbarConfig {
    pub show_home: bool,
    pub show_extensions: bool,
    pub show_vpn: bool,
    pub auto_hide_downloads: bool,
    pub bookmarks_mode: usize,
}

pub fn customize_toolbar(
    owner: &nwg::Window,
    current: ToolbarConfig,
    vpn_available: bool,
    on_change: impl Fn(ToolbarConfig) + 'static,
) -> Result<ToolbarConfig, nwg::NwgError> {
    const WIDTH: u32 = 420;
    const HEIGHT: u32 = 388;
    let w = window(owner, "Customize Toolbar", (WIDTH as i32, HEIGHT as i32))?;
    w.set_size(WIDTH, HEIGHT);
    round_window(&w);
    outline_window(&w);

    let state = Rc::new(Cell::new(current));
    let mode_label = |m: usize| match m {
        1 => "Bookmarks Toolbar: Never Show",
        2 => "Bookmarks Toolbar: Only Show on New Tab",
        _ => "Bookmarks Toolbar: Always Show",
    };
    let toggle_label = |name: &str, on: bool| {
        format!("{name}: {}", if on { "Shown" } else { "Hidden" })
    };
    let dl_label = |auto_hide: bool| {
        if auto_hide {
            "Downloads button: Hide When Empty"
        } else {
            "Downloads button: Always Show"
        }
    };

    let (client_w, client_h) = w.size();
    let btn_w = (client_w as i32 - 48).max(200) as u32;
    let home_btn = button(&w, &toggle_label("Home button", current.show_home), 24, 24)?;
    home_btn.set_size(btn_w, 38);
    let ext_btn = button(&w, &toggle_label("Extensions button", current.show_extensions), 24, 72)?;
    ext_btn.set_size(btn_w, 38);
    let dl_btn = button(&w, dl_label(current.auto_hide_downloads), 24, 120)?;
    dl_btn.set_size(btn_w, 38);
    let vpn_btn = button(&w, &toggle_label("VPN button", current.show_vpn), 24, 168)?;
    vpn_btn.set_size(btn_w, 38);
    vpn_btn.set_visible(vpn_available);
    let bm_y = if vpn_available { 216 } else { 168 };
    let bm_btn = button(&w, mode_label(current.bookmarks_mode), 24, bm_y)?;
    bm_btn.set_size(btn_w, 38);

    let footer_y = (client_h as i32 - 46).max(bm_y + 54);
    let reset_btn = button(&w, "Restore Defaults", 24, footer_y)?;
    reset_btn.set_size(146, 34);
    let done_btn = button(&w, "Done", client_w as i32 - 122, footer_y)?;
    done_btn.set_size(98, 34);

    let done_flag = Rc::new(Cell::new(false));
    let primary = done_btn.handle.hwnd().unwrap() as isize;

    let home_h = home_btn.handle;
    let ext_h = ext_btn.handle;
    let dl_h = dl_btn.handle;
    let vpn_h = vpn_btn.handle;
    let bm_h = bm_btn.handle;
    let reset_h = reset_btn.handle;
    let done_h = done_btn.handle;
    let home_hwnd = home_h.hwnd().unwrap() as isize;
    let ext_hwnd = ext_h.hwnd().unwrap() as isize;
    let dl_hwnd = dl_h.hwnd().unwrap() as isize;
    let vpn_hwnd = vpn_h.hwnd().unwrap() as isize;
    let bm_hwnd = bm_h.hwnd().unwrap() as isize;
    let st = state.clone();
    let df = done_flag.clone();
    let set_label = |hwnd: isize, text: &str| unsafe {
        SetWindowTextW(hwnd, crate::chrome::wide(text).as_ptr());
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd, std::ptr::null(), 0);
    };
    let handler = nwg::full_bind_event_handler(&w.handle, move |evt, _, control| {
        match evt {
            nwg::Event::OnWindowClose => df.set(true),
            nwg::Event::OnButtonClick => {
                let mut cfg = st.get();
                let mut changed = false;
                if control == home_h {
                    cfg.show_home = !cfg.show_home;
                    set_label(home_hwnd, &toggle_label("Home button", cfg.show_home));
                    changed = true;
                } else if control == ext_h {
                    cfg.show_extensions = !cfg.show_extensions;
                    set_label(ext_hwnd, &toggle_label("Extensions button", cfg.show_extensions));
                    changed = true;
                } else if control == dl_h {
                    cfg.auto_hide_downloads = !cfg.auto_hide_downloads;
                    set_label(dl_hwnd, dl_label(cfg.auto_hide_downloads));
                    changed = true;
                } else if control == vpn_h {
                    cfg.show_vpn = !cfg.show_vpn;
                    set_label(vpn_hwnd, &toggle_label("VPN button", cfg.show_vpn));
                    changed = true;
                } else if control == bm_h {
                    cfg.bookmarks_mode = (cfg.bookmarks_mode + 1) % 3;
                    set_label(bm_hwnd, mode_label(cfg.bookmarks_mode));
                    changed = true;
                } else if control == reset_h {
                    cfg = ToolbarConfig {
                        show_home: true,
                        show_extensions: true,
                        show_vpn: true,
                        auto_hide_downloads: true,
                        bookmarks_mode: 0,
                    };
                    set_label(home_hwnd, &toggle_label("Home button", cfg.show_home));
                    set_label(ext_hwnd, &toggle_label("Extensions button", cfg.show_extensions));
                    set_label(dl_hwnd, dl_label(cfg.auto_hide_downloads));
                    set_label(vpn_hwnd, &toggle_label("VPN button", cfg.show_vpn));
                    set_label(bm_hwnd, mode_label(cfg.bookmarks_mode));
                    changed = true;
                } else if control == done_h {
                    df.set(true);
                }
                if changed {
                    st.set(cfg);
                    on_change(cfg);
                }
            }
            _ => {}
        }
    });
    modal(owner, &w, &done_flag, primary);
    nwg::unbind_event_handler(&handler);
    Ok(state.get())
}

#[cfg(test)]
#[test]
fn customize_toolbar_applies_live_without_closing_and_done_exits_cleanly() {
    let _guard = DIALOG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    thread_local! {
        static CLICKED_HOME: Cell<bool> = const { Cell::new(false) };
        static CLICKED_DONE: Cell<bool> = const { Cell::new(false) };
    }
    unsafe extern "system" fn step_click(_: isize, _: u32, timer: usize, _: u32) {
        let dialog = GetActiveWindow();
        let mut child = GetWindow(dialog, GW_CHILD);
        let mut home_hwnd = 0isize;
        let mut done_hwnd = 0isize;
        while child != 0 {
            let mut text = [0u16; 64];
            let len = GetWindowTextW(child, text.as_mut_ptr(), text.len() as i32) as usize;
            let label = String::from_utf16_lossy(&text[..len]);
            if label.starts_with("Home button:") {
                home_hwnd = child;
            } else if label == "Done" {
                done_hwnd = child;
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
        if !CLICKED_HOME.with(Cell::get) {
            CLICKED_HOME.with(|c| c.set(true));
            if home_hwnd != 0 {
                SendMessageW(home_hwnd, BM_CLICK, 0, 0);
            }
            return;
        }
        KillTimer(0, timer);
        CLICKED_DONE.with(|c| c.set(true));
        if done_hwnd != 0 {
            SendMessageW(done_hwnd, BM_CLICK, 0, 0);
        }
    }
    let _ = nwg::init();
    let mut owner = nwg::Window::default();
    nwg::Window::builder()
        .size((240, 160))
        .flags(nwg::WindowFlags::WINDOW)
        .build(&mut owner)
        .unwrap();
    CLICKED_HOME.with(|c| c.set(false));
    CLICKED_DONE.with(|c| c.set(false));
    let live_updates = Rc::new(RefCell::new(Vec::new()));
    let live_ref = live_updates.clone();
    let timer = unsafe { SetTimer(0, 0, 40, Some(step_click)) };
    let final_cfg = customize_toolbar(
        &owner,
        ToolbarConfig {
            show_home: true,
            show_extensions: true,
            show_vpn: false,
            auto_hide_downloads: true,
            bookmarks_mode: 0,
        },
        true,
        move |cfg| {
            // Live update must fire BEFORE Done is clicked.
            assert!(!CLICKED_DONE.with(Cell::get));
            live_ref.borrow_mut().push(cfg);
        },
    )
    .unwrap();
    unsafe {
        KillTimer(0, timer);
    }
    assert!(CLICKED_HOME.with(Cell::get));
    assert!(CLICKED_DONE.with(Cell::get));
    assert_eq!(live_updates.borrow().len(), 1);
    assert!(!live_updates.borrow()[0].show_home);
    assert!(!final_cfg.show_home);
}

#[cfg(test)]
#[test]
fn clear_browsing_data_dialog_uses_rounded_modern_cards_without_search_or_listbox() {
    let _guard = DIALOG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    thread_local! {
        static PROBE: Cell<bool> = const { Cell::new(false) };
    }
    unsafe extern "system" fn inspect(_: isize, _: u32, timer: usize, _: u32) {
        KillTimer(0, timer);
        let dialog = GetActiveWindow();
        let mut child = GetWindow(dialog, GW_CHILD);
        let mut cards = 0usize;
        let mut has_edit_or_list = false;
        let mut cookies_card = 0isize;
        let mut clear_button = 0isize;
        while child != 0 {
            let mut class = [0u16; 32];
            let class_len = GetClassNameW(child, class.as_mut_ptr(), class.len() as i32) as usize;
            let class_name = String::from_utf16_lossy(&class[..class_len]).to_ascii_lowercase();
            if class_name == "edit" || class_name == "listbox" {
                has_edit_or_list = true;
            }
            let mut text = [0u16; 64];
            let text_len = GetWindowTextW(child, text.as_mut_ptr(), text.len() as i32) as usize;
            let caption = String::from_utf16_lossy(&text[..text_len]);
            if GetPropW(child, CUSTOM_BUTTON) != 0 {
                cards += 1;
                if caption == "Cookies and site data" {
                    cookies_card = child;
                }
            } else if caption == "Clear data" {
                clear_button = child;
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
        let mut bounds: RECT = std::mem::zeroed();
        GetWindowRect(dialog, &mut bounds);
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let region = CreateRectRgn(0, 0, 0, 0);
        let rounded = region != 0
            && GetWindowRgn(dialog, region) != 0
            && PtInRegion(region, width / 2, height - 1) != 0
            && PtInRegion(region, 0, height - 1) == 0;
        DeleteObject(region);
        PROBE.set(
            cards == 4
                && !has_edit_or_list
                && rounded
                && GetPropW(dialog, WINDOW_OUTLINE) != 0
                && cookies_card != 0
                && clear_button != 0,
        );
        if cookies_card != 0 && clear_button != 0 {
            SendMessageW(cookies_card, BM_CLICK, 0, 0);
            SendMessageW(clear_button, BM_CLICK, 0, 0);
        } else {
            PostMessageW(dialog, WM_CLOSE, 0, 0);
        }
    }
    nwg::init().unwrap();
    nwg::Font::set_global_family("Segoe UI").unwrap();
    let mut owner = nwg::Window::default();
    nwg::Window::builder()
        .title("SilentFox clear data test")
        .size((540, 320))
        .build(&mut owner)
        .unwrap();
    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect)) }, 0);
    let chosen = clear_browsing_data(&owner).unwrap();
    assert!(PROBE.get());
    assert_eq!(
        chosen,
        Some(ClearDataSelection {
            history: true,
            cookies: true,
            cache: true,
            autofill: false,
            range: ClearTimeRange::Everything,
            open_manage_sites: false,
        })
    );
}

#[cfg(test)]
#[test]
fn modern_dialogs_have_rounded_corners_and_dark_grey_outline() {
    let _guard = DIALOG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetCapture};
    thread_local! {
        static PROBE: Cell<bool> = const { Cell::new(false) };
    }
    unsafe extern "system" fn inspect_outlined(_: isize, _: u32, timer: usize, _: u32) {
        KillTimer(0, timer);
        let dialog = GetActiveWindow();
        let mut bounds: RECT = std::mem::zeroed();
        GetWindowRect(dialog, &mut bounds);
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let region = CreateRectRgn(0, 0, 0, 0);
        let rounded = region != 0
            && GetWindowRgn(dialog, region) != 0
            && PtInRegion(region, width / 2, height - 1) != 0
            && PtInRegion(region, 0, height - 1) == 0;
        DeleteObject(region);
        let drag_lparam =
            (((bounds.top + 12) as u16 as usize) << 16) | ((bounds.left + 60) as u16 as usize);
        let hit = SendMessageW(dialog, WM_NCHITTEST, 0, drag_lparam as isize);
        SendMessageW(dialog, WM_NCLBUTTONDOWN, HTCAPTION as usize, drag_lparam as isize);
        let captured = GetCapture() == dialog;
        SendMessageW(dialog, WM_KEYDOWN, 0x1b, 0);
        let released = GetCapture() != dialog;
        PROBE.set(
            rounded
                && GetPropW(dialog, WINDOW_OUTLINE) != 0
                && hit == HTCAPTION as isize
                && captured
                && released,
        );
        PostMessageW(dialog, WM_CLOSE, 0, 0);
    }
    nwg::init().unwrap();
    nwg::Font::set_global_family("Segoe UI").unwrap();
    let mut owner = nwg::Window::default();
    nwg::Window::builder()
        .title("SilentFox modern dialogs test")
        .size((540, 320))
        .build(&mut owner)
        .unwrap();

    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect_outlined)) }, 0);
    assert!(saved_logins(&owner, &[]).unwrap().is_none());
    assert!(PROBE.replace(false));

    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect_outlined)) }, 0);
    assert!(keyboard_shortcuts(
        &owner,
        vec![("New tab".into(), "Ctrl+T".into())],
    )
    .unwrap()
    .is_none());
    assert!(PROBE.replace(false));

    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect_outlined)) }, 0);
    assert!(import_browser_data(
        &owner,
        vec![("Firefox profile   ·   default".into(), "C:\\places.sqlite".into())],
    )
    .unwrap()
    .is_none());
    assert!(PROBE.replace(false));

    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect_outlined)) }, 0);
    about(&owner);
    assert!(PROBE.replace(false));

    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect_outlined)) }, 0);
    assert!(choose(&owner, "Open tabs", vec![("Example".into(), "0".into())], "Open")
        .unwrap()
        .is_none());
    assert!(PROBE.replace(false));

    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect_outlined)) }, 0);
    assert!(homepage(&owner, "https://example.com").unwrap().is_none());
    assert!(PROBE.replace(false));

    assert_ne!(unsafe { SetTimer(0, 0, 80, Some(inspect_outlined)) }, 0);
    assert!(shortcut(&owner, "New Bookmark", None, true).unwrap().is_none());
    assert!(PROBE.get());
}
