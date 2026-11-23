use cove_native::document::{Page, Style};
use std::mem::{size_of, zeroed};
use url::Url;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::*,
    UI::{Controls::SetScrollInfo, WindowsAndMessaging::*},
};

const FLAGS: u32 = DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;
struct Row {
    text: Vec<u16>,
    top: i32,
    bottom: i32,
}
pub struct View {
    pub page: Page,
    rows: Vec<Row>,
    width: i32,
    height: i32,
    pub offset: i32,
    regular: HFONT,
    heading: HFONT,
}
impl View {
    pub fn new() -> Self {
        let font = |height, weight| unsafe {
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
                "Segoe UI\0".encode_utf16().collect::<Vec<_>>().as_ptr(),
            )
        };
        Self {
            page: Page::message("Enter an HTTPS address to browse."),
            rows: Vec::new(),
            width: -1,
            height: 0,
            offset: 0,
            regular: font(-18, 400),
            heading: font(-25, 600),
        }
    }
    pub fn replace(&mut self, page: Page) {
        self.page = page;
        self.width = -1;
        self.offset = 0;
    }
    fn font(&self, index: usize) -> HFONT {
        if self.page.blocks[index].style == Style::Heading {
            self.heading
        } else {
            self.regular
        }
    }
    pub fn scroll(&mut self, delta: i32, visible: i32) {
        self.offset = self
            .offset
            .saturating_add(delta)
            .clamp(0, (self.height - visible).max(0));
    }
    pub fn link(&self, x: i32, y: i32) -> Option<Url> {
        if x < 20 || x > self.width - 20 {
            return None;
        }
        let y = y + self.offset;
        let i = self.rows.partition_point(|r| r.bottom <= y);
        let row = self.rows.get(i)?;
        if y < row.top {
            return None;
        }
        match &self.page.blocks[i].style {
            Style::Link(url) => Some((**url).clone()),
            _ => None,
        }
    }
    pub unsafe fn paint(&mut self, hwnd: HWND) {
        let mut ps: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        if dc == 0 {
            return;
        }
        let mut client: RECT = zeroed();
        GetClientRect(hwnd, &mut client);
        let brush = CreateSolidBrush(0x00242424);
        FillRect(dc, &ps.rcPaint, brush);
        DeleteObject(brush);
        let saved = SaveDC(dc);
        SetBkMode(dc, TRANSPARENT as i32);
        if self.width != client.right {
            self.width = client.right;
            self.rows.clear();
            let mut top = 18;
            for (i, b) in self.page.blocks.iter().enumerate() {
                let mut text: Vec<u16> = b.text.encode_utf16().collect();
                let mut rect = RECT {
                    left: 20,
                    top: 0,
                    right: (client.right - 20).max(40),
                    bottom: 0,
                };
                SelectObject(dc, self.font(i));
                let len = text.len() as i32;
                DrawTextW(dc, text.as_mut_ptr(), len, &mut rect, FLAGS | DT_CALCRECT);
                let bottom = top + rect.bottom.max(20);
                self.rows.push(Row { text, top, bottom });
                top = bottom + 8;
            }
            self.height = top + 10;
        }
        self.scroll(0, client.bottom);
        let start = self.rows.partition_point(|r| r.bottom <= self.offset);
        for i in start..self.rows.len() {
            let row = &self.rows[i];
            let top = row.top - self.offset;
            if top >= client.bottom {
                break;
            }
            SelectObject(dc, self.font(i));
            SetTextColor(
                dc,
                if matches!(self.page.blocks[i].style, Style::Link(_)) {
                    0x00ffcc85
                } else {
                    0x00f3f3f3
                },
            );
            let mut rect = RECT {
                left: 20,
                top,
                right: (client.right - 20).max(40),
                bottom: row.bottom - self.offset,
            };
            DrawTextW(
                dc,
                row.text.as_ptr(),
                row.text.len() as i32,
                &mut rect,
                FLAGS,
            );
        }
        let info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
            nMin: 0,
            nMax: self.height - 1,
            nPage: client.bottom.max(1) as u32,
            nPos: self.offset,
            nTrackPos: 0,
        };
        SetScrollInfo(hwnd, SB_VERT, &info, 1);
        RestoreDC(dc, saved);
        EndPaint(hwnd, &ps);
    }
}
impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.regular);
            DeleteObject(self.heading);
        }
    }
}
