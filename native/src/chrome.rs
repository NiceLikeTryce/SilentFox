use native_windows_gui as nwg;
use std::{mem::zeroed, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*, GdiPlus::*},
    UI::{
        Controls::{
            SetWindowTheme, DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_DISABLED, ODS_FOCUS,
            ODS_SELECTED, ODT_MENU,
        },
        Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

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
        SetWindowSubclass(h, Some(hover_button), 1, 0);
    }
    Result::Ok(b)
}
unsafe extern "system" fn hover_button(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    tracking: usize,
) -> LRESULT {
    match message {
        WM_MOUSEMOVE if tracking == 0 => {
            let mut event = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as _,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            if TrackMouseEvent(&mut event) != 0 {
                SetWindowSubclass(hwnd, Some(hover_button), id, 1);
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            if w & 1 == 0 {
                return 0;
            }
        }
        WM_MOUSEMOVE if w & 1 == 0 => return 0,
        0x02A3 => {
            // WM_MOUSELEAVE
            SetWindowSubclass(hwnd, Some(hover_button), id, 0);
            InvalidateRect(hwnd, ptr::null(), 0);
        }
        WM_ERASEBKGND => return 1,
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(hover_button), id);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, message, w, l)
}
pub fn style_window(window: &nwg::Window, address: &nwg::TextInput) {
    unsafe {
        let h = window.handle.hwnd().unwrap() as isize;
        let on = 1i32;
        DwmSetWindowAttribute(h, 20, &on as *const _ as _, 4);
        // Cove draws its own frame. Keep DWM's non-client theme off this window.
        DwmSetWindowAttribute(h, 2, &on as *const _ as _, 4); // DWMNCRP_DISABLED
        SetWindowLongW(
            h,
            GWL_STYLE,
            (GetWindowLongW(h, GWL_STYLE) & !(WS_CAPTION as i32)) | WS_CLIPCHILDREN as i32,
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
    }
    style_edit(address, 10);
}
pub fn style_edit(edit: &nwg::TextInput, margin: usize) {
    unsafe {
        let addr = edit.handle.hwnd().unwrap() as isize;
        let unthemed = [0u16];
        let _ = SetWindowTheme(addr, unthemed.as_ptr(), unthemed.as_ptr());
        SetWindowLongW(
            addr,
            GWL_EXSTYLE,
            GetWindowLongW(addr, GWL_EXSTYLE)
                & !((WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_WINDOWEDGE) as i32),
        );
        SetWindowLongW(
            addr,
            GWL_STYLE,
            GetWindowLongW(addr, GWL_STYLE) & !(WS_BORDER as i32),
        );
        SetWindowSubclass(addr, Some(flat_edit), 2, 0);
        SetWindowPos(
            addr,
            0,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
        SendMessageW(addr, 0x00d3, 3, (margin | (margin << 16)) as _); // EM_SETMARGINS
    }
}
pub fn edit_background() -> u32 {
    white_text_background(crate::theme::current().field)
}
pub fn round_search_edit(edit: &nwg::TextInput) {
    unsafe {
        let hwnd = edit.handle.hwnd().unwrap() as isize;
        let mut rect: RECT = zeroed();
        GetWindowRect(hwnd, &mut rect);
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return;
        }
        let mut current: RECT = zeroed();
        if GetWindowRgnBox(hwnd, &mut current) != 0
            && current.right == width
            && current.bottom == height
        {
            return;
        }
        let radius = width.min(height);
        let region = CreateRoundRectRgn(0, 0, width, height, radius, radius);
        if region != 0 && SetWindowRgn(hwnd, region, 1) == 0 {
            DeleteObject(region);
        }
    }
}
fn white_text_background(color: u32) -> u32 {
    let channel = |shift: u32| {
        let srgb = ((color >> shift) & 255) as f32 / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = channel(0) * 0.2126 + channel(8) * 0.7152 + channel(16) * 0.0722;
    if luminance <= 0.179 {
        return color;
    }
    // Keep the theme's hue while reserving enough contrast for white text.
    let darken = (100.0 * (1.0 - (0.179 / luminance).powf(1.0 / 2.4)) + 2.0).ceil() as u32;
    crate::theme::mix(color, 0, darken)
}
unsafe fn centered_edit_client(hwnd: HWND, area: &mut RECT) {
    let dc = GetDC(hwnd);
    if dc == 0 {
        return;
    }
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
    let old = if font != 0 { SelectObject(dc, font) } else { 0 };
    let mut metrics: TEXTMETRICW = zeroed();
    if GetTextMetricsW(dc, &mut metrics) != 0 {
        let extra = (area.bottom - area.top - metrics.tmHeight).max(0);
        let top = (extra + 1) / 2;
        area.top += top;
        area.bottom -= extra - top;
    }
    if old != 0 {
        SelectObject(dc, old);
    }
    ReleaseDC(hwnd, dc);
}
unsafe fn edit_margins(hwnd: HWND) {
    let dc = GetWindowDC(hwnd);
    if dc == 0 {
        return;
    }
    let mut outer: RECT = zeroed();
    let mut inner: RECT = zeroed();
    GetWindowRect(hwnd, &mut outer);
    GetClientRect(hwnd, &mut inner);
    MapWindowPoints(hwnd, 0, (&mut inner as *mut RECT).cast(), 2);
    ExcludeClipRect(
        dc,
        inner.left - outer.left,
        inner.top - outer.top,
        inner.right - outer.left,
        inner.bottom - outer.top,
    );
    fill(
        dc,
        &RECT {
            left: 0,
            top: 0,
            right: outer.right - outer.left,
            bottom: outer.bottom - outer.top,
        },
        edit_background(),
    );
    ReleaseDC(hwnd, dc);
}
unsafe fn print_edit(hwnd: HWND, dc: HDC, flags: LPARAM) {
    let saved = SaveDC(dc);
    let region = CreateRectRgn(0, 0, 0, 0);
    if region != 0 {
        if GetWindowRgn(hwnd, region) != 0 {
            let mut offset: POINT = zeroed();
            GetViewportOrgEx(dc, &mut offset);
            OffsetRgn(region, offset.x, offset.y);
            ExtSelectClipRgn(dc, region, RGN_AND);
        }
        DeleteObject(region);
    }
    let mut bounds: RECT = zeroed();
    GetWindowRect(hwnd, &mut bounds);
    let outer = RECT {
        left: 0,
        top: 0,
        right: bounds.right - bounds.left,
        bottom: bounds.bottom - bounds.top,
    };
    fill(dc, &outer, edit_background());
    let mut client: POINT = zeroed();
    ClientToScreen(hwnd, &mut client);
    OffsetViewportOrgEx(
        dc,
        client.x - bounds.left,
        client.y - bounds.top,
        ptr::null_mut(),
    );
    SendMessageW(hwnd, WM_PRINTCLIENT, dc as usize, flags);
    RestoreDC(dc, saved);
}
unsafe fn draw_unfocused_edit(hwnd: HWND, message: u32, w: WPARAM) -> bool {
    if windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() == hwnd {
        return false;
    }
    let length = GetWindowTextLengthW(hwnd).clamp(0, 8192);
    let mut text = vec![
        0u16;
        if length == 0 {
            256
        } else {
            length as usize + 1
        }
    ];
    if length == 0 {
        SendMessageW(
            hwnd,
            windows_sys::Win32::UI::Controls::EM_GETCUEBANNER,
            text.as_mut_ptr() as _,
            text.len() as _,
        );
    } else {
        GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32);
    }
    let mut paint = zeroed();
    let dc = if message == WM_PAINT {
        BeginPaint(hwnd, &mut paint)
    } else {
        w as isize
    };
    if dc == 0 {
        return false;
    }
    let mut rect: RECT = zeroed();
    GetClientRect(hwnd, &mut rect);
    fill(dc, &rect, edit_background());
    let mut formatting = rect;
    SendMessageW(hwnd, 0x00b2, 0, (&mut formatting as *mut RECT) as _); // EM_GETRECT
    rect.left = formatting.left;
    rect.right = formatting.right;
    let saved = SaveDC(dc);
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
    if font != 0 {
        SelectObject(dc, font);
    }
    SetTextColor(dc, 0x00ffffff);
    SetBkMode(dc, TRANSPARENT as i32);
    DrawTextW(
        dc,
        text.as_ptr(),
        -1,
        &mut rect,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    RestoreDC(dc, saved);
    if message == WM_PAINT {
        EndPaint(hwnd, &paint);
    }
    true
}
unsafe extern "system" fn flat_edit(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match message {
        WM_CHAR if w == 1 => {
            SendMessageW(hwnd, 0x00b1, 0, -1); // EM_SETSEL
            0
        }
        WM_NCCALCSIZE if l != 0 => {
            // Both forms of WM_NCCALCSIZE start with the proposed client RECT.
            centered_edit_client(hwnd, &mut *(l as *mut RECT));
            0
        }
        WM_NCPAINT => {
            edit_margins(hwnd);
            0
        }
        WM_PRINT if w != 0 => {
            print_edit(hwnd, w as isize, l);
            0
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let result = DefSubclassProc(hwnd, message, w, l);
            edit_margins(hwnd);
            InvalidateRect(hwnd, ptr::null(), 0);
            result
        }
        WM_NCHITTEST => HTCLIENT as isize,
        WM_PAINT | WM_PRINTCLIENT if draw_unfocused_edit(hwnd, message, w) => 0,
        WM_SETFONT => {
            let result = DefSubclassProc(hwnd, message, w, l);
            SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
            result
        }
        WM_ERASEBKGND => {
            let mut area: RECT = zeroed();
            GetClientRect(hwnd, &mut area);
            fill(w as isize, &area, edit_background());
            1
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(flat_edit), id);
            DefSubclassProc(hwnd, message, w, l)
        }
        _ => DefSubclassProc(hwnd, message, w, l),
    }
}
pub enum Face<'a> {
    Preference(&'a str),
    Category(&'a str, bool),
    AddonCategory(&'a str, bool),
    Tile(&'a str, Option<&'a crate::home_page::Bitmap>),
    Action(&'a str),
    Tab(&'a str, bool),
    Glyph(&'a str),
    NewTab,
    CloseTab,
    Bookmark(&'a str),
    FieldGlyph(&'a str),
    Caption(&'a str, bool),
    More,
    CenteredAction(&'a str),
}
pub unsafe fn fill(dc: HDC, r: &RECT, color: u32) {
    let b = CreateSolidBrush(color);
    FillRect(dc, r, b);
    DeleteObject(b);
}
pub unsafe fn draw_switch(item: &DRAWITEMSTRUCT, position: f32) {
    let dc = item.hDC;
    let palette = crate::theme::current();
    let saved = SaveDC(dc);
    let r = item.rcItem;
    fill(
        dc,
        &r,
        crate::theme::mix(palette.panel, palette.panel_ink, 8),
    );
    let height = (r.bottom - r.top) * 5 / 8;
    let width = height * 2;
    let left = (r.right + r.left - width) / 2;
    let top = (r.top + r.bottom - height) / 2;
    let track = crate::theme::mix(
        0x00706864,
        palette.accent,
        (position * 100.0).round() as u32,
    );
    let x = left + ((width - height) as f32 * position).round() as i32;
    capsule(dc, left, top, width, height, track);
    let pad = (height / 8).max(2);
    capsule(
        dc,
        x + pad,
        top + pad,
        height - 2 * pad,
        height - 2 * pad,
        0x00f6f4f2,
    );
    RestoreDC(dc, saved);
}
pub unsafe fn capsule(dc: HDC, x: i32, y: i32, width: i32, height: i32, color: u32) {
    let mut graphics = ptr::null_mut();
    if GdipCreateFromHDC(dc, &mut graphics) != 0 {
        return;
    }
    GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
    let argb = 0xff000000 | (color & 255) << 16 | color & 0xff00 | color >> 16;
    let mut brush = ptr::null_mut();
    if GdipCreateSolidFill(argb, &mut brush) == 0 {
        if width <= height {
            GdipFillEllipseI(graphics, brush, x, y, width, height);
        } else {
            let mut path = ptr::null_mut();
            if GdipCreatePath(FillModeWinding, &mut path) == 0 {
                GdipAddPathArcI(path, x, y, height, height, 90., 180.);
                GdipAddPathArcI(path, x + width - height, y, height, height, 270., 180.);
                GdipClosePathFigure(path);
                GdipFillPath(graphics, brush, path);
                GdipDeletePath(path);
            }
        }
        GdipDeleteBrush(brush);
    }
    GdipDeleteGraphics(graphics);
}
pub unsafe fn draw(item: &DRAWITEMSTRUCT, face: Face<'_>) {
    if matches!(face, Face::Tab(..) | Face::CloseTab | Face::NewTab) {
        let rect = item.rcItem;
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let buffer = CreateCompatibleDC(item.hDC);
        let bitmap = CreateCompatibleBitmap(item.hDC, width, height);
        if buffer != 0 && bitmap != 0 {
            let old = SelectObject(buffer, bitmap);
            if old != 0 {
                let mut copy = *item;
                copy.hDC = buffer;
                copy.rcItem = RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                };
                draw_button(&copy, face);
                BitBlt(
                    item.hDC, rect.left, rect.top, width, height, buffer, 0, 0, SRCCOPY,
                );
                SelectObject(buffer, old);
                DeleteObject(bitmap);
                DeleteDC(buffer);
                return;
            }
        }
        if bitmap != 0 {
            DeleteObject(bitmap);
        }
        if buffer != 0 {
            DeleteDC(buffer);
        }
    }
    draw_button(item, face);
}
unsafe fn draw_button(item: &DRAWITEMSTRUCT, face: Face<'_>) {
    let dc = item.hDC;
    let palette = crate::theme::current();
    let saved = SaveDC(dc);
    let r = item.rcItem;
    let strip = matches!(
        face,
        Face::Tab(..) | Face::NewTab | Face::CloseTab | Face::Caption(..)
    );
    let closing = matches!(face, Face::CloseTab);
    let base = if matches!(face, Face::More) {
        crate::theme::mix(palette.panel, palette.panel_ink, 8)
    } else if matches!(face, Face::Category(..) | Face::AddonCategory(..)) {
        crate::theme::mix(palette.panel, palette.panel_ink, 5)
    } else if matches!(
        face,
        Face::Action(_) | Face::Tile(..) | Face::Preference(_) | Face::CenteredAction(_)
    ) {
        palette.panel
    } else if strip {
        if GetForegroundWindow() == GetAncestor(item.hwndItem, GA_ROOT) {
            palette.frame
        } else {
            palette.inactive
        }
    } else if matches!(face, Face::FieldGlyph(_)) {
        edit_background()
    } else {
        palette.toolbar
    };
    fill(dc, &r, base);
    let artwork = (strip || matches!(face, Face::Glyph(_) | Face::Bookmark(_)))
        && crate::theme::paint_header(dc, item.hwndItem, r);
    let (text, label, selected) = match face {
        Face::Tab(s, a) => (s, true, a),
        Face::Action(s) | Face::CenteredAction(s) => (s, true, true),
        Face::Preference(s) => (s, true, false),
        Face::Category(s, active) | Face::AddonCategory(s, active) => (s, true, active),
        Face::Tile(s, _) => (s, true, false),
        Face::Glyph(s) | Face::FieldGlyph(s) => (s, false, false),
        Face::NewTab => ("+", false, false),
        Face::CloseTab => ("×", false, true),
        Face::Bookmark(s) => (s, true, false),
        Face::Caption(s, _) => (s, false, false),
        Face::More => ("", false, false),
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
    if matches!(face, Face::More) {
        let x = (r.left + r.right) / 2 - 1;
        let y = (r.top + r.bottom) / 2 - 1;
        for offset in [-5, 0, 5] {
            capsule(
                dc,
                x,
                y + offset,
                3,
                3,
                if hover {
                    palette.accent
                } else {
                    palette.panel_ink
                },
            );
        }
        RestoreDC(dc, saved);
        return;
    }
    if let Face::Caption(glyph, close) = face {
        let pressed = item.itemState & ODS_SELECTED != 0;
        let shade = match (close, pressed, hover) {
            (true, true, _) => 0x001122a9,
            (true, _, true) => 0x001623e8,
            (_, true, _) => crate::theme::mix(base, palette.tab_ink, 30),
            (_, _, true) => crate::theme::mix(base, palette.tab_ink, 17),
            _ => base,
        };
        if !artwork || pressed || hover {
            let shade = if pressed || hover {
                white_text_background(shade)
            } else {
                shade
            };
            fill(dc, &r, shade);
        }
        let ink = if pressed || hover {
            0x00ffffff
        } else {
            palette.tab_ink
        };
        if close && crate::icons::Icon::CloseWindow.paint(dc, r, ink) {
            RestoreDC(dc, saved);
            return;
        }
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, ink);
        let font = CreateFontW(
            if close { -17 } else { -15 },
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
        DrawTextW(
            dc,
            wide(glyph).as_ptr(),
            -1,
            &mut r.clone(),
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        RestoreDC(dc, saved);
        DeleteObject(font);
        return;
    }
    let shade = if item.itemState & ODS_SELECTED != 0 {
        0x003b3028
    } else if selected {
        palette.selected
    } else if hover || (!matches!(face, Face::Category(..)) && item.itemState & ODS_FOCUS != 0) {
        crate::theme::mix(base, palette.ink, 17)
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
    let radius = if matches!(face, Face::Tile(..)) {
        12
    } else {
        24
    };
    let interacted = hover || item.itemState & (ODS_SELECTED | ODS_FOCUS) != 0;
    if matches!(face, Face::NewTab) {
        if interacted {
            let diameter = 24;
            capsule(
                dc,
                (r.left + r.right - diameter) / 2,
                (r.top + r.bottom - diameter) / 2,
                diameter,
                diameter,
                shade,
            );
        }
    } else if !artwork || selected || interacted {
        if matches!(face, Face::Tab(..) | Face::CloseTab) {
            let height = r.bottom - r.top - 4;
            if selected {
                let border = crate::theme::mix(palette.selected, palette.selected_ink, 21);
                capsule(dc, left, r.top + 2, right - left, height, border);
                capsule(dc, left + 1, r.top + 3, right - left - 2, height - 2, shade);
            } else {
                capsule(dc, left, r.top + 2, right - left, height, shade);
            }
        } else {
            RoundRect(dc, left, r.top + 1, right, r.bottom - 1, radius, radius);
        }
    }
    let font = CreateFontW(
        if matches!(face, Face::AddonCategory(..)) {
            -16
        } else if matches!(face, Face::Category(..)) {
            -15
        } else if matches!(face, Face::CenteredAction(_)) {
            -14
        } else if label {
            -13
        } else {
            -19
        },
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
    let ink = if selected && strip {
        palette.selected_ink
    } else if strip {
        palette.tab_ink
    } else if matches!(face, Face::FieldGlyph(_)) {
        if edit_background() == palette.field {
            palette.field_ink
        } else {
            0x00ffffff
        }
    } else if matches!(
        face,
        Face::Category(..) | Face::AddonCategory(..) | Face::Preference(_) | Face::Tile(..)
    ) {
        palette.panel_ink
    } else {
        palette.ink
    };
    let mut ink = if disabled {
        crate::theme::mix(base, ink, 44)
    } else {
        ink
    };
    if closing && (hover || item.itemState & ODS_SELECTED != 0) {
        let side = (r.right - r.left - 7).clamp(12, 22);
        let x = (r.left + r.right - side) / 2 - 3;
        let y = (r.top + r.bottom - side) / 2 + 1;
        let highlight = crate::theme::mix(palette.selected, palette.selected_ink, 35);
        capsule(dc, x, y, side, side, white_text_background(highlight));
        ink = 0x00ffffff;
    }
    SetTextColor(dc, ink);
    let mut content = r;
    use crate::icons::Icon;
    let icon = match face {
        Face::Glyph("←") => Some(Icon::Back),
        Face::Glyph("→") => Some(Icon::Forward),
        Face::FieldGlyph("→") => Some(Icon::Forward),
        Face::Glyph("↻") => Some(Icon::Reload),
        Face::Glyph("⌂") => Some(Icon::Home),
        Face::Glyph("⊞") => Some(Icon::Extensions),
        Face::FieldGlyph("★") => Some(Icon::Saved),
        Face::FieldGlyph("☆") => Some(Icon::Star),
        Face::CloseTab => Some(Icon::Close),
        Face::Bookmark("▱  Bookmarks") => Some(Icon::Folder),
        _ => None,
    };
    let drawn = icon.is_some_and(|shape| {
        let mut bounds = r;
        if shape == Icon::Close {
            OffsetRect(&mut bounds, -3, 1);
        }
        shape.paint(dc, bounds, ink)
    });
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
            let surface = CreateSolidBrush(crate::theme::mix(
                palette.panel,
                palette.panel_ink,
                if hover { 20 } else { 12 },
            ));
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
            SetTextColor(dc, palette.panel_ink);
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
    if let Face::Tile(name, icon) = face {
        let side = ((r.bottom - r.top) * 3 / 5).min(r.right - r.left - 6);
        let mid = (r.left + r.right) / 2;
        let mut badge = RECT {
            left: mid - side / 2,
            right: mid + (side + 1) / 2,
            top: r.top + 3,
            bottom: r.top + 3 + side,
        };
        let tile_brush = CreateSolidBrush(crate::theme::mix(palette.panel, palette.panel_ink, 14));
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
        let mut picture = badge;
        InflateRect(&mut picture, -6, -6);
        let pictured = if name == "Add shortcut" {
            Icon::Plus.paint(dc, badge, ink)
        } else {
            icon.is_some_and(|image| image.paint(dc, picture, false))
        };
        if !pictured {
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
        }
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
        SetTextColor(dc, palette.panel_ink);
    }
    let left_aligned = label && !matches!(face, Face::Tile(..) | Face::CenteredAction(_));
    if left_aligned {
        content.left += if drawn { 29 } else { 11 };
        content.right -= 7;
    }
    let align = if left_aligned { DT_LEFT } else { DT_CENTER };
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
    let palette = crate::theme::current();
    fill(
        item.hDC,
        &item.rcItem,
        crate::theme::mix(
            palette.panel,
            palette.panel_ink,
            if selected { 17 } else { 8 },
        ),
    );
    SetBkMode(item.hDC, TRANSPARENT as i32);
    SetTextColor(
        item.hDC,
        if item.itemState & ODS_DISABLED != 0 {
            crate::theme::mix(palette.panel, palette.panel_ink, 50)
        } else {
            palette.panel_ink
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
    let palette = crate::theme::current();
    let background = CreateSolidBrush(crate::theme::mix(palette.panel, palette.panel_ink, 8));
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
            ("Extensions", &[3, 5, 6][..]),
            ("Zoom", &[12, 13, 14][..]),
            ("More tools", &[4, 20, 21, 26][..]),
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
