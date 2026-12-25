use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    rc::Rc,
    sync::Once,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush, DeleteDC,
        DeleteObject, DrawTextW, Ellipse, FillRect, GdiFlush, GetDC, LineTo, MoveToEx, ReleaseDC,
        RoundRect, SelectObject, SetBkMode, SetTextColor, ValidateRect, AC_SRC_ALPHA, AC_SRC_OVER,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS,
        DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, FW_NORMAL, FW_SEMIBOLD,
        PS_SOLID, TRANSPARENT,
    },
    UI::{
        Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW,
            GetWindowRect, RegisterClassExW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
            UpdateLayeredWindow, GWLP_USERDATA, SW_SHOW, ULW_ALPHA, WA_INACTIVE, WM_ACTIVATE,
            WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY,
            WM_PAINT, WNDCLASSEXW, WS_CLIPCHILDREN, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
};

use crate::{
    engine::{Event, Events},
    home_page::Bitmap,
    theme,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const POPUP_WIDTH: i32 = 344;
const HEADER_HEIGHT: i32 = 44;
const ROW_HEIGHT: i32 = 66;
const FOOTER_HEIGHT: i32 = 48;
const MAX_VISIBLE_ROWS: usize = 6;
const SUBMENU_WIDTH: i32 = 198;
const SUBMENU_ITEM_H: i32 = 34;
const SUBMENU_SEP_H: i32 = 9;
const SUBMENU_PAD_Y: i32 = 6;

#[derive(Clone)]
pub enum ExtPopupAction {
    Open(String, RECT),
    OpenUrl(String),
    PinToggle(String),
    MoveUp(String),
    MoveDown(String),
    ManageOne(String),
    Remove(String),
    Report(String),
    ManageAll,
}

#[derive(Clone)]
pub struct ExtPopupItem {
    pub key: String,
    pub name: String,
    pub site_caption: String,
    pub pinned: bool,
    pub can_pin: bool,
    pub can_move_up: bool,
    pub can_move_down: bool,
    pub can_remove: bool,
    pub icon: Option<Bitmap>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowHover {
    Main,
    Dots,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn clamp_pos(anchor: RECT, bounds: RECT, width: i32, height: i32, align_right: bool) -> (i32, i32) {
    let min_x = bounds.left + 8;
    let max_x = (bounds.right - width - 8).max(min_x);
    let desired_x = if align_right {
        anchor.right - width
    } else {
        anchor.left
    };
    let x = desired_x.clamp(min_x, max_x);
    let min_y = bounds.top + 8;
    let max_y = (bounds.bottom - height - 8).max(min_y);
    let y = if anchor.bottom + 4 + height <= bounds.bottom - 8 {
        anchor.bottom + 4
    } else {
        (anchor.top - height - 4).clamp(min_y, max_y)
    };
    (x, y)
}

struct LayeredSurface {
    mem_dc: isize,
    dib: isize,
    old_bmp: isize,
    bits_ptr: *mut u8,
    width: i32,
    height: i32,
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            if self.mem_dc != 0 {
                if self.old_bmp != 0 {
                    SelectObject(self.mem_dc, self.old_bmp);
                }
                DeleteDC(self.mem_dc);
            }
            if self.dib != 0 {
                DeleteObject(self.dib);
            }
        }
    }
}

struct CornerMask {
    radius_bits: u32,
    r_int: i32,
    alpha: Vec<u8>,
}

impl CornerMask {
    fn build(radius: f32, r_int: i32) -> Self {
        let side = r_int.max(0) as usize;
        let mut alpha = Vec::with_capacity(side * side);
        for dy_i in 0..r_int {
            let dy = (dy_i as f32 + 0.5) - radius;
            for dx_i in 0..r_int {
                let dx = (dx_i as f32 + 0.5) - radius;
                let cov = (radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                alpha.push((cov * 255.0).round() as u8);
            }
        }
        Self {
            radius_bits: radius.to_bits(),
            r_int,
            alpha,
        }
    }
}

struct PopupFonts {
    header: isize,
    title: isize,
    sub: isize,
}

impl Drop for PopupFonts {
    fn drop(&mut self) {
        unsafe {
            for font in [self.header, self.title, self.sub] {
                if font != 0 {
                    DeleteObject(font);
                }
            }
        }
    }
}

thread_local! {
    static LAYERED_SURFACE: RefCell<Option<LayeredSurface>> = const { RefCell::new(None) };
    static CORNER_MASK: RefCell<Option<CornerMask>> = const { RefCell::new(None) };
    static POPUP_FONTS: RefCell<Option<PopupFonts>> = const { RefCell::new(None) };
}

pub fn clear_popup_cache() {
    LAYERED_SURFACE.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut() {
            slot.take();
        }
    });
    CORNER_MASK.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut() {
            slot.take();
        }
    });
    POPUP_FONTS.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut() {
            slot.take();
        }
    });
}

