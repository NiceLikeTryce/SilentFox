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

unsafe fn fill_circle(graphics: *mut GpGraphics, cx: f32, cy: f32, radius: f32, color: u32, alpha: u8) {
    if radius <= 0.0 || alpha == 0 {
        return;
    }
    let mut brush = ptr::null_mut();
    if GdipCreateSolidFill(argb(color, alpha), &mut brush) == 0 {
        GdipFillEllipse(
            graphics,
            brush.cast(),
            cx - radius,
            cy - radius,
            radius * 2.0,
            radius * 2.0,
        );
        GdipDeleteBrush(brush.cast());
    }
}

unsafe fn stroke_arc(
    graphics: *mut GpGraphics,
    cx: f32,
    cy: f32,
    radius: f32,
    stroke_width: f32,
    start_deg: f32,
    sweep_deg: f32,
    color: u32,
    alpha: u8,
) {
    if radius <= 0.0 || alpha == 0 {
        return;
    }
    let mut pen = ptr::null_mut();
    if GdipCreatePen1(argb(color, alpha), stroke_width, UnitPixel, &mut pen) == 0 {
        GdipSetPenStartCap(pen, LineCapRound);
        GdipSetPenEndCap(pen, LineCapRound);
        GdipDrawArc(
            graphics,
            pen,
            cx - radius,
            cy - radius,
            radius * 2.0,
            radius * 2.0,
            start_deg,
            sweep_deg,
        );
        GdipDeletePen(pen);
    }
}

unsafe fn stroke_circle(
    graphics: *mut GpGraphics,
    cx: f32,
    cy: f32,
    radius: f32,
    stroke_width: f32,
    color: u32,
    alpha: u8,
) {
    if radius <= 0.0 || alpha == 0 {
        return;
    }
    let mut pen = ptr::null_mut();
    if GdipCreatePen1(argb(color, alpha), stroke_width, UnitPixel, &mut pen) == 0 {
        GdipDrawEllipse(
            graphics,
            pen,
            cx - radius,
            cy - radius,
            radius * 2.0,
            radius * 2.0,
        );
        GdipDeletePen(pen);
    }
}

pub unsafe fn loading_area(hwnd: HWND) -> RECT {
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let scale = scale_for_window();
    let half_w = (220.0 * scale).round() as i32;
    let half_h = (165.0 * scale).round() as i32;
    let cx = client.right / 2;
    let cy = client.bottom / 2;
    RECT {
        left: (cx - half_w).max(0),
        top: (cy - half_h).max(0),
        right: (cx + half_w).min(client.right),
        bottom: (cy + half_h).min(client.bottom),
    }
}

