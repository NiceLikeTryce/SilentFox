use std::{mem::zeroed, ptr};
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::{Gdi::HDC, GdiPlus::*},
};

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
    Reload,
    Home,
    Extensions,
    Folder,
    Star,
    Saved,
    Close,
}
impl Icon {
    fn segments(self) -> &'static [Segment] {
        match self {
            Self::Back => &[M(19., 12.), L(4., 12.), M(11., 5.), L(4., 12.), L(11., 19.)],
            Self::Forward => &[
                M(5., 12.),
                L(20., 12.),
                M(13., 5.),
                L(20., 12.),
                L(13., 19.),
            ],
            Self::Reload => &[
                M(20., 10.),
                C(19., 6., 16., 4., 12., 4.),
                C(7.5, 4., 4., 7.5, 4., 12.),
                C(4., 16.5, 7.5, 20., 12., 20.),
                C(15.5, 20., 18.5, 18., 19.6, 15.),
                M(20., 4.),
                L(20., 10.),
                L(14., 10.),
            ],
            Self::Home => &[
                M(2., 11.),
                L(12., 2.8),
                L(22., 11.),
                M(5., 9.),
                L(5., 19.),
                C(5., 20., 5.5, 21., 7., 21.),
                L(10., 21.),
                L(10., 14.),
                L(14., 14.),
                L(14., 21.),
                L(17., 21.),
                C(18.5, 21., 19., 20., 19., 19.),
                L(19., 9.),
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
            ],
            Self::Extensions => &[
                M(4., 7.),
                L(9., 7.),
                L(9., 5.),
                C(9., 1., 15., 1., 15., 5.),
                L(15., 7.),
                L(19., 7.),
                L(19., 11.),
                L(20., 11.),
                C(24., 11., 24., 17., 20., 17.),
                L(19., 17.),
                L(19., 21.),
                L(13., 21.),
                C(14., 16.5, 7., 16.5, 8., 21.),
                L(4., 21.),
                Z,
            ],
            Self::Star | Self::Saved => &[
                M(12., 2.5),
                L(15., 8.8),
                L(22., 9.8),
                L(17., 14.8),
                L(18.2, 21.8),
                L(12., 18.4),
                L(5.8, 21.8),
                L(7., 14.8),
                L(2., 9.8),
                L(9., 8.8),
                Z,
            ],
            Self::Close => &[M(6., 6.), L(18., 18.), M(18., 6.), L(6., 18.)],
        }
    }
    pub unsafe fn paint(self, dc: HDC, r: RECT, color: u32) -> bool {
        let mut g = ptr::null_mut();
        if GdipCreateFromHDC(dc, &mut g) != 0 {
            return false;
        }
        let mut path = ptr::null_mut();
        let mut pen = ptr::null_mut();
        let argb = 0xff000000 | (color & 255) << 16 | color & 0xff00 | color >> 16;
        let scale = (r.bottom - r.top) as f32
            / if self == Self::Folder {
                30.
            } else if self == Self::Close {
                40.
            } else {
                36.
            };
        let x = if self == Self::Folder {
            r.left as f32 + 6. * scale
        } else {
            (r.left + r.right) as f32 / 2. - 12. * scale
        };
        let y = (r.top + r.bottom) as f32 / 2.
            - 12. * scale
            - if self == Self::Close { scale } else { 0. };
        let ok = GdipCreatePath(FillModeAlternate, &mut path) == 0
            && GdipCreatePen1(argb, 1.8 * scale, UnitPixel, &mut pen) == 0;
        if ok {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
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
            if self == Self::Saved {
                let mut brush = ptr::null_mut();
                if GdipCreateSolidFill(argb, &mut brush) == 0 {
                    GdipFillPath(g, brush.cast(), path);
                    GdipDeleteBrush(brush.cast());
                }
            }
            GdipDrawPath(g, pen, path);
        }
        if !pen.is_null() {
            GdipDeletePen(pen);
        }
        if !path.is_null() {
            GdipDeletePath(path);
        }
        GdipDeleteGraphics(g);
        ok
    }
}