unsafe fn cached_fonts() -> (isize, isize, isize) {
    POPUP_FONTS.with(|cell| {
        let mut slot = cell.borrow_mut();
        let fonts = slot.get_or_insert_with(|| PopupFonts {
            header: make_font(-14, true),
            title: make_font(-14, false),
            sub: make_font(-12, false),
        });
        (fonts.header, fonts.title, fonts.sub)
    })
}

unsafe fn render_layered(
    hwnd: HWND,
    width: i32,
    height: i32,
    radius: f32,
    border: u32,
    draw: impl FnOnce(isize, RECT),
) {
    if hwnd == 0 || width <= 0 || height <= 0 {
        return;
    }
    let screen_dc = GetDC(0);
    if screen_dc == 0 {
        return;
    }
    LAYERED_SURFACE.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            ReleaseDC(0, screen_dc);
            return;
        };
        let need_alloc = slot
            .as_ref()
            .is_none_or(|s| s.width != width || s.height != height);
        if need_alloc {
            slot.take();
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc == 0 {
                ReleaseDC(0, screen_dc);
                return;
            }
            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..zeroed()
            };
            let mut bits_ptr = std::ptr::null_mut();
            let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, 0, 0);
            if dib == 0 || bits_ptr.is_null() {
                if dib != 0 {
                    DeleteObject(dib);
                }
                DeleteDC(mem_dc);
                ReleaseDC(0, screen_dc);
                return;
            }
            let old_bmp = SelectObject(mem_dc, dib);
            *slot = Some(LayeredSurface {
                mem_dc,
                dib,
                old_bmp,
                bits_ptr: bits_ptr.cast(),
                width,
                height,
            });
        }
        let Some(surf) = slot.as_ref() else {
            ReleaseDC(0, screen_dc);
            return;
        };
        let r = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        draw(surf.mem_dc, r);
        // Smooth anti-aliased border sitting cleanly on the exact rounded edge
        crate::chrome::rounded_stroke(
            surf.mem_dc,
            (
                0.5,
                0.5,
                (width - 1).max(1) as f32,
                (height - 1).max(1) as f32,
            ),
            (radius * 2.0 - 1.0).max(1.0),
            1.0,
            border,
            255,
        );
        GdiFlush();

        // Apply cached analytical anti-aliased rounded-corner alpha mask
        let total = (width as usize) * (height as usize);
        let pixels_u32 = std::slice::from_raw_parts_mut(surf.bits_ptr as *mut u32, total);
        let r_int = (radius.ceil() as i32 + 1).min(width / 2).min(height / 2);
        let r_usize = r_int as usize;
        let w_usize = width as usize;
        let h_usize = height as usize;

        CORNER_MASK.with(|mask_cell| {
            let mut mask_slot = mask_cell.borrow_mut();
            if mask_slot
                .as_ref()
                .is_none_or(|m| m.radius_bits != radius.to_bits() || m.r_int != r_int)
            {
                *mask_slot = Some(CornerMask::build(radius, r_int));
            }
            let mask = &mask_slot.as_ref().unwrap().alpha;

            // Fast interior horizontal band (full opaque alpha in one word op per pixel)
            let mid_start = r_usize * w_usize;
            let mid_end = (h_usize - r_usize) * w_usize;
            for px in &mut pixels_u32[mid_start..mid_end] {
                *px |= 0xFF00_0000;
            }

            let apply_corner_px = |px: &mut u32, a: u8| {
                if a == 255 {
                    *px |= 0xFF00_0000;
                } else if a == 0 {
                    *px = 0;
                } else {
                    let au = u32::from(a);
                    let b = ((*px & 0xFF) * au + 127) / 255;
                    let g = (((*px >> 8) & 0xFF) * au + 127) / 255;
                    let r_ch = (((*px >> 16) & 0xFF) * au + 127) / 255;
                    *px = b | (g << 8) | (r_ch << 16) | (au << 24);
                }
            };

            for dy in 0..r_usize {
                let top_row = dy * w_usize;
                let bot_row = (h_usize - 1 - dy) * w_usize;
                for px in &mut pixels_u32[top_row + r_usize..top_row + w_usize - r_usize] {
                    *px |= 0xFF00_0000;
                }
                for px in &mut pixels_u32[bot_row + r_usize..bot_row + w_usize - r_usize] {
                    *px |= 0xFF00_0000;
                }
                let mask_row = dy * r_usize;
                for dx in 0..r_usize {
                    let a = mask[mask_row + dx];
                    apply_corner_px(&mut pixels_u32[top_row + dx], a);
                    apply_corner_px(&mut pixels_u32[top_row + w_usize - 1 - dx], a);
                    apply_corner_px(&mut pixels_u32[bot_row + dx], a);
                    apply_corner_px(&mut pixels_u32[bot_row + w_usize - 1 - dx], a);
                }
            }
        });

        let size = SIZE {
            cx: width,
            cy: height,
        };
        let src_pt = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            hwnd,
            screen_dc,
            std::ptr::null(),
            &size,
            surf.mem_dc,
            &src_pt,
            0,
            &blend,
            ULW_ALPHA,
        );
        ReleaseDC(0, screen_dc);
    });
}

