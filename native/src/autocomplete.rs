use crate::{home_page::Bitmap, icons::Icon};
use std::{
    cell::RefCell, cmp::Reverse, collections::VecDeque, mem::zeroed, ptr, rc::Rc, sync::OnceLock,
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
const EDIT_FOCUS: usize = 0x4650;
const CLASS: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxAddressSuggestions");
const ROW: i32 = 35;
const EDGE: i32 = 5;
const GROUP: i32 = 26;
const LIMIT: usize = 8;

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
    Search(String),
}

struct Row {
    label: String,
    detail: String,
    choice: Choice,
    favicon: Option<Rc<Bitmap>>,
}
impl Row {
    fn site(&self) -> Option<&str> {
        match &self.choice {
            Choice::Site(url) => Some(url),
            Choice::Search(_) => None,
        }
    }
}

#[derive(Default)]
struct Popup {
    rows: Vec<Row>,
    selected: Option<usize>,
    hovered: Option<usize>,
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
}

pub struct Completion {
    owner: HWND,
    anchor: HWND,
    edit: HWND,
    window: HWND,
    popup: Box<RefCell<Popup>>,
    entries: RefCell<Vec<Entry>>,
    recent_icons: RefCell<VecDeque<(Origin, Rc<Bitmap>)>>,
}

fn compact(url: &str) -> &str {
    let url = url.strip_prefix("https://").unwrap_or(url);
    url.strip_prefix("www.").unwrap_or(url)
}

