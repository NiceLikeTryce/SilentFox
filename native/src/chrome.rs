use native_windows_gui as nwg;
use std::{mem::zeroed, ptr};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
    UI::{
        Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED},
        WindowsAndMessaging::*,
    },
};

pub const BAR: u32 = 0x00272320;
pub const FIELD: u32 = 0x003b3530;
const ACTIVE: u32 = 0x00473f38;
const ACCENT: u32 = 0x00d0cf85;
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
pub fn button(window: &nwg::Window, name: &str) -> Result<nwg::Button, nwg::NwgError> {
    let mut b = nwg::Button::default();
    nwg::Button::builder()
        .parent(window)
        .text(name)
        .build(&mut b)?;
    unsafe {
        let h = b.handle.hwnd().unwrap() as isize;
        SendMessageW(h, BM_SETSTYLE, BS_OWNERDRAW as usize, 1);
    }
    Ok(b)
}
pub fn style_window(window: &nwg::Window, address: &nwg::TextInput) {
    unsafe {
        let h = window.handle.hwnd().unwrap() as isize;
        let on = 1i32;
        DwmSetWindowAttribute(h, 20, &on as *const _ as _, 4);
        let addr = address.handle.hwnd().unwrap() as isize;
        SetWindowLongW(
            addr,
            GWL_EXSTYLE,
            GetWindowLongW(addr, GWL_EXSTYLE) & !(WS_EX_CLIENTEDGE as i32),
        );
        SetWindowLongW(
            addr,
            GWL_STYLE,
            GetWindowLongW(addr, GWL_STYLE) & !(WS_BORDER as i32),
        );
        SetWindowPos(
            addr,
            0,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
        SendMessageW(addr, 0x00d3, 3, 10 | (10 << 16)); // EM_SETMARGINS
    }
}
pub enum Face<'a> {
    Tab(&'a str, bool),
    Glyph(&'a str),
}
pub unsafe fn fill(dc: HDC, r: &RECT, color: u32) {
    let b = CreateSolidBrush(color);
    FillRect(dc, r, b);
    DeleteObject(b);
}
pub unsafe fn draw(item: &DRAWITEMSTRUCT, face: Face<'_>) {
    let dc = item.hDC;
    let saved = SaveDC(dc);
    let r = item.rcItem;
    fill(dc, &r, BAR);
    let (text, tab, selected) = match face {
        Face::Tab(s, a) => (s, true, a),
        Face::Glyph(s) => (s, false, false),
    };
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
    ScreenToClient(item.hwndItem, &mut point);
    let disabled = item.itemState & ODS_DISABLED != 0;
    let hover = !disabled
        && point.x >= r.left
        && point.x < r.right
        && point.y >= r.top
        && point.y < r.bottom;
    let shade = if item.itemState & ODS_SELECTED != 0 {
        0x00514841
    } else if selected {
        ACTIVE
    } else if hover || item.itemState & ODS_FOCUS != 0 {
        FIELD
    } else {
        BAR
    };
    let brush = CreateSolidBrush(shade);
    SelectObject(dc, brush);
    SelectObject(dc, GetStockObject(NULL_PEN));
    RoundRect(dc, r.left + 1, r.top + 1, r.right - 1, r.bottom - 1, 10, 10);
    if selected {
        let line = RECT {
            left: r.left + 10,
            right: r.left + 26,
            top: r.bottom - 4,
            bottom: r.bottom - 2,
        };
        fill(dc, &line, ACCENT);
    }
    let font = CreateFontW(
        if tab { -15 } else { -21 },
        0,
        0,
        0,
        if selected { 600 } else { 400 },
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        wide("Segoe UI").as_ptr(),
    );
    SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, if disabled { 0x007f7873 } else { 0x00f2f1ed });
    let mut content = r;
    if tab {
        content.left += 11;
        content.right -= 7;
    }
    let align = if tab { DT_LEFT } else { DT_CENTER };
    DrawTextW(
        dc,
        wide(text).as_ptr(),
        -1,
        &mut content,
        align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    RestoreDC(dc, saved);
    DeleteObject(font);
    DeleteObject(brush);
}
pub unsafe fn menu(anchor: isize, owner: isize, items: &[(usize, String, bool)]) -> usize {
    let m = CreatePopupMenu();
    if m == 0 {
        return 0;
    }
    for (id, label, enabled) in items {
        if *id == 0 {
            AppendMenuW(m, MF_SEPARATOR, 0, ptr::null());
        } else {
            AppendMenuW(
                m,
                if *enabled { MF_STRING } else { MF_GRAYED },
                *id,
                wide(label).as_ptr(),
            );
        }
    }
    let mut r: RECT = zeroed();
    GetWindowRect(anchor, &mut r);
    let result = TrackPopupMenu(
        m,
        TPM_RETURNCMD | TPM_RIGHTALIGN,
        r.right,
        r.bottom,
        0,
        owner,
        ptr::null(),
    );
    DestroyMenu(m);
    result as usize
}
