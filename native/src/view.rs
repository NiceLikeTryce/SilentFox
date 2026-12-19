use silentfox::document::Page;
use std::mem::zeroed;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::GetClientRect,
};

pub const LOADING_STEP_MS: u32 = 240;

pub unsafe fn loading_area(hwnd: HWND) -> RECT {
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    RECT {
        left: (client.right / 2 - 112).max(0),
        top: (client.bottom / 2 - 24).max(0),
        right: (client.right / 2 + 112).min(client.right),
        bottom: (client.bottom / 2 + 24).min(client.bottom),
    }
}

pub struct View {
    pub page: Page,
    pub offset: i32,
    regular: HFONT,
}

impl View {
    pub fn new() -> Self {
        let regular = unsafe {
            CreateFontW(
                -17,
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
                "Segoe UI\0".encode_utf16().collect::<Vec<_>>().as_ptr(),
            )
        };
        Self {
            page: Page::message("Enter an HTTPS address to browse."),
            offset: 0,
            regular,
        }
    }

    pub fn replace(&mut self, page: Page) {
        self.page = page;
        self.offset = 0;
    }

    pub fn restore_offset(&mut self, offset: i32) {
        self.offset = offset;
    }

    pub fn paint(&mut self, hwnd: HWND, dc: HDC, surface: u32, ink: u32, loading_phase: usize) {
        unsafe {
            let mut client: RECT = zeroed();
            GetClientRect(hwnd, &mut client);
            crate::chrome::fill(dc, &client, surface);
            SetBkMode(dc, TRANSPARENT as i32);
            let old = SelectObject(dc, self.regular);
            SetTextColor(dc, ink);
            if self.page.loading {
                let dots = match loading_phase % 4 {
                    0 => "Loading",
                    1 => "Loading.",
                    2 => "Loading..",
                    _ => "Loading...",
                };
                let mut text: Vec<u16> = dots.encode_utf16().collect();
                let mut area = client;
                DrawTextW(
                    dc,
                    text.as_mut_ptr(),
                    text.len() as i32,
                    &mut area,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            } else if !self.page.message.is_empty() {
                let mut text: Vec<u16> = self.page.message.encode_utf16().collect();
                let mut area = RECT {
                    left: 48,
                    top: (client.bottom / 2 - 40).max(32),
                    right: (client.right - 48).max(48),
                    bottom: client.bottom - 32,
                };
                DrawTextW(
                    dc,
                    text.as_mut_ptr(),
                    text.len() as i32,
                    &mut area,
                    DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
                );
            }
            SelectObject(dc, old);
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
