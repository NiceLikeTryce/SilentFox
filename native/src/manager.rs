use crate::{chrome, icons::Icon, packages::Entry};
use native_windows_gui as nwg;
use std::{cell::Cell, mem::zeroed};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

const HEADER: i32 = 107;
const ROW: i32 = 66;
pub struct Panel {
    pub install: nwg::Button,
    pub previous: nwg::Button,
    pub next: nwg::Button,
    pub actions: Vec<nwg::Button>,
    pub first: Cell<usize>,
    amount: Cell<usize>,
}
fn inset(w: i32) -> i32 {
    if w > 780 {
        (w - 720) / 2
    } else {
        16
    }
}
impl Panel {
    pub fn new(w: &nwg::Window) -> Result<Self, nwg::NwgError> {
        let mut actions = Vec::new();
        for _ in 0..6 {
            actions.push(chrome::button(w, "Manage extension")?);
        }
        Ok(Self {
            install: chrome::button(w, "Install from file…")?,
            previous: chrome::button(w, "Previous extensions")?,
            next: chrome::button(w, "Next extensions")?,
            actions,
            first: Cell::new(0),
            amount: Cell::new(1),
        })
    }
    pub fn layout(&self, w: u32, h: u32, open: bool, entries: &[Entry]) {
        let w = w as i32;
        let left = inset(w);
        let right = w - left;
        let per = (((h as i32 - HEADER - 175) / ROW).clamp(1, self.actions.len() as i32)) as usize;
        self.amount.set(per);
        let first = self.first.get().min(entries.len().saturating_sub(per));
        self.first.set(first);
        self.install.set_visible(open);
        if open {
            self.install.set_position(right - 140, HEADER + 22);
            self.install.set_size(140, 34);
        }
        for (i, b) in self.actions.iter().enumerate() {
            let e = entries.get(first + i);
            let visible = open && i < per && e.is_some();
            b.set_visible(visible);
            if visible {
                b.set_position(right - 51, HEADER + 153 + i as i32 * ROW);
                b.set_size(35, 30);
                b.set_text(&format!("Manage {}", e.unwrap().name));
            }
        }
        for (i, b) in [&self.previous, &self.next].into_iter().enumerate() {
            let visible = open && entries.len() > per;
            b.set_visible(visible);
            if visible {
                b.set_position(right - 84 + i as i32 * 42, HEADER + 106);
                b.set_size(36, 28);
            }
        }
        self.previous.set_enabled(first > 0);
        self.next.set_enabled(first + per < entries.len());
    }
    pub fn shift(&self, forward: bool) {
        self.first.set(if forward {
            self.first.get() + self.amount.get()
        } else {
            self.first.get().saturating_sub(self.amount.get())
        });
    }
    pub unsafe fn paint(&self, hwnd: isize, logical_width: u32, entries: &[Entry], filters: bool) {
        let mut ps: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        if dc == 0 {
            return;
        }
        let mut r: RECT = zeroed();
        GetClientRect(hwnd, &mut r);
        chrome::fill(dc, &r, 0x001a1715);
        let saved = SaveDC(dc);
        let scale = r.right as f32 / logical_width.max(1) as f32;
        let px = |n: i32| (n as f32 * scale).round() as i32;
        let rect = |x, y, x2, y2| RECT {
            left: px(x),
            top: px(y),
            right: px(x2),
            bottom: px(y2),
        };
        let left = inset(logical_width as i32);
        let right = logical_width as i32 - left;
        let text = |s: &str, x, y, x2, y2, height, weight, color| {
            let font = CreateFontW(
                -px(height),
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
                chrome::wide("Segoe UI").as_ptr(),
            );
            let old = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, color);
            DrawTextW(
                dc,
                chrome::wide(s).as_ptr(),
                -1,
                &mut rect(x, y, x2, y2),
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(dc, old);
            DeleteObject(font);
        };
        Icon::Extensions.paint(dc, rect(left, 20, left + 38, 59), chrome::CYAN);
        text(
            "Extensions",
            left + 48,
            16,
            right - 146,
            60,
            26,
            600,
            0x00f4efeb,
        );
        chrome::fill(dc, &rect(left, 71, right, 98), 0x0028231f);
        text(
            if filters {
                "Site protection   ·   Community filters active"
            } else {
                "Site protection   ·   No community filter pack loaded"
            },
            left + 12,
            71,
            right - 8,
            98,
            13,
            400,
            chrome::CYAN,
        );
        text(
            "Installed extensions",
            left,
            107,
            right - 90,
            136,
            16,
            600,
            0x00f4efeb,
        );
        if entries.is_empty() {
            text(
                "Install a Firefox extension package (.xpi) to get started.",
                left + 12,
                145,
                right - 8,
                191,
                14,
                400,
                0x00b9afaa,
            );
        }
        for (i, e) in entries
            .iter()
            .skip(self.first.get())
            .take(self.amount.get())
            .enumerate()
        {
            let y = 143 + i as i32 * ROW;
            chrome::fill(dc, &rect(left, y, right, y + 59), 0x002c2724);
            text(
                &e.name,
                left + 14,
                y + 3,
                right - 140,
                y + 31,
                16,
                600,
                0x00f4efeb,
            );
            let state = if !e.enabled {
                "Disabled"
            } else if e.status.starts_with("Inactive:") {
                "Inactive"
            } else {
                "Enabled"
            };
            text(
                state,
                right - 135,
                y + 3,
                right - 55,
                y + 31,
                13,
                500,
                chrome::CYAN,
            );
            let detail = if e.enabled {
                format!("{}   ·   {}", e.version, e.status)
            } else {
                e.version.clone()
            };
            text(
                &detail,
                left + 14,
                y + 29,
                right - 66,
                y + 55,
                12,
                400,
                0x00c4bab5,
            );
        }
        RestoreDC(dc, saved);
        EndPaint(hwnd, &ps);
    }
}
