use crate::{home_page::Bitmap, icons::Icon};
use std::{
    cell::RefCell,
    cmp::Reverse,
    collections::HashMap,
    mem::zeroed,
    ptr,
    rc::Rc,
    sync::OnceLock,
};
use url::{Origin, Url};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub const ACCEPT: u32 = WM_APP + 0x51;
pub const ROW_MENU: u32 = WM_APP + 0x52;
const EDIT_FOCUS: usize = 0x4650;
const CLASS: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxAddressSuggestions");
const ROW: i32 = 35;
const EDGE: i32 = 5;
const GROUP: i32 = 26;
const ONE_OFF_BAR: i32 = 40;
const LIMIT: usize = 8;

struct OneOff {
    name: &'static str,
    badge: &'static str,
    accent: u32,
    home: &'static str,
    endpoint: &'static str,
    param: &'static str,
    width: i32,
}

const ONE_OFFS: &[OneOff] = &[
    OneOff {
        name: "DuckDuckGo",
        badge: "D",
        accent: 0x003358DE,
        home: "https://duckduckgo.com/",
        endpoint: "https://duckduckgo.com/",
        param: "q",
        width: 128,
    },
    OneOff {
        name: "Google",
        badge: "G",
        accent: 0x00F48542,
        home: "https://www.google.com/",
        endpoint: "https://www.google.com/search",
        param: "q",
        width: 90,
    },
    OneOff {
        name: "Bing",
        badge: "B",
        accent: 0x009E8000,
        home: "https://www.bing.com/",
        endpoint: "https://www.bing.com/search",
        param: "q",
        width: 74,
    },
    OneOff {
        name: "Wikipedia",
        badge: "W",
        accent: 0x008A847E,
        home: "https://en.wikipedia.org/",
        endpoint: "https://en.wikipedia.org/wiki/Special:Search",
        param: "search",
        width: 112,
    },
];

fn one_off_url(index: usize, query: &str) -> String {
    let engine = &ONE_OFFS[index];
    let term = query.trim();
    if term.is_empty() {
        return engine.home.to_owned();
    }
    let mut url = Url::parse(engine.endpoint).unwrap();
    url.query_pairs_mut().append_pair(engine.param, term);
    url.into()
}

pub struct Entry {
    pub url: String,
    pub title: String,
    pub choices: u32,
    pub kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tab,
    Bookmark,
    History,
    Shortcut,
    Search,
}

#[derive(Clone)]
pub enum Choice {
    Site(String),
    SwitchTab(String),
    Search(String),
    SearchUrl(String),
}

struct Row {
    label: String,
    detail: String,
    choice: Choice,
    kind: Kind,
    favicon: Option<Rc<Bitmap>>,
}
impl Row {
    fn site(&self) -> Option<&str> {
        match &self.choice {
            Choice::Site(url) | Choice::SwitchTab(url) => Some(url),
            Choice::Search(_) | Choice::SearchUrl(_) => None,
        }
    }
}

#[derive(Clone)]
pub struct RowMenuRequest {
    pub url: String,
    pub point: (i32, i32),
}

#[derive(Default)]
struct Popup {
    rows: Vec<Row>,
    selected: Option<usize>,
    hovered: Option<usize>,
    hovered_menu: Option<usize>,
    menu_row: Option<usize>,
    pending_menu: Option<RowMenuRequest>,
    hovered_one_off: Option<usize>,
    picked_one_off: Option<usize>,
    query: String,
    font: HFONT,
    primary: bool,
}

impl Popup {
    fn group_visible(&self) -> bool {
        self.rows.len() > usize::from(self.primary)
    }

    fn row_top(&self, index: usize) -> i32 {
        EDGE + index as i32 * ROW
            + if self.group_visible() && index >= usize::from(self.primary) {
                GROUP
            } else {
                0
            }
    }

    fn row_at(&self, y: i32) -> Option<usize> {
        (0..self.rows.len()).find(|&i| (self.row_top(i)..self.row_top(i) + ROW).contains(&y))
    }

    fn row_has_menu(&self, index: usize) -> bool {
        if index < usize::from(self.primary) {
            return false;
        }
        self.rows
            .get(index)
            .is_some_and(|row| row.kind != Kind::Tab && row.site().is_some())
    }

    fn menu_button_rect(&self, index: usize, width: i32) -> RECT {
        let y = self.row_top(index);
        let top = y + (ROW - 22) / 2;
        RECT {
            left: width - 34,
            top,
            right: width - 12,
            bottom: top + 22,
        }
    }

    fn menu_at(&self, x: i32, y: i32, width: i32) -> Option<usize> {
        let row = self.row_at(y)?;
        if !self.row_has_menu(row) {
            return None;
        }
        let r = self.menu_button_rect(row, width);
        (x >= r.left && x < r.right && y >= r.top && y < r.bottom).then_some(row)
    }

    fn footer_top(&self) -> i32 {
        self.row_top(self.rows.len()) + EDGE
    }

