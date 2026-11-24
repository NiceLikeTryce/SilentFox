use crate::{chrome, personalize::*};
use native_windows_gui as nwg;
use std::cell::Cell;
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
#[derive(Clone, Copy, PartialEq)]
pub enum Screen {
    Web,
    Home,
    Settings,
}
pub struct Surface {
    pub screen: Cell<Screen>,
    pub category: Cell<usize>,
    pub search: nwg::TextInput,
    pub filter: nwg::TextInput,
    pub settings_offset: Cell<usize>,
    pub max_offset: Cell<usize>,
    pub tiles: Vec<nwg::Button>,
    pub add: nwg::Button,
    pub categories: Vec<nwg::Button>,
    pub fields: Vec<nwg::Button>,
    pub import: nwg::Button,
}

#[cfg(test)]
#[test]
fn saved_engine_matches_the_start_page_hint_and_search_destination() {
    nwg::init().unwrap();
    let mut window = nwg::Window::default();
    nwg::Window::builder()
        .flags(nwg::WindowFlags::MAIN_WINDOW)
        .build(&mut window)
        .unwrap();
    let surface = Surface::new(&window).unwrap();
    let profile = tempfile::tempdir().unwrap();
    assert_eq!(
        Prefs::load(profile.path()).unwrap().search_hint(),
        "Search DuckDuckGo"
    );
    for (i, (name, host, parameter)) in [
        ("DuckDuckGo", "duckduckgo.com", "q"),
        ("Google", "www.google.com", "q"),
        ("Bing", "www.bing.com", "q"),
        ("Yahoo", "search.yahoo.com", "p"),
        ("Yandex", "yandex.com", "text"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(choices(5)[i], name);
        Prefs::update(profile.path(), |p| set(p, 5, i)).unwrap();
        let prefs = Prefs::load(profile.path()).unwrap();
        surface.layout(Screen::Home, 920, 650, 107, &prefs, &[]);
        let mut cue = [0u16; 64];
        unsafe {
            SendMessageW(
                surface.search.handle.hwnd().unwrap() as _,
                windows_sys::Win32::UI::Controls::EM_GETCUEBANNER,
                cue.as_mut_ptr() as _,
                cue.len() as _,
            );
        }
        let end = cue.iter().position(|c| *c == 0).unwrap();
        assert_eq!(
            String::from_utf16_lossy(&cue[..end]),
            format!("Search {name}")
        );
        let url = prefs.query("C++ & Rust");
        assert_eq!(url.host_str(), Some(host));
        assert_eq!(
            url.query_pairs().collect::<Vec<_>>(),
            [(parameter.into(), "C++ & Rust".into())]
        );
    }
}
impl Surface {
    pub fn new(w: &nwg::Window) -> Result<Self, nwg::NwgError> {
        let mut search = Default::default();
        nwg::TextInput::builder()
            .parent(w)
            .background_color(Some([32, 34, 35]))
            .build(&mut search)?;
        let mut filter = Default::default();
        nwg::TextInput::builder()
            .parent(w)
            .placeholder_text(Some("Find in Settings"))
            .background_color(Some([32, 34, 35]))
            .build(&mut filter)?;
        chrome::style_edit(&search, 9);
        chrome::style_edit(&filter, 9);
        let buttons = |names: &[&str]| {
            names
                .iter()
                .map(|s| chrome::button(w, s))
                .collect::<Result<Vec<_>, _>>()
        };
        Ok(Self {
            screen: Cell::new(Screen::Web),
            category: Cell::new(0),
            search,
            filter,
            settings_offset: Cell::new(0),
            max_offset: Cell::new(0),
            tiles: buttons(&["Shortcut"; 24])?,
            add: chrome::button(w, "Add shortcut")?,
            categories: buttons(&CATEGORIES)?,
            fields: buttons(&LABELS)?,
            import: chrome::button(w, "Import browser data…")?,
        })
    }
    pub fn layout(&self, screen: Screen, w: i32, h: i32, top: i32, p: &Prefs, tiles: &[Shortcut]) {
        self.screen.set(screen);
        let home = screen == Screen::Home;
        let settings = screen == Screen::Settings;
        let columns = ((w - 40) / 110).clamp(2, 6);
        let width = (w - 32).min(columns * 110);
        let left = (w - width) / 2;
        let y = top + ((h - top) / 5).clamp(25, 128);
        self.search.set_visible(home && p.home_search);
        if home {
            self.search.set_placeholder_text(Some(&p.search_hint()));
            self.search.set_position(left, y);
            self.search.set_size(width as _, 36);
        }
        let cap = (columns as usize * p.shortcut_rows).min(self.tiles.len());
        let n = tiles.len().min(cap);
        for (i, b) in self.tiles.iter().enumerate() {
            let on = home && i < n;
            b.set_visible(on);
            if on {
                let s = &tiles[i];
                b.set_text(&s.name);
                b.set_position(
                    left + (i as i32 % columns) * width / columns,
                    y + 57 + (i as i32 / columns) * 70,
                );
                b.set_size((width / columns - 6) as _, 61);
            }
        }
        self.add.set_visible(home && n < cap);
        if home && n < cap {
            self.add.set_position(
                left + (n as i32 % columns) * width / columns,
                y + 57 + (n as i32 / columns) * 70,
            );
            self.add.set_size((width / columns - 6) as _, 61);
        }
        let nav = if w < 600 { 114 } else { 174 };
        let right = w - 16;
        for (i, b) in self.categories.iter().enumerate() {
            b.set_visible(settings);
            if settings {
                b.set_position(8, top + 55 + i as i32 * 40);
                b.set_size((nav - 16) as _, 34);
            }
        }
        self.filter.set_visible(settings);
        if settings {
            let width = (right - nav - 125).clamp(90, 245);
            self.filter.set_position(right - width, top + 12);
            self.filter.set_size(width as _, 29);
        }
        let term = self.filter.text().trim().to_lowercase();
        let matches = |i: usize| {
            if term.is_empty() {
                GROUP[i] == self.category.get()
            } else {
                LABELS[i].to_lowercase().contains(&term)
            }
        };
        let available = ((h - top - 70) / 41).max(1) as usize;
        let count = (0..self.fields.len()).filter(|i| matches(*i)).count();
        let import = settings
            && ((term.is_empty() && self.category.get() == 0)
                || (!term.is_empty()
                    && "import browser data firefox chrome bookmarks".contains(&term)));
        self.max_offset
            .set((count + import as usize).saturating_sub(available));
        let offset = self.settings_offset.get().min(self.max_offset.get());
        self.settings_offset.set(offset);
        let mut position = 0usize;
        let mut row = 0;
        for (i, b) in self.fields.iter().enumerate() {
            let matched = matches(i);
            let on = settings && matched && (offset..offset + available).contains(&position);
            if matched {
                position += 1
            }
            b.set_visible(on);
            if on {
                b.set_text(&field_caption(p, i));
                if i == REMOVE_THEME {
                    b.set_enabled(p.active_theme().is_some());
                }
                b.set_position(nav + 16, top + 62 + row * 41);
                b.set_size((right - nav - 16).max(90) as _, 35);
                row += 1;
            }
        }
        self.import
            .set_visible(import && (offset..offset + available).contains(&position));
        if settings {
            self.import.set_position(nav + 16, top + 65 + row * 41);
            self.import.set_size(192, 34);
        }
    }
    pub unsafe fn paint(&self, h: isize, w: u32) {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(h, &mut ps);
        if dc == 0 {
            return;
        }
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(h, &mut r);
        let palette = crate::theme::current();
        chrome::fill(dc, &r, palette.panel);
        let scale = r.right as f32 / w.max(1) as f32;
        let px = |v: i32| (v as f32 * scale).round() as i32;
        let saved = SaveDC(dc);
        let title = |label: &str, left: i32, right: i32| {
            let f = CreateFontW(
                -px(22),
                0,
                0,
                0,
                600,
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
            let old = SelectObject(dc, f);
            SetTextColor(dc, palette.panel_ink);
            SetBkMode(dc, TRANSPARENT as i32);
            DrawTextW(
                dc,
                chrome::wide(label).as_ptr(),
                -1,
                &mut RECT {
                    left: px(left),
                    top: px(10),
                    right: px(right),
                    bottom: px(52),
                },
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(dc, old);
            DeleteObject(f);
        };
        if self.screen.get() == Screen::Settings {
            let nav = if w < 600 { 114 } else { 174 };
            chrome::fill(
                dc,
                &RECT {
                    right: px(nav),
                    ..r
                },
                crate::theme::mix(palette.panel, palette.panel_ink, 5),
            );
            title("Settings", 16, nav);
            title(
                if self.filter.text().is_empty() {
                    CATEGORIES[self.category.get()]
                } else {
                    "Search results"
                },
                nav + 16,
                w as i32 - 8,
            );
        }
        RestoreDC(dc, saved);
        EndPaint(h, &ps);
    }
}
