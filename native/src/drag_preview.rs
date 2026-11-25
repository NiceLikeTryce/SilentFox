use std::ptr;
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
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
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            windows_sys::w!("STATIC"),
            ptr::null(),
            WS_POPUP | SS_BITMAP,
            0,
            0,
            width,
            height,
            GetAncestor(source, GA_ROOT),
            0,
            0,
            ptr::null(),
        );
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

    pub(super) unsafe fn clip_tab(&self, pill: RECT) {
        crate::chrome::clip_to_tab_pill(self.hwnd, pill);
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
impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
            DeleteObject(self.image);
        }
    }
}