    fn total_height(&self) -> i32 {
        self.footer_top() + ONE_OFF_BAR
    }

    fn one_off_rects(&self, width: i32) -> Vec<(usize, RECT)> {
        let top = self.footer_top() + (ONE_OFF_BAR - 24) / 2;
        let mut x = 186;
        let mut out = Vec::with_capacity(ONE_OFFS.len());
        for (i, engine) in ONE_OFFS.iter().enumerate() {
            if x + engine.width > width - 10 {
                break;
            }
            out.push((
                i,
                RECT {
                    left: x,
                    top,
                    right: x + engine.width,
                    bottom: top + 24,
                },
            ));
            x += engine.width + 6;
        }
        out
    }

    fn one_off_at(&self, x: i32, y: i32, width: i32) -> Option<usize> {
        self.one_off_rects(width).into_iter().find_map(|(i, r)| {
            (x >= r.left && x < r.right && y >= r.top && y < r.bottom).then_some(i)
        })
    }
}

struct IndexedEntry {
    entry: Entry,
    title_lower: String,
    address_lower: String,
    host_len: usize,
}

impl IndexedEntry {
    fn from_entry(entry: Entry) -> Self {
        let title_lower = entry.title.to_lowercase();
        let address_lower = if entry.kind == Kind::Search {
            String::new()
        } else {
            let lowered = entry.url.to_lowercase();
            compact(lowered.strip_prefix("http://").unwrap_or(&lowered)).to_owned()
        };
        let host_len = address_lower
            .find(['/', '?', '#'])
            .unwrap_or(address_lower.len());
        Self {
            entry,
            title_lower,
            address_lower,
            host_len,
        }
    }
}

pub struct Completion {
    owner: HWND,
    anchor: HWND,
    edit: HWND,
    window: HWND,
    popup: Box<RefCell<Popup>>,
    entries: RefCell<Vec<IndexedEntry>>,
    recent_icons: RefCell<HashMap<Origin, (u64, Rc<Bitmap>)>>,
    icon_tick: std::cell::Cell<u64>,
}

fn compact(url: &str) -> &str {
    let url = url.strip_prefix("https://").unwrap_or(url);
    url.strip_prefix("www.").unwrap_or(url)
}

fn match_rank_prepared(
    address: &str,
    host: &str,
    title: &str,
    query: &str,
    query_parts: &[&str],
) -> Option<u8> {
    if !query.is_empty() && (host == query || address.trim_end_matches('/') == query) {
        Some(0)
    } else if !address.is_empty() && address.starts_with(query) {
        Some(1)
    } else if title.starts_with(query) {
        Some(2)
    } else {
        let words = || {
            address
                .split(|c: char| !c.is_alphanumeric())
                .chain(title.split(|c: char| !c.is_alphanumeric()))
        };
        if query_parts
            .iter()
            .all(|part| words().any(|word| word.starts_with(part)))
        {
            Some(3)
        } else if query_parts
            .iter()
            .all(|part| address.contains(part) || title.contains(part))
        {
            Some(4)
        } else {
            None
        }
    }
}

