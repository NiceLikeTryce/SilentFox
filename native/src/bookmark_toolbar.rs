use crate::{bookmarks, chrome, dialogs, private_window, Browser, Shortcut};
use native_windows_gui as nwg;
use std::mem::zeroed;
use std::rc::Rc;
use url::Url;
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::{MapWindowPoints, PtInRect},
    UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, IsWindowVisible, WindowFromPoint},
};

pub(super) const TOP: i32 = 80;
pub(super) const HEIGHT: u32 = 24;

impl Browser {
    pub(super) fn bookmark_toolbar_bounds(&self) -> Option<RECT> {
        if !self.bookmarks_bar_shown() {
            return None;
        }
        let owner = self.window.handle.hwnd().unwrap() as isize;
        let mut row: RECT = unsafe { zeroed() };
        unsafe {
            if IsWindowVisible(owner) == 0 || GetClientRect(owner, &mut row) == 0 {
                return None;
            }
            row.top = self.client_y(TOP);
            row.bottom = self.client_y(TOP + HEIGHT as i32);
            MapWindowPoints(owner, 0, (&mut row as *mut RECT).cast(), 2);
        }
        Some(row)
    }
    pub(super) fn bookmark_toolbar_context(self: &Rc<Self>, target: isize, coords: isize) -> bool {
        let owner = self.window.handle.hwnd().unwrap() as isize;
        let Some(row) = self.bookmark_toolbar_bounds() else {
            return false;
        };
        let point = if coords == -1 {
            let mut control: RECT = unsafe { zeroed() };
            if unsafe { GetWindowRect(target, &mut control) } == 0 {
                return false;
            }
            POINT {
                x: (control.left + control.right) / 2,
                y: (control.top + control.bottom) / 2,
            }
        } else {
            POINT {
                x: coords as i16 as i32,
                y: (coords >> 16) as i16 as i32,
            }
        };
        if unsafe { PtInRect(&row, point) } == 0 {
            return false;
        }
        let button = if coords == -1 {
            target
        } else {
            unsafe { WindowFromPoint(point) }
        };
        let url = self.bookmarks.borrow().iter().find_map(|(url, control)| {
            (control.handle.hwnd().unwrap() as isize == button).then(|| url.clone())
        });
        let mark = url.and_then(|url| {
            self.saved
                .borrow()
                .iter()
                .find(|item| item.url == url.as_str() && item.on_toolbar())
                .cloned()
        });
        let folder = self
            .bookmark_folders
            .borrow()
            .iter()
            .find_map(|(name, control)| {
                (control.handle.hwnd().unwrap() as isize == button).then(|| name.clone())
            });

        let mut items = Vec::new();
        if mark.is_some() {
            items.extend([
                (10, "Open".into(), !self.busy.get()),
                (11, "Open in New Tab".into(), !self.busy.get()),
                (12, "Open in New Window".into(), true),
                (16, "Open in New Private Window".into(), true),
                (0, String::new(), false),
                (14, "Edit Bookmark…".into(), true),
                (15, "Delete Bookmark".into(), true),
                (0, String::new(), false),
                (13, "Copy".into(), true),
                (0, String::new(), false),
            ]);
        }
        if let Some(ref fname) = folder {
            let folder_count = self
                .saved
                .borrow()
                .iter()
                .filter(|item| item.toolbar_folder() == Some(fname.as_str()))
                .count();
            items.extend([
                (
                    17,
                    "Open All Bookmarks".into(),
                    !self.busy.get() && folder_count > 0,
                ),
                (0, String::new(), false),
                (18, "Edit Folder…".into(), true),
                (19, "Delete Folder".into(), true),
                (20, "Sort By Name".into(), folder_count > 1),
                (0, String::new(), false),
            ]);
        }
        let bm_mode = self.prefs.borrow().bookmarks_bar_mode;
        let mark_mode = |m: usize, label: &str| {
            if bm_mode == m {
                format!("✓  {label}")
            } else {
                label.to_owned()
            }
        };
        items.extend([
            (1, "Add Bookmark…".into(), true),
            (2, "Add Folder…".into(), true),
            (
                3,
                "Bookmark Current Tab…".into(),
                !self.history.borrow().is_empty(),
            ),
            (0, String::new(), false),
            (901, mark_mode(0, "Always Show"), true),
            (902, mark_mode(1, "Never Show"), true),
            (903, mark_mode(2, "Only Show on New Tab"), true),
            (4, "Manage Bookmarks".into(), true),
            (0, String::new(), false),
            (904, "Customize Toolbar…".into(), true),
        ]);
        match unsafe { chrome::grouped_context_menu(owner, &items, (point.x, point.y)) } {
            1 => self.edit_toolbar_bookmark(None, folder.as_deref()),
            2 => self.add_toolbar_folder(),
            3 => self.toggle_bookmark(),
            4 => self.library(false),
            901 => self.edit_pref(|prefs| prefs.set_bookmarks_bar_mode(0)),
            902 => self.edit_pref(|prefs| prefs.set_bookmarks_bar_mode(1)),
            903 => self.edit_pref(|prefs| prefs.set_bookmarks_bar_mode(2)),
            904 => self.open_customize_toolbar(),
            17 => {
                if let Some(name) = folder {
                    self.open_toolbar_folder_tabs(&name);
                }
            }
            18 => {
                if let Some(name) = folder {
                    self.rename_toolbar_folder(&name);
                }
            }
            19 => {
                if let Some(name) = folder {
                    self.delete_toolbar_folder(&name);
                }
            }
            20 => {
                if let Some(name) = folder {
                    self.sort_toolbar_folder(&name);
                }
            }
            choice => {
                if let Some(mark) = mark {
                    self.bookmark_action(choice, mark);
                }
            }
        }
        true
    }

