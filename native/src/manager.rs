use crate::{chrome, icons::Icon, packages::Entry};
use native_windows_gui as nwg;
use std::{cell::Cell, mem::zeroed};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

const HEADER: i32 = 107;
const ROW: i32 = 66;
pub struct Panel {
    pub search: nwg::TextInput,
    pub submit: nwg::Button,
    pub add: nwg::Button,
    pub browse: nwg::Button,
    pub installed: nwg::Button,
    pub install: nwg::Button,
    pub find: nwg::Button,
    pub previous: nwg::Button,
    pub next: nwg::Button,
    pub actions: Vec<nwg::Button>,
    pub switches: Vec<nwg::Button>,
    pub status: std::cell::RefCell<String>,
    pub first: Cell<usize>,
    amount: Cell<usize>,
}
fn inset(w: i32) -> i32 {
    if w >= 760 {
        194 + (w - 1020).max(0) / 2
    } else {
        144
    }
}
impl Panel {
    pub fn new(w: &nwg::Window) -> Result<Self, nwg::NwgError> {
        let mut search = Default::default();
        nwg::TextInput::builder()
            .parent(w)
            .limit(100)
            .placeholder_text(Some("Search addons.mozilla.org"))
            .background_color(Some([32, 34, 35]))
            .build(&mut search)?;
        let mut actions = Vec::new();
        let mut switches = Vec::new();
        for _ in 0..6 {
            actions.push(chrome::button(w, "Manage extension")?);
            switches.push(chrome::button(w, "Toggle extension")?);
        }
        Ok(Self {
            search,
            submit: chrome::button(w, "Search")?,
            add: chrome::button(w, "Add to Firefox")?,
            browse: chrome::button(w, "Browse extensions")?,
            installed: chrome::button(w, "My extensions")?,
            find: chrome::button(w, "Add add-on…")?,
            install: chrome::button(w, "Install from file…")?,
            previous: chrome::button(w, "Previous extensions")?,
            next: chrome::button(w, "Next extensions")?,
            actions,
            switches,
            first: Cell::new(0),
            status: Default::default(),
            amount: Cell::new(1),
        })
    }
    pub fn layout(
        &self,
        w: u32,
        h: u32,
        open: bool,
        catalog: bool,
        offer: Option<&cove_native::catalog::Offer>,
        entries: &[Entry],
    ) {
        let w = w as i32;
        let left = inset(w);
        let right = w - if w >= 760 {
            (w - 1020).max(0) / 2 + 20
        } else {
            16
        };
        let per = (((h as i32 - HEADER - 220) / ROW).clamp(1, self.actions.len() as i32)) as usize;
        self.search.set_visible(open || catalog);
        self.submit.set_visible(open || catalog);
        self.add.set_visible(catalog && offer.is_some());
        if open || catalog {
            let start = if open { left } else { 16 };
            let mut end = if open { right } else { w - 16 };
            if catalog {
                if let Some(offer) = offer {
                    self.add
                        .set_text(if entries.iter().any(|e| e.id == offer.guid) {
                            "Manage extension"
                        } else {
                            "Add to Firefox"
                        });
                    self.add.set_position(end - 144, HEADER + 12);
                    self.add.set_size(144, 30);
                    end -= 152;
                }
            }
            self.search.set_position(start, HEADER + 16);
            self.search.set_size((end - start - 85).max(80) as u32, 23);
            self.submit.set_position(end - 78, HEADER + 12);
            self.submit.set_size(78, 30);
        }
        self.installed.set_visible(open);
        self.browse.set_visible(open);
        self.install.set_visible(open);
        self.find.set_visible(open);
        if open {
            for (i, button) in [&self.installed, &self.find, &self.install, &self.browse]
                .iter()
                .enumerate()
            {
                button.set_position(8, HEADER + 61 + i as i32 * 39);
                button.set_size(if w >= 760 { 166 } else { 128 }, 34);
            }
        }
        self.amount.set(per);
        let first = self.first.get().min(entries.len().saturating_sub(per));
        self.first.set(first);
        for (i, b) in self.actions.iter().enumerate() {
            let e = entries.get(first + i);
            let visible = open && i < per && e.is_some();
            let switch = &self.switches[i];
            switch.set_visible(visible);
            b.set_visible(visible);
            if visible {
                let row = e.unwrap();
                switch.set_position(right - 148, HEADER + 194 + i as i32 * ROW);
                switch.set_size(54, 32);
                switch.set_text(&format!(
                    "Turn {} {} ({})",
                    if row.enabled { "off" } else { "on" },
                    row.name,
                    row.status
                ));
                b.set_position(right - 87, HEADER + 195 + i as i32 * ROW);
                b.set_size(78, 30);
                b.set_text(&format!("Remove {} ({})", row.name, row.status));
            }
        }
        for (i, b) in [&self.previous, &self.next].into_iter().enumerate() {
            let visible = open && entries.len() > per;
            b.set_visible(visible);
            if visible {
                b.set_position(right - 84 + i as i32 * 42, HEADER + 148);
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
    pub unsafe fn paint(&self, hwnd: isize, logical_width: u32, entries: &[Entry]) {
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
        let right = logical_width as i32
            - if logical_width >= 760 {
                (logical_width as i32 - 1020).max(0) / 2 + 20
            } else {
                16
            };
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
        {
            chrome::fill(
                dc,
                &rect(
                    0,
                    0,
                    if logical_width >= 760 { 183 } else { 139 },
                    (r.bottom as f32 / scale) as i32,
                ),
                0x00241f1c,
            );
            text("Add-ons Manager", 17, 12, 179, 49, 18, 600, 0x00f4efeb);
        }
        Icon::Extensions.paint(dc, rect(left, 58, left + 36, 96), chrome::CYAN);
        text(
            if logical_width >= 760 {
                "Manage your extensions"
            } else {
                "Extensions"
            },
            left + 48,
            53,
            right,
            99,
            22,
            600,
            0x00f4efeb,
        );
        let status = self.status.borrow();
        if !status.is_empty() {
            text(&status, left, 99, right, 145, 13, 400, chrome::CYAN);
        }
        text(
            "Installed extensions",
            left,
            149,
            right - 90,
            178,
            16,
            600,
            0x00f4efeb,
        );
        if entries.is_empty() {
            text(
                "Find an extension above or install a local XPI file.",
                left + 12,
                187,
                right - 8,
                233,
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
            let y = 185 + i as i32 * ROW;
            chrome::fill(dc, &rect(left, y, right, y + 59), 0x002c2724);
            text(
                &e.name,
                left + 14,
                y + 3,
                right - 219,
                y + 31,
                16,
                600,
                0x00f4efeb,
            );
            let state = if e.status.ends_with(" queued") {
                "Pending"
            } else if !e.enabled {
                "Disabled"
            } else if e.status.starts_with("Inactive:") {
                "Inactive"
            } else {
                "Enabled"
            };
            text(
                state,
                right - 217,
                y + 3,
                right - 151,
                y + 31,
                13,
                500,
                chrome::CYAN,
            );
            let detail = format!("{}   ·   {}", e.version, e.status);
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
