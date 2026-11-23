use native_windows_gui as nwg;
use std::{mem::zeroed, ptr};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
    UI::{
        Controls::{
            DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, ODT_MENU,
        },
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
    Preference(&'a str),
    Category(&'a str, bool),
    Tile(&'a str),
    Action(&'a str),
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
pub unsafe fn draw_switch(item: &DRAWITEMSTRUCT, on: bool) {
    let dc = item.hDC;
    let saved = SaveDC(dc);
    let r = item.rcItem;
    fill(dc, &r, 0x002c2724);
    let height = (r.bottom - r.top) * 5 / 8;
    let width = height * 2;
    let left = (r.right + r.left - width) / 2;
    let top = (r.top + r.bottom - height) / 2;
    let track = CreateSolidBrush(if item.itemState & ODS_DISABLED != 0 {
        0x0055514e
    } else if on {
        CYAN
    } else {
        0x00706864
    });
    SelectObject(dc, GetStockObject(NULL_PEN));
    SelectObject(dc, track);
    RoundRect(dc, left, top, left + width, top + height, height, height);
    let knob = CreateSolidBrush(if on { 0x00251a11 } else { 0x00f6f4f2 });
    SelectObject(dc, knob);
    let x = if on { left + width - height } else { left };
    let pad = (height / 7).max(2);
    Ellipse(dc, x + pad, top + pad, x + height - pad, top + height - pad);
    if item.itemState & ODS_FOCUS != 0 {
        let ring = RECT {
            left: left - 2,
            top: top - 2,
            right: left + width + 2,
            bottom: top + height + 2,
        };
        DrawFocusRect(dc, &ring);
    }
    RestoreDC(dc, saved);
    DeleteObject(knob);
    DeleteObject(track);
}
pub unsafe fn draw(item: &DRAWITEMSTRUCT, face: Face<'_>) {
    let dc = item.hDC;
    let saved = SaveDC(dc);
    let r = item.rcItem;
    let strip = matches!(face, Face::Tab(..) | Face::Strip(_) | Face::CloseTab);
    let closing = matches!(face, Face::CloseTab);
    let base = if matches!(face, Face::Category(..)) {
        0x00241f1c
    } else if matches!(face, Face::Action(_) | Face::Tile(_) | Face::Preference(_)) {
        0x001a1715
    } else if strip {
        0
    } else if matches!(face, Face::FieldGlyph(_)) {
        FIELD
    } else {
        BAR
    };
    fill(dc, &r, base);
    let (text, label, selected) = match face {
        Face::Tab(s, a) => (s, true, a),
        Face::Action(s) => (s, true, true),
        Face::Preference(s) => (s, true, false),
        Face::Category(s, active) => (s, true, active),
        Face::Tile(s) => (s, true, false),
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
    let right = if selected && !closing && strip {
        r.right + 26
    } else {
        r.right - 1
    };
    let radius = if matches!(face, Face::Tile(_)) {
        12
    } else {
        24
    };
    RoundRect(dc, left, r.top + 1, right, r.bottom - 1, radius, radius);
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
    use crate::icons::Icon;
    let icon = match face {
        Face::Glyph("←") => Some(Icon::Back),
        Face::Glyph("→") => Some(Icon::Forward),
        Face::Glyph("↻") => Some(Icon::Reload),
        Face::Glyph("⌂") => Some(Icon::Home),
        Face::Glyph("⊞") => Some(Icon::Extensions),
        Face::FieldGlyph("★") => Some(Icon::Saved),
        Face::FieldGlyph("☆") => Some(Icon::Star),
        Face::CloseTab => Some(Icon::Close),
        Face::Bookmark("▱  Bookmarks") => Some(Icon::Folder),
        _ => None,
    };
    let ink = if disabled { 0x00ae9174 } else { CYAN };
    let drawn = icon.is_some_and(|shape| shape.paint(dc, r, ink));
    let mut text = text;
    if let Face::Preference(s) = face {
        if let Some((label, value)) = s.split_once("   ·   ") {
            text = label;
            let mut value_rect = r;
            let width = ((r.right - r.left) / 2).clamp(80, 178);
            value_rect.left = (r.right - width).max(r.left);
            value_rect.right -= 3;
            value_rect.top += 2;
            value_rect.bottom -= 2;
            let surface = CreateSolidBrush(if hover { 0x00463d38 } else { 0x00352e2a });
            let prev = SelectObject(dc, surface);
            SelectObject(dc, GetStockObject(NULL_PEN));
            RoundRect(
                dc,
                value_rect.left,
                value_rect.top,
                value_rect.right,
                value_rect.bottom,
                8,
                8,
            );
            SelectObject(dc, prev);
            DeleteObject(surface);
            content.right = value_rect.left - 3;
            value_rect.left += 9;
            value_rect.right -= 7;
            SetTextColor(dc, 0x00ebe6e2);
            DrawTextW(
                dc,
                wide(value).as_ptr(),
                -1,
                &mut value_rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            DrawTextW(
                dc,
                wide("⌄").as_ptr(),
                -1,
                &mut value_rect,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }
    let text = if drawn && label {
        "Bookmarks"
    } else if drawn {
        ""
    } else {
        text
    };
    if let Face::Tile(name) = face {
        let side = ((r.bottom - r.top) * 3 / 5).min(r.right - r.left - 6);
        let mid = (r.left + r.right) / 2;
        let mut badge = RECT {
            left: mid - side / 2,
            right: mid + (side + 1) / 2,
            top: r.top + 3,
            bottom: r.top + 3 + side,
        };
        let tile_brush = CreateSolidBrush(0x003e3530);
        let previous = SelectObject(dc, tile_brush);
        SelectObject(dc, GetStockObject(NULL_PEN));
        RoundRect(dc, badge.left, badge.top, badge.right, badge.bottom, 11, 11);
        SelectObject(dc, previous);
        DeleteObject(tile_brush);
        let glyph = CreateFontW(
            -side / 2,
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
            wide("Segoe UI").as_ptr(),
        );
        let prev_font = SelectObject(dc, glyph);
        DrawTextW(
            dc,
            wide(&if name == "Add shortcut" {
                "+".into()
            } else {
                name.chars()
                    .next()
                    .unwrap_or('+')
                    .to_uppercase()
                    .to_string()
            })
            .as_ptr(),
            -1,
            &mut badge,
            DT_SINGLELINE | DT_CENTER | DT_VCENTER,
        );
        SelectObject(dc, prev_font);
        DeleteObject(glyph);
        if hover && name != "Add shortcut" {
            let mut more = RECT {
                left: r.right - 22,
                right: r.right - 2,
                top: r.top,
                bottom: r.top + 21,
            };
            DrawTextW(
                dc,
                wide("⋯").as_ptr(),
                -1,
                &mut more,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
        }
        content.top = badge.bottom + 2;
        SetTextColor(dc, 0x00eee9e6);
    }
    if label && !matches!(face, Face::Tile(_)) {
        content.left += if drawn { 29 } else { 11 };
        content.right -= 7;
    }
    let align = if label && !matches!(face, Face::Tile(_)) {
        DT_LEFT
    } else {
        DT_CENTER
    };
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
const MENU_TAG: usize = 0x436f7665;
pub unsafe fn measure_menu(l: isize) -> bool {
    let Some(item) = (l as *mut MEASUREITEMSTRUCT).as_mut() else {
        return false;
    };
    if item.CtlType != ODT_MENU || item.itemData != MENU_TAG {
        return false;
    }
    item.itemWidth = 245;
    item.itemHeight = 29;
    true
}
pub unsafe fn draw_menu(item: &DRAWITEMSTRUCT) -> bool {
    if item.CtlType != ODT_MENU || item.itemData != MENU_TAG {
        return false;
    }
    let mut label = [0u16; 512];
    let len = GetMenuStringW(
        item.hwndItem,
        item.itemID,
        label.as_mut_ptr(),
        label.len() as _,
        MF_BYCOMMAND,
    );
    let saved = SaveDC(item.hDC);
    let selected = item.itemState & ODS_SELECTED != 0;
    fill(
        item.hDC,
        &item.rcItem,
        if selected { 0x00443a35 } else { 0x002a2522 },
    );
    SetBkMode(item.hDC, TRANSPARENT as i32);
    SetTextColor(
        item.hDC,
        if item.itemState & ODS_DISABLED != 0 {
            0x00948f8b
        } else {
            0x00f4efeb
        },
    );
    let mut r = item.rcItem;
    r.left += 15;
    r.right -= 10;
    DrawTextW(
        item.hDC,
        label.as_ptr(),
        len,
        &mut r,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
    RestoreDC(item.hDC, saved);
    true
}
pub unsafe fn menu(anchor: isize, owner: isize, items: &[(usize, String, bool)]) -> usize {
    popup(anchor, owner, items, false)
}
pub unsafe fn browser_menu(anchor: isize, owner: isize, items: &[(usize, String, bool)]) -> usize {
    popup(anchor, owner, items, true)
}
unsafe fn popup(
    anchor: isize,
    owner: isize,
    items: &[(usize, String, bool)],
    grouped: bool,
) -> usize {
    let m = CreatePopupMenu();
    if m == 0 {
        return 0;
    }
    let background = CreateSolidBrush(0x002a2522);
    let info = MENUINFO {
        cbSize: std::mem::size_of::<MENUINFO>() as _,
        fMask: MIM_BACKGROUND,
        hbrBack: background,
        ..zeroed()
    };
    SetMenuInfo(m, &info);
    let mut groups = Vec::new();
    if grouped {
        for (title, ids) in [
            ("Bookmarks", &[9usize, 10][..]),
            ("Extensions", &[3, 5, 6, 27][..]),
            ("Zoom", &[12, 13, 14][..]),
            ("More tools", &[4, 20, 21, 26, 25][..]),
        ] {
            if ids.iter().any(|id| items.iter().any(|i| i.0 == *id)) {
                let sub = CreatePopupMenu();
                if sub != 0 {
                    SetMenuInfo(sub, &info);
                    groups.push((title, ids, sub, false));
                }
            }
        }
    }
    for (id, label, enabled) in items {
        let parent = if let Some((title, _, sub, inserted)) =
            groups.iter_mut().find(|(_, ids, _, _)| ids.contains(id))
        {
            if !*inserted {
                AppendMenuW(m, MF_POPUP, *sub as usize, wide(title).as_ptr());
                *inserted = true;
            }
            *sub
        } else {
            m
        };
        if *id == 0 {
            AppendMenuW(m, MF_SEPARATOR, 0, ptr::null());
        } else {
            AppendMenuW(
                parent,
                if *enabled { MF_STRING } else { MF_GRAYED },
                *id,
                wide(label).as_ptr(),
            );
            let info = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as _,
                fMask: MIIM_FTYPE | MIIM_DATA,
                fType: MFT_OWNERDRAW,
                dwItemData: MENU_TAG,
                ..zeroed()
            };
            SetMenuItemInfoW(parent, *id as u32, 0, &info);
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
    DeleteObject(background);
    result as usize
}
