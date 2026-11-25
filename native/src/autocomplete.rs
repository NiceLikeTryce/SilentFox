use std::{cell::RefCell, cmp::Reverse, mem::zeroed, ptr, sync::OnceLock};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};

pub const ACCEPT: u32 = WM_APP + 0x51;
const CLASS: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxAddressSuggestions");
const ROW: i32 = 44;
const EDGE: i32 = 5;
const LIMIT: usize = 7;

pub struct Entry {
    pub url: String,
    pub title: String,
    pub choices: u32,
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
}

#[derive(Default)]
struct Popup {
    rows: Vec<Row>,
    selected: Option<usize>,
    hovered: Option<usize>,
    font: HFONT,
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

    pub fn suggest(&self, input: &str, engine: &str, show: bool, inline: bool) -> Option<String> {
        let query = compact(input.trim()).to_lowercase();
        if query.is_empty() || (!show && !inline) {
            self.hide();
            return None;
        }
        let entries = self.entries.borrow();
        let mut ranked: Vec<_> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                match_rank(&e.url.to_lowercase(), &e.title.to_lowercase(), &query)
                    .map(|rank| (rank, Reverse(e.choices), i))
            })
            .collect();
        ranked.sort_unstable();
        let fill = inline
            .then(|| {
                ranked
                    .iter()
                    .find_map(|(_, _, i)| inline_url(&entries[*i].url, input))
            })
            .flatten();
        if !show {
            return fill;
        }
        let mut rows: Vec<_> = ranked
            .into_iter()
            .take(LIMIT - 1)
            .map(|(_, _, i)| {
                let entry = &entries[i];
                Row {
                    label: entry.title.clone(),
                    detail: compact(&entry.url).to_owned(),
                    choice: Choice::Site(entry.url.clone()),
                }
            })
            .collect();
        rows.push(Row {
            label: input.trim().to_owned(),
            detail: format!("Search with {engine}"),
            choice: Choice::Search(input.trim().to_owned()),
        });
        let font = self.popup.borrow().font;
        self.popup.replace(Popup {
            rows,
            font,
            ..Default::default()
        });
        self.reposition();
        unsafe {
            InvalidateRect(self.window, ptr::null(), 0);
        }
        fill
    }

    pub fn reposition(&self) {
        let count = self.popup.borrow().rows.len();
        if count == 0 {
            return;
        }
        unsafe {
            let mut anchor: RECT = zeroed();
            if GetWindowRect(self.anchor, &mut anchor) == 0 || IsIconic(self.owner) != 0 {
                return;
            }
            let height = count as i32 * ROW + 2 * EDGE;
            let monitor = MonitorFromWindow(self.anchor, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            let have_monitor = GetMonitorInfoW(monitor, &mut info) != 0;
            let mut x = anchor.left - 8;
            let mut y = anchor.bottom + 6;
            let mut width = anchor.right - anchor.left + 76;
            if have_monitor {
                x = x.max(info.rcWork.left);
                width = width.min(info.rcWork.right - x);
                if y + height > info.rcWork.bottom && anchor.top - height >= info.rcWork.top {
                    y = anchor.top - height - 2;
                }
            }
            SetWindowPos(self.window, HWND_TOP, x, y, width, height, SWP_NOACTIVATE);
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
            None => Some(if down { 0 } else { count - 1 }),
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

unsafe extern "system" fn procedure(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let create = &*(l as *const CREATESTRUCTW);
        SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as _);
    }
    let popup = GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Popup>;
    if popup.is_null() {
        return DefWindowProcW(window, msg, w, l);
    }
    let row_at = || {
        ((l >> 16) as i16 as i32 - EDGE)
            .checked_div(ROW)
            .filter(|i| (l >> 16) as i16 as i32 >= EDGE && *i >= 0)
            .map(|i| i as usize)
    };
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE | 0x02A3 => {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
            };
            let mut state = (*popup).borrow_mut();
            let next = if msg == WM_MOUSEMOVE {
                row_at().filter(|i| *i < state.rows.len())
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
            if let Some(row) = row_at().filter(|i| *i < state.rows.len()) {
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
    let url_ink = colors(if crate::chrome::relative_luminance(palette.panel) < 0.3 {
        50
    } else {
        60
    });
    crate::chrome::buffered(dc, bounds, |dc| {
        crate::chrome::fill(dc, &bounds, palette.panel);
        SetBkMode(dc, TRANSPARENT as i32);
        if popup.font != 0 {
            SelectObject(dc, popup.font);
        }
        for (i, row) in popup.rows.iter().enumerate() {
            let y = EDGE + i as i32 * ROW;
            if popup.hovered.or(popup.selected) == Some(i) {
                crate::chrome::fill(
                    dc,
                    &RECT {
                        left: EDGE,
                        top: y,
                        right: bounds.right - EDGE,
                        bottom: y + ROW,
                    },
                    colors(14),
                );
            }
            let write = |text: &str, y: i32, color| {
                SetTextColor(dc, color);
                DrawTextW(
                    dc,
                    crate::chrome::wide(text).as_ptr(),
                    -1,
                    &mut RECT {
                        left: 15,
                        top: y,
                        right: bounds.right - 15,
                        bottom: y + 19,
                    },
                    DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX | DT_VCENTER,
                );
            };
            write(&row.label, y + 4, palette.panel_ink);
            write(
                &row.detail,
                y + 22,
                if matches!(row.choice, Choice::Site(_)) {
                    url_ink
                } else {
                    colors(65)
                },
            );
        }
    });
}
