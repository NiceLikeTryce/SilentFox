use std::{cell::RefCell, collections::HashMap, mem::zeroed, ptr};
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::{Gdi::HDC, GdiPlus::*},
};

const MAX_ICON_CACHE: usize = 128;
type IconCacheKey = (u8, i32, i32, u32, bool);

thread_local! {
    static ICON_CACHE: RefCell<HashMap<IconCacheKey, *mut GpBitmap>> =
        RefCell::new(HashMap::new());
}

fn clear_icon_cache() {
    ICON_CACHE.with(|cache| {
        if let std::result::Result::Ok(mut map) = cache.try_borrow_mut() {
            for (_, bmp) in map.drain() {
                if !bmp.is_null() {
                    unsafe {
                        GdipDisposeImage(bmp.cast());
                    }
                }
            }
        }
    });
}

pub struct GraphicsRuntime(usize);
impl GraphicsRuntime {
    pub fn start() -> Self {
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..unsafe { zeroed() }
        };
        unsafe {
            GdiplusStartup(&mut token, &input, ptr::null_mut());
        }
        Self(token)
    }
}
impl Drop for GraphicsRuntime {
    fn drop(&mut self) {
        clear_icon_cache();
        crate::home_page::clear_bitmap_cache();
        crate::theme::clear_header_cache();
        crate::extensions_popup::clear_popup_cache();
        if self.0 != 0 {
            unsafe { GdiplusShutdown(self.0) }
        }
    }
}

