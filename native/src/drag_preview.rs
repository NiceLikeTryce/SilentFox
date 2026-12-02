use std::{
    mem::{size_of, zeroed},
    ptr, slice,
};
use windows_sys::Win32::{
    Foundation::{POINT, RECT, SIZE},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};

pub(super) struct Preview {
    hwnd: isize,
    image: HBITMAP,
}

struct Canvas {
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut [u8; 4],
    len: usize,
}

impl Canvas {
    unsafe fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits = ptr::null_mut();
        let memory = CreateCompatibleDC(0);
        if memory == 0 {
            return None;
        }
        let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, 0, 0);
        let previous = if bitmap != 0 && !bits.is_null() {
            SelectObject(memory, bitmap)
        } else {
            0
        };
        if previous == 0 {
            DeleteObject(bitmap);
            DeleteDC(memory);
            return None;
        }
        Some(Self {
            memory,
            bitmap,
            previous,
            bits: bits.cast(),
            len: width as usize * height as usize,
        })
    }

    unsafe fn pixels(&mut self) -> &mut [[u8; 4]] {
        GdiFlush();
        slice::from_raw_parts_mut(self.bits, self.len)
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memory, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.memory);
        }
    }
}

impl Preview {
    pub(super) unsafe fn new(
        source: isize,
        width: i32,
        height: i32,
        opacity: u8,
        paint: impl FnOnce(HDC),
    ) -> Option<Self> {
        let dc = GetDC(source);
        if dc == 0 {
            return None;
        }
        let memory = CreateCompatibleDC(dc);
        let image = CreateCompatibleBitmap(dc, width, height);
        ReleaseDC(source, dc);
        let previous = if memory != 0 && image != 0 {
            SelectObject(memory, image)
        } else {
            0
        };
        if previous == 0 {
            if image != 0 {
                DeleteObject(image);
            }
            if memory != 0 {
                DeleteDC(memory);
            }
            return None;
        }
        paint(memory);
        SelectObject(memory, previous);
        DeleteDC(memory);

        const SS_BITMAP: u32 = 0x000e;
        let hwnd = create_preview(source, width, height, SS_BITMAP);
        if hwnd == 0 {
            DeleteObject(image);
            return None;
        }
        SendMessageW(hwnd, STM_SETIMAGE, IMAGE_BITMAP as _, image);
        SetLayeredWindowAttributes(hwnd, 0, opacity, LWA_ALPHA);
        Some(Self { hwnd, image })
    }

    pub(super) unsafe fn hide(&self) {
        ShowWindow(self.hwnd, SW_HIDE);
    }