pub struct View {
    pub page: Page,
    pub offset: i32,
    regular: HFONT,
    title_font: HFONT,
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
            title_font: create_ui_font((-16.5 * scale).round() as i32, 600),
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
        target_host: Option<&str>,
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
                    self.paint_loading_scene(buf, client, palette, elapsed_ms, target_host);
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
        palette: theme::Palette,
        elapsed_ms: u64,
        target_host: Option<&str>,
    ) {
        let scale = scale_for_window();
        let animated = crate::motion::enabled();
        let t = if animated {
            elapsed_ms as f32 / 1000.0
        } else {
            0.85
        };

        let cx = client.right as f32 * 0.5;
        let cy = client.bottom as f32 * 0.5;
        let ring_cy = cy - 34.0 * scale;
        let ring_r = 42.0 * scale;

        let accent = palette.accent;
        let bright_accent = theme::mix(accent, 0x00ff_ffff, 52);
        let medallion_fill = theme::mix(palette.panel, palette.panel_ink, 5);

        let mut graphics = ptr::null_mut();
        if GdipCreateFromHDC(dc, &mut graphics) == 0 {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);

            // 1. Soft ambient breathing aura behind the emblem
            let breath = 0.76 + 0.24 * (t * 2.1).sin();
            for (radius_mul, base_alpha) in [
                (2.25_f32, 6.0_f32),
                (1.82, 10.0),
                (1.45, 14.0),
                (1.16, 19.0),
                (0.92, 24.0),
            ] {
                let alpha = (base_alpha * breath).round().clamp(1.0, 255.0) as u8;
                fill_circle(graphics, cx, ring_cy, ring_r * radius_mul, accent, alpha);
            }

            // 2. Subtle elevated medallion cushion behind the SilentFox emblem
            fill_circle(graphics, cx, ring_cy, ring_r - 5.5 * scale, medallion_fill, 245);
            stroke_circle(
                graphics,
                cx,
                ring_cy,
                ring_r - 5.5 * scale,
                1.0 * scale,
                palette.panel_ink,
                22,
            );

            // 3. Hairline precision track circle
            stroke_circle(graphics, cx, ring_cy, ring_r, 1.5 * scale, palette.panel_ink, 24);

            // 4. Smooth variable-sweep orbital accent arc with luminous glow trail & bright tip
            let wave = 0.5 - 0.5 * (t * 2.45).cos();
            let sweep = 52.0 + 168.0 * wave;
            let start = (t * 230.0 - sweep * 0.32) % 360.0;

            stroke_arc(
                graphics,
                cx,
                ring_cy,
                ring_r,
                7.0 * scale,
                start,
                sweep,
                accent,
                42,
            );
            stroke_arc(
                graphics,
                cx,
                ring_cy,
                ring_r,
                2.7 * scale,
                start,
                sweep,
                accent,
                245,
            );
            let tip_sweep = (sweep * 0.22).clamp(14.0, 34.0);
            let tip_start = (start + sweep - tip_sweep) % 360.0;
            stroke_arc(
                graphics,
                cx,
                ring_cy,
                ring_r,
                2.7 * scale,
                tip_start,
                tip_sweep,
                bright_accent,
                235,
            );

            GdipDeleteGraphics(graphics);
        }

        // 5. Crisp centered SilentFox fox emblem inside the orbital ring
        if let Some(logo) = &self.logo {
            let side = (38.0 * scale).round() as i32;
            let left = (cx - side as f32 * 0.5).round() as i32;
            let top = (ring_cy - side as f32 * 0.5).round() as i32;
            logo.paint(
                dc,
                RECT {
                    left,
                    top,
                    right: left + side,
                    bottom: top + side,
                },
                false,
            );
        }

        // 6. Clean site title (e.g., "youtube.com" or "SilentFox")
        let headline = target_host
            .map(str::trim)
            .filter(|host| !host.is_empty())
            .unwrap_or("SilentFox");
        let title_y = (ring_cy + ring_r + 22.0 * scale).round() as i32;
        SetBkMode(dc, TRANSPARENT as i32);
        let old_font = SelectObject(dc, self.title_font);
        SetTextColor(dc, palette.panel_ink);
        let mut title_wide: Vec<u16> = headline.encode_utf16().collect();
        let mut title_rect = RECT {
            left: (cx - 190.0 * scale).round() as i32,
            top: title_y,
            right: (cx + 190.0 * scale).round() as i32,
            bottom: title_y + (26.0 * scale).round() as i32,
        };
        DrawTextW(
            dc,
            title_wide.as_mut_ptr(),
            title_wide.len() as i32,
            &mut title_rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        SelectObject(dc, old_font);

        // 7. Sleek indeterminate shimmer progress pill bar + three centered wave-pulsing dots
        let bar_w = 164.0 * scale;
        let bar_h = 3.6 * scale;
        let bar_x = cx - bar_w * 0.5;
        let bar_y = title_y as f32 + 34.0 * scale;
        let dot_gap = 8.5 * scale;
        let dot_r = 2.2 * scale;
        let dots_base_x = cx - dot_gap;
        let dots_cy = bar_y + 20.0 * scale;

        let mut graphics = ptr::null_mut();
        if GdipCreateFromHDC(dc, &mut graphics) == 0 {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);

            let track = create_pill_path(bar_x, bar_y, bar_w, bar_h);
            if !track.is_null() {
                let mut track_brush = ptr::null_mut();
                if GdipCreateSolidFill(argb(palette.panel_ink, 24), &mut track_brush) == 0 {
                    GdipFillPath(graphics, track_brush.cast(), track);
                    GdipDeleteBrush(track_brush.cast());
                }

                // Clip glowing comet pill strictly inside the rounded track
                if GdipSetClipPath(graphics, track, CombineModeReplace) == 0 {
                    let phase = if animated { (t / 1.45) % 1.0 } else { 0.42 };
                    let eased = smoothstep(0.0, 1.0, phase);
                    let comet_w = 58.0 * scale;
                    let comet_x = bar_x - comet_w + (bar_w + comet_w) * eased;
                    let comet = create_pill_path(comet_x, bar_y, comet_w, bar_h);
                    if !comet.is_null() {
                        let mut comet_brush = ptr::null_mut();
                        if GdipCreateSolidFill(argb(accent, 235), &mut comet_brush) == 0 {
                            GdipFillPath(graphics, comet_brush.cast(), comet);
                            GdipDeleteBrush(comet_brush.cast());
                        }
                        GdipDeletePath(comet);
                    }
                    let core_w = 24.0 * scale;
                    let core_x = comet_x + (comet_w - core_w) * 0.62;
                    let core = create_pill_path(core_x, bar_y, core_w, bar_h);
                    if !core.is_null() {
                        let mut core_brush = ptr::null_mut();
                        if GdipCreateSolidFill(argb(bright_accent, 195), &mut core_brush) == 0 {
                            GdipFillPath(graphics, core_brush.cast(), core);
                            GdipDeleteBrush(core_brush.cast());
                        }
                        GdipDeletePath(core);
                    }
                    GdipResetClip(graphics);
                }
                GdipDeletePath(track);
            }

            for i in 0..3 {
                let pulse = if animated {
                    0.5 + 0.5 * (t * 4.4 - i as f32 * 0.95).sin()
                } else {
                    0.6
                };
                let dot_color = theme::mix(palette.tab_ink, bright_accent, (pulse * 72.0).round() as u32);
                let dot_alpha = (70.0 + 170.0 * pulse).round().clamp(1.0, 255.0) as u8;
                let dot_scale = 0.85 + 0.25 * pulse;
                fill_circle(
                    graphics,
                    dots_base_x + i as f32 * dot_gap,
                    dots_cy,
                    dot_r * dot_scale,
                    dot_color,
                    dot_alpha,
                );
            }

            GdipDeleteGraphics(graphics);
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            for font in [self.regular, self.title_font] {
                if font != 0 {
                    DeleteObject(font);
                }
            }
        }
    }
}
