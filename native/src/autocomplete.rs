use std::{cell::RefCell, cmp::Reverse, mem::zeroed, ptr, sync::OnceLock};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};

pub const ACCEPT: u32 = WM_APP + 0x51;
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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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
    SwitchTab(String),
}

struct Row {
    label: String,
    detail: String,
    choice: Choice,
    icon: crate::icons::Icon,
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
    window: HWND,
    popup: Box<RefCell<Popup>>,
    entries: RefCell<Vec<Entry>>,
}

fn compact(url: &str) -> &str {
    let url = url.strip_prefix("https://").unwrap_or(url);
    url.strip_prefix("www.").unwrap_or(url)
}

fn match_rank(url: &str, title: &str, query: &str) -> Option<u8> {
    if compact(url).starts_with(query) {
        Some(0)
    } else if query
        .split_whitespace()
        .all(|part| url.contains(part) || title.contains(part))
    {
        Some(1)
    } else {
        None
    }
}

fn inline_url(url: &str, input: &str) -> Option<String> {
    if input.contains(char::is_whitespace) || compact(input).is_empty() {
        return None;
    }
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
            (window != 0).then_some(Self {
                owner,
                anchor,
                window,
                popup,
                entries: Default::default(),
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
    ) -> Option<String> {
        let query = compact(input.trim()).to_lowercase();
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
                match_rank(&e.url.to_lowercase(), &e.title.to_lowercase(), &query)
                    .map(|rank| (rank, e.kind, Reverse(e.choices), i, e))
            })
            .collect();
        ranked
            .sort_unstable_by_key(|&(rank, kind, choices, index, _)| (rank, kind, choices, index));
        let fill = inline
            .then(|| {
                ranked
                    .iter()
                    .filter(|(_, kind, ..)| *kind != Kind::Search)
                    .find_map(|(.., entry)| inline_url(&entry.url, input))
            })
            .flatten();
        if !show {
            return fill;
        }
        use crate::icons::Icon;
        let primary = !query.is_empty();
        let mut rows = Vec::new();
        if primary {
            let typed = input.trim();
            let address = fill.as_deref().unwrap_or(typed);
            let site = (!address.contains(char::is_whitespace)
                && (address.contains(['.', '/', ':']) || address == "localhost"))
                .then(|| silentfox::web_destination(address, None).ok())
                .flatten();
            rows.push(match site {
                Some(url) => Row {
                    label: address.into(),
                    detail: "Visit".into(),
                    choice: Choice::Site(url.into()),
                    icon: Icon::Globe,
                },
                None => Row {
                    label: typed.into(),
                    detail: format!("Search with {engine}"),
                    choice: Choice::Search(typed.into()),
                    icon: Icon::Search,
                },
            });
        }
        let mut seen = std::collections::HashSet::new();
        for (_, _, _, _, entry) in ranked {
            if rows.len() == LIMIT {
                break;
            }
            if !seen.insert(&entry.url) {
                continue;
            }
            let (detail, choice, icon) = match entry.kind {
                Kind::Tab => (
                    format!("Switch to Tab — {}", compact(&entry.url)),
                    Choice::SwitchTab(entry.url.clone()),
                    Icon::Tabs,
                ),
                Kind::Search if entry.title.eq_ignore_ascii_case(input.trim()) => continue,
                Kind::Search => (
                    format!("Search with {engine}"),
                    Choice::Search(entry.title.clone()),
                    Icon::Search,
                ),
                other => (
                    compact(&entry.url).to_owned(),
                    Choice::Site(entry.url.clone()),
                    if other == Kind::Bookmark {
                        Icon::Saved
                    } else {
                        Icon::Globe
                    },
                ),
            };
            rows.push(Row {
                label: entry.title.clone(),
                detail,
                choice,
                icon,
            });
        }
        if rows.is_empty() {
            self.hide();
            return fill;
        }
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
            SetWindowPos(self.window, HWND_TOP, x, y, width, height, SWP_NOACTIVATE);
            let region = dropdown_region(width, height);
            if region != 0 && SetWindowRgn(self.window, region, 1) == 0 {
                DeleteObject(region);
            }
            if IsWindowVisible(self.window) == 0 {
                crate::motion::show_popup(self.window, false);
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
            DestroyWindow(self.window);
        }
    }
}

unsafe fn dropdown_region(width: i32, height: i32) -> HRGN {
    let edge = CreateRoundRectRgn(0, 0, width + 1, height + 1, 18, 18);
    let top = CreateRectRgn(0, 0, width, 12);
    if edge != 0 && top != 0 {
        CombineRgn(edge, edge, top, RGN_OR);
    }
    if top != 0 {
        DeleteObject(top);
    }
    edge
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
            row.icon.paint(
                dc,
                RECT {
                    left: 8,
                    top: y + 2,
                    right: 31,
                    bottom: y + ROW - 2,
                },
                detail,
            );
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
        let region = dropdown_region(bounds.right, bounds.bottom);
        if region != 0 {
            let brush = CreateSolidBrush(colors(22));
            FrameRgn(dc, region, brush, 1, 1);
            DeleteObject(brush);
            DeleteObject(region);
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
            icon: crate::icons::Icon::Search,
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
    fn dropdown_has_square_top_and_rounded_bottom() {
        unsafe {
            let region = dropdown_region(200, 100);
            assert_ne!(region, 0);
            assert_ne!(PtInRegion(region, 0, 0), 0);
            assert_eq!(PtInRegion(region, 0, 99), 0);
            assert_eq!(PtInRegion(region, 199, 99), 0);
            assert_ne!(PtInRegion(region, 100, 99), 0);
            DeleteObject(region);
        }
    }
}