    pub(super) unsafe fn move_to(&self, x: i32, y: i32) {
        SetWindowPos(
            self.hwnd,
            HWND_TOPMOST,
            x,
            y,
            0,
            0,
            SWP_SHOWWINDOW | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }

    pub(super) unsafe fn rounded_tab(
        source: isize,
        width: i32,
        height: i32,
        pill: RECT,
        edge: u32,
        paint: impl FnOnce(HDC),
    ) -> Option<Self> {
        let mut canvas = Canvas::new(width, height)?;
        paint(canvas.memory);
        mask_tab(canvas.pixels(), width, pill, edge);
        Self::from_alpha(source, width, height, canvas.memory)
    }

    pub(super) unsafe fn transparent(
        source: isize,
        rect: RECT,
        paint: impl Fn(HDC),
    ) -> Option<Self> {
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let (mut black, mut white) = (Canvas::new(width, height)?, Canvas::new(width, height)?);
        crate::chrome::fill(black.memory, &rect, 0);
        paint(black.memory);
        crate::chrome::fill(white.memory, &rect, 0x00ffffff);
        paint(white.memory);
        // Derive opacity from the change in backdrop. The black render already
        // contains the premultiplied color that UpdateLayeredWindow expects.
        for (dark, light) in black.pixels().iter_mut().zip(white.pixels()) {
            let background: u16 = (0..3)
                .map(|i| u16::from(light[i].saturating_sub(dark[i])))
                .sum();
            dark[3] = (255 - (background / 3) as u8)
                .max(dark[0])
                .max(dark[1])
                .max(dark[2]);
        }
        Self::from_alpha(source, width, height, black.memory)
    }

    unsafe fn from_alpha(source: isize, width: i32, height: i32, memory: HDC) -> Option<Self> {
        let hwnd = create_preview(source, width, height, 0);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let shown = hwnd != 0
            && UpdateLayeredWindow(
                hwnd,
                0,
                ptr::null(),
                &SIZE {
                    cx: width,
                    cy: height,
                },
                memory,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            ) != 0;
        if shown {
            Some(Self { hwnd, image: 0 })
        } else {
            if hwnd != 0 {
                DestroyWindow(hwnd);
            }
            None
        }
    }
    pub(super) unsafe fn follow(&self, mouse: POINT) {
        let mut x = mouse.x + 13;
        let mut y = mouse.y + 17;
        let mut bounds: RECT = std::mem::zeroed();
        let mut monitor: MONITORINFO = std::mem::zeroed();
        monitor.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetWindowRect(self.hwnd, &mut bounds) != 0
            && GetMonitorInfoW(
                MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            ) != 0
        {
            let width = bounds.right - bounds.left;
            let height = bounds.bottom - bounds.top;
            if x + width > monitor.rcMonitor.right {
                x = mouse.x - width - 13;
            }
            if y + height > monitor.rcMonitor.bottom {
                y = mouse.y - height - 13;
            }
        }
        self.move_to(x, y);
    }
}

unsafe fn create_preview(source: isize, width: i32, height: i32, style: u32) -> isize {
    CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
        windows_sys::w!("STATIC"),
        ptr::null(),
        WS_POPUP | style,
        0,
        0,
        width,
        height,
        GetAncestor(source, GA_ROOT),
        0,
        0,
        ptr::null(),
    )
}

fn mask_tab(pixels: &mut [[u8; 4]], width: i32, pill: RECT, edge: u32) {
    let radius = (pill.bottom - pill.top).min(pill.right - pill.left) as f32 / 2.;
    let start = pill.left as f32 + radius;
    let end = pill.right as f32 - radius;
    let top = pill.top as f32 + radius;
    let bottom = pill.bottom as f32 - radius;
    let distance_sq = |x: f32, y: f32| {
        let dx = x - x.max(start).min(end);
        let dy = y - y.max(top).min(bottom);
        dx * dx + dy * dy
    };
    let border = [(edge >> 16) as u8, (edge >> 8) as u8, edge as u8];
    let outside = radius * radius;
    let inside = (radius - 1.).max(0.).powi(2);
    for (y, row) in pixels.chunks_exact_mut(width as usize).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let (x, y) = (x as f32, y as f32);
            let distance = distance_sq(x + 0.5, y + 0.5);
            if distance <= (radius - 1.75).max(0.).powi(2) {
                pixel[3] = 255;
                continue;
            }
            if distance >= (radius + 0.75).powi(2) {
                *pixel = [0; 4];
                continue;
            }
            let (mut fill, mut stroke) = (0u16, 0u16);
            for row in 0..8 {
                for column in 0..8 {
                    let d =
                        distance_sq(x + (column as f32 + 0.5) / 8., y + (row as f32 + 0.5) / 8.);
                    fill += u16::from(d < inside);
                    stroke += u16::from(d >= inside && d < outside);
                }
            }
            for (channel, color) in pixel[..3].iter_mut().zip(border) {
                *channel =
                    ((u16::from(*channel) * fill + u16::from(color) * stroke + 32) / 64) as u8;
            }
            pixel[3] = ((255 * (fill + stroke) + 32) / 64) as u8;
        }
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
            if self.image != 0 {
                DeleteObject(self.image);
            }
        }
    }
}
