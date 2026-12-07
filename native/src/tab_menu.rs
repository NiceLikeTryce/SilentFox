use crate::{chrome, Browser};
use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::GetWindowRect};

impl Browser {
    pub(super) fn tab_context(&self, control: isize, coords: isize) -> bool {
        let tabs = self.tabs.borrow();
        let Some(index) = tabs.iter().position(|tab| {
            [tab.button.handle, tab.close.handle]
                .iter()
                .any(|handle| handle.hwnd() == Some(control as _))
        }) else {
            return false;
        };
        let count = tabs.len();
        let web = tabs[index].web.clone();
        drop(tabs);
        let idle = !self.busy.get();
        let mut bounds: RECT = unsafe { std::mem::zeroed() };
        let point = if coords == -1 {
            unsafe { GetWindowRect(control, &mut bounds) };
            (bounds.left, bounds.bottom)
        } else {
            (coords as i16 as i32, (coords >> 16) as i16 as i32)
        };
        let tab_url = web
            .as_ref()
            .and_then(|w| url::Url::parse(&w.state().0).ok())
            .or_else(|| {
                let tabs = self.tabs.borrow();
                tabs.get(index)
                    .and_then(|t| t.state.history.get(t.state.position).cloned())
            });
        let mute = web.as_ref().and_then(|web| web.muted());
        let options = [
            (1, "New Tab".into(), idle),
            (2, "Reload Tab".into(), idle),
            (
                3,
                if mute == Some(true) {
                    "Unmute Tab"
                } else {
                    "Mute Tab"
                }
                .into(),
                mute.is_some(),
            ),
            (9, "Duplicate Tab".into(), idle && tab_url.is_some()),
            (0, String::new(), false),
            (4, "Move Tab to Start".into(), idle && index > 0),
            (5, "Move Tab to End".into(), idle && index + 1 < count),
            (0, String::new(), false),
            (6, "Close Tab".into(), idle),
            (10, "Close Tabs to Right".into(), idle && index + 1 < count),
            (11, "Close Tabs to Left".into(), idle && index > 0),
            (7, "Close Other Tabs".into(), idle && count > 1),
            (
                8,
                "Reopen Closed Tab".into(),
                idle && !self.closed_tabs.borrow().is_empty(),
            ),
        ];
        match unsafe {
            chrome::context_menu(self.window.handle.hwnd().unwrap() as _, &options, point)
        } {
            1 => self.add_tab(),
            2 => {
                if let Some(web) = web {
                    web.step(0);
                } else {
                    self.switch_tab(index);
                    self.history_step(0);
                }
            }
            3 => {
                if let (Some(web), Some(muted)) = (web, mute) {
                    web.set_muted(!muted);
                    if let Some(tab) = self.tabs.borrow().get(index) {
                        chrome::invalidate_tab(&tab.button);
                    }
                }
            }
            9 => {
                if let Some(url) = tab_url {
                    self.open_link_tab(url, true);
                }
            }
            action @ (4 | 5) => {
                let to = if action == 4 { 0 } else { count - 1 };
                let active = self.active.get();
                let mut tabs = self.tabs.borrow_mut();
                let tab = tabs.remove(index);
                tabs.insert(to, tab);
                self.active.set(if active == index {
                    to
                } else if to <= active && active < index {
                    active + 1
                } else if index < active && active <= to {
                    active - 1
                } else {
                    active
                });
                drop(tabs);
                self.refresh_tab_strip();
            }
            6 => self.close_at(index),
            10 => {
                if self.active.get() > index {
                    self.select_tab(index);
                }
                for tab in ((index + 1)..count).rev() {
                    self.record_closed_tab(tab);
                }
                self.refresh_tab_strip();
            }
            11 => {
                let active = self.active.get();
                if active < index {
                    self.select_tab(index);
                }
                for tab in (0..index).rev() {
                    self.record_closed_tab(tab);
                }
                let new_active = active.saturating_sub(index);
                self.active.set(new_active);
                self.refresh_tab_strip();
            }
            7 => {
                if self.active.get() != index {
                    self.select_tab(index);
                }
                for tab in (0..count).rev().filter(|tab| *tab != index) {
                    self.record_closed_tab(tab);
                }
                self.active.set(0);
                self.refresh_tab_strip();
            }
            8 => self.reopen_tab(),
            _ => {}
        }
        true
    }
}