unsafe fn make_font(height: i32, bold: bool) -> isize {
    CreateFontW(
        height,
        0,
        0,
        0,
        if bold { FW_SEMIBOLD } else { FW_NORMAL } as i32,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        wide("Segoe UI").as_ptr(),
    )
}

pub struct ExtensionsPopup {
    items: RefCell<Vec<ExtPopupItem>>,
    popup: Cell<HWND>,
    submenu: Cell<HWND>,
    owner: Cell<HWND>,
    anchor: Cell<RECT>,
    hover_row: Cell<Option<(usize, RowHover)>>,
    hover_footer: Cell<bool>,
    submenu_row: Cell<Option<usize>>,
    scroll: Cell<usize>,
    closed_at: Cell<Option<Instant>>,
    events: RefCell<Option<Events>>,
}

impl ExtensionsPopup {
    pub fn new() -> Self {
        Self {
            items: RefCell::new(Vec::new()),
            popup: Cell::new(0),
            submenu: Cell::new(0),
            owner: Cell::new(0),
            anchor: Cell::new(unsafe { zeroed() }),
            hover_row: Cell::new(None),
            hover_footer: Cell::new(false),
            submenu_row: Cell::new(None),
            scroll: Cell::new(0),
            closed_at: Cell::new(None),
            events: RefCell::new(None),
        }
    }

    pub fn set_events(&self, events: Events) {
        self.events.replace(Some(events));
    }

    pub fn is_open(&self) -> bool {
        self.popup.get() != 0
    }

    pub fn hide(&self) {
        self.hide_submenu();
        let hwnd = self.popup.replace(0);
        self.submenu_row.set(None);
        if hwnd != 0 {
            self.closed_at.set(Some(Instant::now()));
            unsafe {
                DestroyWindow(hwnd);
            }
        }
    }

    fn hide_submenu(&self) {
        let sub = self.submenu.replace(0);
        self.submenu_row.set(None);
        if sub != 0 {
            unsafe {
                DestroyWindow(sub);
            }
        }
        let main_hwnd = self.popup.get();
        if main_hwnd != 0 {
            unsafe {
                self.paint(main_hwnd);
            }
        }
    }

    fn post(&self, action: ExtPopupAction) {
        if let Some(events) = self.events.borrow().as_ref() {
            events.post(Event::ExtensionPopup(action));
        }
    }

    pub fn toggle(self: &Rc<Self>, owner: HWND, anchor: RECT, items: Vec<ExtPopupItem>) {
        if self.is_open() {
            self.hide();
            return;
        }
        if self
            .closed_at
            .get()
            .is_some_and(|at| at.elapsed() < Duration::from_millis(220))
        {
            self.closed_at.set(None);
            return;
        }
        self.items.replace(items);
        self.owner.set(owner);
        self.anchor.set(anchor);
        self.hover_row.set(None);
        self.hover_footer.set(false);
        self.submenu_row.set(None);
        self.scroll.set(0);

        let count = self.items.borrow().len();
        let body_h = if count == 0 {
            58
        } else {
            count.min(MAX_VISIBLE_ROWS) as i32 * ROW_HEIGHT + 12
        };
        let total_h = HEADER_HEIGHT + body_h + FOOTER_HEIGHT;

        unsafe {
            let mut owner_rect: RECT = zeroed();
            let (x, y) = if GetWindowRect(owner, &mut owner_rect) != 0 {
                clamp_pos(anchor, owner_rect, POPUP_WIDTH, total_h, true)
            } else {
                (anchor.right - POPUP_WIDTH, anchor.bottom + 4)
            };
            let state = Rc::into_raw(self.clone()) as isize;
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                popup_class(),
                [0u16].as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                x,
                y,
                POPUP_WIDTH,
                total_h,
                owner,
                0,
                0,
                state as _,
            );
            if hwnd == 0 {
                let _ = Rc::from_raw(state as *const Self);
                return;
            }
            self.popup.set(hwnd);
            self.paint(hwnd);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }

