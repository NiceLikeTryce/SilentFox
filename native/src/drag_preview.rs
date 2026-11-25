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

    pub(super) unsafe fn move_to(&self, x: i32, y: i32) {
        SetWindowPos(
            self.hwnd,
            HWND_TOPMOST,
            x,
            y,
            0,
            0,
            SWP_SHOWWINDOW | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }

    pub(super) unsafe fn rounded_tab(
        source: isize,
        width: i32,
        height: i32,
        pill: RECT,
        paint: impl FnOnce(HDC),
    ) -> Option<Self> {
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
        if bitmap == 0 || bits.is_null() {
            DeleteObject(bitmap);
            DeleteDC(memory);
            return None;
        }
        let previous = SelectObject(memory, bitmap);
        if previous == 0 {
            DeleteObject(bitmap);
            DeleteDC(memory);
            return None;
        }
        paint(memory);
        GdiFlush();
        mask_tab(
            slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), width as usize * height as usize),
            width,
            pill,
        );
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
        SelectObject(memory, previous);
        DeleteObject(bitmap);
        DeleteDC(memory);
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

fn mask_tab(pixels: &mut [[u8; 4]], width: i32, pill: RECT) {
    let radius = (pill.bottom - pill.top).min(pill.right - pill.left) as f32 / 2.;
    let start = pill.left as f32 + radius;
    let end = pill.right as f32 - radius;
    let middle = (pill.top + pill.bottom) as f32 / 2.;
    for (y, row) in pixels.chunks_exact_mut(width as usize).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let x = x as f32 + 0.5;
            let dx = x - x.max(start).min(end);
            let dy = y as f32 + 0.5 - middle;
            let coverage = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
            let alpha = (coverage * 255.).round() as u16;
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
            pixel[3] = alpha as u8;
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