fn match_rank(url: &str, title: &str, query: &str) -> Option<u8> {
    let address = compact(url.strip_prefix("http://").unwrap_or(url));
    let host = address.split(['/', '?', '#']).next().unwrap_or_default();
    if !query.is_empty() && (host == query || address.trim_end_matches('/') == query) {
        Some(0)
    } else if !address.is_empty() && address.starts_with(query) {
        Some(1)
    } else if title.starts_with(query) {
        Some(2)
    } else {
        let words = || {
            address.split(|c: char| !c.is_alphanumeric())
                .chain(title.split(|c: char| !c.is_alphanumeric()))
        };
        if query.split_whitespace().all(|part| words().any(|word| word.starts_with(part))) {
            Some(3)
        } else if query.split_whitespace().all(|part| address.contains(part) || title.contains(part)) {
            Some(4)
        } else {
            None
        }
    }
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
            })
        }
    }

    pub fn update(&self, entries: Vec<Entry>, show: bool) {
        self.entries.replace(entries);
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
        let entries = self.entries.borrow();
        let mut ranked: Vec<_> = tabs
            .iter()
            .chain(entries.iter())
            .enumerate()
            .filter_map(|(i, e)| {
                let title = e.title.to_lowercase();
                if query.is_empty() {
                    let priority = match e.kind {
                        Kind::Shortcut => 0,
                        Kind::History => 1,
                        Kind::Bookmark => 2,
                        Kind::Tab => 3,
                        Kind::Search => return None,
                    };
                    Some((priority, Reverse(e.choices), i, e))
                } else {
                    let url = if e.kind == Kind::Search { String::new() } else { e.url.to_lowercase() };
                    match_rank(&url, &title, query)
                        .map(|rank| (rank, Reverse(e.choices), i, e))
                }
            })
            .collect();
        ranked.sort_unstable_by_key(|&(rank, choices, index, _)| (rank, choices, index));
        let fill = inline
            .then(|| {
                ranked
                    .iter()
                    .filter(|(.., entry)| entry.kind != Kind::Search)
                    .find_map(|(.., entry)| inline_url(&entry.url, input))
            })
            .flatten();
        if !show {
            return fill;
        }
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
                        favicon: None,
                    }
                }
                None => Row {
                    label: typed.into(),
                    detail: format!("Search with {engine}"),
                    choice: Choice::Search(typed.into()),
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
                _ => (
                    compact(&entry.url).to_owned(),
                    Choice::Site(entry.url.clone()),
                ),
            };
            rows.push(Row {
                label: entry.title.clone(),
                detail,
                choice,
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
        let mut recent = self.recent_icons.borrow_mut();
        recent.retain(|(site, _)| *site != origin);
        recent.push_front((origin, icon));
        recent.truncate(128);
    }

    fn apply_icons(&self, rows: &mut [Row], cached_icon: impl Fn(&str) -> Option<Rc<Bitmap>>) {
        let recent = self.recent_icons.borrow();
        for row in rows {
            row.favicon = row.site().and_then(|url| {
                let origin = Url::parse(url).ok()?.origin();
                recent
                    .iter()
                    .find(|(site, _)| *site == origin)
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
            let height = popup.row_top(count) + EDGE;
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
        popup
            .selected
            .and_then(|i| popup.rows.get(i))
            .map(|row| row.choice.clone())
    }

    pub fn hide(&self) -> bool {
        let open = !self.popup.borrow().rows.is_empty();
        if open {
            self.popup.borrow_mut().rows.clear();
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
            state.borrow_mut().rows.clear();
            ShowWindow(popup, SW_HIDE);
        }
    }
    DefSubclassProc(edit, message, w, l)
}

unsafe fn dropdown_region(width: i32, height: i32) -> HRGN {
    CreateRoundRectRgn(0, 0, width + 1, height + 1, 18, 18)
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
    let y = (l >> 16) as i16 as i32;
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE | 0x02A3 => {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
            };
            let mut state = (*popup).borrow_mut();
            let next = if msg == WM_MOUSEMOVE {
                state.row_at(y)
            } else {
                None
            };
            if state.hovered != next {
                state.hovered = next;
                InvalidateRect(window, ptr::null(), 0);
                if next.is_some() {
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
            let mut state = (*popup).borrow_mut();
            if let Some(row) = state.row_at(y) {
                state.selected = Some(row);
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
    let colors = |percent| crate::theme::mix(palette.panel, palette.panel_ink, percent);
    let url_ink = if crate::chrome::relative_luminance(palette.panel) < 0.3 {
        0x00ffce95
    } else {
        0x00a05000
    };
    let focused = popup
        .hovered
        .or(popup.selected)
        .or_else(|| popup.primary.then_some(0));
    crate::chrome::buffered(dc, bounds, |dc| {
        crate::chrome::fill(dc, &bounds, palette.panel);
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
                        left: 13,
                        top: y + 2,
                        right: bounds.right - 13,
                        bottom: y + 3,
                    },
                    colors(18),
                );
            }
            SetTextColor(dc, colors(72));
            DrawTextW(
                dc,
                windows_sys::w!("SilentFox Suggest"),
                -1,
                &mut RECT {
                    left: 15,
                    top: y + 4,
                    right: bounds.right - 15,
                    bottom: y + GROUP + 1,
                },
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }
        for (i, row) in popup.rows.iter().enumerate() {
            let y = popup.row_top(i);
            let selected = focused == Some(i);
            if selected {
                crate::chrome::rounded_fill(
                    dc,
                    (
                        EDGE as f32,
                        (y + 1) as f32,
                        (bounds.right - 2 * EDGE).max(1) as f32,
                        (ROW - 2) as f32,
                    ),
                    Some(8.),
                    0x00ffdcbe,
                    255,
                );
            }
            let ink = if selected {
                0x00302218
            } else {
                palette.panel_ink
            };
            let detail = if selected { 0x00723b13 } else { url_ink };
            let slot = RECT {
                left: 10,
                top: y + 2,
                right: 28,
                bottom: y + ROW - 2,
            };
            if !row.favicon.as_ref().is_some_and(|icon| {
                let top = y + (ROW - 18) / 2;
                icon.paint_icon(
                    dc,
                    RECT {
                        left: slot.left,
                        top,
                        right: slot.right,
                        bottom: top + 18,
                    },
                )
            }) {
                let icon = if row.site().is_some() {
                    Icon::Globe
                } else {
                    Icon::Search
                };
                icon.paint_centered(dc, slot, detail);
            }
            let write = |text: &[u16], left: i32, right: i32, color| {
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
            let start = 39;
            let end = (bounds.right - 17).max(start);
            let title = crate::chrome::wide(&row.label);
            let mut extent = zeroed();
            GetTextExtentPoint32W(dc, title.as_ptr(), title.len() as i32 - 1, &mut extent);
            let boundary = start + extent.cx.min((end - start) * 2 / 3);
            write(&title, start, boundary, ink);
            write(
                &crate::chrome::wide(&format!(" —  {}", row.detail)),
                boundary + 3,
                end,
                detail,
            );
        }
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
}