#[cfg(test)]
fn match_rank(url: &str, title: &str, query: &str) -> Option<u8> {
    let address = compact(url.strip_prefix("http://").unwrap_or(url));
    let host = address.split(['/', '?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = query.split_whitespace().collect();
    match_rank_prepared(address, host, title, query, &parts)
}

fn inline_url(url: &str, input: &str) -> Option<String> {
    if input.contains(char::is_whitespace) || compact(input).is_empty() {
        return None;
    }
    let url = url.split(['?', '#']).next()?;
    let no_scheme = url.strip_prefix("https://").unwrap_or(url);
    let requested = input.to_ascii_lowercase();
    [compact(url), no_scheme, url].into_iter().find_map(|form| {
        let tail = form.get(input.len()..)?;
        if tail.is_empty() || !form.to_ascii_lowercase().starts_with(&requested) {
            return None;
        }
        let tail = tail
            .split_once('/')
            .map_or(tail, |(part, _)| &tail[..part.len() + 1]);
        Some(format!("{input}{tail}"))
    })
}

impl Completion {
    pub fn new(owner: HWND, anchor: HWND, edit: HWND) -> Option<Self> {
        unsafe {
            let module = GetWindowLongPtrW(owner, GWLP_HINSTANCE);
            static REGISTERED: OnceLock<bool> = OnceLock::new();
            if !REGISTERED.get_or_init(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(procedure),
                    hInstance: module,
                    lpszClassName: CLASS,
                    hCursor: LoadCursorW(0, IDC_ARROW),
                    ..zeroed()
                }) != 0
            }) {
                return None;
            }
            let popup = Box::new(RefCell::new(Popup {
                font: SendMessageW(edit, WM_GETFONT, 0, 0),
                ..Default::default()
            }));
            let window = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                CLASS,
                windows_sys::w!("Address suggestions"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                owner,
                0,
                module,
                (&*popup as *const RefCell<Popup>).cast(),
            );
            if window != 0 {
                SetWindowSubclass(edit, Some(edit_proc), EDIT_FOCUS, window as usize);
            }
            (window != 0).then_some(Self {
                owner,
                anchor,
                edit,
                window,
                popup,
                entries: Default::default(),
                recent_icons: Default::default(),
                icon_tick: Default::default(),
            })
        }
    }

    pub fn update(&self, entries: Vec<Entry>, show: bool) {
        let indexed = entries.into_iter().map(IndexedEntry::from_entry).collect();
        self.entries.replace(indexed);
        if show {
            unsafe {
                InvalidateRect(self.window, ptr::null(), 0);
            }
        } else {
            self.hide();
        }
    }

    pub fn suggest(
        &self,
        input: &str,
        engine: &str,
        tabs: &[Entry],
        show: bool,
        inline: bool,
        cached_icon: impl Fn(&str) -> Option<Rc<Bitmap>>,
    ) -> Option<String> {
        let typed = input.trim();
        let lowercase = typed.to_lowercase();
        let query = compact(lowercase.strip_prefix("http://").unwrap_or(&lowercase));
        if !show && !inline {
            self.hide();
            return None;
        }
        let query_parts: Vec<&str> = if query.is_empty() {
            Vec::new()
        } else {
            query.split_whitespace().collect()
        };
        type RankKey = (u8, Reverse<u32>, usize);
        let entries = self.entries.borrow();
        let mut ranked: Vec<(u8, Reverse<u32>, usize, &Entry)> = Vec::new();
        let mut best_inline: Option<(RankKey, String)> = None;
        let tab_count = tabs.len();
        for (i, e) in tabs.iter().enumerate() {
            let rank = if query.is_empty() {
                match e.kind {
                    Kind::Shortcut => Some(0),
                    Kind::History => Some(1),
                    Kind::Bookmark => Some(2),
                    Kind::Tab => Some(3),
                    Kind::Search => None,
                }
            } else {
                let title = e.title.to_lowercase();
                let url_lower = if e.kind == Kind::Search {
                    String::new()
                } else {
                    e.url.to_lowercase()
                };
                let address = compact(url_lower.strip_prefix("http://").unwrap_or(&url_lower));
                let host = address.split(['/', '?', '#']).next().unwrap_or_default();
                match_rank_prepared(address, host, &title, query, &query_parts)
            };
            if let Some(rank) = rank {
                let key = (rank, Reverse(e.choices), i);
                if inline
                    && e.kind != Kind::Search
                    && best_inline.as_ref().is_none_or(|(best_key, _)| key < *best_key)
                {
                    if let Some(candidate) = inline_url(&e.url, input) {
                        best_inline = Some((key, candidate));
                    }
                }
                if show {
                    ranked.push((rank, Reverse(e.choices), i, e));
                }
            }
        }
        for (offset, item) in entries.iter().enumerate() {
            let e = &item.entry;
            let rank = if query.is_empty() {
                match e.kind {
                    Kind::Shortcut => Some(0),
                    Kind::History => Some(1),
                    Kind::Bookmark => Some(2),
                    Kind::Tab => Some(3),
                    Kind::Search => None,
                }
            } else {
                let host = &item.address_lower[..item.host_len];
                match_rank_prepared(
                    &item.address_lower,
                    host,
                    &item.title_lower,
                    query,
                    &query_parts,
                )
            };
            if let Some(rank) = rank {
                let idx = tab_count + offset;
                let key = (rank, Reverse(e.choices), idx);
                if inline
                    && e.kind != Kind::Search
                    && best_inline.as_ref().is_none_or(|(best_key, _)| key < *best_key)
                {
                    if let Some(candidate) = inline_url(&e.url, input) {
                        best_inline = Some((key, candidate));
                    }
                }
                if show {
                    ranked.push((rank, Reverse(e.choices), idx, e));
                }
            }
        }
        let fill = best_inline.map(|(_, candidate)| candidate);
        if !show {
            return fill;
        }
        const TOP_POOL: usize = LIMIT * 6;
        if ranked.len() > TOP_POOL {
            ranked.select_nth_unstable_by_key(TOP_POOL - 1, |&(rank, choices, index, _)| {
                (rank, choices, index)
            });
            ranked.truncate(TOP_POOL);
        }
        ranked.sort_unstable_by_key(|&(rank, choices, index, _)| (rank, choices, index));
        let primary = !typed.is_empty();
        let mut seen = std::collections::HashSet::new();
        let mut search_terms = std::collections::HashSet::new();
        let mut rows = Vec::new();
        if primary {
            let address = fill.as_deref().unwrap_or(typed);
            let site = (!address.contains(char::is_whitespace)
                && (address.contains(['.', '/', ':']) || address == "localhost"))
                .then(|| silentfox::web_destination(address, None).ok())
                .flatten();
            rows.push(match site {
                Some(url) => {
                    let url = url.to_string();
                    seen.insert(url.clone());
                    Row {
                        label: address.into(),
                        detail: "Visit".into(),
                        choice: Choice::Site(url),
                        kind: Kind::History,
                        favicon: None,
                    }
                }
                None => Row {
                    label: typed.into(),
                    detail: format!("Search with {engine}"),
                    choice: Choice::Search(typed.into()),
                    kind: Kind::Search,
                    favicon: None,
                },
            });
        }
        for (.., entry) in ranked {
            if rows.len() == LIMIT {
                break;
            }
            if !seen.insert(entry.url.clone()) {
                continue;
            }
            let (detail, choice) = match entry.kind {
                Kind::Search if entry.title.to_lowercase() == lowercase
                    || !search_terms.insert(entry.title.to_lowercase()) => continue,
                Kind::Search => (
                    format!("Search with {engine}"),
                    Choice::Search(entry.title.clone()),
                ),
                Kind::Tab => (
                    compact(&entry.url).to_owned(),
                    Choice::SwitchTab(entry.url.clone()),
                ),
                _ => (
                    compact(&entry.url).to_owned(),
                    Choice::Site(entry.url.clone()),
                ),
            };
            rows.push(Row {
                label: entry.title.clone(),
                detail,
                choice,
                kind: entry.kind,
                favicon: None,
            });
        }
        if rows.is_empty() {
            self.hide();
            return fill;
        }
        self.apply_icons(&mut rows, cached_icon);
        let font = self.popup.borrow().font;
        self.popup.replace(Popup {
            rows,
            query: typed.into(),
            font,
            primary,
            ..Default::default()
        });
        self.reposition();
        unsafe {
            InvalidateRect(self.window, ptr::null(), 0);
        }
        fill
    }

    pub fn remember_favicon(&self, url: &Url, icon: Rc<Bitmap>) {
        let origin = url.origin();
        let tick = self.icon_tick.get().wrapping_add(1);
        self.icon_tick.set(tick);
        let mut recent = self.recent_icons.borrow_mut();
        recent.insert(origin, (tick, icon));
        if recent.len() > 128 {
            if let Some(oldest) = recent
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(k, _)| k.clone())
            {
                recent.remove(&oldest);
            }
        }
    }

    fn apply_icons(&self, rows: &mut [Row], cached_icon: impl Fn(&str) -> Option<Rc<Bitmap>>) {
        let recent = self.recent_icons.borrow();
        for row in rows {
            row.favicon = row.site().and_then(|url| {
                let origin = Url::parse(url).ok()?.origin();
                recent
                    .get(&origin)
                    .map(|(_, icon)| icon.clone())
                    .or_else(|| cached_icon(url))
            });
        }
    }

    pub fn refresh_icons(&self, cached_icon: impl Fn(&str) -> Option<Rc<Bitmap>>) {
        let mut popup = self.popup.borrow_mut();
        if !popup.rows.is_empty() {
            self.apply_icons(&mut popup.rows, cached_icon);
            unsafe {
                InvalidateRect(self.window, ptr::null(), 0);
            }
        }
    }

    pub fn reposition(&self) {
        let popup = self.popup.borrow();
        let count = popup.rows.len();
        if count == 0 {
            return;
        }
        unsafe {
            let mut anchor: RECT = zeroed();
            if GetWindowRect(self.anchor, &mut anchor) == 0 || IsIconic(self.owner) != 0 {
                return;
            }
            let height = popup.total_height();
            drop(popup);
            let monitor = MonitorFromWindow(self.anchor, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            let have_monitor = GetMonitorInfoW(monitor, &mut info) != 0;
            let mut x = anchor.left - 8;
            let mut y = anchor.bottom + 4;
            let mut width = anchor.right - anchor.left + 104;
            if have_monitor {
                x = x.max(info.rcWork.left);
                width = width.min(info.rcWork.right - x);
                if y + height > info.rcWork.bottom && anchor.top - height >= info.rcWork.top {
                    y = anchor.top - height - 2;
                }
            }
            let opening = IsWindowVisible(self.window) == 0;
            if opening {
                crate::menu_window::stage_popup(self.window);
            }
            let mut previous: RECT = zeroed();
            if GetWindowRect(self.window, &mut previous) == 0
                || (previous.right - previous.left, previous.bottom - previous.top) != (width, height)
            {
                let region = dropdown_region(width, height);
                if region != 0 && SetWindowRgn(self.window, region, 0) == 0 {
                    DeleteObject(region);
                }
            }
            SetWindowPos(self.window, HWND_TOP, x, y, width, height,
                SWP_NOACTIVATE | if opening { SWP_SHOWWINDOW } else { 0 });
            if opening {
                crate::menu_window::reveal_popup(self.window);
            }
        }
    }

    pub fn step(&self, down: bool) -> bool {
        let mut popup = self.popup.borrow_mut();
        let count = popup.rows.len();
        if count == 0 {
            return false;
        }
        popup.hovered = None;
        popup.hovered_one_off = None;
        popup.picked_one_off = None;
        popup.selected = match popup.selected {
            Some(i) if down && i + 1 < count => Some(i + 1),
            Some(i) if !down && i > 0 => Some(i - 1),
            Some(_) => None,
            None => Some(if down {
                usize::from(popup.primary && count > 1)
            } else {
                count - 1
            }),
        };
        unsafe {
            InvalidateRect(self.window, ptr::null(), 0);
        }
        true
    }

    pub fn selected(&self) -> Option<Choice> {
        let popup = self.popup.borrow();
        if let Some(index) = popup.picked_one_off {
            return Some(Choice::SearchUrl(one_off_url(index, &popup.query)));
        }
        popup
            .selected
            .and_then(|i| popup.rows.get(i))
            .map(|row| row.choice.clone())
    }

    pub fn take_row_menu(&self) -> Option<RowMenuRequest> {
        self.popup.borrow_mut().pending_menu.take()
    }

    pub fn end_row_menu(&self) {
        let mut popup = self.popup.borrow_mut();
        popup.menu_row = None;
        popup.hovered_menu = None;
        drop(popup);
        unsafe {
            InvalidateRect(self.window, ptr::null(), 0);
        }
    }

    pub fn hide(&self) -> bool {
        let open = !self.popup.borrow().rows.is_empty();
        if open {
            let mut popup = self.popup.borrow_mut();
            popup.rows.clear();
            popup.menu_row = None;
            popup.hovered_menu = None;
            popup.pending_menu = None;
            drop(popup);
            unsafe {
                ShowWindow(self.window, SW_HIDE);
            }
        }
        open
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        unsafe {
            RemoveWindowSubclass(self.edit, Some(edit_proc), EDIT_FOCUS);
            DestroyWindow(self.window);
        }
    }
}

