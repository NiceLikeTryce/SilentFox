use super::*;
use crate::bookmarks::{folder_path, Bookmark, Folder, Library};
use std::collections::VecDeque;
use std::path::PathBuf;
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::*,
    UI::{Controls::*, Input::KeyboardAndMouse::*},
};

#[derive(Clone)]
enum Row {
    Folder(Folder),
    Bookmark(Bookmark),
}

impl Row {
    fn cell(&self, column: usize) -> String {
        match self {
            Self::Folder(path) if column == 0 => path.last().cloned().unwrap_or_default(),
            Self::Bookmark(mark) => match column {
                0 => mark.title.clone(),
                1 => mark.url.clone(),
                2 => mark.tags.join(", "),
                _ => folder_path(&mark.folders).join(" › "),
            },
            _ => String::new(),
        }
    }
}

enum Action {
    Close,
    Resize,
    Reload,
    Folder,
    Search,
    Details,
    Save,
    Open,
    Sort(usize),
    Back,
    Forward,
    Organize,
    View,
    Transfer,
    Context(bool),
    Drag,
    Delete,
}

struct Manager {
    window: nwg::Window,
    tree: nwg::TreeView,
    list: nwg::ListView,
    bar: [nwg::Button; 5],
    search_clip: chrome::SearchClip,
    search: nwg::TextInput,
    field_clips: [chrome::SearchClip; 3],
    fields: [nwg::TextInput; 3],
    labels: [nwg::Label; 3],
    save: nwg::Button,
    folder_name: nwg::Label,
    library: Library,
    directory: PathBuf,
    folders: Vec<(Folder, nwg::TreeItem)>,
    rows: Vec<Row>,
    path: Folder,
    trail: Vec<Folder>,
    position: usize,
    sort: Option<(usize, bool)>,
    dirty: bool,
    drag: Vec<Row>,
    rounded_size: Cell<(u32, u32)>,
}

fn hwnd(handle: nwg::ControlHandle) -> isize {
    handle.hwnd().unwrap() as isize
}

fn round_child_panel(control: nwg::ControlHandle) {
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
        let mut bounds: RECT = zeroed();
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

const WAKE: u32 = WM_APP + 0x59;

pub(super) struct Window {
    events: nwg::EventHandler,
    handlers: [Option<nwg::RawEventHandler>; 3],
    queue: Rc<RefCell<VecDeque<Action>>>,
    manager: Manager,
}

impl Drop for Window {
    fn drop(&mut self) {
        for handler in self.handlers.iter().flatten() {
            let _ = nwg::unbind_raw_event_handler(handler);
        }
        nwg::unbind_event_handler(&self.events);
    }
}

enum Effect {
    None,
    Close,
    Open(usize, Bookmark),
}

fn enqueue(queue: &RefCell<VecDeque<Action>>, window: isize, action: Action) {
    queue.borrow_mut().push_back(action);
    unsafe {
        PostMessageW(window, WAKE, 0, 0);
    }
}

pub(super) fn open(app: &Browser) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(window) = app.bookmark_library.borrow().as_ref() {
        let handle = hwnd(window.manager.window.handle);
        unsafe {
            if IsIconic(handle) != 0 {
                ShowWindow(handle, SW_RESTORE);
            }
            SetForegroundWindow(handle);
        }
        return Ok(());
    }
    let mut manager = Manager::new(app)?;
    let handle = hwnd(manager.window.handle);
    let queue = Rc::new(RefCell::new(VecDeque::new()));
    let events = {
        let queue = queue.clone();
        let bar = manager.bar.each_ref().map(|button| button.handle);
        let search = manager.search.handle;
        let save = manager.save.handle;
        let list = manager.list.handle;
        let tree = manager.tree.handle;
        nwg::full_bind_event_handler(&manager.window.handle, move |event, data, control| {
            use nwg::Event::*;
            let action = match event {
                OnWindowClose => {
                    if let nwg::EventData::OnWindowClose(close) = data {
                        close.close(false);
                    }
                    Action::Close
                }
                OnResize => Action::Resize,
                OnTextInput if control == search => Action::Search,
                OnListViewItemChanged if control == list => Action::Details,
                OnListViewDoubleClick if control == list => Action::Open,
                OnListViewColumnClick if control == list => {
                    let nwg::EventData::OnListViewItemIndex { column_index, .. } = data else {
                        return;
                    };
                    Action::Sort(column_index)
                }
                OnListViewRightClick if control == list => Action::Context(false),
                OnTreeViewRightClick if control == tree => Action::Context(true),
                OnButtonClick if control == save => Action::Save,
                OnButtonClick => match bar.iter().position(|button| *button == control) {
                    Some(0) => Action::Back,
                    Some(1) => Action::Forward,
                    Some(2) => Action::Organize,
                    Some(3) => Action::View,
                    Some(4) => Action::Transfer,
                    _ => return,
                },
                _ => return,
            };
            enqueue(&queue, handle, action);
        })
    };
    let painting = dialogs::themed_popup(&manager.window, hwnd(manager.save.handle)).ok();
    let header_queue = queue.clone();
    let header_painting =
        nwg::bind_raw_event_handler(&manager.list.handle, 0x10043, move |_, msg, _, l| unsafe {
            if msg != WM_NOTIFY || l == 0 {
                return None;
            }
            match (*(l as *const NMHDR)).code {
                NM_CUSTOMDRAW => {
                    let p = theme::current();
                    draw_library_header(&*(l as *const NMCUSTOMDRAW), theme::mix(p.panel, p.panel_ink, 9), p.panel_ink)
                }
                HDN_ITEMCLICKA | HDN_ITEMCLICKW => {
                    let clicked = &*(l as *const NMHEADERW);
                    if clicked.iButton == 0 && (0..4).contains(&clicked.iItem) {
                        enqueue(&header_queue, handle, Action::Sort(clicked.iItem as usize));
                    }
                    Some(0)
                }
                _ => None,
            }
        })
        .ok();
    let notifications = {
        let queue = queue.clone();
        let tree = hwnd(manager.tree.handle);
        let list = hwnd(manager.list.handle);
        nwg::bind_raw_event_handler(
            &manager.window.handle,
            0x10042,
            move |_, message, w, l| unsafe {
                if message == WM_ACTIVATE && w as u16 != WA_INACTIVE as u16 {
                    enqueue(&queue, handle, Action::Reload);
                }
                if message == WM_GETMINMAXINFO && l != 0 {
                    let info = &mut *(l as *mut MINMAXINFO);
                    let scale = nwg::scale_factor();
                    info.ptMinTrackSize.x = (690. * scale) as i32;
                    info.ptMinTrackSize.y = (440. * scale) as i32;
                }
                if message == WM_NOTIFY && l != 0 {
                    let note = &*(l as *const NMHDR);
                    if note.hwndFrom == tree
                        && matches!(note.code, TVN_SELCHANGEDA | TVN_SELCHANGEDW)
                    {
                        enqueue(&queue, handle, Action::Folder);
                    } else if note.hwndFrom == list && note.code == LVN_BEGINDRAG {
                        enqueue(&queue, handle, Action::Drag);
                    }
                }
                None
            },
        )
        .ok()
    };
    manager.rebuild_tree();
    manager.refresh_rows();
    app.bookmark_library.replace(Some(Window {
        events,
        handlers: [notifications, painting, header_painting],
        queue,
        manager,
    }));
    unsafe {
        ShowWindow(handle, SW_SHOWNORMAL);
        SetForegroundWindow(handle);
    }
    Ok(())
}

