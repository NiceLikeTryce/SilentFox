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

pub const BAR: u32 = 0x00121110;
pub const FIELD: u32 = 0x00232220;
pub const CYAN: u32 = 0x00fac03c;
const ACTIVE: u32 = 0x00151210;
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
        SetWindowLongW(
            h,
            GWL_STYLE,
            GetWindowLongW(h, GWL_STYLE) & !(WS_CAPTION as i32),
        );
        SetWindowPos(
            h,
            0,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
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
    Strip(&'a str),
    CloseTab,
    Bookmark(&'a str),
    FieldGlyph(&'a str),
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
    let strip = matches!(face, Face::Tab(..) | Face::Strip(_) | Face::CloseTab);
    let closing = matches!(face, Face::CloseTab);
    let base = if strip {
        0
    } else if matches!(face, Face::FieldGlyph(_)) {
        FIELD
    } else {
        BAR
    };
    fill(dc, &r, base);
    let (text, label, selected) = match face {
        Face::Tab(s, a) => (s, true, a),
        Face::Glyph(s) | Face::Strip(s) | Face::FieldGlyph(s) => (s, false, false),
        Face::CloseTab => ("×", false, true),
        Face::Bookmark(s) => (s, true, false),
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
        0x003b3028
    } else if selected {
        ACTIVE
    } else if hover || item.itemState & ODS_FOCUS != 0 {
        FIELD
    } else {
        base
    };
    let brush = CreateSolidBrush(shade);
    SelectObject(dc, brush);
    let outline = CreatePen(PS_SOLID, 1, if selected { 0x004e3e31 } else { shade });
    SelectObject(dc, outline);
    // The selected tab and its independently clickable close button share a capsule.
    let left = if closing { r.left - 26 } else { r.left + 1 };
    let right = if selected && !closing {
        r.right + 26
    } else {
        r.right - 1
    };
    RoundRect(dc, left, r.top + 1, right, r.bottom - 1, 24, 24);
    let font = CreateFontW(
        if label { -13 } else { -19 },
        0,
        0,
        0,
        400,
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
    SetTextColor(dc, if disabled { 0x005c4830 } else { CYAN });
    let mut content = r;
    let icon = if text == "▱  Bookmarks" {
        Some(&[(0, 4), (5, 4), (7, 6), (14, 6), (14, 14), (0, 14), (0, 4)][..])
    } else {
        match text {
            "⊞" => Some(
                &[
                    (1, 6),
                    (5, 6),
                    (5, 4),
                    (6, 2),
                    (8, 2),
                    (9, 4),
                    (9, 6),
                    (13, 6),
                    (13, 10),
                    (15, 10),
                    (16, 11),
                    (16, 13),
                    (14, 14),
                    (13, 14),
                    (13, 16),
                    (1, 16),
                    (1, 6),
                ][..],
            ),
            "⌂" => Some(
                &[
                    (0, 8),
                    (8, 1),
                    (16, 8),
                    (14, 8),
                    (14, 15),
                    (9, 15),
                    (9, 10),
                    (6, 10),
                    (6, 15),
                    (2, 15),
                    (2, 8),
                    (0, 8),
                ][..],
            ),
            _ => None,
        }
    };
    if let Some(points) = icon {
        let x = if label {
            r.left + 7
        } else {
            (r.right + r.left - 16) / 2
        };
        let y = (r.top + r.bottom - 17) / 2;
        let pen = CreatePen(PS_SOLID, 1, if disabled { 0x005c4830 } else { CYAN });
        let old = SelectObject(dc, pen);
        MoveToEx(dc, x + points[0].0, y + points[0].1, ptr::null_mut());
        for &(px, py) in &points[1..] {
            LineTo(dc, x + px, y + py);
        }
        SelectObject(dc, old);
        DeleteObject(pen);
    }
    let text = if icon.is_some() {
        if label {
            "Bookmarks"
        } else {
            ""
        }
    } else {
        text
    };
    if label {
        content.left += if icon.is_some() { 28 } else { 11 };
        content.right -= 7;
    }
    let align = if label { DT_LEFT } else { DT_CENTER };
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
    DeleteObject(outline);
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
