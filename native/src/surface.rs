use crate::{
    chrome,
    home_page::{self, Background, Bitmap},
    personalize::*,
};
use native_windows_gui as nwg;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::{Dwm::DwmFlush, Gdi::*},
    UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};
#[derive(Clone, Copy, PartialEq)]
pub enum Screen {
    Web,
    Home,
    Settings,
    Extensions,
}
struct CachedWallpaper {
    key: Background,
    color: u32,
    width: i32,
    height: i32,
    bitmap: HBITMAP,
}
impl Drop for CachedWallpaper {
    fn drop(&mut self) {
        if self.bitmap != 0 {
            unsafe {
                DeleteObject(self.bitmap);
            }
        }
    }
}
pub struct Surface {
    pub screen: Cell<Screen>,
    pub native_page: nwg::ExternCanvas,
    pub category: Cell<usize>,
    pub filter: nwg::TextInput,
    search_clip: chrome::SearchClip,
    pub settings_offset: Cell<usize>,
    pub max_offset: Cell<usize>,
    pub tiles: RefCell<Vec<nwg::Button>>,
    pub add: nwg::Button,
    pub customize: nwg::Button,
    pub weather: nwg::Button,
    background: RefCell<(Background, Option<Bitmap>)>,
    wallpaper_cache: RefCell<Option<CachedWallpaper>>,
    logo: Option<Bitmap>,
    brand_y: Cell<i32>,
    layout_width: Cell<i32>,
    search_bounds: Cell<Option<RECT>>,
    home_search_bounds: Cell<Option<RECT>>,
    home_dock_bounds: Cell<Option<RECT>>,
    home_search_hint: RefCell<String>,
    pub categories: Vec<nwg::Button>,
    pub fields: Vec<nwg::Button>,
    pub import: nwg::Button,
}