    fn open_row_submenu(self: &Rc<Self>, row_idx: usize) {
        let item = {
            let items = self.items.borrow();
            match items.get(row_idx) {
                Some(it) => it.clone(),
                None => return,
            }
        };
        if self.submenu_row.get() == Some(row_idx) && self.submenu.get() != 0 {
            self.hide_submenu();
            return;
        }
        self.hide_submenu();
        let main_hwnd = self.popup.get();
        if main_hwnd == 0 {
            return;
        }
        let scroll = self.scroll.get();
        if row_idx < scroll {
            return;
        }
        let vis = (row_idx - scroll) as i32;
        let row_top = HEADER_HEIGHT + 6 + vis * ROW_HEIGHT;
        let mut main_rect: RECT = unsafe { zeroed() };
        unsafe {
            GetWindowRect(main_hwnd, &mut main_rect);
        }
        let dots_anchor = RECT {
            left: main_rect.left + POPUP_WIDTH - 44,
            top: main_rect.top + row_top + (ROW_HEIGHT - 32) / 2,
            right: main_rect.left + POPUP_WIDTH - 12,
            bottom: main_rect.top + row_top + (ROW_HEIGHT + 32) / 2,
        };
        self.submenu_row.set(Some(row_idx));
        unsafe {
            self.paint(main_hwnd);
        }
        let entries = vec![
            SubmenuEntry::Item {
                id: SubmenuId::PinToggle,
                label: if item.pinned {
                    "Unpin from Toolbar".into()
                } else {
                    "Pin to Toolbar".into()
                },
                enabled: item.pinned || item.can_pin,
            },
            SubmenuEntry::Item {
                id: SubmenuId::MoveUp,
                label: "Move Up".into(),
                enabled: item.can_move_up,
            },
            SubmenuEntry::Item {
                id: SubmenuId::MoveDown,
                label: "Move Down".into(),
                enabled: item.can_move_down,
            },
            SubmenuEntry::Separator,
            SubmenuEntry::Item {
                id: SubmenuId::Manage,
                label: "Manage Extension".into(),
                enabled: true,
            },
            SubmenuEntry::Item {
                id: SubmenuId::Remove,
                label: "Remove Extension".into(),
                enabled: item.can_remove,
            },
            SubmenuEntry::Item {
                id: SubmenuId::Report,
                label: "Report Extension".into(),
                enabled: true,
            },
        ];
        let parent_rc = self.clone();
        let owner = self.owner.get();
        let _ = open_submenu_window(
            main_hwnd,
            owner,
            dots_anchor,
            item.key,
            entries,
            Some(parent_rc),
            self.events.borrow().clone(),
        );
    }

    fn hit_test(&self, pt: POINT, client: RECT) -> (Option<(usize, RowHover)>, bool) {
        let count = self.items.borrow().len();
        let footer_top = client.bottom - FOOTER_HEIGHT;
        if pt.y >= footer_top && pt.y < client.bottom {
            return (None, true);
        }
        if count == 0 || pt.y < HEADER_HEIGHT + 6 || pt.y >= footer_top - 6 {
            return (None, false);
        }
        let rel_y = pt.y - (HEADER_HEIGHT + 6);
        let vis_idx = (rel_y / ROW_HEIGHT) as usize;
        let idx = self.scroll.get() + vis_idx;
        if idx >= count || vis_idx >= MAX_VISIBLE_ROWS {
            return (None, false);
        }
        let dots_left = client.right - 46;
        let part = if pt.x >= dots_left && pt.x <= client.right - 8 {
            RowHover::Dots
        } else {
            RowHover::Main
        };
        (Some((idx, part)), false)
    }

