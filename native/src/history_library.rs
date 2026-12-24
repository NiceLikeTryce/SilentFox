use crate::{bookmark_library, chrome, dialogs, history::{self, Record}, theme};
use native_windows_gui as nwg;
use std::{
    cell::{Cell, RefCell},
    mem::zeroed,
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, ScreenToClient, SetWindowRgn},
    UI::{Controls::*, WindowsAndMessaging::*},
};

struct Library {
    tree: nwg::TreeView,
    search: nwg::TextInput,
    list: nwg::ListView,
    header: isize,
    rows: RefCell<Vec<Record>>,
    shown: RefCell<Vec<usize>>,
    sort: Cell<(usize, bool)>,
}

pub(super) enum Outcome {
    Open(String),
    OpenTab(String),
    OpenWindow(String),
    OpenPrivateWindow(String),
    ClearHistory,
    ManageSites,
}

const COLUMNS: [(&str, i32); 3] = [("Name", 226), ("Location", 259), ("Most Recent Visit", 147)];

fn cell(row: &Record, column: usize) -> &str {
    match column {
        0 if !row.title.is_empty() => &row.title,
        2 => &row.date,
        _ => &row.url,
    }
}

fn select_rows(
    rows: &[Record],
    group: isize,
    query: &str,
    (column, reverse): (usize, bool),
) -> Vec<usize> {
    let mut shown: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let included = match group {
                1 => row.age == 0,
                2 => row.age == 1,
                3 => row.age <= 6,
                4 => row.age <= 29,
                5 => row.age >= 30,
                _ => true,
            };
            (included
                && (query.is_empty()
                    || row.title.to_lowercase().contains(query)
                    || row.url.to_lowercase().contains(query)))
            .then_some(index)
        })
        .collect();
    shown.sort_by_cached_key(|&index| cell(&rows[index], column).to_lowercase());
    if reverse {
        shown.reverse();
    }
    shown
}

fn hwnd(handle: nwg::ControlHandle) -> isize {
    handle.hwnd().unwrap() as isize
}