unsafe extern "system" fn edit_proc(
    edit: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    popup: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        RemoveWindowSubclass(edit, Some(edit_proc), id);
    } else if message == WM_KILLFOCUS {
        let popup = popup as HWND;
        let state = GetWindowLongPtrW(popup, GWLP_USERDATA) as *const RefCell<Popup>;
        if let Some(state) = state.as_ref() {
            let mut guard = state.borrow_mut();
            if guard.menu_row.is_none() {
                guard.rows.clear();
                ShowWindow(popup, SW_HIDE);
            }
        }
    }
    DefSubclassProc(edit, message, w, l)
}

unsafe fn dropdown_region(width: i32, height: i32) -> HRGN {
    CreateRoundRectRgn(0, 0, width + 1, height + 1, 22, 22)
}

unsafe extern "system" fn procedure(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let create = &*(l as *const CREATESTRUCTW);
        SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as _);
    }
    let popup = GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Popup>;
    if popup.is_null() {
        return DefWindowProcW(window, msg, w, l);
    }
    let x = (l & 0xffff) as i16 as i32;
    let y = (l >> 16) as i16 as i32;
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE | 0x02A3 => {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
            };
            let mut rect: RECT = zeroed();
            GetClientRect(window, &mut rect);
            let mut state = (*popup).borrow_mut();
            let (next_row, next_menu, next_chip) = if msg == WM_MOUSEMOVE {
                (
                    state.row_at(y),
                    state.menu_at(x, y, rect.right),
                    state.one_off_at(x, y, rect.right),
                )
            } else {
                (None, None, None)
            };
            if state.hovered != next_row
                || state.hovered_menu != next_menu
                || state.hovered_one_off != next_chip
            {
                state.hovered = next_row;
                state.hovered_menu = next_menu;
                state.hovered_one_off = next_chip;
                InvalidateRect(window, ptr::null(), 0);
                if next_row.is_some() || next_menu.is_some() || next_chip.is_some() {
                    TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: window,
                        dwHoverTime: 0,
                    });
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let mut rect: RECT = zeroed();
            GetClientRect(window, &mut rect);
            let mut state = (*popup).borrow_mut();
            if let Some(menu_row) = state.menu_at(x, y, rect.right) {
                if let Some(url) = state.rows[menu_row].site().map(str::to_owned) {
                    let btn = state.menu_button_rect(menu_row, rect.right);
                    let mut screen = windows_sys::Win32::Foundation::POINT {
                        x: btn.left,
                        y: btn.bottom + 4,
                    };
                    ClientToScreen(window, &mut screen);
                    state.menu_row = Some(menu_row);
                    state.hovered = Some(menu_row);
                    state.hovered_menu = Some(menu_row);
                    state.pending_menu = Some(RowMenuRequest {
                        url,
                        point: (screen.x, screen.y),
                    });
                    InvalidateRect(window, ptr::null(), 0);
                    PostMessageW(GetWindow(window, GW_OWNER), ROW_MENU, 0, 0);
                }
            } else if let Some(row) = state.row_at(y) {
                state.selected = Some(row);
                state.picked_one_off = None;
                PostMessageW(GetWindow(window, GW_OWNER), ACCEPT, 0, 0);
            } else if let Some(chip) = state.one_off_at(x, y, rect.right) {
                state.selected = None;
                state.picked_one_off = Some(chip);
                PostMessageW(GetWindow(window, GW_OWNER), ACCEPT, 0, 0);
            }
            0
        }
        WM_PAINT => {
            let mut paint = zeroed();
            let dc = BeginPaint(window, &mut paint);
            if dc != 0 {
                let mut rect: RECT = zeroed();
                GetClientRect(window, &mut rect);
                draw(dc, rect, &(*popup).borrow());
            }
            EndPaint(window, &paint);
            0
        }
        _ => DefWindowProcW(window, msg, w, l),
    }
}