    unsafe fn paint(&self, hwnd: HWND) {
        let mut r: RECT = zeroed();
        GetClientRect(hwnd, &mut r);
        let w = (r.right - r.left).max(1);
        let h = (r.bottom - r.top).max(1);

        let p = theme::current();
        let dark = crate::chrome::relative_luminance(p.panel) < 0.35;
        let bg = if dark {
            theme::mix(p.panel, p.panel_ink, 7)
        } else {
            0x00ff_ffff
        };
        let border = theme::mix(bg, p.panel_ink, 22);
        let sep = theme::mix(bg, p.panel_ink, 14);
        let row_hover = theme::mix(bg, p.panel_ink, 10);
        let dots_hover = theme::mix(bg, p.panel_ink, 18);
        let text_ink = p.panel_ink;
        let muted_ink = theme::mix(bg, p.panel_ink, 66);

        render_layered(hwnd, w, h, 11.0, border, |dc, r| {
            let bg_brush = CreateSolidBrush(bg);
            FillRect(dc, &r, bg_brush);
            DeleteObject(bg_brush);

            SetBkMode(dc, TRANSPARENT as i32);

            // Header: centered "Extensions"
            let (header_font, title_font, sub_font) = cached_fonts();
            let old_font = SelectObject(dc, header_font);
            SetTextColor(dc, text_ink);
            let mut hdr = RECT {
                left: 14,
                top: 2,
                right: r.right - 14,
                bottom: HEADER_HEIGHT,
            };
            let title_w = wide("Extensions");
            DrawTextW(
                dc,
                title_w.as_ptr(),
                -1,
                &mut hdr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Top separator line
            let sep_pen = CreatePen(PS_SOLID, 1, sep);
            let old_sep_pen = SelectObject(dc, sep_pen);
            MoveToEx(dc, 12, HEADER_HEIGHT, std::ptr::null_mut());
            LineTo(dc, r.right - 12, HEADER_HEIGHT);

            let items = self.items.borrow();
            let hover_row = self.hover_row.get();
            let sub_row = self.submenu_row.get();
            let scroll = self.scroll.get();

            if items.is_empty() {
                SelectObject(dc, sub_font);
                SetTextColor(dc, muted_ink);
                let mut empty_r = RECT {
                    left: 18,
                    top: HEADER_HEIGHT + 6,
                    right: r.right - 18,
                    bottom: r.bottom - FOOTER_HEIGHT - 6,
                };
                let msg = wide("All enabled extensions are pinned to the toolbar");
                DrawTextW(
                    dc,
                    msg.as_ptr(),
                    -1,
                    &mut empty_r,
                    DT_CENTER | DT_VCENTER | DT_WORDBREAK | DT_NOPREFIX,
                );
            } else {
                for vis in 0..MAX_VISIBLE_ROWS {
                    let idx = scroll + vis;
                    let Some(item) = items.get(idx) else {
                        break;
                    };
                    let y = HEADER_HEIGHT + 6 + vis as i32 * ROW_HEIGHT;
                    let main_hovered = hover_row == Some((idx, RowHover::Main));
                    let dots_hovered =
                        hover_row == Some((idx, RowHover::Dots)) || sub_row == Some(idx);

                    if main_hovered {
                        let hbrush = CreateSolidBrush(row_hover);
                        let hpen = CreatePen(PS_SOLID, 1, row_hover);
                        let op = SelectObject(dc, hpen);
                        let ob = SelectObject(dc, hbrush);
                        RoundRect(dc, 8, y + 2, r.right - 50, y + ROW_HEIGHT - 2, 10, 10);
                        SelectObject(dc, ob);
                        SelectObject(dc, op);
                        DeleteObject(hpen);
                        DeleteObject(hbrush);
                    }

                    let icon_slot = RECT {
                        left: 18,
                        top: y + (ROW_HEIGHT - 28) / 2,
                        right: 46,
                        bottom: y + (ROW_HEIGHT + 28) / 2,
                    };
                    if let Some(icon) = &item.icon {
                        icon.paint_icon(dc, icon_slot);
                    } else {
                        crate::icons::Icon::Extensions.paint(dc, icon_slot, p.accent);
                    }

                    SelectObject(dc, title_font);
                    SetTextColor(dc, text_ink);
                    let mut name_r = RECT {
                        left: 58,
                        top: y + 10,
                        right: r.right - 56,
                        bottom: y + 30,
                    };
                    let name_w = wide(&item.name);
                    DrawTextW(
                        dc,
                        name_w.as_ptr(),
                        -1,
                        &mut name_r,
                        DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );

                    let subtext = if main_hovered {
                        "Open extension"
                    } else if dots_hovered {
                        "Manage extension"
                    } else {
                        item.site_caption.as_str()
                    };
                    SelectObject(dc, sub_font);
                    SetTextColor(dc, muted_ink);
                    let mut sub_r = RECT {
                        left: 58,
                        top: y + 30,
                        right: r.right - 56,
                        bottom: y + ROW_HEIGHT - 4,
                    };
                    let sub_w = wide(subtext);
                    DrawTextW(
                        dc,
                        sub_w.as_ptr(),
                        -1,
                        &mut sub_r,
                        DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );

                    let cx = r.right - 28;
                    let cy = y + ROW_HEIGHT / 2;
                    if dots_hovered {
                        let cbrush = CreateSolidBrush(dots_hover);
                        let cpen = CreatePen(PS_SOLID, 1, dots_hover);
                        let op = SelectObject(dc, cpen);
                        let ob = SelectObject(dc, cbrush);
                        Ellipse(dc, cx - 16, cy - 16, cx + 16, cy + 16);
                        SelectObject(dc, ob);
                        SelectObject(dc, op);
                        DeleteObject(cpen);
                        DeleteObject(cbrush);
                    }
                    let dot_brush = CreateSolidBrush(text_ink);
                    let dot_pen = CreatePen(PS_SOLID, 1, text_ink);
                    let op = SelectObject(dc, dot_pen);
                    let ob = SelectObject(dc, dot_brush);
                    for dx in [-5, 0, 5] {
                        Ellipse(dc, cx + dx - 1, cy - 1, cx + dx + 2, cy + 2);
                    }
                    SelectObject(dc, ob);
                    SelectObject(dc, op);
                    DeleteObject(dot_pen);
                    DeleteObject(dot_brush);
                }
            }

            let footer_top = r.bottom - FOOTER_HEIGHT;
            SelectObject(dc, sep_pen);
            MoveToEx(dc, 12, footer_top, std::ptr::null_mut());
            LineTo(dc, r.right - 12, footer_top);

            if self.hover_footer.get() {
                let fbrush = CreateSolidBrush(row_hover);
                let fpen = CreatePen(PS_SOLID, 1, row_hover);
                let op = SelectObject(dc, fpen);
                let ob = SelectObject(dc, fbrush);
                RoundRect(dc, 8, footer_top + 6, r.right - 8, r.bottom - 6, 8, 8);
                SelectObject(dc, ob);
                SelectObject(dc, op);
                DeleteObject(fpen);
                DeleteObject(fbrush);
            }
            SelectObject(dc, title_font);
            SetTextColor(dc, text_ink);
            let mut foot_r = RECT {
                left: 18,
                top: footer_top + 2,
                right: r.right - 18,
                bottom: r.bottom - 2,
            };
            let foot_w = wide("Manage extensions");
            DrawTextW(
                dc,
                foot_w.as_ptr(),
                -1,
                &mut foot_r,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            SelectObject(dc, old_sep_pen);
            SelectObject(dc, old_font);
            DeleteObject(sep_pen);
        });
    }
}

fn popup_class() -> *const u16 {
    static CLASS: Once = Once::new();
    static NAME: &[u16] = &[
        b'S' as u16, b'i' as u16, b'l' as u16, b'e' as u16, b'n' as u16, b't' as u16, b'F' as u16,
        b'o' as u16, b'x' as u16, b'E' as u16, b'x' as u16, b't' as u16, b'P' as u16, b'o' as u16,
        b'p' as u16, 0,
    ];
    CLASS.call_once(|| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(popup_proc),
            lpszClassName: NAME.as_ptr(),
            ..zeroed()
        };
        RegisterClassExW(&wc);
    });
    NAME.as_ptr()
}