pub(super) unsafe fn dispatch(app: &Browser, root: isize, message: &mut MSG) -> bool {
    let mut slot = app.bookmark_library.borrow_mut();
    let Some(window) = slot.as_mut() else {
        return false;
    };
    if hwnd(window.manager.window.handle) != root {
        return false;
    }
    if message.message != WAKE {
        window.manager.message(app, &window.queue, message);
    }
    loop {
        let action = window.queue.borrow_mut().pop_front();
        let Some(action) = action else {
            break;
        };
        match window.manager.action(action) {
            Effect::None => {}
            Effect::Close => {
                if GetCapture() == root {
                    ReleaseCapture();
                }
                slot.take();
                return true;
            }
            Effect::Open(mode, mark) => app.bookmark_action(mode, mark),
        }
    }
    if std::mem::take(&mut window.manager.dirty) {
        match app.show_bookmarks(window.manager.library.entries.clone()) {
            Ok(()) => app.resize(),
            Err(error) => window.manager.error(&error.to_string()),
        }
    }
    true
}

impl Manager {
    fn new(app: &Browser) -> Result<Self, Box<dyn std::error::Error>> {
        let directory = std::env::current_exe()?.parent().unwrap().to_owned();
        let legacy = app.prefs.borrow().toolbar_folders.clone();
        let library = if legacy.is_empty() {
            bookmarks::library(&directory)?
        } else {
            let library = bookmarks::edit_library(&directory, |library| {
                for name in legacy {
                    let path = vec![bookmarks::ROOTS[0].into(), name];
                    if !library.folders.contains(&path) {
                        library.folders.push(path);
                    }
                }
                Ok(())
            })?;
            app.edit_pref(|prefs| prefs.toolbar_folders.clear());
            library
        };
        let mut window = nwg::Window::default();
        nwg::Window::builder()
            .title("Bookmark Library")
            .size((985, 646))
            .center(true)
            .flags(nwg::WindowFlags::WINDOW | nwg::WindowFlags::RESIZABLE)
            .build(&mut window)?;
        chrome::apply_app_icon(&window);
        let bar = ["‹", "›", "Organize ▾", "Views ▾", "Import and Backup ▾"]
            .map(|label| chrome::button(&window, label));
        let [back, forward, organize, view, transfer] = bar;
        let bar = [back?, forward?, organize?, view?, transfer?];
        let search_clip = chrome::SearchClip::new(&window, true)?;
        let mut search = nwg::TextInput::default();
        nwg::TextInput::builder()
            .parent(search_clip.handle())
            .placeholder_text(Some("Search bookmarks"))
            .build(&mut search)?;
        chrome::style_edit(&search, 9);
        let mut tree = nwg::TreeView::default();
        nwg::TreeView::builder()
            .parent(&window)
            .flags(
                nwg::TreeViewFlags::VISIBLE
                    | nwg::TreeViewFlags::TAB_STOP
                    | nwg::TreeViewFlags::ALWAYS_SHOW_SELECTION,
            )
            .build(&mut tree)?;
        let palette = theme::current();
        let panel_bg = theme::mix(palette.panel, palette.panel_ink, 4);
        unsafe {
            let h = hwnd(tree.handle);
            SetWindowLongW(
                h,
                GWL_STYLE,
                GetWindowLongW(h, GWL_STYLE)
                    | (TVS_HASBUTTONS | TVS_HASLINES | TVS_LINESATROOT) as i32,
            );
            SendMessageW(h, TVM_SETBKCOLOR, 0, panel_bg as isize);
            SendMessageW(
                h,
                TVM_SETLINECOLOR,
                0,
                theme::mix(panel_bg, palette.panel_ink, 28) as isize,
            );
        }
        let rgb = |color: u32| [color as u8, (color >> 8) as u8, (color >> 16) as u8];
        let [r, g, b] = rgb(palette.panel_ink);
        tree.set_text_color(r, g, b);
        let mut list = nwg::ListView::default();
        nwg::ListView::builder()
            .parent(&window)
            .double_buffer(false)
            .list_style(nwg::ListViewStyle::Detailed)
            .flags(
                nwg::ListViewFlags::VISIBLE
                    | nwg::ListViewFlags::TAB_STOP
                    | nwg::ListViewFlags::ALWAYS_SHOW_SELECTION,
            )
            .ex_flags(
                nwg::ListViewExFlags::FULL_ROW_SELECT | nwg::ListViewExFlags::HEADER_DRAG_DROP,
            )
            .text_color(rgb(palette.panel_ink))
            .background_color(rgb(panel_bg))
            .build(&mut list)?;
        list.set_headers_enabled(true);
        unsafe {
            let list = hwnd(list.handle);
            crate::scrollbar::install(hwnd(tree.handle), panel_bg);
            crate::scrollbar::install(list, panel_bg);
            let header = SendMessageW(list, LVM_GETHEADER, 0, 0);
            if header != 0 {
                SetWindowLongW(
                    header,
                    GWL_STYLE,
                    GetWindowLongW(header, GWL_STYLE) | HDS_BUTTONS as i32,
                );
            }
            let font = SendMessageW(hwnd(search.handle), WM_GETFONT, 0, 0);
            if font != 0 {
                SendMessageW(list, WM_SETFONT, font as usize, 0);
            }
            SendMessageW(list, LVM_SETTEXTBKCOLOR, 0, panel_bg as isize);
            SendMessageW(
                list,
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                LVS_EX_DOUBLEBUFFER as usize,
                LVS_EX_DOUBLEBUFFER as isize,
            );
        }
        for (i, label) in ["Name", "Address", "Tags", "Folder"]
            .into_iter()
            .enumerate()
        {
            list.insert_column(nwg::InsertListViewColumn {
                index: Some(i as i32),
                fmt: None,
                width: Some(120),
                text: Some(label.into()),
            });
        }
        let field_clips = [
            chrome::SearchClip::new(&window, true)?,
            chrome::SearchClip::new(&window, true)?,
            chrome::SearchClip::new(&window, true)?,
        ];
        let mut labels = std::array::from_fn(|_| nwg::Label::default());
        let mut fields = std::array::from_fn(|_| nwg::TextInput::default());
        for (i, label) in ["Name", "Address", "Tags"].into_iter().enumerate() {
            nwg::Label::builder()
                .parent(&window)
                .text(label)
                .build(&mut labels[i])?;
            nwg::TextInput::builder()
                .parent(field_clips[i].handle())
                .build(&mut fields[i])?;
            chrome::style_edit(&fields[i], 9);
        }
        let save = chrome::button(&window, "Save")?;
        let mut folder_name = nwg::Label::default();
        nwg::Label::builder()
            .parent(&window)
            .text("All Bookmarks")
            .build(&mut folder_name)?;
        let manager = Self {
            window,
            tree,
            list,
            bar,
            search_clip,
            search,
            field_clips,
            fields,
            labels,
            save,
            folder_name,
            library,
            directory,
            folders: Vec::new(),
            rows: Vec::new(),
            path: Vec::new(),
            trail: vec![Vec::new()],
            position: 0,
            sort: None,
            dirty: false,
            drag: Vec::new(),
            rounded_size: Cell::new((0, 0)),
        };
        manager.layout();
        Ok(manager)
    }