#[derive(Clone, Copy)]
enum Segment {
    M(f32, f32),
    L(f32, f32),
    C(f32, f32, f32, f32, f32, f32),
    Z,
}
use Segment::*;
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Back,
    Forward,
    Go,
    Translate,
    Reload,
    StopLoading,
    Home,
    Downloads,
    Extensions,
    Folder,
    Globe,
    Search,
    Star,
    Saved,
    Close,
    CloseWindow,
    Plus,
    Pencil,
    AudioOn,
    AudioMuted,
}
impl Icon {
    fn segments(self) -> &'static [Segment] {
        match self {
            Self::Back => &[
                M(19.5, 12.),
                L(4.8, 12.),
                M(11.3, 5.4),
                L(4.8, 12.),
                L(11.3, 18.6),
            ],
            Self::Forward => &[
                M(4.5, 12.),
                L(19.2, 12.),
                M(12.7, 5.4),
                L(19.2, 12.),
                L(12.7, 18.6),
            ],
            Self::Search => &[
                M(18., 10.), C(18., 14.4, 14.4, 18., 10., 18.),
                C(5.6, 18., 2., 14.4, 2., 10.), C(2., 5.6, 5.6, 2., 10., 2.),
                C(14.4, 2., 18., 5.6, 18., 10.), Z,
                M(16., 16.), L(22., 22.),
            ],
            Self::Go => &[
                M(2.8, 10.9), L(16.5, 10.9), L(11.7, 6.1),
                C(10.7, 5.1, 12.2, 3.6, 13.2, 4.6), L(20., 11.4),
                C(20.4, 11.8, 20.4, 12.2, 20., 12.6), L(13.2, 19.4),
                C(12.2, 20.4, 10.7, 18.9, 11.7, 17.9), L(16.5, 13.1),
                L(2.8, 13.1), C(1.4, 13.1, 1.4, 10.9, 2.8, 10.9), Z,
            ],
            Self::Downloads => &[
                M(12., 2.5), L(12., 15.5),
                M(6.8, 10.5), L(12., 15.8), L(17.2, 10.5),
                M(3., 16.5), L(3., 19.),
                C(3., 20.5, 4., 21.5, 5.5, 21.5),
                L(18.5, 21.5),
                C(20., 21.5, 21., 20.5, 21., 19.),
                L(21., 16.5),
            ],
            Self::Translate => &[
                M(2., 5.8), L(15., 5.8), M(8.4, 2.6), L(8.4, 5.8),
                M(12.8, 6.), C(11.8, 11., 8.3, 15.2, 2.7, 18.),
                M(5.2, 9.4), C(6.5, 12.3, 8.6, 14.6, 11.2, 16.),
                M(12.5, 21.), L(17.3, 8.6), L(22.1, 21.),
                M(14.2, 16.8), L(20.4, 16.8),
            ],
            Self::Reload => &[
                // True circular arc (center 12,12 radius 7.8) using cubic Bezier constant 0.5522847
                M(19.3, 9.2),
                C(18.1, 6.1, 15.3, 4.2, 12.0, 4.2),
                C(7.69, 4.2, 4.2, 7.69, 4.2, 12.0),
                C(4.2, 16.31, 7.69, 19.8, 12.0, 19.8),
                C(15.2, 19.8, 18.0, 17.9, 19.2, 15.1),
                M(19.8, 4.3),
                L(19.8, 9.5),
                L(14.6, 9.5),
            ],
            Self::Home => &[
                M(2.8, 11.2),
                L(11.4, 3.6),
                C(11.75, 3.3, 12.25, 3.3, 12.6, 3.6),
                L(21.2, 11.2),
                M(5.2, 9.4),
                L(5.2, 18.6),
                C(5.2, 19.7, 6.0, 20.5, 7.1, 20.5),
                L(9.7, 20.5),
                L(9.7, 14.5),
                C(9.7, 13.7, 10.3, 13.2, 11.1, 13.2),
                L(12.9, 13.2),
                C(13.7, 13.2, 14.3, 13.7, 14.3, 14.5),
                L(14.3, 20.5),
                L(16.9, 20.5),
                C(18.0, 20.5, 18.8, 19.7, 18.8, 18.6),
                L(18.8, 9.4),
            ],
            Self::Folder => &[
                M(3., 7.),
                C(3., 5.5, 3.5, 5., 5., 5.),
                L(9., 5.),
                L(11.5, 7.5),
                L(19., 7.5),
                C(21., 7.5, 21.5, 8., 21.5, 10.),
                L(21.5, 17.5),
                C(21.5, 19., 21., 19.5, 19., 19.5),
                L(5., 19.5),
                C(3.5, 19.5, 3., 19., 3., 17.5),
                Z,
                M(3.1, 11.1), L(7.4, 11.1),
                C(8.6, 11.1, 9.2, 9.7, 10.6, 9.7), L(21.4, 9.7),
            ],
            Self::Globe => &[
                M(21., 12.),
                C(21., 17., 17., 21., 12., 21.),
                C(7., 21., 3., 17., 3., 12.),
                C(3., 7., 7., 3., 12., 3.),
                C(17., 3., 21., 7., 21., 12.),
                Z,
                M(3., 12.),
                L(21., 12.),
                M(12., 3.),
                C(7., 8., 7., 16., 12., 21.),
                C(17., 16., 17., 8., 12., 3.),
            ],
            Self::Extensions => &[
                M(5.0, 6.5),
                L(8.5, 6.5),
                C(8.1, 5.6, 8.0, 5.1, 8.0, 4.5),
                C(8.0, 1.0, 14.0, 1.0, 14.0, 4.5),
                C(14.0, 5.1, 13.9, 5.7, 13.6, 6.5),
                L(16.5, 6.5),
                C(18.0, 6.5, 18.5, 7.1, 18.5, 8.5),
                L(18.5, 11.3),
                C(19.2, 10.9, 19.6, 10.8, 20.1, 10.8),
                C(23.4, 10.8, 23.4, 16.4, 20.1, 16.4),
                C(19.5, 16.4, 19.0, 16.2, 18.5, 16.0),
                L(18.5, 19.0),
                C(18.5, 20.5, 17.6, 21.0, 16.4, 21.0),
                L(12.6, 21.0),
                C(13.3, 17.2, 7.2, 17.2, 7.9, 21.0),
                L(4.9, 21.0),
                C(3.5, 21.0, 2.8, 20.3, 2.8, 19.0),
                L(2.8, 15.6),
                C(6.7, 16.4, 6.7, 10.8, 2.8, 11.5),
                L(2.8, 8.5),
                C(2.8, 7.2, 3.4, 6.5, 5.0, 6.5),
                Z,
            ],
            Self::Star | Self::Saved => &[
                M(11.45, 2.95), C(11.7, 2.4, 12.3, 2.4, 12.55, 2.95),
                L(15.4, 8.65), L(21.7, 9.6), C(22.3, 9.7, 22.5, 10.3, 22., 10.8),
                L(17.4, 15.2), L(18.5, 21.35), C(18.6, 22., 18.1, 22.3, 17.5, 22.),
                L(12., 19.05), L(6.5, 22.), C(5.9, 22.3, 5.4, 22., 5.5, 21.35),
                L(6.6, 15.2), L(2., 10.8), C(1.5, 10.3, 1.7, 9.7, 2.3, 9.6),
                L(8.6, 8.65),
                Z,
            ],
            Self::Close | Self::CloseWindow | Self::StopLoading => {
                &[M(6., 6.), L(18., 18.), M(18., 6.), L(6., 18.)]
            }
            Self::Plus => &[M(5., 12.), L(19., 12.), M(12., 5.), L(12., 19.)],
            Self::Pencil => &[
                M(3., 21.),
                L(4.5, 15.5),
                L(16.5, 3.5),
                C(17.5, 2.5, 19., 2.5, 20., 3.5),
                L(20.5, 4.),
                C(21.5, 5., 21.5, 6.5, 20.5, 7.5),
                L(8.5, 19.5),
                Z,
                M(14.7, 5.3),
                L(18.7, 9.3),
            ],
            Self::AudioOn => &[
                M(3., 9.5),
                L(7.2, 9.5),
                L(12.2, 4.8),
                L(12.2, 19.2),
                L(7.2, 14.5),
                L(3., 14.5),
                Z,
                M(15.4, 8.6),
                C(17.3, 10.2, 17.3, 13.8, 15.4, 15.4),
                M(18.0, 5.8),
                C(21.4, 9.0, 21.4, 15.0, 18.0, 18.2),
            ],
            Self::AudioMuted => &[
                M(3., 9.5),
                L(7.2, 9.5),
                L(12.2, 4.8),
                L(12.2, 19.2),
                L(7.2, 14.5),
                L(3., 14.5),
                Z,
                M(15.8, 9.0),
                L(21.2, 15.0),
                M(21.2, 9.0),
                L(15.8, 15.0),
            ],
        }
    }
    pub unsafe fn paint(self, dc: HDC, r: RECT, color: u32) -> bool {
        self.paint_aligned(dc, r, color, false)
    }

    pub unsafe fn paint_centered(self, dc: HDC, r: RECT, color: u32) -> bool {
        self.paint_aligned(dc, r, color, true)
    }

    unsafe fn paint_aligned(self, dc: HDC, r: RECT, color: u32, centered: bool) -> bool {
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w <= 0 || h <= 0 {
            return false;
        }
        let mut g = ptr::null_mut();
        if GdipCreateFromHDC(dc, &mut g) != 0 {
            return false;
        }
        let cache_key = (self as u8, w, h, color, centered);
        if w <= 128 && h <= 128 {
            let cached = ICON_CACHE.with(|cache| cache.borrow().get(&cache_key).copied());
            if let Some(bmp) = cached {
                let ok = GdipDrawImageI(g, bmp.cast(), r.left, r.top) == 0;
                GdipDeleteGraphics(g);
                return ok;
            }
        }
        let ss: i32 = if w <= 128 && h <= 128 { 4 } else { 1 };
        let ssf = ss as f32;
        let mut surface_bmp: *mut GpBitmap = ptr::null_mut();
        let mut target_g = g;
        let mut ox = r.left as f32;
        let mut oy = r.top as f32;
        if ss > 1 {
            const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
            if GdipCreateBitmapFromScan0(
                w * ss,
                h * ss,
                0,
                PIXEL_FORMAT_32BPP_PARGB,
                ptr::null_mut(),
                &mut surface_bmp,
            ) == 0
                && !surface_bmp.is_null()
            {
                let mut bg = ptr::null_mut();
                if GdipGetImageGraphicsContext(surface_bmp.cast(), &mut bg) == 0 && !bg.is_null() {
                    GdipGraphicsClear(bg, 0);
                    target_g = bg;
                    ox = 0.0;
                    oy = 0.0;
                } else {
                    GdipDisposeImage(surface_bmp.cast());
                    surface_bmp = ptr::null_mut();
                }
            }
        }
        let used_ss = !surface_bmp.is_null();
        let draw_sf = if used_ss { ssf } else { 1.0 };
        let mut path = ptr::null_mut();
        let mut pen = ptr::null_mut();
        let argb = 0xff000000 | (color & 255) << 16 | color & 0xff00 | color >> 16;
        let leading = matches!(self, Self::Folder | Self::Globe);
        let scale = (h as f32 * draw_sf)
            / if leading {
                30.
            } else if self == Self::Translate {
                42.
            } else if matches!(self, Self::Star | Self::Saved | Self::Go) {
                32.
            } else if matches!(self, Self::Back | Self::Forward | Self::Reload | Self::Home) {
                33.5
            } else if self == Self::Extensions {
                37.2
            } else if self == Self::Close {
                56.
            } else if self == Self::CloseWindow {
                46.
            } else if matches!(self, Self::AudioOn | Self::AudioMuted) {
                28.
            } else {
                36.
            };
        let x = if leading && !centered {
            ox + 6. * scale
        } else {
            ox + (w as f32 * draw_sf) / 2. - 12. * scale
        };
        let y = oy + (h as f32 * draw_sf) / 2. - 12. * scale;
        let stroke_w = if matches!(self, Self::Back | Self::Forward | Self::Reload | Self::Home) {
            1.85 * scale
        } else {
            1.8 * scale
        };
        let ok = GdipCreatePath(FillModeAlternate, &mut path) == 0
            && GdipCreatePen1(argb, stroke_w, UnitPixel, &mut pen) == 0;
        if ok {
            GdipSetSmoothingMode(target_g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(target_g, PixelOffsetModeHighQuality);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapRound);
            let mut at = (0., 0.);
            for &s in self.segments() {
                match s {
                    M(a, b) => {
                        GdipStartPathFigure(path);
                        at = (a, b);
                    }
                    L(a, b) => {
                        GdipAddPathLine(
                            path,
                            x + at.0 * scale,
                            y + at.1 * scale,
                            x + a * scale,
                            y + b * scale,
                        );
                        at = (a, b);
                    }
                    C(a, b, c, d, e, f) => {
                        GdipAddPathBezier(
                            path,
                            x + at.0 * scale,
                            y + at.1 * scale,
                            x + a * scale,
                            y + b * scale,
                            x + c * scale,
                            y + d * scale,
                            x + e * scale,
                            y + f * scale,
                        );
                        at = (e, f);
                    }
                    Z => {
                        GdipClosePathFigure(path);
                    }
                }
            }
            if self == Self::Extensions {
                let mut bounds: RectF = std::mem::zeroed();
                if GdipGetPathWorldBounds(path, &mut bounds, ptr::null_mut(), pen) == 0 {
                    GdipTranslateWorldTransform(
                        target_g,
                        ox + (w as f32 * draw_sf) / 2. - bounds.X - bounds.Width / 2.,
                        oy + (h as f32 * draw_sf) / 2. - bounds.Y - bounds.Height / 2.,
                        MatrixOrderPrepend,
                    );
                }
            }
            if matches!(self, Self::Saved | Self::Extensions | Self::Go) {
                let mut brush = ptr::null_mut();
                if GdipCreateSolidFill(
                    if self == Self::Extensions {
                        (argb & 0x00ffffff) | 0x44000000
                    } else {
                        argb
                    },
                    &mut brush,
                ) == 0
                {
                    GdipFillPath(target_g, brush.cast(), path);
                    GdipDeleteBrush(brush.cast());
                }
            }
            if self != Self::Go {
                GdipDrawPath(target_g, pen, path);
            }
        }
        if !pen.is_null() {
            GdipDeletePen(pen);
        }
        if !path.is_null() {
            GdipDeletePath(path);
        }
        if used_ss {
            GdipDeleteGraphics(target_g);
            const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
            let mut downscaled: *mut GpBitmap = ptr::null_mut();
            let mut cached_ok = false;
            if ok
                && GdipCreateBitmapFromScan0(
                    w,
                    h,
                    0,
                    PIXEL_FORMAT_32BPP_PARGB,
                    ptr::null_mut(),
                    &mut downscaled,
                ) == 0
                && !downscaled.is_null()
            {
                let mut dg = ptr::null_mut();
                if GdipGetImageGraphicsContext(downscaled.cast(), &mut dg) == 0 && !dg.is_null() {
                    GdipGraphicsClear(dg, 0);
                    GdipSetInterpolationMode(dg, InterpolationModeHighQualityBicubic);
                    GdipSetPixelOffsetMode(dg, PixelOffsetModeHalf);
                    let mut attrs = ptr::null_mut();
                    let drew = if GdipCreateImageAttributes(&mut attrs) == 0 && !attrs.is_null() {
                        GdipSetImageAttributesWrapMode(attrs, WrapModeTileFlipXY, 0, 0);
                        let res = GdipDrawImageRectRectI(
                            dg,
                            surface_bmp.cast(),
                            0,
                            0,
                            w,
                            h,
                            0,
                            0,
                            w * ss,
                            h * ss,
                            UnitPixel,
                            attrs,
                            0,
                            ptr::null_mut(),
                        );
                        GdipDisposeImageAttributes(attrs);
                        res == 0
                    } else {
                        GdipDrawImageRectI(dg, surface_bmp.cast(), 0, 0, w, h) == 0
                    };
                    GdipDeleteGraphics(dg);
                    if drew {
                        let _ = GdipDrawImageI(g, downscaled.cast(), r.left, r.top);
                        ICON_CACHE.with(|cache| {
                            let mut map = cache.borrow_mut();
                            if map.len() >= MAX_ICON_CACHE {
                                for (_, old) in map.drain() {
                                    if !old.is_null() {
                                        GdipDisposeImage(old.cast());
                                    }
                                }
                            }
                            if let Some(old) = map.insert(cache_key, downscaled) {
                                if !old.is_null() {
                                    GdipDisposeImage(old.cast());
                                }
                            }
                        });
                        cached_ok = true;
                    }
                }
                if !cached_ok {
                    GdipDisposeImage(downscaled.cast());
                }
            }
            if !cached_ok {
                GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
                GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
                let mut attrs = ptr::null_mut();
                if GdipCreateImageAttributes(&mut attrs) == 0 && !attrs.is_null() {
                    GdipSetImageAttributesWrapMode(attrs, WrapModeTileFlipXY, 0, 0);
                    GdipDrawImageRectRectI(
                        g,
                        surface_bmp.cast(),
                        r.left,
                        r.top,
                        w,
                        h,
                        0,
                        0,
                        w * ss,
                        h * ss,
                        UnitPixel,
                        attrs,
                        0,
                        ptr::null_mut(),
                    );
                    GdipDisposeImageAttributes(attrs);
                } else {
                    GdipDrawImageRectI(g, surface_bmp.cast(), r.left, r.top, w, h);
                }
            }
            GdipDisposeImage(surface_bmp.cast());
        }
        GdipDeleteGraphics(g);
        ok
    }
}
