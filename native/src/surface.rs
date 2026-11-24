use crate::{
    chrome,
    home_page::{self, Background, Bitmap},
    personalize::*,
};
use native_windows_gui as nwg;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};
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
    search_clip: chrome::SearchClip,
    pub settings_offset: Cell<usize>,
    pub max_offset: Cell<usize>,
    pub tiles: Vec<nwg::Button>,
    pub add: nwg::Button,
    pub customize: nwg::Button,
    pub weather: nwg::Button,
    background: RefCell<(Background, Option<Bitmap>)>,
    search_backdrop: RefCell<Option<chrome::EditBackdrop>>,
    search_bounds: Cell<Option<RECT>>,
    pub categories: Vec<nwg::Button>,
    pub fields: Vec<nwg::Button>,
    pub import: nwg::Button,
}

fn settings_column(width: i32, sidebar: i32) -> (i32, i32) {
    let available = (width - sidebar).max(1);
    let column = (available - 32).clamp(90, 540);
    let left = sidebar + ((available - column) / 2).max(8);
    (left, left + column)
}
fn settings_sidebar(width: i32) -> i32 {
    if width < 600 {
        139
    } else {
        216
    }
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
        let search_clip = chrome::SearchClip::new(w, false)?;
        let mut search = Default::default();
        nwg::TextInput::builder()
            .parent(search_clip.handle())
            .build(&mut search)?;
        let mut filter = Default::default();
        nwg::TextInput::builder()
            .parent(search_clip.handle())
            .placeholder_text(Some("Find in Settings"))
            .build(&mut filter)?;
        chrome::style_blended_edit(&search, 9);
        chrome::style_centered_edit(&filter, 9);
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
            search_clip,
            settings_offset: Cell::new(0),
            max_offset: Cell::new(0),
            tiles: buttons(&["Shortcut"; 24])?,
            add: chrome::button(w, "Add shortcut")?,
            customize: chrome::button(w, "Customize")?,
            weather: chrome::button(w, "Set weather location")?,
            background: Default::default(),
            search_backdrop: Default::default(),
            search_bounds: Cell::new(None),
            categories: buttons(&CATEGORIES)?,
            fields: buttons(&LABELS)?,
            import: chrome::button(w, "Import browser data…")?,
        })
    }
    pub fn layout(&self, screen: Screen, w: i32, h: i32, top: i32, p: &Prefs, tiles: &[Shortcut]) {
        self.screen.set(screen);
        let home = screen == Screen::Home;
        let settings = screen == Screen::Settings;
        self.customize.set_visible(home);
        self.weather.set_visible(home && p.show_weather);
        if home {
            self.customize.set_position(w - 136, (h - 48).max(top + 2));
            self.customize.set_size(117, 32);
            self.weather.set_position(16, top + 13);
            self.weather.set_size((w - 32).clamp(210, 352) as _, 36);
            let mut background = self.background.borrow_mut();
            if background.0 != p.home_background {
                let image = match &p.home_background {
                    Background::Image(key) => home_page::wallpaper(key),
                    _ => None,
                };
                *background = (p.home_background.clone(), image);
                self.invalidate_search_backdrop();
            }
        }
        let columns = ((w - 40) / 110).clamp(2, 6);
        let width = (w - 32).min(columns * 110);
        let left = (w - width) / 2;
        let y = top + ((h - top) / 5).clamp(if p.show_weather { 58 } else { 25 }, 128);
        self.search.set_visible(home && p.home_search);
        self.search_clip
            .set_visible(home && p.home_search || settings);
        self.search_bounds.set(None);
        if home && p.home_search {
            self.search.set_placeholder_text(Some(&p.search_hint()));
            self.place_search(&self.search, left, y, width, 36, top);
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
        let nav = settings_sidebar(w);
        let (left, right) = settings_column(w, nav);
        for (i, b) in self.categories.iter().enumerate() {
            b.set_visible(settings);
            if settings {
                b.set_position(8, top + 55 + i as i32 * 45);
                b.set_size((nav - 16) as _, 38);
            }
        }
        self.filter.set_visible(settings);
        if settings {
            let width = (right - left).clamp(90, 245);
            self.place_search(&self.filter, right - width, top + 12, width, 29, top);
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
                b.set_position(left, top + 62 + row * 41);
                b.set_size((right - left).max(90) as _, 35);
                row += 1;
            }
        }
        self.import
            .set_visible(import && (offset..offset + available).contains(&position));
        if settings {
            self.import.set_position(left, top + 65 + row * 41);
            self.import.set_size(192, 34);
        }
    }
    fn place_search(
        &self,
        edit: &nwg::TextInput,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        canvas_top: i32,
    ) {
        let rect = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        self.search_clip.place(edit, rect);
        self.search_bounds.set(Some(RECT {
            top: rect.top - canvas_top,
            bottom: rect.bottom - canvas_top,
            ..rect
        }));
    }
    fn search_rect(&self, px: impl Fn(i32) -> i32) -> Option<RECT> {
        let rect = self.search_bounds.get()?;
        Some(RECT {
            left: px(rect.left),
            top: px(rect.top),
            right: px(rect.right),
            bottom: px(rect.bottom),
        })
    }
    pub unsafe fn focus_search_at(&self, canvas: isize, width: u32, point: POINT) -> bool {
        if self.search_bounds.get().is_none() {
            return false;
        }
        let mut bounds: RECT = std::mem::zeroed();
        GetClientRect(canvas, &mut bounds);
        let scale = bounds.right as f32 / width.max(1) as f32;
        if self
            .search_rect(|v| (v as f32 * scale).round() as i32)
            .is_some_and(|rect| PtInRect(&rect, point) != 0)
        {
            let edit = if self.screen.get() == Screen::Settings {
                &self.filter
            } else {
                &self.search
            };
            SetFocus(edit.handle.hwnd().unwrap() as _);
            return true;
        }
        false
    }
    pub unsafe fn paint(&self, h: isize, w: u32) {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(h, &mut ps);
        if dc == 0 {
            return;
        }
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(h, &mut r);
        if self.screen.get() == Screen::Home {
            chrome::buffered(dc, r, |buffer| self.paint_contents(buffer, r, w));
        } else {
            self.paint_contents(dc, r, w);
        }
        EndPaint(h, &ps);
    }
    pub fn invalidate_search_backdrop(&self) {
        self.search_backdrop.borrow_mut().take();
    }
    pub unsafe fn paint_search_backdrop(&self, canvas: isize, edit: isize, dc: isize) -> isize {
        chrome::EditBackdrop::paint(
            &mut self.search_backdrop.borrow_mut(),
            edit,
            canvas,
            dc,
            |buffer, rect| {
                self.paint_home_behind(canvas, edit, buffer, rect);
                chrome::translucent_field(buffer, rect, false);
            },
        )
    }
    pub unsafe fn paint_home_behind(&self, canvas: isize, control: isize, dc: isize, rect: RECT) {
        let mut backdrop: RECT = std::mem::zeroed();
        GetClientRect(canvas, &mut backdrop);
        MapWindowPoints(canvas, control, (&mut backdrop as *mut RECT).cast(), 2);
        let saved = SaveDC(dc);
        IntersectClipRect(dc, rect.left, rect.top, rect.right, rect.bottom);
        self.paint_home_background(dc, backdrop, rect);
        RestoreDC(dc, saved);
    }
    unsafe fn paint_home_background(&self, dc: isize, canvas: RECT, paint: RECT) {
        let background = self.background.borrow();
        let color = match background.0 {
            Background::Color(color) => color,
            _ => crate::theme::current().panel,
        };
        chrome::fill(dc, &paint, color);
        if let Some(image) = background.1.as_ref() {
            image.paint(dc, canvas, true);
        }
    }
    unsafe fn paint_contents(&self, dc: isize, r: RECT, w: u32) {
        let palette = crate::theme::current();
        let home = self.screen.get() == Screen::Home;
        if home {
            self.paint_home_background(dc, r, r);
        } else {
            chrome::fill(dc, &r, palette.panel);
        }
        let scale = r.right as f32 / w.max(1) as f32;
        let px = |v: i32| (v as f32 * scale).round() as i32;
        if let Some(search) = self.search_rect(px) {
            if home {
                chrome::translucent_field(dc, search, true);
            } else {
                chrome::capsule(
                    dc,
                    search.left,
                    search.top,
                    search.right - search.left,
                    search.bottom - search.top,
                    chrome::edit_background(),
                );
            }
        }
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
            let nav = settings_sidebar(w as i32);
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
                settings_column(w as i32, nav).0,
                settings_column(w as i32, nav).1,
            );
        }
        RestoreDC(dc, saved);
    }
}