    fn layout(&self) {
        let (w, h) = self.window.size();
        if self.rounded_size.replace((w, h)) != (w, h) {
            dialogs::round_window(&self.window);
        }
        let (w, h) = (w.max(650) as i32, h.max(400) as i32);
        let sidebar = (w / 4).clamp(185, 250);
        let (left, width) = (sidebar + 12, w - sidebar - 23);
        let mut x = 10;
        for (button, size) in self.bar.iter().zip([32, 32, 95, 78, 169]) {
            button.set_position(x, 9);
            button.set_size(size, 29);
            x += size as i32 + 6;
        }
        let search_x = (w - 265).max(x);
        let search_w = (w - search_x - 10).max(100);
        self.search_clip.place(
            &self.search,
            RECT {
                left: search_x,
                top: 9,
                right: search_x + search_w,
                bottom: 39,
            },
        );
        self.tree.set_position(10, 48);
        self.tree.set_size((sidebar - 10) as u32, (h - 58) as u32);
        round_child_panel(self.tree.handle);
        self.folder_name.set_position(left, 48);
        self.folder_name.set_size(width as u32, 21);
        self.list.set_position(left, 72);
        self.list.set_size(width as u32, (h - 196) as u32);
        round_child_panel(self.list.handle);
        let usable = width - 20;
        for (i, ratio) in [29, 40, 13, 18].into_iter().enumerate() {
            self.list
                .set_column_width(i, (usable * ratio / 100) as isize);
        }
        for i in 0..3 {
            let y = h - 114 + i as i32 * 35;
            self.labels[i].set_position(left, y + 6);
            self.labels[i].set_size(66, 20);
            self.field_clips[i].place(
                &self.fields[i],
                RECT {
                    left: left + 69,
                    top: y,
                    right: left + 69 + (width - 157).max(80),
                    bottom: y + 29,
                },
            );
        }
        self.save.set_position(w - 89, h - 46);
        self.save.set_size(77, 30);
    }

    fn rebuild_tree(&mut self) {
        let expanded: std::collections::HashSet<_> = self
            .folders
            .iter()
            .filter(|(_, item)| {
                self.tree
                    .item_state(item)
                    .is_some_and(|state| state.contains(nwg::TreeItemState::EXPANDED))
            })
            .map(|(path, _)| path.clone())
            .collect();
        self.tree.clear();
        self.folders.clear();
        let root =
            self.tree
                .insert_item_with_param("All Bookmarks", None, nwg::TreeInsert::Root, 0);
        self.folders.push((Vec::new(), root));
        for path in self.library.paths() {
            let parent = &path[..path.len() - 1];
            let item = self
                .folders
                .iter()
                .find(|(folder, _)| folder == parent)
                .map(|(_, item)| item);
            let node = self.tree.insert_item_with_param(
                path.last().unwrap(),
                item,
                nwg::TreeInsert::Last,
                self.folders.len() as isize,
            );
            self.folders.push((path, node));
        }
        self.tree
            .set_expand_state(&self.folders[0].1, nwg::ExpandState::Expand);
        for (path, item) in &self.folders {
            if expanded.contains(path) {
                self.tree.set_expand_state(item, nwg::ExpandState::Expand);
            }
        }
        self.select_folder();
    }