unsafe extern "system" fn popup_proc(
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ExtensionsPopup;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &*ptr;

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            ValidateRect(hwnd, std::ptr::null());
            state.paint(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut tme);
            let mut client: RECT = zeroed();
            GetClientRect(hwnd, &mut client);
            let pt = POINT {
                x: (lparam as i16) as i32,
                y: ((lparam >> 16) as i16) as i32,
            };
            let (row_hit, footer_hit) = state.hit_test(pt, client);
            if state.hover_row.get() != row_hit || state.hover_footer.get() != footer_hit {
                state.hover_row.set(row_hit);
                state.hover_footer.set(footer_hit);
                state.paint(hwnd);
            }
            0
        }
        WM_MOUSELEAVE => {
            if state.hover_row.get().is_some() || state.hover_footer.get() {
                state.hover_row.set(None);
                state.hover_footer.set(false);
                state.paint(hwnd);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = (wparam >> 16) as i16;
            let count = state.items.borrow().len();
            if count > MAX_VISIBLE_ROWS {
                let max_scroll = count - MAX_VISIBLE_ROWS;
                let cur = state.scroll.get();
                let next = if delta < 0 {
                    (cur + 1).min(max_scroll)
                } else {
                    cur.saturating_sub(1)
                };
                if next != cur {
                    state.scroll.set(next);
                    state.paint(hwnd);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let mut client: RECT = zeroed();
            GetClientRect(hwnd, &mut client);
            let pt = POINT {
                x: (lparam as i16) as i32,
                y: ((lparam >> 16) as i16) as i32,
            };
            let (row_hit, footer_hit) = state.hit_test(pt, client);
            if footer_hit {
                state.hide();
                state.post(ExtPopupAction::ManageAll);
                return 0;
            }
            if let Some((idx, part)) = row_hit {
                match part {
                    RowHover::Main => {
                        let key = state.items.borrow().get(idx).map(|i| i.key.clone());
                        let anchor = state.anchor.get();
                        state.hide();
                        if let Some(key) = key {
                            state.post(ExtPopupAction::Open(key, anchor));
                        }
                    }
                    RowHover::Dots => {
                        // Borrow an Rc without dropping the window's owned ref
                        Rc::increment_strong_count(ptr);
                        let rc = Rc::from_raw(ptr);
                        rc.open_row_submenu(idx);
                    }
                }
            }
            0
        }
        WM_KEYDOWN if wparam == 0x1B => {
            state.hide();
            0
        }
        WM_ACTIVATE if (wparam as u16) == WA_INACTIVE as u16 => {
            let target = lparam as HWND;
            let sub = state.submenu.get();
            if sub != 0 && target == sub {
                return 0;
            }
            state.hide();
            0
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if state.popup.get() == hwnd {
                state.popup.set(0);
            }
            let _ = Rc::from_raw(ptr);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------------------
// Floating Firefox-style "..." Submenu Popup (also reused for pinned icon context menu)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubmenuId {
    PinToggle,
    MoveUp,
    MoveDown,
    Manage,
    Remove,
    Report,
}

enum SubmenuEntry {
    Item {
        id: SubmenuId,
        label: String,
        enabled: bool,
    },
    Separator,
}

struct SubmenuState {
    key: String,
    entries: Vec<SubmenuEntry>,
    hover: Cell<Option<usize>>,
    parent: Option<Rc<ExtensionsPopup>>,
    events: Option<Events>,
    hwnd: Cell<HWND>,
}

impl SubmenuState {
    fn total_height(&self) -> i32 {
        let inner: i32 = self
            .entries
            .iter()
            .map(|e| match e {
                SubmenuEntry::Item { .. } => SUBMENU_ITEM_H,
                SubmenuEntry::Separator => SUBMENU_SEP_H,
            })
            .sum();
        inner + SUBMENU_PAD_Y * 2
    }

    fn hit_test(&self, y: i32) -> Option<usize> {
        let mut cy = SUBMENU_PAD_Y;
        for (i, e) in self.entries.iter().enumerate() {
            let h = match e {
                SubmenuEntry::Item { .. } => SUBMENU_ITEM_H,
                SubmenuEntry::Separator => SUBMENU_SEP_H,
            };
            if y >= cy && y < cy + h {
                if let SubmenuEntry::Item { enabled, .. } = e {
                    return enabled.then_some(i);
                }
                return None;
            }
            cy += h;
        }
        None
    }

    fn close_self(&self) {
        let h = self.hwnd.replace(0);
        if let Some(parent) = &self.parent {
            if parent.submenu.get() == h {
                parent.submenu.set(0);
                parent.submenu_row.set(None);
                let mp = parent.popup.get();
                if mp != 0 {
                    unsafe {
                        parent.paint(mp);
                    }
                }
            }
        }
        if h != 0 {
            unsafe {
                DestroyWindow(h);
            }
        }
    }

    unsafe fn paint(&self, hwnd: HWND) {
        let mut r: RECT = zeroed();
        GetClientRect(hwnd, &mut r);
        let w = (r.right - r.left).max(1);
        let h = (r.bottom - r.top).max(1);

        let p = theme::current();
        let dark = crate::chrome::relative_luminance(p.panel) < 0.35;
        let bg = if dark {
            theme::mix(p.panel, p.panel_ink, 7)
        } else {
            0x00ff_ffff
        };
        let border = theme::mix(bg, p.panel_ink, 24);
        let sep = theme::mix(bg, p.panel_ink, 15);
        let hover_bg = theme::mix(bg, p.panel_ink, 13);
        let text_ink = p.panel_ink;
        let disabled_ink = theme::mix(bg, p.panel_ink, 42);

        render_layered(hwnd, w, h, 8.0, border, |dc, r| {
            let bg_brush = CreateSolidBrush(bg);
            FillRect(dc, &r, bg_brush);
            DeleteObject(bg_brush);

            SetBkMode(dc, TRANSPARENT as i32);
            let (_, font, _) = cached_fonts();
            let old_font = SelectObject(dc, font);
            let sep_pen = CreatePen(PS_SOLID, 1, sep);

            let mut cy = SUBMENU_PAD_Y;
            let hover = self.hover.get();
            for (i, entry) in self.entries.iter().enumerate() {
                match entry {
                    SubmenuEntry::Separator => {
                        let op = SelectObject(dc, sep_pen);
                        MoveToEx(dc, 12, cy + SUBMENU_SEP_H / 2, std::ptr::null_mut());
                        LineTo(dc, r.right - 12, cy + SUBMENU_SEP_H / 2);
                        SelectObject(dc, op);
                        cy += SUBMENU_SEP_H;
                    }
                    SubmenuEntry::Item { label, enabled, .. } => {
                        if *enabled && hover == Some(i) {
                            let hb = CreateSolidBrush(hover_bg);
                            let hp = CreatePen(PS_SOLID, 1, hover_bg);
                            let op = SelectObject(dc, hp);
                            let ob = SelectObject(dc, hb);
                            RoundRect(dc, 6, cy + 2, r.right - 6, cy + SUBMENU_ITEM_H - 2, 8, 8);
                            SelectObject(dc, ob);
                            SelectObject(dc, op);
                            DeleteObject(hp);
                            DeleteObject(hb);
                        }
                        SetTextColor(dc, if *enabled { text_ink } else { disabled_ink });
                        let mut tr = RECT {
                            left: 16,
                            top: cy,
                            right: r.right - 14,
                            bottom: cy + SUBMENU_ITEM_H,
                        };
                        let lw = wide(label);
                        DrawTextW(
                            dc,
                            lw.as_ptr(),
                            -1,
                            &mut tr,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        cy += SUBMENU_ITEM_H;
                    }
                }
            }

            SelectObject(dc, old_font);
            DeleteObject(sep_pen);
        });
    }
}

fn submenu_class() -> *const u16 {
    static CLASS: Once = Once::new();
    static NAME: &[u16] = &[
        b'S' as u16, b'i' as u16, b'l' as u16, b'e' as u16, b'n' as u16, b't' as u16, b'F' as u16,
        b'o' as u16, b'x' as u16, b'E' as u16, b'x' as u16, b't' as u16, b'S' as u16, b'u' as u16,
        b'b' as u16, 0,
    ];
    CLASS.call_once(|| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(submenu_proc),
            lpszClassName: NAME.as_ptr(),
            ..zeroed()
        };
        RegisterClassExW(&wc);
    });
    NAME.as_ptr()
}

fn open_submenu_window(
    parent_hwnd: HWND,
    owner_bounds_hwnd: HWND,
    anchor: RECT,
    key: String,
    entries: Vec<SubmenuEntry>,
    parent: Option<Rc<ExtensionsPopup>>,
    events: Option<Events>,
) -> HWND {
    let st = Rc::new(SubmenuState {
        key,
        entries,
        hover: Cell::new(None),
        parent,
        events,
        hwnd: Cell::new(0),
    });
    let h = st.total_height();
    unsafe {
        let mut bounds: RECT = zeroed();
        let (x, y) = if GetWindowRect(owner_bounds_hwnd, &mut bounds) != 0 {
            clamp_pos(anchor, bounds, SUBMENU_WIDTH, h, true)
        } else {
            (anchor.right - SUBMENU_WIDTH, anchor.bottom + 4)
        };
        let raw = Rc::into_raw(st.clone()) as isize;
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            submenu_class(),
            [0u16].as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            SUBMENU_WIDTH,
            h,
            parent_hwnd,
            0,
            0,
            raw as _,
        );
        if hwnd == 0 {
            let _ = Rc::from_raw(raw as *const SubmenuState);
            return 0;
        }
        st.hwnd.set(hwnd);
        if let Some(parent) = &st.parent {
            parent.submenu.set(hwnd);
        }
        st.paint(hwnd);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        hwnd
    }
}

pub fn show_pinned_context_menu(
    owner: HWND,
    anchor: RECT,
    key: String,
    can_remove: bool,
    events: Events,
) {
    let entries = vec![
        SubmenuEntry::Item {
            id: SubmenuId::PinToggle,
            label: "Unpin from Toolbar".into(),
            enabled: true,
        },
        SubmenuEntry::Separator,
        SubmenuEntry::Item {
            id: SubmenuId::Manage,
            label: "Manage Extension".into(),
            enabled: true,
        },
        SubmenuEntry::Item {
            id: SubmenuId::Remove,
            label: "Remove Extension".into(),
            enabled: can_remove,
        },
        SubmenuEntry::Item {
            id: SubmenuId::Report,
            label: "Report Extension".into(),
            enabled: true,
        },
    ];
    let _ = open_submenu_window(owner, owner, anchor, key, entries, None, Some(events));
}

unsafe extern "system" fn submenu_proc(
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const SubmenuState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &*ptr;

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            ValidateRect(hwnd, std::ptr::null());
            st.paint(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut tme);
            let y = ((lparam >> 16) as i16) as i32;
            let hit = st.hit_test(y);
            if st.hover.get() != hit {
                st.hover.set(hit);
                st.paint(hwnd);
            }
            0
        }
        WM_MOUSELEAVE => {
            if st.hover.get().is_some() {
                st.hover.set(None);
                st.paint(hwnd);
            }
            0
        }
        WM_LBUTTONUP => {
            let y = ((lparam >> 16) as i16) as i32;
            if let Some(idx) = st.hit_test(y) {
                if let Some(SubmenuEntry::Item { id, enabled: true, .. }) = st.entries.get(idx) {
                    let action = match id {
                        SubmenuId::PinToggle => ExtPopupAction::PinToggle(st.key.clone()),
                        SubmenuId::MoveUp => ExtPopupAction::MoveUp(st.key.clone()),
                        SubmenuId::MoveDown => ExtPopupAction::MoveDown(st.key.clone()),
                        SubmenuId::Manage => ExtPopupAction::ManageOne(st.key.clone()),
                        SubmenuId::Remove => ExtPopupAction::Remove(st.key.clone()),
                        SubmenuId::Report => ExtPopupAction::Report(st.key.clone()),
                    };
                    let events = st.events.clone();
                    let parent = st.parent.clone();
                    st.close_self();
                    if let Some(parent) = parent {
                        parent.hide();
                    }
                    if let Some(events) = events {
                        events.post(Event::ExtensionPopup(action));
                    }
                }
            }
            0
        }
        WM_KEYDOWN if wparam == 0x1B => {
            st.close_self();
            0
        }
        WM_ACTIVATE if (wparam as u16) == WA_INACTIVE as u16 => {
            let target = lparam as HWND;
            let parent_hwnd = st.parent.as_ref().map_or(0, |p| p.popup.get());
            let parent = st.parent.clone();
            st.close_self();
            if let Some(parent) = parent {
                if parent_hwnd != 0 && target != parent_hwnd {
                    parent.hide();
                }
            }
            0
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = Rc::from_raw(ptr);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
