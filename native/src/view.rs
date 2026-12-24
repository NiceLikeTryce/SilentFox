use crate::{chrome, home_page::Bitmap, theme};
use silentfox::document::Page;
use std::{mem::zeroed, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::{Gdi::*, GdiPlus::*},
    UI::WindowsAndMessaging::GetClientRect,
};

pub const LOADING_STEP_MS: u32 = 16;

#[inline]
fn argb(color: u32, alpha: u8) -> u32 {
    (u32::from(alpha) << 24)
        | ((color & 0x0000_00ff) << 16)
        | (color & 0x0000_ff00)
        | ((color & 0x00ff_0000) >> 16)
}

#[inline]
fn scale_for_window() -> f32 {
    (native_windows_gui::scale_factor() as f32).max(1.0)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn rects_intersect(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

struct LoadingLayout {
    logo: RECT,
    bar_x: f32,
    bar_y: f32,
    bar_w: f32,
    bar_h: f32,
}

impl LoadingLayout {
    fn compute(client: RECT, scale: f32) -> Self {
        let cx = client.right as f32 * 0.5;
        let cy = client.bottom as f32 * 0.5;
        let logo_side = (52.0 * scale).round() as i32;
        let gap = 24.0 * scale;
        let bar_w = 168.0 * scale;
        let bar_h = 4.0 * scale;
        let total_h = logo_side as f32 + gap + bar_h;
        let top = (cy - total_h * 0.5 - 4.0 * scale).round() as i32;
        let left = (cx - logo_side as f32 * 0.5).round() as i32;
        Self {
            logo: RECT {
                left,
                top,
                right: left + logo_side,
                bottom: top + logo_side,
            },
            bar_x: cx - bar_w * 0.5,
            bar_y: (top + logo_side) as f32 + gap,
            bar_w,
            bar_h,
        }
    }

    fn bar_bounds(&self, client: RECT, scale: f32) -> RECT {
        let pad = (6.0 * scale).ceil() as i32;
        let max_x = client.right.max(0);
        let max_y = client.bottom.max(0);
        RECT {
            left: (self.bar_x.floor() as i32 - pad).clamp(0, max_x),
            top: (self.bar_y.floor() as i32 - pad).clamp(0, max_y),
            right: ((self.bar_x + self.bar_w).ceil() as i32 + pad).clamp(0, max_x),
            bottom: ((self.bar_y + self.bar_h).ceil() as i32 + pad).clamp(0, max_y),
        }
    }
}

unsafe fn create_pill_path(x: f32, y: f32, width: f32, height: f32) -> *mut GpPath {
    let d = height.min(width);
    let mut path = ptr::null_mut();
    if d <= 0.0 || GdipCreatePath(FillModeWinding, &mut path) != 0 {
        return ptr::null_mut();
    }
    GdipAddPathArc(path, x, y, d, d, 90.0, 180.0);
    GdipAddPathArc(path, x + width - d, y, d, d, 270.0, 180.0);
    GdipClosePathFigure(path);
    path
}

pub unsafe fn loading_area(hwnd: HWND) -> RECT {
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let scale = scale_for_window();
    LoadingLayout::compute(client, scale).bar_bounds(client, scale)
}

pub struct View {
    pub page: Page,
    pub offset: i32,
    regular: HFONT,
    logo: Option<Bitmap>,
}

fn create_ui_font(height: i32, weight: i32) -> HFONT {
    let family: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            family.as_ptr(),
        )
    }
}

impl View {
    pub fn new() -> Self {
        let scale = scale_for_window();
        Self {
            page: Page::message("Enter an HTTPS address to browse."),
            offset: 0,
            regular: create_ui_font((-17.0 * scale).round() as i32, 400),
            logo: Bitmap::silentfox_logo(),
        }
    }

    pub fn replace(&mut self, page: Page) {
        self.page = page;
        self.offset = 0;
    }