unsafe fn draw(dc: HDC, bounds: RECT, popup: &Popup) {
    let palette = crate::theme::current();
    let dark = crate::chrome::relative_luminance(palette.panel) < 0.3;
    let surface = palette.panel;
    let colors = |percent| crate::theme::mix(surface, palette.panel_ink, percent);
    let firefox_blue = 0x00DF6000; // #0060DF (Firefox Proton focus/selection blue)
    let url_ink = if dark { 0x00FFBE78 } else { 0x00CC5200 };
    let star_blue = if dark { 0x00FFAA40 } else { 0x00E06100 };
    let selected_row = popup.selected.or_else(|| popup.primary.then_some(0));
    crate::chrome::buffered(dc, bounds, |dc| {
        crate::chrome::fill(dc, &bounds, surface);
        SetBkMode(dc, TRANSPARENT as i32);
        if popup.font != 0 {
            SelectObject(dc, popup.font);
        }
        if popup.group_visible() {
            let y = EDGE + i32::from(popup.primary) * ROW;
            if popup.primary {
                crate::chrome::fill(
                    dc,
                    &RECT {
                        left: 12,
                        top: y + 2,
                        right: bounds.right - 12,
                        bottom: y + 3,
                    },
                    colors(14),
                );
            }
            SetTextColor(dc, colors(58));
            DrawTextW(
                dc,
                windows_sys::w!("SilentFox Suggest"),
                -1,
                &mut RECT {
                    left: 14,
                    top: y + 4,
                    right: bounds.right - 14,
                    bottom: y + GROUP + 1,
                },
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }
        for (i, row) in popup.rows.iter().enumerate() {
            let y = popup.row_top(i);
            let is_selected = selected_row == Some(i);
            let is_menu_open = popup.menu_row == Some(i);
            let is_hovered = (popup.hovered == Some(i) || is_menu_open) && !is_selected;
            let show_menu_btn = popup.row_has_menu(i)
                && (popup.hovered == Some(i) || is_menu_open || is_selected);
            if is_selected {
                crate::chrome::rounded_fill(
                    dc,
                    (
                        (EDGE + 1) as f32,
                        (y + 1) as f32,
                        (bounds.right - 2 * (EDGE + 1)).max(1) as f32,
                        (ROW - 2) as f32,
                    ),
                    Some(10.),
                    firefox_blue,
                    255,
                );
            } else if is_hovered {
                crate::chrome::rounded_fill(
                    dc,
                    (
                        (EDGE + 1) as f32,
                        (y + 1) as f32,
                        (bounds.right - 2 * (EDGE + 1)).max(1) as f32,
                        (ROW - 2) as f32,
                    ),
                    Some(10.),
                    colors(14),
                    255,
                );
            }
            let ink = if is_selected {
                0x00FFFFFF
            } else {
                palette.panel_ink
            };
            let detail_color = if is_selected { 0x00FFDEC2 } else { url_ink };
            let icon_color = if is_selected { 0x00FFFFFF } else { colors(68) };
            let slot = RECT {
                left: 14,
                top: y + 2,
                right: 30,
                bottom: y + ROW - 2,
            };
            if !row.favicon.as_ref().is_some_and(|icon| {
                let top = y + (ROW - 16) / 2;
                icon.paint_icon(
                    dc,
                    RECT {
                        left: slot.left,
                        top,
                        right: slot.right,
                        bottom: top + 16,
                    },
                )
            }) {
                let icon = if row.site().is_some() {
                    Icon::Globe
                } else {
                    Icon::Search
                };
                icon.paint_centered(dc, slot, icon_color);
            }
            let write = |text: &[u16], left: i32, right: i32, color| {
                if right <= left {
                    return;
                }
                SetTextColor(dc, color);
                DrawTextW(
                    dc,
                    text.as_ptr(),
                    -1,
                    &mut RECT {
                        left,
                        top: y,
                        right,
                        bottom: y + ROW,
                    },
                    DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX | DT_VCENTER,
                );
            };
            let mut start = 40;
            let end = (bounds.right - if show_menu_btn { 42 } else { 16 }).max(start);
            if row.kind == Kind::Bookmark {
                let star_rect = RECT {
                    left: start - 2,
                    top: y + (ROW - 13) / 2,
                    right: start + 11,
                    bottom: y + (ROW + 13) / 2,
                };
                Icon::Saved.paint_centered(
                    dc,
                    star_rect,
                    if is_selected { 0x00FFFFFF } else { star_blue },
                );
                start += 16;
            }
            let title = crate::chrome::wide(&row.label);
            let mut extent = zeroed();
            GetTextExtentPoint32W(dc, title.as_ptr(), title.len() as i32 - 1, &mut extent);
            let max_title = ((end - start) * 3 / 5).max(80);
            let boundary = (start + extent.cx.min(max_title)).min(end);
            write(&title, start, boundary, ink);
            if row.kind == Kind::Tab && boundary + 98 < end {
                let badge_left = boundary + 10;
                let badge_right = (badge_left + 84).min(end);
                let badge_bg = if is_selected {
                    0x00B84B00
                } else {
                    colors(12)
                };
                let badge_ink = if is_selected { 0x00FFFFFF } else { colors(78) };
                crate::chrome::rounded_fill(
                    dc,
                    (
                        badge_left as f32,
                        (y + 7) as f32,
                        (badge_right - badge_left) as f32,
                        (ROW - 14) as f32,
                    ),
                    Some(8.),
                    badge_bg,
                    255,
                );
                SetTextColor(dc, badge_ink);
                DrawTextW(
                    dc,
                    windows_sys::w!("Switch to tab"),
                    -1,
                    &mut RECT {
                        left: badge_left,
                        top: y + 7,
                        right: badge_right,
                        bottom: y + ROW - 7,
                    },
                    DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX,
                );
                write(
                    &crate::chrome::wide(&format!(" - {}", row.detail)),
                    badge_right + 4,
                    end,
                    detail_color,
                );
            } else {
                write(
                    &crate::chrome::wide(&format!(" - {}", row.detail)),
                    boundary + 3,
                    end,
                    detail_color,
                );
            }
            if show_menu_btn {
                let btn = popup.menu_button_rect(i, bounds.right);
                let active_btn = popup.hovered_menu == Some(i) || is_menu_open;
                let circle_bg = if active_btn {
                    if dark { 0x00CECECE } else { colors(26) }
                } else if is_selected {
                    0x00B84B00
                } else {
                    colors(22)
                };
                let dot_color = if active_btn && dark {
                    0x001E1D1C
                } else if is_selected {
                    0x00FFFFFF
                } else {
                    palette.panel_ink
                };
                crate::chrome::rounded_fill(
                    dc,
                    (btn.left as f32, btn.top as f32, 22., 22.),
                    Some(22.),
                    circle_bg,
                    255,
                );
                let cy = (btn.top + btn.bottom) as f32 * 0.5 - 1.3;
                let cx = (btn.left + btn.right) as f32 * 0.5;
                for offset in [-4.8f32, 0.0, 4.8] {
                    crate::chrome::rounded_fill(
                        dc,
                        (cx + offset - 1.3, cy, 2.6, 2.6),
                        Some(2.6),
                        dot_color,
                        255,
                    );
                }
            }
        }
        let footer = popup.footer_top();
        crate::chrome::fill(
            dc,
            &RECT {
                left: 1,
                top: footer,
                right: bounds.right - 1,
                bottom: footer + 1,
            },
            colors(14),
        );
        SetTextColor(dc, colors(58));
        DrawTextW(
            dc,
            windows_sys::w!("This time, search with:"),
            -1,
            &mut RECT {
                left: 14,
                top: footer + 1,
                right: 180,
                bottom: bounds.bottom - 1,
            },
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        for (i, chip) in popup.one_off_rects(bounds.right) {
            let engine = &ONE_OFFS[i];
            let hovered = popup.hovered_one_off == Some(i);
            let bg = if hovered { colors(16) } else { colors(7) };
            let w = (chip.right - chip.left) as f32;
            let h = (chip.bottom - chip.top) as f32;
            crate::chrome::rounded_fill(
                dc,
                (chip.left as f32, chip.top as f32, w, h),
                Some(10.),
                bg,
                255,
            );
            if hovered {
                crate::chrome::rounded_stroke(
                    dc,
                    (chip.left as f32, chip.top as f32, w, h),
                    10.,
                    1.,
                    colors(28),
                    255,
                );
            }
            crate::chrome::rounded_fill(
                dc,
                ((chip.left + 5) as f32, (chip.top + 4) as f32, 16., 16.),
                Some(8.),
                engine.accent,
                255,
            );
            SetTextColor(dc, 0x00FFFFFF);
            let badge = crate::chrome::wide(engine.badge);
            DrawTextW(
                dc,
                badge.as_ptr(),
                -1,
                &mut RECT {
                    left: chip.left + 5,
                    top: chip.top + 4,
                    right: chip.left + 21,
                    bottom: chip.top + 20,
                },
                DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX,
            );
            SetTextColor(dc, palette.panel_ink);
            let name = crate::chrome::wide(engine.name);
            DrawTextW(
                dc,
                name.as_ptr(),
                -1,
                &mut RECT {
                    left: chip.left + 25,
                    top: chip.top,
                    right: chip.right - 4,
                    bottom: chip.bottom,
                },
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        crate::chrome::rounded_stroke(
            dc,
            (
                0.5,
                0.5,
                (bounds.right - 1).max(1) as f32,
                (bounds.bottom - 1).max(1) as f32,
            ),
            21.0,
            1.5,
            crate::theme::outline(surface),
            255,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestion_heading_is_not_selectable() {
        let row = || Row {
            label: "Test".into(),
            detail: "Test result".into(),
            choice: Choice::Search("Test".into()),
            kind: Kind::Search,
            favicon: None,
        };
        let popup = Popup {
            rows: vec![row(), row()],
            primary: true,
            ..Default::default()
        };
        assert_eq!(popup.row_at(EDGE), Some(0));
        assert_eq!(popup.row_at(EDGE + ROW), None);
        assert_eq!(popup.row_at(EDGE + ROW + GROUP), Some(1));
    }

    #[test]
    fn prefers_domain_and_word_matches_and_completes_paths_without_query_data() {
        assert_eq!(match_rank("https://www.example.com/help", "support", "example.com"), Some(0));
        assert_eq!(match_rank("https://example.com/help", "silentfox guide", "fox help"), Some(4));
        assert_eq!(match_rank("https://example.com/help", "silentfox guide", "silent help"), Some(3));
        assert_eq!(match_rank("", "a remembered search", "google"), None);
        assert_eq!(inline_url("https://example.com/docs/start?q=1#topic", "ex"), Some("example.com/".into()));
        assert_eq!(inline_url("https://example.com/docs/start?q=1#topic", "example.com/do"), Some("example.com/docs/".into()));
        assert_eq!(inline_url("https://example.com/?q=1", "example.com/?"), None);
    }

    #[test]
    fn dropdown_has_rounded_corners_on_all_sides() {
        unsafe {
            let region = dropdown_region(200, 100);
            assert_ne!(region, 0);
            assert_eq!(PtInRegion(region, 0, 0), 0);
            assert_eq!(PtInRegion(region, 199, 0), 0);
            assert_ne!(PtInRegion(region, 100, 0), 0);
            assert_eq!(PtInRegion(region, 0, 99), 0);
            assert_eq!(PtInRegion(region, 199, 99), 0);
            assert_ne!(PtInRegion(region, 100, 99), 0);
            DeleteObject(region);
        }
    }

    #[test]
    fn losing_address_focus_dismisses_highlighted_suggestions() {
        use native_windows_gui as nwg;
        nwg::init().unwrap();
        let mut owner = nwg::Window::default();
        nwg::Window::builder()
            .position((-10000, -10000))
            .size((480, 220))
            .build(&mut owner)
            .unwrap();
        let mut edit = nwg::TextInput::default();
        nwg::TextInput::builder()
            .parent(&owner)
            .size((240, 24))
            .build(&mut edit)
            .unwrap();
        let edit_hwnd = edit.handle.hwnd().unwrap() as HWND;
        let completion =
            Completion::new(owner.handle.hwnd().unwrap() as HWND, edit_hwnd, edit_hwnd).unwrap();
        let icon = Rc::new(Bitmap::silentfox_logo().unwrap());
        completion.remember_favicon(&Url::parse("https://example.com/").unwrap(), icon.clone());
        completion.update(
            vec![Entry {
                url: "https://example.com/bookmark".into(),
                title: "Example".into(),
                choices: 0,
                kind: Kind::Bookmark,
            }],
            true,
        );
        completion.suggest("Example", "Search", &[], true, false, |_| None);
        {
            let popup = completion.popup.borrow();
            assert!(popup.rows[0].favicon.is_none());
            assert!(Rc::ptr_eq(popup.rows[1].favicon.as_ref().unwrap(), &icon));
        }
        assert!(completion.step(true));
        assert!(completion.selected().is_some());
        unsafe {
            SendMessageW(edit_hwnd, WM_KILLFOCUS, 0, 0);
        }
        assert!(completion.selected().is_none());
        assert!(!completion.hide());
        let tab = Entry {
            url: "https://example.com/bookmark".into(),
            title: "Different page title".into(),
            choices: 0,
            kind: Kind::Tab,
        };
        completion.suggest("example.com/bookmark", "Search", &[tab], true, false, |_| None);
        assert_eq!(completion.popup.borrow().rows.len(), 1);
        assert_eq!(completion.popup.borrow().rows[0].detail, "Visit");
        assert!(completion.selected().is_none());
        assert!(completion.step(true));
        assert!(matches!(completion.selected(), Some(Choice::Site(url))
            if url == "https://example.com/bookmark"));
    }

    #[test]
    fn one_off_search_engines_build_query_or_homepage_urls() {
        assert_eq!(one_off_url(0, "rust lang"), "https://duckduckgo.com/?q=rust+lang");
        assert_eq!(one_off_url(1, "firefox"), "https://www.google.com/search?q=firefox");
        assert_eq!(one_off_url(3, ""), "https://en.wikipedia.org/");
    }
}