fn round_panel(control: nwg::ControlHandle) {
    unsafe {
        let window = hwnd(control);
        let style = GetWindowLongW(window, GWL_STYLE) & !(WS_BORDER as i32);
        let ex_style = GetWindowLongW(window, GWL_EXSTYLE)
            & !((WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE) as i32);
        SetWindowLongW(window, GWL_STYLE, style);
        SetWindowLongW(window, GWL_EXSTYLE, ex_style);
        SetWindowPos(
            window,
            0,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        let mut bounds = zeroed::<RECT>();
        if GetWindowRect(window, &mut bounds) != 0 {
            let radius = (14. * nwg::scale_factor()).round() as i32;
            let region = CreateRoundRectRgn(
                0,
                0,
                bounds.right - bounds.left + 1,
                bounds.bottom - bounds.top + 1,
                radius,
                radius,
            );
            if region != 0 && SetWindowRgn(window, region, 1) == 0 {
                DeleteObject(region);
            }
        }
    }
}

fn colors() -> (u32, u32, u32, u32) {
    let palette = theme::current();
    let blue = if chrome::relative_luminance(palette.panel) > 0.4 {
        0x00f9dfc1
    } else {
        0x00916b46
    };
    let sidebar = theme::mix(palette.panel, blue, 16);
    let results = theme::mix(palette.panel, blue, 29);
    let header = theme::mix(results, blue, 14);
    (sidebar, results, header, palette.panel_ink)
}

impl Library {
    fn refresh(&self) {
        let group = self
            .tree
            .selected_item()
            .and_then(|item| self.tree.item_param(&item))
            .unwrap_or(0);
        let selected = self.selected();
        let rows = self.rows.borrow();
        let shown = select_rows(
            &rows,
            group,
            &self.search.text().to_lowercase(),
            self.sort.get(),
        );
        self.list.set_redraw(false);
        self.list.clear();
        for (position, &index) in shown.iter().enumerate() {
            let row = &rows[index];
            let cells = (0..COLUMNS.len())
                .map(|column| nwg::InsertListViewItem {
                    index: None,
                    column_index: column as i32,
                    text: Some(cell(row, column).into()),
                })
                .collect::<Vec<_>>();
            self.list.insert_items_row(Some(position as i32), &cells);
            if selected == Some(index) {
                self.list.select_item(position, true);
            }
        }
        self.shown.replace(shown);
        self.list.set_redraw(true);
        self.list.invalidate();
    }

    fn selected(&self) -> Option<usize> {
        let indices = self.shown.borrow();
        self.list
            .selected_items()
            .first()
            .and_then(|pos| indices.get(*pos).copied())
    }

    fn sort_by(&self, column: usize) {
        let current = self.sort.get();
        self.sort.set((
            column,
            if current.0 == column {
                !current.1
            } else {
                column == 2
            },
        ));
        self.update_header();
        self.refresh();
    }

    fn update_header(&self) {
        let (sorted, reverse) = self.sort.get();
        for column in 0..COLUMNS.len() {
            let mut item = HDITEMW {
                mask: HDI_FORMAT,
                ..unsafe { zeroed() }
            };
            unsafe {
                if SendMessageW(
                    self.header,
                    HDM_GETITEMW,
                    column,
                    &mut item as *mut HDITEMW as isize,
                ) != 0
                {
                    item.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
                    if column == sorted {
                        item.fmt |= if reverse { HDF_SORTDOWN } else { HDF_SORTUP };
                    }
                    SendMessageW(
                        self.header,
                        HDM_SETITEMW,
                        column,
                        &item as *const HDITEMW as isize,
                    );
                }
            }
        }
    }
}

pub(super) fn open<FDelete, FForget>(
    owner: &nwg::Window,
    rows: Vec<Record>,
    delete_url: FDelete,
    forget_site: FForget,
) -> Result<Option<Outcome>, nwg::NwgError>
where
    FDelete: Fn(&str) -> bool + 'static,
    FForget: Fn(&str) -> bool + 'static,
{
    let win = dialogs::window(owner, "Library · History", (880, 488))?;
    dialogs::round_window(&win);
    let (sidebar, results, header_color, ink) = colors();
    let mut tree = nwg::TreeView::default();
    nwg::TreeView::builder()
        .parent(&win)
        .position((16, 53))
        .size((166, 336))
        .flags(
            nwg::TreeViewFlags::VISIBLE
                | nwg::TreeViewFlags::TAB_STOP
                | nwg::TreeViewFlags::ALWAYS_SHOW_SELECTION,
        )
        .build(&mut tree)?;
    let tree_handle = hwnd(tree.handle);
    unsafe {
        SetWindowLongW(
            tree_handle,
            GWL_STYLE,
            GetWindowLongW(tree_handle, GWL_STYLE)
                | (TVS_HASBUTTONS | TVS_HASLINES | TVS_LINESATROOT) as i32,
        );
        SendMessageW(tree_handle, TVM_SETBKCOLOR, 0, sidebar as isize);
        SendMessageW(
            tree_handle,
            TVM_SETLINECOLOR,
            0,
            theme::mix(sidebar, ink, 30) as isize,
        );
    }
    tree.set_text_color(ink as u8, (ink >> 8) as u8, (ink >> 16) as u8);
    let root = tree.insert_item_with_param("History", None, nwg::TreeInsert::Root, 0);
    for (i, name) in ["Today", "Yesterday", "Last 7 days", "Last 30 days", "Older"]
        .into_iter()
        .enumerate()
    {
        tree.insert_item_with_param(name, Some(&root), nwg::TreeInsert::Last, i as isize + 1);
    }
    tree.set_expand_state(&root, nwg::ExpandState::Expand);
    tree.select_item(&root);
    round_panel(tree.handle);

    let search_clip = chrome::SearchClip::new(&win, true)?;
    let mut search = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(search_clip.handle())
        .placeholder_text(Some("Search History"))
        .build(&mut search)?;
    chrome::style_history_search(&search);
    search_clip.place(
        &search,
        RECT {
            left: 560,
            top: 12,
            right: 843,
            bottom: 44,
        },
    );
    let search_handle = hwnd(search.handle);

    let mut list = nwg::ListView::default();
    let rgb = |color: u32| [color as u8, (color >> 8) as u8, (color >> 16) as u8];
    nwg::ListView::builder()
        .parent(&win)
        .position((193, 53))
        .size((650, 336))
        .list_style(nwg::ListViewStyle::Detailed)
        .flags(
            nwg::ListViewFlags::VISIBLE
                | nwg::ListViewFlags::TAB_STOP
                | nwg::ListViewFlags::SINGLE_SELECTION
                | nwg::ListViewFlags::ALWAYS_SHOW_SELECTION,
        )
        .ex_flags(nwg::ListViewExFlags::FULL_ROW_SELECT)
        .text_color(rgb(ink))
        .background_color(rgb(results))
        .build(&mut list)?;
    list.set_headers_enabled(true);
    for (column, (title, width)) in COLUMNS.into_iter().enumerate() {
        list.insert_column(nwg::InsertListViewColumn {
            index: Some(column as i32),
            fmt: None,
            width: Some(width),
            text: Some(title.into()),
        });
    }
    let list_handle = hwnd(list.handle);
    let header = unsafe {
        SendMessageW(list_handle, LVM_SETTEXTBKCOLOR, 0, results as isize);
        SendMessageW(
            list_handle,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            LVS_EX_DOUBLEBUFFER as usize,
            LVS_EX_DOUBLEBUFFER as isize,
        );
        let header = SendMessageW(list_handle, LVM_GETHEADER, 0, 0);
        SetWindowLongW(
            header,
            GWL_STYLE,
            GetWindowLongW(header, GWL_STYLE) | HDS_BUTTONS as i32,
        );
        header
    };
    round_panel(list.handle);
    unsafe {
        crate::scrollbar::install(tree_handle, sidebar);
        crate::scrollbar::install(list_handle, results);
    }
    let view = Rc::new(Library {
        tree,
        search,
        list,
        header,
        rows: RefCell::new(rows),
        shown: Default::default(),
        sort: Cell::new((2, true)),
    });
    let delete_btn = dialogs::button(&win, "Delete page", 16, 401)?;
    delete_btn.set_size(106, 32);
    let forget_btn = dialogs::button(&win, "Forget site", 130, 401)?;
    forget_btn.set_size(104, 32);
    let sites_btn = dialogs::button(&win, "Site cookies...", 242, 401)?;
    sites_btn.set_size(116, 32);
    let clear_btn = dialogs::button(&win, "Clear history...", 366, 401)?;
    clear_btn.set_size(118, 32);
    let close = dialogs::button(&win, "Close", 650, 401)?;
    let open = dialogs::button(&win, "Open", 751, 401)?;
    let primary = hwnd(open.handle);
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let finished = done.clone();
    let output = result.clone();
    let events_view = view.clone();
    let delete_cb: Rc<dyn Fn(&str) -> bool> = Rc::new(delete_url);
    let forget_cb: Rc<dyn Fn(&str) -> bool> = Rc::new(forget_site);
    let delete_ev = delete_cb.clone();
    let forget_ev = forget_cb.clone();
    let win_rc = Rc::new(win);
    let win_ev = win_rc.clone();
    let events = nwg::full_bind_event_handler(&win_rc.handle, move |event, _, control| match event {
        nwg::Event::OnTextInput if control == events_view.search => events_view.refresh(),
        nwg::Event::OnWindowClose => finished.set(true),
        nwg::Event::OnButtonClick if control == close => finished.set(true),
        nwg::Event::OnButtonClick if control == clear_btn => {
            output.replace(Some(Outcome::ClearHistory));
            finished.set(true);
        }
        nwg::Event::OnButtonClick if control == sites_btn => {
            output.replace(Some(Outcome::ManageSites));
            finished.set(true);
        }
        nwg::Event::OnButtonClick if control == delete_btn => {
            if let Some(index) = events_view.selected() {
                let url = events_view.rows.borrow()[index].url.clone();
                if delete_ev(&url) {
                    events_view.rows.borrow_mut().remove(index);
                    events_view.refresh();
                }
            }
        }
        nwg::Event::OnButtonClick if control == forget_btn => {
            if let Some(index) = events_view.selected() {
                let url = events_view.rows.borrow()[index].url.clone();
                if let Some(site) = history::url_site(&url) {
                    if dialogs::confirm(
                        &win_ev,
                        "Forget About This Site",
                        &format!(
                            "Remove all browsing history, cookies, and cached site data for {site}?"
                        ),
                    ) && forget_ev(&site)
                    {
                        events_view.rows.borrow_mut().retain(|r| {
                            history::url_site(&r.url).as_deref() != Some(site.as_str())
                        });
                        events_view.refresh();
                    }
                }
            }
        }
        nwg::Event::OnButtonClick | nwg::Event::OnListViewDoubleClick
            if control == open || control == events_view.list =>
        {
            if let Some(index) = events_view.selected() {
                output.replace(Some(Outcome::Open(
                    events_view.rows.borrow()[index].url.clone(),
                )));
                finished.set(true);
            }
        }
        _ => {}
    });
    let tree_view = view.clone();
    let ctx_view = view.clone();
    let ctx_win = win_rc.clone();
    let ctx_done = done.clone();
    let ctx_out = result.clone();
    let tree_notifications =
        nwg::bind_raw_event_handler(&win_rc.handle, 0x10110, move |_, message, w, l| unsafe {
            if message == WM_NOTIFY && l != 0 {
                let note = &*(l as *const NMHDR);
                if note.hwndFrom == tree_handle
                    && matches!(note.code, TVN_SELCHANGEDA | TVN_SELCHANGEDW)
                {
                    tree_view.refresh();
                }
            } else if message == WM_CONTEXTMENU && w as isize == list_handle {
                let mut pt = if l == -1 {
                    let mut r: RECT = zeroed();
                    GetWindowRect(list_handle, &mut r);
                    POINT {
                        x: (r.left + r.right) / 2,
                        y: (r.top + r.bottom) / 2,
                    }
                } else {
                    POINT {
                        x: l as i16 as i32,
                        y: (l >> 16) as i16 as i32,
                    }
                };
                if l != -1 {
                    let mut local = pt;
                    ScreenToClient(list_handle, &mut local);
                    let mut hit: LVHITTESTINFO = zeroed();
                    hit.pt = local;
                    let row_idx = SendMessageW(
                        list_handle,
                        LVM_HITTEST,
                        0,
                        (&mut hit as *mut LVHITTESTINFO) as isize,
                    );
                    if row_idx >= 0 {
                        for prev in ctx_view.list.selected_items() {
                            ctx_view.list.select_item(prev, false);
                        }
                        ctx_view.list.select_item(row_idx as usize, true);
                    }
                } else {
                    let mut r: RECT = zeroed();
                    GetWindowRect(list_handle, &mut r);
                    pt = POINT {
                        x: r.left + 40,
                        y: r.top + 40,
                    };
                }
                let Some(index) = ctx_view.selected() else {
                    return Some(0);
                };
                let url = ctx_view.rows.borrow()[index].url.clone();
                let has_site = history::url_site(&url).is_some();
                let items = [
                    (1, "Open".into(), true),
                    (2, "Open in New Tab".into(), true),
                    (3, "Open in New Window".into(), true),
                    (4, "Open in New Private Window".into(), true),
                    (0, String::new(), false),
                    (5, "Copy".into(), true),
                    (0, String::new(), false),
                    (6, "Delete Page".into(), true),
                    (7, "Forget About This Site…".into(), has_site),
                ];
                let choice = chrome::context_menu(hwnd(ctx_win.handle), &items, (pt.x, pt.y));
                match choice {
                    1 => {
                        ctx_out.replace(Some(Outcome::Open(url)));
                        ctx_done.set(true);
                    }
                    2 => {
                        ctx_out.replace(Some(Outcome::OpenTab(url)));
                        ctx_done.set(true);
                    }
                    3 => {
                        ctx_out.replace(Some(Outcome::OpenWindow(url)));
                        ctx_done.set(true);
                    }
                    4 => {
                        ctx_out.replace(Some(Outcome::OpenPrivateWindow(url)));
                        ctx_done.set(true);
                    }
                    5 => nwg::Clipboard::set_data_text(&*ctx_win, &url),
                    6 => {
                        if delete_cb(&url) {
                            ctx_view.rows.borrow_mut().remove(index);
                            ctx_view.refresh();
                        }
                    }
                    7 => {
                        if let Some(site) = history::url_site(&url) {
                            if dialogs::confirm(
                                &ctx_win,
                                "Forget About This Site",
                                &format!(
                                    "Remove all browsing history, cookies, and cached site data for {site}?"
                                ),
                            ) && forget_cb(&site)
                            {
                                ctx_view.rows.borrow_mut().retain(|r| {
                                    history::url_site(&r.url).as_deref() != Some(site.as_str())
                                });
                                ctx_view.refresh();
                            }
                        }
                    }
                    _ => {}
                }
                return Some(0);
            }
            None
        })?;
    let sorting = view.clone();
    let header_notifications =
        nwg::bind_raw_event_handler(&view.list.handle, 0x10111, move |_, message, _, l| unsafe {
            if message != WM_NOTIFY || l == 0 || (*(l as *const NMHDR)).hwndFrom != header {
                return None;
            }
            match (*(l as *const NMHDR)).code {
                NM_CUSTOMDRAW => bookmark_library::draw_library_header(
                    &*(l as *const NMCUSTOMDRAW),
                    header_color,
                    ink,
                ),
                HDN_ITEMCLICKA | HDN_ITEMCLICKW => {
                    let column = &*(l as *const NMHEADERW);
                    if column.iButton == 0 && (0..COLUMNS.len() as i32).contains(&column.iItem) {
                        sorting.sort_by(column.iItem as usize);
                    }
                    Some(0)
                }
                _ => None,
            }
        })?;
    view.update_header();
    view.refresh();
    dialogs::modal_with_entry(
        owner,
        &win_rc,
        &done,
        Some((&[search_handle], primary)),
        primary,
    );
    let _ = nwg::unbind_raw_event_handler(&header_notifications);
    let _ = nwg::unbind_raw_event_handler(&tree_notifications);
    nwg::unbind_event_handler(&events);
    Ok(result.take())
}

#[test]
fn history_columns_sort_filtered_date_groups() {
    let row = |title: &str, age| Record {
        title: title.into(),
        url: format!("https://{title}.test/"),
        date: String::new(),
        age,
    };
    let rows = [row("Zulu", 0), row("Alpha", 0), row("Yesterday", 1)];
    assert_eq!(select_rows(&rows, 1, "", (0, false)), [1, 0]);
    assert_eq!(select_rows(&rows, 1, "", (0, true)), [0, 1]);
    assert_eq!(select_rows(&rows, 0, "yesterday.test", (0, false)), [2]);
}