    pub fn restore_offset(&mut self, offset: i32) {
        self.offset = offset;
    }

    pub fn paint(
        &mut self,
        hwnd: HWND,
        dc: HDC,
        dirty: RECT,
        palette: theme::Palette,
        elapsed_ms: u64,
    ) {
        unsafe {
            let mut client: RECT = zeroed();
            GetClientRect(hwnd, &mut client);
            let paint_rect = if dirty.right > dirty.left && dirty.bottom > dirty.top {
                dirty
            } else {
                client
            };
            chrome::buffered(dc, paint_rect, |buf| {
                chrome::fill(buf, &paint_rect, palette.panel);
                if self.page.loading {
                    self.paint_loading_scene(buf, client, paint_rect, palette, elapsed_ms);
                } else if !self.page.message.is_empty() {
                    SetBkMode(buf, TRANSPARENT as i32);
                    let old = SelectObject(buf, self.regular);
                    SetTextColor(buf, palette.panel_ink);
                    let mut text: Vec<u16> = self.page.message.encode_utf16().collect();
                    let mut area = RECT {
                        left: 48,
                        top: (client.bottom / 2 - 40).max(32),
                        right: (client.right - 48).max(48),
                        bottom: client.bottom - 32,
                    };
                    DrawTextW(
                        buf,
                        text.as_mut_ptr(),
                        text.len() as i32,
                        &mut area,
                        DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
                    );
                    SelectObject(buf, old);
                }
            });
        }
    }

    unsafe fn paint_loading_scene(
        &self,
        dc: HDC,
        client: RECT,
        paint_rect: RECT,
        palette: theme::Palette,
        elapsed_ms: u64,
    ) {
        let scale = scale_for_window();
        let layout = LoadingLayout::compute(client, scale);

        if rects_intersect(paint_rect, layout.logo) {
            if let Some(logo) = &self.logo {
                logo.paint(dc, layout.logo, false);
            }
        }

        if !rects_intersect(paint_rect, layout.bar_bounds(client, scale)) {
            return;
        }

        let animated = crate::motion::enabled();
        let mut graphics = ptr::null_mut();
        if GdipCreateFromHDC(dc, &mut graphics) == 0 {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);

            let track = create_pill_path(layout.bar_x, layout.bar_y, layout.bar_w, layout.bar_h);
            if !track.is_null() {
                let mut track_brush = ptr::null_mut();
                if GdipCreateSolidFill(argb(palette.panel_ink, 22), &mut track_brush) == 0 {
                    GdipFillPath(graphics, track_brush.cast(), track);
                    GdipDeleteBrush(track_brush.cast());
                }

                if GdipSetClipPath(graphics, track, CombineModeReplace) == 0 {
                    let pill_w = 56.0 * scale;
                    let pill_x = if animated {
                        let t = elapsed_ms as f32 / 1000.0;
                        let phase = ((t / 1.55) + 0.14) % 1.0;
                        let eased = smoothstep(0.0, 1.0, phase);
                        layout.bar_x - pill_w + (layout.bar_w + pill_w) * eased
                    } else {
                        layout.bar_x + (layout.bar_w - pill_w) * 0.5
                    };
                    let pill = create_pill_path(pill_x, layout.bar_y, pill_w, layout.bar_h);
                    if !pill.is_null() {
                        let mut pill_brush = ptr::null_mut();
                        if GdipCreateSolidFill(argb(palette.accent, 225), &mut pill_brush) == 0 {
                            GdipFillPath(graphics, pill_brush.cast(), pill);
                            GdipDeleteBrush(pill_brush.cast());
                        }
                        GdipDeletePath(pill);
                    }
                    GdipResetClip(graphics);
                }
                GdipDeletePath(track);
            }

            GdipDeleteGraphics(graphics);
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            if self.regular != 0 {
                DeleteObject(self.regular);
            }
        }
    }
}
