use cove_native::document::{Page, Style};
use cove_native::styling::Alignment;
use std::mem::{size_of, zeroed};
use windows_sys::Win32::{
    Foundation::{HWND, RECT, SIZE},
    Graphics::Gdi::*,
    UI::{Controls::SetScrollInfo, WindowsAndMessaging::*},
};

const FLAGS: u32 = DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;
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
    bold: HFONT,
    pending_main: Option<usize>,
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
            bold: font(-18, 650),
            pending_main: None,
        }
    }
    pub fn replace(&mut self, page: Page) {
        self.pending_main = page.main_start;
        self.page = page;
        self.rows.clear();
        self.width = -1;
        self.offset = 0;
    }
    pub fn restore_offset(&mut self, offset: i32) {
        self.pending_main = None;
        self.offset = offset;
    }
    fn font(&self, index: usize) -> HFONT {
        if self.page.blocks[index].style == Style::Heading {
            self.heading
        } else if self.page.blocks[index].paint.bold {
            self.bold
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
    pub fn link(&self, x: i32, y: i32) -> Option<Style> {
        let margin = self.margin(self.width);
        if x < margin || x > self.width - margin {
            return None;
        }
        let y = y + self.offset;
        let i = self.rows.partition_point(|r| r.bottom <= y);
        let row = self.rows.get(i)?;
        if y < row.top {
            return None;
        }
        match &self.page.blocks[i].style {
            s @ (Style::Link(_) | Style::Play(_)) => Some(s.clone()),
            _ => None,
        }
    }
    fn margin(&self, width: i32) -> i32 {
        if self.page.catalog {
            ((width - 760) / 2).max(20)
        } else {
            20
        }
    }
    pub unsafe fn paint_loading(&self, hwnd: HWND, dots: i32) {
        let mut paint: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(hwnd, &mut paint);
        if dc != 0 {
            let area = loading_area(hwnd);
            let colors = crate::theme::current();
            let caption = windows_sys::w!("Loading...");
            crate::chrome::buffered(dc, paint.rcPaint, |buffer| {
                crate::chrome::fill(buffer, &paint.rcPaint, colors.panel);
                SelectObject(buffer, self.regular);
                SetTextColor(buffer, colors.panel_ink);
                SetBkMode(buffer, TRANSPARENT as i32);
                let mut width: SIZE = zeroed();
                GetTextExtentPoint32W(buffer, caption, 10, &mut width);
                let mut label = RECT {
                    left: (area.left + area.right - width.cx) / 2,
                    ..area
                };
                // Reserve the full string's width so the word stays in place.
                DrawTextW(
                    buffer,
                    caption,
                    7 + dots,
                    &mut label,
                    DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            });
        }
        EndPaint(hwnd, &paint);
    }
    pub unsafe fn paint(&mut self, hwnd: HWND) {
        let mut ps: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        if dc == 0 {
            return;
        }
        let mut client: RECT = zeroed();
        GetClientRect(hwnd, &mut client);
        let margin = self.margin(client.right);
        let background = self.page.background.unwrap_or(if self.page.catalog {
            0x001a1715
        } else {
            0x00242424
        });
        let brush = CreateSolidBrush(background);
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
                    left: margin,
                    top: 0,
                    right: (client.right - margin).max(40),
                    bottom: 0,
                };
                SelectObject(dc, self.font(i));
                let len = text.len() as i32;
                text.push(0);
                if len > 0 && b.picture.is_none() {
                    DrawTextW(dc, text.as_mut_ptr(), len, &mut rect, FLAGS | DT_CALCRECT);
                }
                let height = b
                    .picture
                    .as_ref()
                    .map(|p| p.size(client.right - 2 * margin).1)
                    .unwrap_or(rect.bottom.max(20));
                let bottom = top + height;
                self.rows.push(Row { text, top, bottom });
                top = bottom + 8;
            }
            self.height = top + 10;
            if let Some(row) = self.pending_main.take().and_then(|i| self.rows.get(i)) {
                self.offset = row.top;
            }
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
            let surface = self.page.blocks[i].paint.background.unwrap_or(background);
            let light = cove_native::styling::brightness(surface) > 135;
            let fallback = if light { 0x181818 } else { 0xf3f3f3 };
            let ink = self.page.blocks[i].paint.color.unwrap_or(
                if matches!(self.page.blocks[i].style, Style::Link(_) | Style::Play(_)) {
                    if light {
                        0x009c4500
                    } else {
                        0x00ffcc85
                    }
                } else {
                    fallback
                },
            );
            SetTextColor(
                dc,
                if (cove_native::styling::brightness(ink)
                    - cove_native::styling::brightness(surface))
                .abs()
                    < 60
                {
                    fallback
                } else {
                    ink
                },
            );
            let mut rect = RECT {
                left: margin,
                top,
                right: (client.right - margin).max(40),
                bottom: row.bottom - self.offset,
            };
            if let Some(color) = self.page.blocks[i].paint.background {
                let brush = CreateSolidBrush(color);
                FillRect(dc, &rect, brush);
                DeleteObject(brush);
            }
            let alignment = match self.page.blocks[i].paint.alignment {
                Alignment::Left => DT_LEFT,
                Alignment::Center => DT_CENTER,
                Alignment::Right => DT_RIGHT,
            };
            if let Some(picture) = &self.page.blocks[i].picture {
                let (w, h) = picture.size(client.right - 2 * margin);
                let x = match alignment {
                    DT_CENTER => (client.right - w) / 2,
                    DT_RIGHT => client.right - margin - w,
                    _ => margin,
                };
                let mut info: BITMAPINFO = zeroed();
                info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = picture.width as i32;
                info.bmiHeader.biHeight = -(picture.height as i32);
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                info.bmiHeader.biCompression = BI_RGB;
                SetStretchBltMode(dc, HALFTONE);
                SetBrushOrgEx(dc, 0, 0, std::ptr::null_mut());
                StretchDIBits(
                    dc,
                    x,
                    top,
                    w,
                    h,
                    0,
                    0,
                    picture.width as i32,
                    picture.height as i32,
                    picture.pixels.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                continue;
            }
            DrawTextW(
                dc,
                row.text.as_ptr(),
                (row.text.len() - 1) as i32,
                &mut rect,
                FLAGS | alignment,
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
        if let Some((width, color)) = self.page.border {
            let brush = CreateSolidBrush(color);
            let mut rect = client;
            for _ in 0..width {
                FrameRect(dc, &rect, brush);
                InflateRect(&mut rect, -1, -1);
            }
            DeleteObject(brush);
        }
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
            DeleteObject(self.bold);
        }
    }
}