    fn select_folder(&self) {
        if let Some((_, item)) = self.folders.iter().find(|(path, _)| path == &self.path) {
            self.tree.ensure_visible(item);
            self.tree.select_item(item);
            self.tree.set_expand_state(item, nwg::ExpandState::Expand);
        }
    }

    fn go(&mut self, path: Folder) {
        if path == self.path {
            return;
        }
        self.trail.truncate(self.position + 1);
        self.trail.push(path.clone());
        self.position += 1;
        self.path = path;
        self.search.set_text("");
        self.select_folder();
        self.refresh_rows();
    }

    fn refresh_rows(&mut self) {
        let query = self.search.text().trim().to_lowercase();
        let paths = self.library.paths();
        let included = |path: &[String]| {
            if query.is_empty() {
                path == self.path
            } else {
                path.starts_with(&self.path)
            }
        };
        let mut rows: Vec<_> = paths
            .into_iter()
            .filter(|path| {
                included(&path[..path.len() - 1])
                    && (query.is_empty() || path.join(" ").to_lowercase().contains(&query))
            })
            .map(Row::Folder)
            .collect();
        rows.extend(
            self.library
                .entries
                .iter()
                .filter(|mark| included(&folder_path(&mark.folders)))
                .filter(|mark| {
                    query.is_empty()
                        || [mark.title.as_str(), mark.url.as_str()]
                            .into_iter()
                            .chain(mark.tags.iter().map(String::as_str))
                            .any(|value| value.to_lowercase().contains(&query))
                })
                .cloned()
                .map(Row::Bookmark),
        );
        if let Some((column, reverse)) = self.sort {
            rows.sort_by_cached_key(|row| {
                (
                    matches!(row, Row::Bookmark(_)),
                    row.cell(column).to_lowercase(),
                )
            });
            if reverse {
                rows.reverse();
            }
        }
        self.list.set_redraw(false);
        self.list.clear();
        for (i, row) in rows.iter().enumerate() {
            let cells: Vec<_> = (0..4)
                .map(|column| nwg::InsertListViewItem {
                    index: None,
                    column_index: column as i32,
                    text: Some(row.cell(column)),
                })
                .collect();
            self.list.insert_items_row(Some(i as i32), &cells);
        }
        self.rows = rows;
        self.list.set_redraw(true);
        self.list.invalidate();
        self.details();
        self.folder_name.set_text(if !query.is_empty() {
            "Search results"
        } else {
            self.path.last().map_or("All Bookmarks", String::as_str)
        });
        self.bar[0].set_enabled(self.position > 0);
        self.bar[1].set_enabled(self.position + 1 < self.trail.len());
    }

    fn selection(&self) -> Vec<Row> {
        self.list
            .selected_items()
            .into_iter()
            .filter_map(|i| self.rows.get(i).cloned())
            .collect()
    }

    fn details(&self) {
        let selection = self.selection();
        let single = selection.len() == 1;
        let folder = matches!(selection.first(), Some(Row::Folder(_)));
        let editable =
            single && !matches!(selection.first(), Some(Row::Folder(path)) if path.len() < 2);
        for (index, field) in self.fields.iter().enumerate() {
            field.set_enabled(editable && (!folder || index == 0));
            field.set_text(
                &selection
                    .first()
                    .filter(|_| single)
                    .map_or_else(String::new, |row| row.cell(index)),
            );
        }
        self.save.set_enabled(
            single && !matches!(selection.first(), Some(Row::Folder(path)) if path.len() < 2),
        );
    }

    fn changed(&mut self, edit: impl FnOnce(&mut Library) -> std::io::Result<()>) {
        match bookmarks::edit_library(&self.directory, edit) {
            Ok(library) => self.accept(library),
            Err(error) => self.error(&error.to_string()),
        }
    }

    fn accept(&mut self, library: Library) {
        self.library = library;
        self.dirty = true;
        let paths = self.library.paths();
        while !self.path.is_empty() && !paths.contains(&self.path) {
            self.path.pop();
        }
        for path in &mut self.trail {
            while !path.is_empty() && !paths.contains(path) {
                path.pop();
            }
        }
        self.rebuild_tree();
        self.refresh_rows();
    }

    fn error(&self, message: &str) {
        dialogs::info(&self.window, "Bookmark Library", message);
    }

    fn save(&mut self, selection: &[Row]) {
        match selection {
            [Row::Folder(path)] => {
                let name = self.fields[0].text().trim().to_owned();
                if name.is_empty() {
                    self.error("Enter a folder name.");
                    return;
                }
                self.changed(|lib| lib.rename_folder(path, name));
            }
            [Row::Bookmark(old)] => {
                let Ok(url) = silentfox::web_destination(self.fields[1].text().trim(), None) else {
                    self.error("Enter a valid HTTP or HTTPS address.");
                    return;
                };
                let title = self.fields[0].text();
                let mut mark = Bookmark::from_url(&url).with_page_title(&title);
                mark.folders = old.folders.clone();
                let mut seen = std::collections::HashSet::new();
                mark.tags = self.fields[2]
                    .text()
                    .split(',')
                    .map(str::trim)
                    .filter(|tag| !tag.is_empty() && seen.insert(tag.to_lowercase()))
                    .map(str::to_owned)
                    .collect();
                self.changed(|lib| {
                    let key = |b: &Bookmark| {
                        b.url == mark.url && folder_path(&b.folders) == folder_path(&mark.folders)
                    };
                    if lib.entries.iter().any(|entry| entry != old && key(entry)) {
                        return Err(std::io::Error::other(
                            "This address already exists in that folder.",
                        ));
                    }
                    let item = lib
                        .entries
                        .iter_mut()
                        .find(|entry| *entry == old)
                        .ok_or_else(|| {
                            std::io::Error::other(
                                "This bookmark has changed. Reopen the Library and try again.",
                            )
                        })?;
                    *item = mark;
                    Ok(())
                });
            }
            _ => {}
        }
    }

