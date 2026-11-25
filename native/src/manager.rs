use crate::{chrome, icons::Icon, packages::Entry};
use native_windows_gui as nwg;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    mem::zeroed,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

const HEADER: i32 = 107;
const ROW: i32 = 66;
pub const SWITCH_TIMER: usize = 0xC071;
const SLIDE: Duration = Duration::from_millis(165);
struct Motion {
    start: Instant,
    from: f32,
    to: f32,
}
impl Motion {
    fn position(&self) -> f32 {
        let t = (self.start.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
        self.from + (self.to - self.from) * t * t * (3.0 - 2.0 * t)
    }
}
pub struct Panel {
    owner: nwg::ControlHandle,
    pub search_host: nwg::ExternCanvas,
    pub search_clip: nwg::ExternCanvas,
    pub search: nwg::TextInput,
    pub submit: nwg::Button,
    pub add: nwg::Button,
    pub browse: nwg::Button,
    pub installed: nwg::Button,
    pub themes: nwg::Button,

    pub previous: nwg::Button,
    pub next: nwg::Button,

    pub switches: Vec<nwg::Button>,
    pub more: Vec<nwg::Button>,
    pub status: std::cell::RefCell<String>,
    pub first: Cell<usize>,
    amount: Cell<usize>,
    motions: RefCell<HashMap<String, Motion>>,
}
fn inset(w: i32) -> i32 {
    sidebar(w) + 12 + (w - 1080).max(0) / 2
}
fn sidebar(w: i32) -> i32 {
    if w >= 760 {
        221
    } else {
        159
    }
}
impl Panel {
    pub fn new(w: &nwg::Window) -> Result<Self, nwg::NwgError> {
        let mut search = Default::default();
        let mut search_host = Default::default();
        let mut search_clip = Default::default();
        nwg::ExternCanvas::builder()
            .parent(Some(w))
            .title("Add-on search field")
            .build(&mut search_host)?;
        nwg::ExternCanvas::builder()
            .parent(Some(&search_host))
            .title("Add-on search text")
            .build(&mut search_clip)?;
        nwg::TextInput::builder()
            .parent(&search_clip)
            .limit(100)
            .placeholder_text(Some("Search addons.mozilla.org"))
            .build(&mut search)?;
        chrome::style_edit(&search, 7);
        let mut switches = Vec::new();
        let mut more = Vec::new();
        for _ in 0..6 {
            switches.push(chrome::button(w, "Toggle extension")?);
            more.push(chrome::button(w, "More options")?);
        }
        Ok(Self {
            owner: w.handle,
            search,
            search_host,
            search_clip,
            submit: chrome::button(w, "Search")?,
            add: chrome::button(w, "Add to SilentFox")?,
            browse: chrome::button(w, "Browse extensions")?,
            installed: chrome::button(w, "My extensions")?,
            themes: chrome::button(w, "Themes")?,
            previous: chrome::button(w, "Previous extensions")?,
            next: chrome::button(w, "Next extensions")?,
            switches,
            more,
            first: Cell::new(0),
            status: Default::default(),
            amount: Cell::new(1),
            motions: Default::default(),
        })
    }
    pub fn layout(
        &self,
        w: u32,
        h: u32,
        manager_host: Option<nwg::ControlHandle>,
        catalog: bool,
        offer: Option<&silentfox::catalog::Offer>,
        entries: &[Entry],
    ) {
        let open = manager_host.is_some();
        let header = if open { 0 } else { HEADER };
        let w = w as i32;
        let left = inset(w);
        let right = w - if w >= 760 {
            (w - 1020).max(0) / 2 + 20
        } else {
            16
        };
        let per = (((h as i32 - HEADER - 220) / ROW).clamp(1, self.switches.len() as i32)) as usize;
        if open || catalog {
            let parent = manager_host.unwrap_or(self.owner).hwnd().unwrap() as isize;
            let move_controls = [self.search_host.handle, self.submit.handle, self.add.handle];
            for control in move_controls.into_iter().chain(
                [
                    &self.installed,
                    &self.browse,
                    &self.themes,
                    &self.previous,
                    &self.next,
                ]
                .into_iter()
                .chain(&self.switches)
                .chain(&self.more)
                .filter(|_| open)
                .map(|button| button.handle),
            ) {
                let hwnd = control.hwnd().unwrap() as isize;
                unsafe {
                    if GetParent(hwnd) != parent {
                        SetParent(hwnd, parent);
                    }
                }
            }
        }
        self.search_host.set_visible(open || catalog);
        self.submit.set_visible(open || catalog);
        self.add.set_visible(catalog && offer.is_some());
        if open || catalog {
            let start = if open { left } else { 16 };
            let mut end = if open { right } else { w - 16 };
            if catalog {
                if offer.is_some() {
                    self.add.set_text("Add to SilentFox");
                    self.add.set_position(end - 144, header + 12);
                    self.add.set_size(144, 30);
                    end -= 152;
                }
            }
            let width = (end - start - 85).max(58) as u32;
            self.search_host.set_position(start, header + 12);
            self.search_host.set_size(width, 30);
            self.search_clip.set_position(13, 3);
            self.search_clip
                .set_size(width - 26, chrome::EDIT_VIEWPORT_HEIGHT);
            self.search.set_position(-5, -3);
            self.search.set_size(width - 16, 30);
            self.submit.set_position(end - 78, header + 12);
            self.submit.set_size(78, 30);
        }
        self.installed.set_visible(open);
        self.browse.set_visible(open);
        self.themes.set_visible(open);
        if open {
            for (i, button) in [&self.installed, &self.browse, &self.themes]
                .iter()
                .enumerate()
            {
                button.set_position(8, header + 61 + i as i32 * 49);
                button.set_size((sidebar(w) - 16) as _, 42);
            }
        }
        self.amount.set(per);
        let first = self.first.get().min(entries.len().saturating_sub(per));
        self.first.set(first);
        for (i, switch) in self.switches.iter().enumerate() {
            let e = entries.get(first + i);
            let visible = open && i < per && e.is_some();
            switch.set_visible(visible);
            let more = &self.more[i];
            more.set_visible(visible);
            if visible {
                let row = e.unwrap();
                let top = header + if w < 555 { 209 } else { 198 } + i as i32 * ROW;
                more.set_position(right - 48, top);
                more.set_size(40, 32);
                more.set_text(&format!("More options for {} ({})", row.name, row.status));
                switch.set_position(right - 109, top);
                switch.set_size(54, 32);
                switch.set_text(&format!(
                    "Turn {} {} ({})",
                    if row.enabled { "off" } else { "on" },
                    row.name,
                    row.status
                ));
            }
        }
        for (i, b) in [&self.previous, &self.next].into_iter().enumerate() {
            let visible = open && entries.len() > per;
            b.set_visible(visible);
            if visible {
                b.set_position(right - 84 + i as i32 * 42, header + 148);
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
    pub fn animate(&self, hwnd: isize, old: &[Entry], new: &[Entry]) {
        let mut motions = self.motions.borrow_mut();
        for row in new {
            if old
                .iter()
                .any(|previous| previous.key == row.key && previous.enabled != row.enabled)
            {
                let to = u8::from(row.enabled) as f32;
                let from = motions.get(&row.key).map_or(1.0 - to, Motion::position);
                motions.insert(
                    row.key.clone(),
                    Motion {
                        start: Instant::now(),
                        from,
                        to,
                    },
                );
            }
        }
        if !motions.is_empty() {
            unsafe {
                SetTimer(hwnd, SWITCH_TIMER, 15, None);
            }
        }
    }
    pub fn slide_position(&self, row: &Entry) -> f32 {
        self.motions
            .borrow()
            .get(&row.key)
            .map_or(u8::from(row.enabled) as f32, Motion::position)
    }
    pub fn tick(&self, hwnd: isize) {
        let mut motions = self.motions.borrow_mut();
        motions.retain(|_, motion| motion.start.elapsed() < SLIDE);
        for switch in &self.switches {
            unsafe {
                InvalidateRect(switch.handle.hwnd().unwrap() as _, std::ptr::null(), 0);
            }
        }
        if motions.is_empty() {
            unsafe {
                KillTimer(hwnd, SWITCH_TIMER);
            }
        }
    }
    pub fn update_switches(&self, entries: &[Entry], busy: bool, private: bool) {
        for (index, button) in self.switches.iter().enumerate() {
            if let Some(row) = entries.get(self.first.get() + index) {
                let label = format!(
                    "Turn {} {} ({})",
                    if row.enabled { "off" } else { "on" },
                    row.name,
                    row.status
                );
                if button.text() != label {
                    button.set_text(&label);
                }
                let enabled = !busy
                    && !row.status.ends_with(" queued")
                    && !(private && (row.key.starts_with("engine:") || row.key == "web:ubo"));
                if button.enabled() != enabled {
                    button.set_enabled(enabled);
                }
            }
        }
    }
    pub unsafe fn paint(&self, hwnd: isize, logical_width: u32, entries: &[Entry]) {
        let mut ps: PAINTSTRUCT = zeroed();
        let screen = BeginPaint(hwnd, &mut ps);
        if screen == 0 {
            return;
        }
        let mut r: RECT = zeroed();
        GetClientRect(hwnd, &mut r);
        let buffer = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, r.right, r.bottom);
        let previous = if buffer != 0 && bitmap != 0 {
            SelectObject(buffer, bitmap)
        } else {
            0
        };
        let dc = if previous == 0 { screen } else { buffer };
        let palette = crate::theme::current();
        chrome::fill(dc, &r, palette.panel);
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
        let narrow = logical_width < 555;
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
                    sidebar(logical_width as i32),
                    (r.bottom as f32 / scale) as i32,
                ),
                crate::theme::mix(palette.panel, palette.panel_ink, 5),
            );
            text(
                "Add-ons Manager",
                13,
                12,
                sidebar(logical_width as i32) - 8,
                49,
                if logical_width >= 760 { 20 } else { 16 },
                600,
                palette.panel_ink,
            );
        }
        Icon::Extensions.paint(dc, rect(left, 58, left + 36, 96), palette.accent);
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
            palette.panel_ink,
        );
        let status = self.status.borrow();
        if !status.is_empty() {
            text(&status, left, 99, right, 145, 13, 400, palette.accent);
        }
        text(
            "Installed extensions",
            left,
            149,
            right - 90,
            178,
            16,
            600,
            palette.panel_ink,
        );
        if entries.is_empty() {
            text(
                "Search Mozilla Add-ons above to add an extension to SilentFox.",
                left + 12,
                187,
                right - 8,
                233,
                14,
                400,
                crate::theme::mix(palette.panel, palette.panel_ink, 76),
            );
        }
        for (i, e) in entries
            .iter()
            .skip(self.first.get())
            .take(self.amount.get())
            .enumerate()
        {
            let y = 185 + i as i32 * ROW;
            chrome::fill(
                dc,
                &rect(left, y, right, y + 59),
                crate::theme::mix(palette.panel, palette.panel_ink, 8),
            );
            text(
                &e.name,
                left + 14,
                y + 3,
                if narrow { right - 10 } else { right - 184 },
                y + 31,
                16,
                600,
                palette.panel_ink,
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
                right - 180,
                if narrow { y + 24 } else { y + 13 },
                right - 112,
                if narrow { y + 56 } else { y + 45 },
                13,
                500,
                match state {
                    "Enabled" => 0x008cdda0,
                    "Disabled" => 0x008080ff,
                    _ => 0x007cc8ef,
                },
            );
            let detail = format!("{}   ·   {}", e.version, e.status);
            text(
                &detail,
                left + 14,
                y + 29,
                if narrow { right - 182 } else { right - 180 },
                y + 55,
                12,
                400,
                crate::theme::mix(palette.panel, palette.panel_ink, 80),
            );
        }
        RestoreDC(dc, saved);
        if previous != 0 {
            BitBlt(screen, 0, 0, r.right, r.bottom, buffer, 0, 0, SRCCOPY);
            SelectObject(buffer, previous);
        }
        if bitmap != 0 {
            DeleteObject(bitmap);
        }
        if buffer != 0 {
            DeleteDC(buffer);
        }
        EndPaint(hwnd, &ps);
    }
}