fn settings_column(width: i32, sidebar: i32) -> (i32, i32) {
    let available = (width - sidebar).max(1);
    let column = (available - 32).clamp(90, 600);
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
fn saved_engine_matches_the_address_hint_and_search_destination() {
    let profile = tempfile::tempdir().unwrap();
    assert_eq!(
        Prefs::load(profile.path()).unwrap().search_hint(),
        "Search with DuckDuckGo or enter address"
    );
    for (i, (name, host, parameter)) in [
        ("DuckDuckGo", "duckduckgo.com", "q"),
        ("Google", "www.google.com", "q"),
        ("Bing", "www.bing.com", "q"),
        ("Yahoo", "search.yahoo.com", "p"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(choices(5)[i], name);
        Prefs::update(profile.path(), |p| set(p, 5, i)).unwrap();
        let prefs = Prefs::load(profile.path()).unwrap();
        assert_eq!(
            prefs.search_hint(),
            format!("Search with {name} or enter address")
        );
        let url = prefs.query("C++ & Rust");
        assert_eq!(url.host_str(), Some(host));
        assert_eq!(
            url.query_pairs().collect::<Vec<_>>(),
            [(parameter.into(), "C++ & Rust".into())]
        );
    }
}

#[cfg(test)]
#[test]
fn shortcuts_keep_the_add_button_at_the_right_of_a_full_row() {
    nwg::init().unwrap();
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join("silentfox-settings.json"), r#"{"shortcut_rows":4}"#)
        .unwrap();
    let prefs = Prefs::load(profile.path()).unwrap();
    assert_eq!(prefs.shortcut_rows, 1);
    let mut window = nwg::Window::default();
    nwg::Window::builder()
        .position((-10000, -10000))
        .size((500, 480))
        .build(&mut window)
        .unwrap();
    let surface = Surface::new(&window).unwrap();
    let tiles = vec![prefs.shortcuts[0].clone(); MAX_HOME_SHORTCUTS + 2];
    surface.layout(Screen::Home, 480, 400, 0, &prefs, &tiles);
    surface.reveal_native_page();
    let buttons = surface.tiles.borrow();
    assert_eq!(buttons.len(), 7);
    assert!(buttons.iter().all(|button| button.visible()));
    let y = buttons[0].position().1;
    assert!(buttons.iter().all(|button| button.position().1 == y));
    assert!(buttons[0].position().0 >= 0);
    let last = buttons.last().unwrap();
    assert!(surface.add.visible());
    assert_eq!(surface.add.position().1, y);
    assert!(surface.add.position().0 > last.position().0 + last.size().0 as i32);
    assert!(surface.add.position().0 + surface.add.size().0 as i32 <= 480);
}

impl Surface {
    pub fn new(w: &nwg::Window) -> Result<Self, nwg::NwgError> {
        let mut native_page = nwg::ExternCanvas::default();
        nwg::ExternCanvas::builder()
            .parent(Some(w))
            .flags(nwg::ExternCanvasFlags::NONE)
            .ex_flags(WS_EX_CONTROLPARENT)
            .build(&mut native_page)?;
        let parent = native_page.handle;
        let search_clip = chrome::SearchClip::new(parent, false)?;
        let mut filter = Default::default();
        nwg::TextInput::builder()
            .parent(search_clip.handle())
            .placeholder_text(Some("Find in Settings"))
            .build(&mut filter)?;
        chrome::style_centered_edit(&filter, 9);
        let buttons = |names: &[&str]| {
            names
                .iter()
                .map(|s| chrome::button(parent, s))
                .collect::<Result<Vec<_>, _>>()
        };
        Ok(Self {
            screen: Cell::new(Screen::Web),
            category: Cell::new(0),
            filter,
            search_clip,
            settings_offset: Cell::new(0),
            max_offset: Cell::new(0),
            tiles: RefCell::new(
                (0..MAX_HOME_SHORTCUTS)
                    .map(|_| chrome::shortcut_button(parent, "Shortcut"))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            add: chrome::shortcut_button(parent, "Add shortcut")?,
            customize: chrome::button(parent, "Customize")?,
            weather: chrome::button(parent, "Set weather location")?,
            native_page,
            background: Default::default(),
            wallpaper_cache: Default::default(),
            logo: Bitmap::silentfox_logo(),
            brand_y: Cell::new(0),
            layout_width: Cell::new(1),
            search_bounds: Cell::new(None),
            home_search_bounds: Cell::new(None),
            home_dock_bounds: Cell::new(None),
            home_search_hint: RefCell::new(String::new()),
            categories: buttons(&CATEGORIES)?,
            fields: buttons(&LABELS)?,
            import: chrome::button(parent, "Import browser data")?,
        })
    }
    pub fn layout(&self, screen: Screen, w: i32, h: i32, top: i32, p: &Prefs, tiles: &[Shortcut]) {
        let previous = self.screen.replace(screen);
        let home = screen == Screen::Home;
        let settings = screen == Screen::Settings;
        if screen == Screen::Web && previous != Screen::Web {
            self.native_page.set_visible(false);
            let hwnd = self.native_page.handle.hwnd().unwrap() as isize;
            unsafe {
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                if style & WS_EX_LAYERED as i32 != 0 {
                    SetWindowLongW(hwnd, GWL_EXSTYLE, style & !(WS_EX_LAYERED as i32));
                }
            }
        }
        self.customize.set_visible(home);
        self.weather.set_visible(home && p.show_weather);
        if screen != Screen::Web {
            let size = (w.max(0) as u32, (h - top).max(0) as u32);
            if self.native_page.position() != (0, top) {
                self.native_page.set_position(0, top);
            }
            if self.native_page.size() != size {
                self.native_page.set_size(size.0, size.1);
            }
        }
        if home {
            self.customize.set_position(w - 54, (h - top - 54).max(2));
            self.customize.set_size(38, 38);
            self.weather.set_position(w - 252, 16);
            self.weather.set_size(236, 36);
            *self.home_search_hint.borrow_mut() = p.search_hint();
            let desired_bg = if p.show_wallpaper {
                p.home_background.clone()
            } else {
                Background::default()
            };
            let mut background = self.background.borrow_mut();
            if background.0 != desired_bg {
                let image = match &desired_bg {
                    Background::Image(key) => home_page::wallpaper(key),
                    _ => None,
                };
                *background = (desired_bg, image);
                self.wallpaper_cache.borrow_mut().take();
            }
        }
        self.layout_width.set(w.max(1));
        let brand_y = ((h - top) * 13 / 100).clamp(34, 126);
        self.brand_y.set(brand_y);
        let search_w = (w - 48).clamp(240, 540);
        let search_y = brand_y + 92;
        if home {
            let sx = (w - search_w) / 2;
            self.home_search_bounds.set(Some(RECT {
                left: sx,
                top: search_y,
                right: sx + search_w,
                bottom: search_y + 44,
            }));
        } else {
            self.home_search_bounds.set(None);
        }
        let y = search_y + 72;
        self.search_clip.set_visible(settings);
        self.search_bounds.set(None);
        let buttons = self.tiles.borrow();
        let n = tiles.len().min(buttons.len());
        let total = (n + 1) as i32;
        let gap = 8;
        let tile_width = ((w - 48 - (total - 1) * gap) / total)
            .clamp(1, chrome::SHORTCUT_WIDTH as i32);
        let dock_inner_w = total * tile_width + (total - 1) * gap;
        let left = (w - dock_inner_w) / 2;
        let tile_left = |i: usize| left + i as i32 * (tile_width + gap);
        let show_shortcuts = home && p.shortcut_rows != 0;
        if show_shortcuts {
            self.home_dock_bounds.set(Some(RECT {
                left: (left - 18).max(8),
                top: y - 12,
                right: (left + dock_inner_w + 18).min(w - 8),
                bottom: y + chrome::SHORTCUT_HEIGHT as i32 + 12,
            }));
        } else {
            self.home_dock_bounds.set(None);
        }
        for (i, b) in buttons.iter().enumerate() {
            let on = show_shortcuts && i < n;
            if on {
                let s = &tiles[i];
                if b.text() != s.name {
                    b.set_text(&s.name);
                }
                b.set_position(tile_left(i), y);
                b.set_size(tile_width as u32, chrome::SHORTCUT_HEIGHT);
            }
            b.set_visible(on);
        }
        self.add.set_visible(show_shortcuts);
        if show_shortcuts {
            self.add.set_position(tile_left(n), y);
            self.add
                .set_size(tile_width as u32, chrome::SHORTCUT_HEIGHT);
        }
        let nav = settings_sidebar(w);
        let (left, right) = settings_column(w, nav);
        for (i, b) in self.categories.iter().enumerate() {
            b.set_visible(settings);
            if settings {
                b.set_position(8, 55 + i as i32 * 45);
                b.set_size((nav - 16) as _, 38);
            }
        }
        self.filter.set_visible(settings);
        if settings {
            let width = (right - left).clamp(90, 245);
            self.place_search(right - width, 12, width, 29);
        }
        let term = self.filter.text().trim().to_lowercase();
        let matches = |i: usize| {
            if LABELS[i].is_empty() {
                return false;
            }
            if i == INSTALL_VPN && (crate::proxy_switch::available() || crate::private_window()) {
                return false;
            }
            if i == SHOW_VPN && !crate::proxy_switch::available() {
                return false;
            }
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
        let fields = [
            INSTALL_VPN,
            SHOW_VPN,
            HISTORY_MODE,
            HISTORY_RETENTION,
            CLEAR_ON_CLOSE,
            CLEAR_DATA,
            MANAGE_SITE_DATA,
        ]
        .into_iter()
        .chain(
            (0..self.fields.len())
                .filter(|&index| {
                    !matches!(
                        index,
                        INSTALL_VPN
                            | SHOW_VPN
                            | HISTORY_MODE
                            | HISTORY_RETENTION
                            | CLEAR_ON_CLOSE
                            | CLEAR_DATA
                            | MANAGE_SITE_DATA
                    )
                })
                .map(|index| match index {
                    SHORTCUT_SETTINGS => RIVATUNER,
                    RIVATUNER => SHORTCUT_SETTINGS,
                    _ => index,
                }),
        );
        let field_width = (right - left).max(90) as u32;
        let action_width = field_width.min(192);
        for i in fields {
            let b = &self.fields[i];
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
                if i == SHORTCUT_SETTINGS {
                    b.set_position(left, 65 + row * 41);
                    b.set_size(action_width, 34);
                } else {
                    b.set_position(left, 62 + row * 41);
                    b.set_size(field_width, 35);
                }
                row += 1;
            }
        }
        self.import
            .set_visible(import && (offset..offset + available).contains(&position));
        if settings {
            self.import.set_position(left, 65 + row * 41);
            self.import.set_size(action_width, 34);
        }
    }
    pub fn reveal_native_page(&self) {
        let hwnd = self.native_page.handle.hwnd().unwrap() as isize;
        unsafe {
            let revealing = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE == 0;
            let mut staged = false;
            if revealing && matches!(self.screen.get(), Screen::Settings | Screen::Extensions) {
                // Commit the complete native panel before making it opaque.
                // The old webpage can remain visible while the child controls paint.
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                SetWindowLongW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED as i32);
                staged = SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA) != 0;
                if !staged {
                    SetWindowLongW(hwnd, GWL_EXSTYLE, style);
                }
            }
            if revealing {
                SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOREDRAW,
                );
            }
            RedrawWindow(
                hwnd,
                std::ptr::null(),
                0,
                RDW_INVALIDATE
                    | RDW_NOERASE
                    | RDW_ALLCHILDREN
                    | if revealing { RDW_UPDATENOW } else { 0 },
            );
            if staged {
                let _ = DwmFlush();
                let _ = SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                if style & WS_EX_LAYERED as i32 != 0 {
                    SetWindowLongW(hwnd, GWL_EXSTYLE, style & !(WS_EX_LAYERED as i32));
                }
            }
        }
    }
    fn place_search(&self, x: i32, y: i32, width: i32, height: i32) {
        let rect = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        self.search_clip.place(&self.filter, rect);
        self.search_bounds.set(Some(rect));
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
    pub unsafe fn home_search_hit(&self, canvas: isize, width: u32, point: POINT) -> bool {
        let Some(rect) = self.home_search_bounds.get() else {
            return false;
        };
        let mut bounds: RECT = std::mem::zeroed();
        GetClientRect(canvas, &mut bounds);
        let scale = bounds.right as f32 / width.max(1) as f32;
        let px = |v: i32| (v as f32 * scale).round() as i32;
        let scaled = RECT {
            left: px(rect.left),
            top: px(rect.top),
            right: px(rect.right),
            bottom: px(rect.bottom),
        };
        PtInRect(&scaled, point) != 0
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
            SetFocus(self.filter.handle.hwnd().unwrap() as _);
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
        chrome::buffered(dc, ps.rcPaint, |buffer| {
            self.paint_contents(buffer, r, ps.rcPaint, w)
        });
        EndPaint(h, &ps);
    }
    pub unsafe fn paint_home_behind(&self, control: isize, dc: isize, rect: RECT) {
        let canvas = self.native_page.handle.hwnd().unwrap() as isize;
        let mut backdrop: RECT = std::mem::zeroed();
        GetClientRect(canvas, &mut backdrop);
        MapWindowPoints(canvas, control, (&mut backdrop as *mut RECT).cast(), 2);
        let saved = SaveDC(dc);
        IntersectClipRect(dc, rect.left, rect.top, rect.right, rect.bottom);
        self.paint_home_background(dc, backdrop, rect);
        self.paint_home_dock(dc, backdrop);
        RestoreDC(dc, saved);
    }
    unsafe fn paint_home_dock(&self, dc: isize, canvas: RECT) {
        let Some(dk) = self.home_dock_bounds.get() else {
            return;
        };
        let logical_w = self.layout_width.get().max(1) as f32;
        let scale = (canvas.right - canvas.left).max(1) as f32 / logical_w;
        let px = |v: i32| (v as f32 * scale).round() as i32;
        let df = (
            (canvas.left + px(dk.left)) as f32,
            (canvas.top + px(dk.top)) as f32,
            px(dk.right - dk.left).max(1) as f32,
            px(dk.bottom - dk.top).max(1) as f32,
        );
        let radius = px(38) as f32;
        chrome::rounded_fill(dc, df, Some(radius), 0x00151519, 128);
        chrome::rounded_stroke(
            dc,
            (df.0 + 0.5, df.1 + 0.5, (df.2 - 1.).max(1.), (df.3 - 1.).max(1.)),
            radius,
            1.0,
            0x00ffffff,
            38,
        );
    }
    unsafe fn paint_home_background(&self, dc: isize, canvas: RECT, paint: RECT) {
        let background = self.background.borrow();
        let color = match background.0 {
            Background::Color(color) => color,
            _ => crate::theme::current().panel,
        };
        let width = canvas.right - canvas.left;
        let height = canvas.bottom - canvas.top;
        if let Some(image) = background.1.as_ref().filter(|_| width > 0 && height > 0) {
            let mut cache = self.wallpaper_cache.borrow_mut();
            let valid = cache.as_ref().is_some_and(|entry| {
                entry.key == background.0
                    && entry.color == color
                    && entry.width == width
                    && entry.height == height
            });
            if !valid {
                cache.take();
                let screen = GetDC(0);
                let mem = CreateCompatibleDC(if screen != 0 { screen } else { dc });
                let bitmap = if mem != 0 {
                    CreateCompatibleBitmap(if screen != 0 { screen } else { dc }, width, height)
                } else {
                    0
                };
                if screen != 0 {
                    ReleaseDC(0, screen);
                }
                if mem != 0 && bitmap != 0 {
                    let previous = SelectObject(mem, bitmap);
                    let full = RECT {
                        left: 0,
                        top: 0,
                        right: width,
                        bottom: height,
                    };
                    chrome::fill(mem, &full, color);
                    image.paint(mem, full, true);
                    SelectObject(mem, previous);
                    DeleteDC(mem);
                    *cache = Some(CachedWallpaper {
                        key: background.0.clone(),
                        color,
                        width,
                        height,
                        bitmap,
                    });
                } else {
                    if bitmap != 0 {
                        DeleteObject(bitmap);
                    }
                    if mem != 0 {
                        DeleteDC(mem);
                    }
                }
            }
            if let Some(entry) = cache.as_ref() {
                let mem = CreateCompatibleDC(dc);
                if mem != 0 {
                    let previous = SelectObject(mem, entry.bitmap);
                    let pw = paint.right - paint.left;
                    let ph = paint.bottom - paint.top;
                    if pw > 0 && ph > 0 {
                        BitBlt(
                            dc,
                            paint.left,
                            paint.top,
                            pw,
                            ph,
                            mem,
                            paint.left - canvas.left,
                            paint.top - canvas.top,
                            SRCCOPY,
                        );
                    }
                    SelectObject(mem, previous);
                    DeleteDC(mem);
                    return;
                }
            }
            chrome::fill(dc, &paint, color);
            image.paint(dc, canvas, true);
            return;
        }
        chrome::fill(dc, &paint, color);
    }
    unsafe fn paint_contents(&self, dc: isize, r: RECT, paint: RECT, w: u32) {
        let settings = self.screen.get() == Screen::Settings;
        let palette = if settings { chrome::settings_palette() } else { crate::theme::current() };
        let home = self.screen.get() == Screen::Home;
        if home {
            self.paint_home_background(dc, r, paint);
        } else {
            chrome::fill(dc, &paint, palette.panel);
        }
        let scale = r.right as f32 / w.max(1) as f32;
        let px = |v: i32| (v as f32 * scale).round() as i32;
        if let Some(search) = self.search_rect(px) {
            let sr = (
                search.left as f32,
                search.top as f32,
                (search.right - search.left) as f32,
                (search.bottom - search.top) as f32,
            );
            chrome::rounded_fill(dc, sr, Some(px(14) as f32), palette.field, 255);
            chrome::rounded_stroke(
                dc,
                sr,
                px(14) as f32,
                1.0,
                crate::theme::mix(palette.panel, palette.panel_ink, 14),
                255,
            );
        }
        if home {
            self.paint_brand(dc, r.right, px(self.brand_y.get()), px(52), px(14), px(34));
            if let Some(sb) = self.home_search_bounds.get() {
                let srect = RECT {
                    left: px(sb.left),
                    top: px(sb.top),
                    right: px(sb.right),
                    bottom: px(sb.bottom),
                };
                let sf = (
                    srect.left as f32,
                    srect.top as f32,
                    (srect.right - srect.left).max(1) as f32,
                    (srect.bottom - srect.top).max(1) as f32,
                );
                let radius = px(26) as f32;
                chrome::rounded_fill(dc, sf, Some(radius), 0x0018181c, 192);
                chrome::rounded_stroke(
                    dc,
                    (sf.0 + 0.5, sf.1 + 0.5, (sf.2 - 1.).max(1.), (sf.3 - 1.).max(1.)),
                    radius,
                    1.0,
                    0x00ffffff,
                    58,
                );
                let saved_s = SaveDC(dc);
                let f = chrome::cached_font(-px(14), 400);
                SelectObject(dc, f);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, 0x00b8bcc4);
                let hint = self.home_search_hint.borrow();
                let label = if hint.is_empty() {
                    "Search the web or enter an address...".to_owned()
                } else {
                    format!("⌕   {hint}")
                };
                let mut tr = RECT {
                    left: srect.left + px(18),
                    top: srect.top,
                    right: srect.right - px(18),
                    bottom: srect.bottom,
                };
                DrawTextW(
                    dc,
                    chrome::wide(&label).as_ptr(),
                    -1,
                    &mut tr,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                RestoreDC(dc, saved_s);
            }
            self.paint_home_dock(dc, r);
        }
        let saved = SaveDC(dc);
        let title = |label: &str, left: i32, right: i32| {
            let f = chrome::cached_font(-px(22), 600);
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
        };
        if settings {
            let nav = settings_sidebar(w as i32);
            chrome::fill(
                dc,
                &RECT {
                    left: px(nav),
                    top: r.top,
                    right: px(nav) + px(1).max(1),
                    bottom: r.bottom,
                },
                crate::theme::mix(palette.panel, palette.panel_ink, 11),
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

    unsafe fn paint_brand(&self, dc: HDC, width: i32, y: i32, side: i32, gap: i32, font_size: i32) {
        let text = chrome::wide("SilentFox");
        let font = chrome::cached_font(-font_size, 700);
        let saved = SaveDC(dc);
        SelectObject(dc, font);
        let mut size: windows_sys::Win32::Foundation::SIZE = std::mem::zeroed();
        GetTextExtentPoint32W(dc, text.as_ptr(), (text.len() - 1) as i32, &mut size);
        let logo_width = if self.logo.is_some() { side + gap } else { 0 };
        let x = (width - logo_width - size.cx) / 2;
        if let Some(logo) = &self.logo {
            logo.paint(
                dc,
                RECT {
                    left: x,
                    top: y,
                    right: x + side,
                    bottom: y + side,
                },
                false,
            );
        }
        let mut label = RECT {
            left: x + logo_width,
            top: y,
            right: width,
            bottom: y + side,
        };
        SetBkMode(dc, TRANSPARENT as i32);
        let title_top = y + (side - size.cy) / 2;
        let mut luminance = 0.;
        let mut samples = 0;
        // Sample the scaled wallpaper where the glyphs will be painted.
        for row in 0..3 {
            for column in 0..7 {
                let px = label.left + (2 * column + 1) * size.cx / 14;
                let py = title_top + (2 * row + 1) * size.cy / 6;
                let pixel = GetPixel(dc, px, py);
                if pixel != CLR_INVALID {
                    luminance += chrome::relative_luminance(pixel);
                    samples += 1;
                }
            }
        }
        let background = if samples == 0 {
            chrome::relative_luminance(crate::theme::current().panel)
        } else {
            luminance / samples as f32
        };
        SetTextColor(dc, if background <= 0.179 { 0x00ffffff } else { 0 });
        DrawTextW(
            dc,
            text.as_ptr(),
            -1,
            &mut label,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        let badge_text = chrome::wide("EXPERIMENTAL BUILD");
        let badge_h = (side * 22 / 52).max(18);
        let badge_font = chrome::cached_font(-((badge_h * 56) / 100).max(10), 600);
        SelectObject(dc, badge_font);
        let mut bm: windows_sys::Win32::Foundation::SIZE = std::mem::zeroed();
        GetTextExtentPoint32W(dc, badge_text.as_ptr(), (badge_text.len() - 1) as i32, &mut bm);
        let bw = bm.cx + (badge_h * 11 / 10);
        let bx = (width - bw) / 2;
        let by = y + side + (side / 5).max(8);
        let palette = crate::theme::current();
        chrome::rounded_fill(
            dc,
            (bx as f32, by as f32, bw as f32, badge_h as f32),
            Some(badge_h as f32),
            crate::theme::mix(palette.panel, palette.accent, 20),
            235,
        );
        chrome::rounded_stroke(
            dc,
            (bx as f32, by as f32, bw as f32, badge_h as f32),
            badge_h as f32,
            1.0,
            crate::theme::mix(palette.panel, palette.accent, 48),
            235,
        );
        SetTextColor(
            dc,
            if background <= 0.179 {
                crate::theme::mix(0x00ffffff, palette.accent, 35)
            } else {
                palette.accent
            },
        );
        let mut br = RECT {
            left: bx,
            top: by,
            right: bx + bw,
            bottom: by + badge_h,
        };
        DrawTextW(
            dc,
            badge_text.as_ptr(),
            -1,
            &mut br,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        RestoreDC(dc, saved);
    }
}