    fn add_folder(&mut self) {
        let mut path = self.target();
        if let Ok(Some(name)) = dialogs::text_entry(
            &self.window,
            "New Folder",
            "Folder name",
            "",
            "Add",
            |name| {
                if name.is_empty() {
                    Err("Enter a folder name.")
                } else {
                    Ok(name.chars().take(100).collect::<String>())
                }
            },
        ) {
            path.push(name);
            self.changed(|lib| {
                if lib.paths().contains(&path) || path.len() > 64 {
                    return Err(std::io::Error::other(
                        "That folder already exists or the folder path is too deep.",
                    ));
                }
                lib.folders.push(path);
                Ok(())
            });
        }
    }

    fn target(&self) -> Folder {
        if self.path.is_empty() {
            vec![bookmarks::ROOTS[2].into()]
        } else {
            self.path.clone()
        }
    }

    fn add_bookmark(&mut self) {
        if let Ok(Some(entry)) = dialogs::shortcut(&self.window, "New Bookmark", None, true) {
            let mark = Bookmark {
                title: entry.name,
                url: entry.url,
                folders: self.target(),
                tags: Vec::new(),
            };
            self.changed(|lib| {
                if lib
                    .entries
                    .iter()
                    .any(|item| item.url == mark.url && folder_path(&item.folders) == mark.folders)
                {
                    return Err(std::io::Error::other(
                        "This address already exists in that folder.",
                    ));
                }
                lib.entries.push(mark);
                Ok(())
            });
        }
    }

    fn delete(&mut self, selection: &[Row]) {
        let (marks, folders) = split(selection);
        if marks.is_empty() && folders.is_empty() {
            return;
        }
        if !dialogs::confirm(
            &self.window,
            "Delete selection",
            "Delete the selected bookmarks and folders, including their contents?",
        ) {
            return;
        }
        self.changed(|lib| {
            lib.entries.retain(|mark| {
                !marks.contains(mark)
                    && !folders
                        .iter()
                        .any(|path| folder_path(&mark.folders).starts_with(path))
            });
            lib.folders
                .retain(|path| !folders.iter().any(|folder| path.starts_with(folder)));
            Ok(())
        });
    }

    fn move_items(&mut self, selection: &[Row], destination: Folder) {
        let (marks, paths) = split(selection);
        self.changed(|lib| lib.move_items(&marks, &paths, &destination));
    }

    fn move_to_toolbar(&mut self, marks: &[Bookmark], before: Option<&Url>) {
        self.changed(|library| library.move_to_toolbar(marks, before));
    }

    fn move_menu(&mut self, selection: &[Row]) {
        let paths = self.library.paths();
        let items = paths
            .iter()
            .enumerate()
            .map(|(i, path)| (path.join(" › "), i.to_string()))
            .collect();
        if let Ok(Some(choice)) = dialogs::choose(&self.window, "Move to Folder", items, "Move") {
            if let Some(path) = choice
                .parse::<usize>()
                .ok()
                .and_then(|index| paths.get(index))
            {
                self.move_items(selection, path.clone());
            }
        }
    }

    fn transfer(&mut self, choice: usize) {
        if choice == 1 {
            if let Some(path) = Browser::pick_bookmark_source(&self.window) {
                match bookmarks::import(&self.directory, Path::new(&path))
                    .and_then(|(_, n)| bookmarks::library(&self.directory).map(|lib| (lib, n)))
                {
                    Ok((library, n)) => {
                        self.accept(library);
                        dialogs::info(
                            &self.window,
                            "Import complete",
                            &format!("{n} new bookmarks imported."),
                        );
                    }
                    Err(error) => self.error(&error.to_string()),
                }
            }
            return;
        }
        let (title, extension, filters, action) = match choice {
            2 => (
                "Export Bookmarks to HTML",
                "html",
                "HTML (*.html)",
                nwg::FileDialogAction::Save,
            ),
            3 => (
                "Back Up Bookmarks",
                "json",
                "SilentFox bookmark backup (*.json)",
                nwg::FileDialogAction::Save,
            ),
            4 => (
                "Restore Bookmark Backup",
                "json",
                "SilentFox bookmark backup (*.json)",
                nwg::FileDialogAction::Open,
            ),
            _ => return,
        };
        let mut picker = nwg::FileDialog::default();
        if let Err(error) = nwg::FileDialog::builder()
            .title(title)
            .filters(filters)
            .action(action)
            .build(&mut picker)
        {
            self.error(&error.to_string());
            return;
        }
        if !picker.run(Some(&self.window)) {
            return;
        }
        let Ok(selected) = picker.get_selected_item() else {
            return;
        };
        let mut path = PathBuf::from(selected);
        if path.extension().is_none() {
            path.set_extension(extension);
        }
        if choice == 4 {
            match bookmarks::read_library(&path) {
                Ok(backup) => self.changed(|lib| {
                    let mut seen: std::collections::HashSet<_> = lib
                        .entries
                        .iter()
                        .map(|entry| (entry.url.clone(), folder_path(&entry.folders)))
                        .collect();
                    lib.entries
                        .extend(backup.entries.into_iter().filter(|entry| {
                            seen.insert((entry.url.clone(), folder_path(&entry.folders)))
                        }));
                    for folder in backup.folders {
                        if !lib.folders.contains(&folder) {
                            lib.folders.push(folder);
                        }
                    }
                    Ok(())
                }),
                Err(error) => self.error(&error.to_string()),
            }
        } else {
            let res = if choice == 2 {
                std::fs::write(path, bookmarks::html(&self.library))
            } else {
                bookmarks::backup(&self.library).and_then(|bytes| std::fs::write(path, bytes))
            };
            if let Err(error) = res {
                self.error(&error.to_string());
            }
        }
    }