    pub(super) fn bookmark_action(&self, choice: usize, mark: bookmarks::Bookmark) {
        match choice {
            10 | 11 if !self.busy.get() => {
                if let Ok(url) = Url::parse(&mark.url) {
                    if choice == 11 {
                        self.open_link_tab(url, true);
                    } else {
                        self.navigate(url, None, false);
                    }
                }
            }
            12 | 16 => {
                let result = std::env::current_exe().and_then(|exe| {
                    let mut command = std::process::Command::new(exe);
                    if choice == 16 || private_window() {
                        command.arg("--private-window");
                    }
                    command.arg(&mark.url).spawn()
                });
                if let Err(error) = result {
                    dialogs::info(&self.window, "Open bookmark", &error.to_string());
                }
            }
            13 => nwg::Clipboard::set_data_text(&self.window, &mark.url),
            14 => self.edit_toolbar_bookmark(Some(mark), None),
            15 if dialogs::confirm_bookmark_delete(&self.window, &mark.title) => {
                self.save_toolbar_bookmark(Some(&mark), None);
            }
            _ => {}
        }
    }

    fn add_toolbar_folder(&self) {
        let result = dialogs::text_entry(
            &self.window,
            "Add Bookmark Folder",
            "Folder name",
            "",
            "Add",
            |name| {
                if name.is_empty() {
                    return Err("Enter a folder name.");
                }
                Ok(name
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(100)
                    .collect::<String>())
            },
        );
        match result {
            Ok(Some(name)) => {
                if self
                    .bookmark_folders
                    .borrow()
                    .iter()
                    .any(|(existing, _)| existing == &name)
                {
                    dialogs::info(
                        &self.window,
                        "Bookmarks",
                        "A folder with that name already exists.",
                    );
                    return;
                }
                self.edit_pref(|prefs| {
                    if !prefs.toolbar_folders.contains(&name) {
                        prefs.toolbar_folders.push(name);
                    }
                });
                let saved = self.saved.borrow().clone();
                self.refresh_toolbar_bookmarks(saved);
            }
            Err(error) => dialogs::info(&self.window, "Bookmarks", &error.to_string()),
            Ok(None) => {}
        }
    }

