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
const ROW: i32 = 76;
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
            let width = if open {
                (end - start - 150).clamp(180, 320) as u32
            } else {
                (end - start - 85).max(58) as u32
            };
            let search_x = if open { end - width as i32 - 42 } else { start };
            self.search_host.set_position(search_x, header + 16);
            self.search_host.set_size(width, 32);
            self.search_clip.set_position(14, 4);
            self.search_clip
                .set_size(width - 28, chrome::EDIT_VIEWPORT_HEIGHT);
            self.search.set_position(-5, -3);
            self.search.set_size(width - 18, 32);
            if open {
                self.submit.set_position(end - 36, header + 16);
                self.submit.set_size(34, 32);
            } else {
                self.submit.set_position(end - 78, header + 16);
                self.submit.set_size(78, 32);
            }
        }
        self.installed.set_visible(open);
        self.browse.set_visible(open);
        self.themes.set_visible(open);
        if open {
            for (i, button) in [&self.installed, &self.themes, &self.browse]
                .iter()
                .enumerate()
            {
                button.set_position(14, header + 72 + i as i32 * 48);
                button.set_size((sidebar(w) - 28) as _, 40);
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
                let top = header + 168 + i as i32 * ROW + 16;
                more.set_position(right - 46, top);
                more.set_size(34, 32);
                more.set_text(&format!("More options for {} ({})", row.name, row.status));
                switch.set_position(right - 98, top);
                switch.set_size(48, 32);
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
                b.set_position(right - 84 + i as i32 * 42, header + 126);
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
            Icon::Extensions.paint(dc, rect(18, 22, 42, 46), palette.accent);
            text(
                "Add-ons",
                50,
                16,
                sidebar(logical_width as i32) - 12,
                52,
                20,
                600,
                palette.panel_ink,
            );
            chrome::fill(
                dc,
                &rect(16, 232, sidebar(logical_width as i32) - 16, 233),
                crate::theme::mix(palette.panel, palette.panel_ink, 12),
            );
        }
        if logical_width >= 760 {
            let search_w = (right - left - 150).clamp(180, 320);
            let label_right = right - search_w - 54;
            text(
                "Find more add-ons",
                (label_right - 132).max(left),
                16,
                label_right,
                48,
                13,
                400,
                crate::theme::mix(palette.panel, palette.panel_ink, 72),
            );
        }
        text(
            if logical_width >= 760 {
                "Manage Your Extensions"
            } else {
                "Extensions"
            },
            left,
            60,
            right,
            102,
            22,
            600,
            palette.panel_ink,
        );
        let status = self.status.borrow();
        if !status.is_empty() {
            text(&status, left, 100, right, 126, 13, 400, palette.accent);
        }
        text(
            "Installed",
            left,
            128,
            right - 90,
            156,
            14,
            600,
            palette.panel_ink,
        );
        if entries.is_empty() {
            text(
                "Search Mozilla Add-ons above to add an extension to SilentFox.",
                left + 12,
                172,
                right - 8,
                218,
                14,
                400,
                crate::theme::mix(palette.panel, palette.panel_ink, 76),
            );
        }
        let card_bg = crate::theme::mix(palette.panel, palette.panel_ink, 7);
        let card_border = crate::theme::mix(palette.panel, palette.panel_ink, 14);
        let dark = chrome::relative_luminance(palette.panel) < 0.3;
        for (i, e) in entries
            .iter()
            .skip(self.first.get())
            .take(self.amount.get())
            .enumerate()
        {
            let y = 168 + i as i32 * ROW;
            let card = rect(left, y, right, y + 64);
            let cw = (card.right - card.left).max(1) as f32;
            let ch = (card.bottom - card.top).max(1) as f32;
            let rad = (20.0 * scale).round();
            chrome::rounded_fill(
                dc,
                (card.left as f32, card.top as f32, cw, ch),
                Some(rad),
                card_bg,
                255,
            );
            chrome::rounded_stroke(
                dc,
                (
                    card.left as f32 + 0.5,
                    card.top as f32 + 0.5,
                    (cw - 1.0).max(1.0),
                    (ch - 1.0).max(1.0),
                ),
                rad,
                1.0,
                card_border,
                255,
            );
            let badge = rect(left + 16, y + 18, left + 44, y + 46);
            chrome::rounded_fill(
                dc,
                (
                    badge.left as f32,
                    badge.top as f32,
                    (badge.right - badge.left) as f32,
                    (badge.bottom - badge.top) as f32,
                ),
                Some((12.0 * scale).round()),
                if e.enabled {
                    crate::theme::mix(card_bg, if dark { 0x00ff99b9 } else { palette.accent }, 24)
                } else {
                    crate::theme::mix(card_bg, palette.panel_ink, 8)
                },
                255,
            );
            Icon::Extensions.paint(
                dc,
                rect(left + 21, y + 23, left + 39, y + 41),
                if e.enabled {
                    if dark { 0x00ff99b9 } else { palette.accent }
                } else {
                    crate::theme::mix(card_bg, palette.panel_ink, 45)
                },
            );
            let title = if e.enabled {
                e.name.clone()
            } else {
                format!("{} (disabled)", e.name)
            };
            text(
                &title,
                left + 58,
                y + 10,
                if narrow { right - 108 } else { right - 114 },
                y + 34,
                15,
                600,
                if e.enabled {
                    palette.panel_ink
                } else {
                    crate::theme::mix(card_bg, palette.panel_ink, 64)
                },
            );
            let detail = format!("{}  ·  {}", e.version, e.status);
            text(
                &detail,
                left + 58,
                y + 34,
                right - 114,
                y + 56,
                12,
                400,
                crate::theme::mix(card_bg, palette.panel_ink, 56),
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