    fn sort(&mut self, column: usize) {
        let reverse = self.sort == Some((column, false));
        self.sort = Some((column, reverse));
        for i in 0..4 {
            self.list.set_column_sort_arrow(
                i,
                (i == column).then_some(if reverse {
                    nwg::ListViewColumnSortArrow::Down
                } else {
                    nwg::ListViewColumnSortArrow::Up
                }),
            );
        }
        self.refresh_rows();
    }

    unsafe fn tree_at(&self, mut point: POINT) -> Option<(isize, Folder)> {
        let tree = hwnd(self.tree.handle);
        if WindowFromPoint(point) != tree {
            return None;
        }
        ScreenToClient(tree, &mut point);
        let mut hit: TVHITTESTINFO = zeroed();
        hit.pt = point;
        let item = SendMessageW(
            tree,
            TVM_HITTEST,
            0,
            (&mut hit as *mut TVHITTESTINFO) as isize,
        );
        if item == 0 {
            return None;
        }
        let mut found: TVITEMW = zeroed();
        found.mask = TVIF_PARAM;
        found.hItem = item;
        (SendMessageW(tree, TVM_GETITEMW, 0, (&mut found as *mut TVITEMW) as isize) != 0)
            .then(|| {
                self.folders
                    .get(found.lParam as usize)
                    .map(|(path, _)| (item, path.clone()))
            })
            .flatten()
    }

    unsafe fn list_at(&self, mut point: POINT) -> Option<usize> {
        let list = hwnd(self.list.handle);
        if WindowFromPoint(point) != list {
            return None;
        }
        ScreenToClient(list, &mut point);
        let mut hit: LVHITTESTINFO = zeroed();
        hit.pt = point;
        let row = SendMessageW(
            list,
            LVM_HITTEST,
            0,
            (&mut hit as *mut LVHITTESTINFO) as isize,
        );
        (row >= 0 && (row as usize) < self.rows.len()).then_some(row as usize)
    }

    unsafe fn folder_at(&self, point: POINT) -> Option<Folder> {
        if let Some((_, path)) = self.tree_at(point) {
            return (!path.is_empty()).then_some(path);
        }
        match self.rows.get(self.list_at(point)?) {
            Some(Row::Folder(path)) => Some(path.clone()),
            _ => None,
        }
    }

    fn reload(&mut self) {
        if let Ok(current) = bookmarks::library(&self.directory) {
            if current.entries != self.library.entries || current.folders != self.library.folders {
                self.accept(current);
            }
        }
    }