    fn edit_toolbar_bookmark(&self, old: Option<bookmarks::Bookmark>, folder: Option<&str>) {
        let title = if old.is_some() {
            "Edit Bookmark"
        } else {
            "Add Bookmark"
        };
        let initial = old
            .as_ref()
            .map(|mark| Shortcut {
                name: mark.title.clone(),
                url: mark.url.clone(),
            })
            .or_else(|| {
                self.history
                    .borrow()
                    .get(self.position.get())
                    .map(|url| Shortcut {
                        name: String::new(),
                        url: url.to_string(),
                    })
            });
        match dialogs::shortcut(&self.window, title, initial.as_ref(), false) {
            Ok(Some(edited)) => {
                let folders = old
                    .as_ref()
                    .map(|mark| mark.folders.clone())
                    .unwrap_or_else(|| {
                        folder.map_or_else(Vec::new, |name| {
                            vec!["Bookmarks Toolbar".into(), name.into()]
                        })
                    });
                let default_name = edited.name.is_empty();
                let mark = if let Ok(url) = Url::parse(&edited.url) {
                    if default_name {
                        self.bookmark_draft(&url)
                    } else {
                        bookmarks::Bookmark {
                            tags: old.as_ref().map_or_else(Vec::new, |mark| mark.tags.clone()),
                            url: edited.url,
                            title: edited.name,
                            folders: Vec::new(),
                        }
                    }
                } else {
                    return;
                };
                let mark = bookmarks::Bookmark { folders, ..mark };
                if self.save_toolbar_bookmark(old.as_ref(), Some(mark.clone())) && default_name {
                    self.resolve_bookmark_title(mark);
                }
            }
            Err(error) => dialogs::info(&self.window, title, &error.to_string()),
            Ok(None) => {}
        }
    }

    pub(super) fn bookmark_draft(&self, url: &Url) -> bookmarks::Bookmark {
        let bookmark = bookmarks::Bookmark::from_url(url);
        let current = self.current_web().map(|web| web.state());
        match current {
            Some((source, title, ..)) if source == url.as_str() => bookmark.with_page_title(&title),
            _ => bookmark,
        }
    }
    pub(super) fn resolve_bookmark_title(&self, mark: bookmarks::Bookmark) {
        if private_window() {
            return;
        }
        if Url::parse(&mark.url)
            .is_ok_and(|url| bookmarks::Bookmark::from_url(&url).title == mark.title)
        {
            self.home_data
                .load_bookmark_title(mark, &self.addons.borrow(), self.notice.sender());
        }
    }
    pub(super) fn save_toolbar_bookmark(
        &self,
        old: Option<&bookmarks::Bookmark>,
        new: Option<bookmarks::Bookmark>,
    ) -> bool {
        match std::env::current_exe()
            .and_then(|exe| bookmarks::change(exe.parent().unwrap(), old, new))
        {
            Ok(saved) => {
                self.refresh_toolbar_bookmarks(saved);
                true
            }
            Err(error) => {
                dialogs::info(&self.window, "Bookmarks", &error.to_string());
                false
            }
        }
    }

    pub(super) fn refresh_toolbar_bookmarks(&self, saved: Vec<bookmarks::Bookmark>) {
        match self.show_bookmarks(saved) {
            Ok(()) => self.resize(),
            Err(error) => dialogs::info(&self.window, "Bookmarks", &error.to_string()),
        }
    }