    unsafe fn action(&mut self, action: Action) -> Effect {
        let window = hwnd(self.window.handle);
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        match action {
            Action::Close => return Effect::Close,
            Action::Resize => self.layout(),
            Action::Reload => self.reload(),
            Action::Folder => {
                if let Some(path) = self
                    .tree
                    .selected_item()
                    .and_then(|item| self.tree.item_param(&item))
                    .and_then(|index| self.folders.get(index as usize))
                    .map(|(path, _)| path.clone())
                {
                    self.go(path);
                }
            }
            Action::Search => self.refresh_rows(),
            Action::Details => self.details(),
            Action::Save => self.save(&self.selection()),
            Action::Delete => self.delete(&self.selection()),
            Action::Open => match self.selection().into_iter().next() {
                Some(Row::Folder(path)) => self.go(path),
                Some(Row::Bookmark(mark)) => {
                    return Effect::Open(10, mark);
                }
                _ => {}
            },
            Action::Sort(column) => self.sort(column),
            Action::Back | Action::Forward => {
                self.position = if matches!(action, Action::Back) {
                    self.position.saturating_sub(1)
                } else {
                    (self.position + 1).min(self.trail.len() - 1)
                };
                self.path = self.trail[self.position].clone();
                self.search.set_text("");
                self.select_folder();
                self.refresh_rows();
            }
            Action::Drag => {
                self.drag = self.selection();
                if !self.drag.is_empty() {
                    SetCapture(window);
                }
            }
            Action::View => {
                let mark = |active: bool, label: &str| {
                    if active {
                        format!("✓  {label}")
                    } else {
                        label.to_owned()
                    }
                };
                let (sort_col, sort_desc) = match self.sort {
                    Some((col, desc)) => (Some(col), Some(desc)),
                    None => (None, None),
                };
                let choice = chrome::menu(
                    hwnd(self.bar[3].handle),
                    window,
                    &[
                        (1, mark(sort_col.is_none(), "Unsorted"), true),
                        (2, mark(sort_col == Some(0), "Sort by Name"), true),
                        (3, mark(sort_col == Some(1), "Sort by Location"), true),
                        (4, mark(sort_col == Some(2), "Sort by Tags"), true),
                        (5, mark(sort_col == Some(3), "Sort by Folder"), true),
                        (0, String::new(), false),
                        (
                            6,
                            mark(sort_desc == Some(false), "A > Z Sort Order"),
                            sort_col.is_some(),
                        ),
                        (
                            7,
                            mark(sort_desc == Some(true), "Z > A Sort Order"),
                            sort_col.is_some(),
                        ),
                    ],
                );
                if choice == 1 {
                    self.sort = None;
                    for i in 0..4 {
                        self.list.set_column_sort_arrow(i, None);
                    }
                    self.refresh_rows();
                } else if (2..=5).contains(&choice) {
                    self.sort(choice - 2);
                } else if choice == 6 || choice == 7 {
                    if let Some((col, _)) = self.sort {
                        let reverse = choice == 7;
                        self.sort = Some((col, reverse));
                        for i in 0..4 {
                            self.list.set_column_sort_arrow(
                                i,
                                (i == col).then_some(if reverse {
                                    nwg::ListViewColumnSortArrow::Down
                                } else {
                                    nwg::ListViewColumnSortArrow::Up
                                }),
                            );
                        }
                        self.refresh_rows();
                    }
                }
            }
            Action::Transfer => {
                let choice = chrome::menu(
                    hwnd(self.bar[4].handle),
                    window,
                    &[
                        (3, "Backup…".into(), true),
                        (4, "Restore…".into(), true),
                        (0, String::new(), false),
                        (1, "Import Bookmarks from HTML…".into(), true),
                        (2, "Export Bookmarks to HTML…".into(), true),
                        (5, "Import Data from Another Browser…".into(), true),
                    ],
                );
                self.transfer(if choice == 5 { 1 } else { choice });
            }
            Action::Organize | Action::Context(_) => {
                let context = matches!(action, Action::Context(_));
                let selection = if matches!(action, Action::Context(true)) {
                    let path = self
                        .tree_at(point)
                        .map(|(_, path)| path)
                        .unwrap_or_else(|| self.path.clone());
                    vec![Row::Folder(path)]
                } else if let Some(index) = self
                    .list_at(point)
                    .filter(|index| context && !self.list.selected_items().contains(index))
                {
                    for selected in self.list.selected_items() {
                        self.list.select_item(selected, false);
                    }
                    self.list.select_item(index, true);
                    self.details();
                    vec![self.rows[index].clone()]
                } else {
                    self.selection()
                };
                let first = selection.first().cloned();
                let bookmark = matches!(first, Some(Row::Bookmark(_)));
                let editable =
                    bookmark || matches!(first, Some(Row::Folder(ref path)) if path.len()>1);
                let folder_sel = matches!(first, Some(Row::Folder(ref path)) if path.len() > 1);
                let edit_label = if bookmark {
                    "Edit Bookmark…"
                } else if folder_sel {
                    "Edit Folder…"
                } else {
                    "Edit…"
                };
                let delete_label = if bookmark {
                    "Delete Bookmark"
                } else if folder_sel {
                    "Delete Folder"
                } else {
                    "Delete"
                };
                let items = [
                    (10, "Open".into(), first.is_some()),
                    (11, "Open in New Tab".into(), bookmark),
                    (12, "Open in New Window".into(), bookmark),
                    (16, "Open in New Private Window".into(), bookmark),
                    (6, "Show in Folder".into(), bookmark),
                    (0, String::new(), false),
                    (3, edit_label.into(), editable && selection.len() == 1),
                    (5, delete_label.into(), editable),
                    (0, String::new(), false),
                    (13, "Copy".into(), bookmark),
                    (0, String::new(), false),
                    (1, "Add Bookmark…".into(), true),
                    (2, "Add Folder…".into(), true),
                    (4, "Move to Folder…".into(), editable),
                ];
                let choice = if context {
                    chrome::context_menu(window, &items, (point.x, point.y))
                } else {
                    chrome::menu(hwnd(self.bar[2].handle), window, &items)
                };
                match choice {
                    1 => self.add_bookmark(),
                    2 => self.add_folder(),
                    4 => self.move_menu(&selection),
                    5 => self.delete(&selection),
                    3 => match first {
                        Some(Row::Bookmark(_)) => self.fields[0].set_focus(),
                        Some(Row::Folder(path)) => {
                            let current = path.last().unwrap();
                            if let Ok(Some(name)) = dialogs::text_entry(
                                &self.window,
                                "Rename Folder",
                                "Folder name",
                                current,
                                "Save",
                                |name| {
                                    if name.is_empty() {
                                        Err("Enter a folder name.")
                                    } else {
                                        Ok(name.chars().take(100).collect::<String>())
                                    }
                                },
                            ) {
                                self.changed(|lib| lib.rename_folder(&path, name));
                            }
                        }
                        _ => {}
                    },
                    13 => {
                        if let Some(Row::Bookmark(mark)) = first {
                            nwg::Clipboard::set_data_text(&self.window, &mark.url);
                        }
                    }
                    6 => {
                        if let Some(Row::Bookmark(mark)) = first {
                            if self.path == folder_path(&mark.folders)
                                && !self.search.text().is_empty()
                            {
                                self.search.set_text("");
                                self.refresh_rows();
                            }
                            self.go(folder_path(&mark.folders));
                            if let Some(index) = self
                                .rows
                                .iter()
                                .position(|row| matches!(row, Row::Bookmark(item) if *item == mark))
                            {
                                self.list.select_item(index, true);
                            }
                        }
                    }
                    mode @ (10 | 11 | 12 | 16) => match first {
                        Some(Row::Bookmark(mark)) => {
                            return Effect::Open(mode, mark);
                        }
                        Some(Row::Folder(path)) => self.go(path),
                        _ => {}
                    },
                    _ => {}
                }
            }
        }

        Effect::None
    }