    pub(super) fn open_toolbar_folder(&self, name: &str, anchor: isize) {
        let bookmarks: Vec<_> = self
            .saved
            .borrow()
            .iter()
            .filter(|item| item.toolbar_folder() == Some(name))
            .cloned()
            .collect();
        self.home_data.load_icons(
            std::iter::empty(),
            bookmarks.iter().map(|item| item.url.as_str()),
            &self.addons.borrow(),
            self.notice.sender(),
        );
        let items: Vec<_> = bookmarks
            .iter()
            .enumerate()
            .map(|(index, item)| (index + 2, item.title.replace('&', "&&"), !self.busy.get()))
            .collect();
        let icons: Vec<_> = bookmarks
            .iter()
            .enumerate()
            .map(|(index, item)| (index + 2, self.home_data.cached_icon(&item.url)))
            .collect();
        let mut menu_items = items;
        if menu_items.is_empty() {
            menu_items.push((9999, "(Empty)".into(), false));
        }
        menu_items.push((0, String::new(), false));
        if !bookmarks.is_empty() {
            menu_items.push((10000, "Open All in Tabs".into(), !self.busy.get()));
        }
        menu_items.push((1, "Add Bookmark…".into(), true));
        let (choice, middle) = unsafe {
            chrome::menu_with_icons(
                anchor,
                self.window.handle.hwnd().unwrap() as isize,
                &menu_items,
                icons,
            )
        };
        if choice == 1 {
            self.edit_toolbar_bookmark(None, Some(name));
        } else if choice == 10000 {
            self.open_toolbar_folder_tabs(name);
        } else if let Some(item) = choice.checked_sub(2).and_then(|index| bookmarks.get(index)) {
            if let Ok(url) = Url::parse(&item.url) {
                let ctrl = unsafe {
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) < 0
                };
                if middle {
                    self.open_link_tab(url, false);
                } else if ctrl {
                    self.open_link_tab(url, true);
                } else {
                    self.navigate(url, None, false);
                }
            }
        }
    }

    pub(super) fn open_toolbar_folder_tabs(&self, name: &str) {
        if self.busy.get() {
            return;
        }
        let urls: Vec<Url> = self
            .saved
            .borrow()
            .iter()
            .filter(|item| item.toolbar_folder() == Some(name))
            .filter_map(|item| Url::parse(&item.url).ok())
            .collect();
        for url in urls {
            self.open_link_tab(url, false);
        }
    }

    fn rename_toolbar_folder(&self, old_name: &str) {
        let result = dialogs::text_entry(
            &self.window,
            "Rename Bookmark Folder",
            "Folder name",
            old_name,
            "Save",
            |name| {
                if name.is_empty() {
                    return Err("Enter a folder name.");
                }
                Ok(name
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(100)
                    .collect::<String>())
            },
        );
        match result {
            Ok(Some(new_name)) if new_name != old_name => {
                if self
                    .bookmark_folders
                    .borrow()
                    .iter()
                    .any(|(existing, _)| existing == &new_name)
                {
                    dialogs::info(
                        &self.window,
                        "Bookmarks",
                        "A folder with that name already exists.",
                    );
                    return;
                }
                self.edit_pref(|prefs| {
                    for slot in &mut prefs.toolbar_folders {
                        if slot == old_name {
                            *slot = new_name.clone();
                        }
                    }
                });
                match std::env::current_exe().and_then(|exe| {
                    bookmarks::rename_toolbar_folder(exe.parent().unwrap(), old_name, &new_name)
                }) {
                    Ok(saved) => self.refresh_toolbar_bookmarks(saved),
                    Err(error) => dialogs::info(&self.window, "Bookmarks", &error.to_string()),
                }
            }
            Err(error) => dialogs::info(&self.window, "Bookmarks", &error.to_string()),
            _ => {}
        }
    }

    fn sort_toolbar_folder(&self, name: &str) {
        match std::env::current_exe()
            .and_then(|exe| bookmarks::sort_toolbar_folder(exe.parent().unwrap(), name))
        {
            Ok(saved) => self.refresh_toolbar_bookmarks(saved),
            Err(error) => dialogs::info(&self.window, "Bookmarks", &error.to_string()),
        }
    }

    fn delete_toolbar_folder(&self, name: &str) {
        if !dialogs::confirm(
            &self.window,
            "Delete Folder",
            &format!("Delete the folder \"{name}\" and all bookmarks inside it?"),
        ) {
            return;
        }
        self.edit_pref(|prefs| prefs.toolbar_folders.retain(|existing| existing != name));
        match std::env::current_exe()
            .and_then(|exe| bookmarks::delete_toolbar_folder(exe.parent().unwrap(), name))
        {
            Ok(saved) => self.refresh_toolbar_bookmarks(saved),
            Err(error) => dialogs::info(&self.window, "Bookmarks", &error.to_string()),
        }
    }
}