    unsafe fn message(
        &mut self,
        app: &Browser,
        queue: &RefCell<VecDeque<Action>>,
        message: &mut MSG,
    ) {
        let window = hwnd(self.window.handle);
        let parent = hwnd(app.window.handle);
        let tree = hwnd(self.tree.handle);
        if !self.drag.is_empty() && GetCapture() != window {
            self.drag.clear();
            SendMessageW(tree, TVM_SELECTITEM, TVGN_DROPHILITE as usize, 0);
        }
        if !self.drag.is_empty()
            && matches!(
                message.message,
                WM_MOUSEMOVE | WM_LBUTTONUP | WM_CAPTURECHANGED
            )
        {
            let hovered = self
                .tree_at(message.pt)
                .filter(|(_, path)| !path.is_empty());
            SendMessageW(
                tree,
                TVM_SELECTITEM,
                TVGN_DROPHILITE as usize,
                hovered.as_ref().map_or(0, |(item, _)| *item),
            );
            if message.message != WM_MOUSEMOVE {
                let selection = std::mem::take(&mut self.drag);
                if GetCapture() == window {
                    ReleaseCapture();
                }
                SendMessageW(tree, TVM_SELECTITEM, TVGN_DROPHILITE as usize, 0);
                if message.message == WM_LBUTTONUP {
                    if let Some(destination) = self.folder_at(message.pt) {
                        self.move_items(&selection, destination);
                    } else if GetAncestor(WindowFromPoint(message.pt), GA_ROOT) == parent
                        && selection.iter().all(|row| matches!(row, Row::Bookmark(_)))
                    {
                        if let Some(before) = url_drop::toolbar_position(app, message.pt) {
                            let (marks, _) = split(&selection);
                            self.move_to_toolbar(&marks, before.as_ref());
                        }
                    }
                }
            }
            return;
        }
        if GetAncestor(message.hwnd, GA_ROOT) == window && message.message == WM_KEYDOWN {
            match message.wParam {
                27 if !self.drag.is_empty() => {
                    self.drag.clear();
                    ReleaseCapture();
                    SendMessageW(tree, TVM_SELECTITEM, TVGN_DROPHILITE as usize, 0);
                    return;
                }
                27 => {
                    queue.borrow_mut().push_back(Action::Close);
                    return;
                }
                0x46 if GetKeyState(VK_CONTROL as i32) < 0 => {
                    self.search.set_focus();
                    return;
                }
                46 if message.hwnd == hwnd(self.list.handle) => {
                    queue.borrow_mut().push_back(Action::Delete);
                    return;
                }
                13 if self
                    .fields
                    .iter()
                    .any(|field| hwnd(field.handle) == message.hwnd) =>
                {
                    queue.borrow_mut().push_back(Action::Save);
                    return;
                }
                13 if message.hwnd == hwnd(self.list.handle) => {
                    queue.borrow_mut().push_back(Action::Open);
                    return;
                }
                _ => {}
            }
        }
        chrome::blur_text_on_click(window, message);
        if IsDialogMessageW(window, message) == 0 {
            TranslateMessage(message);
            DispatchMessageW(message);
        }
    }
}

fn split(selection: &[Row]) -> (Vec<Bookmark>, Vec<Folder>) {
    let mut marks = Vec::new();
    let mut folders = Vec::new();
    for row in selection {
        match row {
            Row::Bookmark(mark) => marks.push(mark.clone()),
            Row::Folder(path) if path.len() > 1 => folders.push(path.clone()),
            _ => {}
        }
    }
    folders.sort_by_key(Vec::len);
    let mut roots: Vec<Folder> = Vec::new();
    for path in folders {
        if !roots.iter().any(|root| path.starts_with(root)) {
            roots.push(path);
        }
    }
    marks.retain(|mark| {
        !roots
            .iter()
            .any(|root| folder_path(&mark.folders).starts_with(root))
    });
    (marks, roots)
}

pub(super) unsafe fn draw_library_header(draw: &NMCUSTOMDRAW, background: u32, ink: u32) -> Option<isize> {
    if draw.dwDrawStage == CDDS_PREPAINT {
        let mut rect = zeroed();
        GetClientRect(draw.hdr.hwndFrom, &mut rect);
        chrome::fill(draw.hdc, &rect, background);
        return Some((CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as isize);
    }
    if draw.dwDrawStage == CDDS_POSTPAINT {
        let header = draw.hdr.hwndFrom;
        let mut gap: RECT = zeroed();
        GetClientRect(header, &mut gap);
        for column in 0..SendMessageW(header, HDM_GETITEMCOUNT, 0, 0) {
            let mut rect: RECT = zeroed();
            if SendMessageW(
                header,
                HDM_GETITEMRECT,
                column as usize,
                (&mut rect as *mut RECT) as isize,
            ) != 0
            {
                gap.left = gap.left.max(rect.right);
            }
        }
        if gap.left < gap.right {
            chrome::fill(draw.hdc, &gap, background);
        }
        return Some(CDRF_DODEFAULT as isize);
    }
    if draw.dwDrawStage != CDDS_ITEMPREPAINT {
        return None;
    }
    let mut text = [0u16; 80];
    let mut item: HDITEMW = zeroed();
    item.mask = HDI_TEXT | HDI_FORMAT;
    item.pszText = text.as_mut_ptr();
    item.cchTextMax = text.len() as i32;
    if SendMessageW(
        draw.hdr.hwndFrom,
        HDM_GETITEMW,
        draw.dwItemSpec,
        (&mut item as *mut HDITEMW) as isize,
    ) == 0
    {
        return None;
    }
    let area = draw.rc;
    let dc = draw.hdc;
    let saved = SaveDC(dc);
    chrome::fill(
        dc,
        &area,
        if draw.uItemState & CDIS_HOT != 0 {
            theme::mix(background, ink, 8)
        } else {
            background
        },
    );
    chrome::fill(
        dc,
        &RECT {
            left: area.right - 1,
            ..area
        },
        theme::mix(background, ink, 12),
    );
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, ink);
    let flags = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
    let arrow = item.fmt & (HDF_SORTUP | HDF_SORTDOWN);
    let mut label = RECT {
        left: area.left + 7,
        right: area.right - if arrow != 0 { 23 } else { 5 },
        ..area
    };
    DrawTextW(dc, text.as_ptr(), -1, &mut label, flags);
    if arrow != 0 {
        let mut indicator = RECT {
            left: area.right - 20,
            ..area
        };
        DrawTextW(
            dc,
            chrome::wide(if arrow & HDF_SORTUP != 0 {
                "▴"
            } else {
                "▾"
            })
            .as_ptr(),
            -1,
            &mut indicator,
            flags,
        );
    }
    RestoreDC(dc, saved);
    Some(CDRF_SKIPDEFAULT as isize)
}
