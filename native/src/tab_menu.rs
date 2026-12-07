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
        let pinned = tabs[index].pinned;
        let pinned_count = tabs.iter().filter(|t| t.pinned).count();
        drop(tabs);
        let group_start = if pinned { 0 } else { pinned_count };
        let group_end = if pinned {
            pinned_count.saturating_sub(1)
        } else {
            count.saturating_sub(1)
        };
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
            (
                12,
                if pinned { "Unpin Tab" } else { "Pin Tab" }.into(),
                idle,
            ),
            (0, String::new(), false),
            (4, "Move Tab to Start".into(), idle && index > group_start),
            (5, "Move Tab to End".into(), idle && index < group_end),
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
            12 => {
                let active = self.active.get();
                let mut tabs = self.tabs.borrow_mut();
                let target_pinned = !tabs[index].pinned;
                tabs[index].pinned = target_pinned;
                let tab = tabs.remove(index);
                let pinned_count = tabs.iter().filter(|t| t.pinned).count();
                let to = pinned_count;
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
                crate::recovery::changed();
                self.refresh_tab_strip();
            }
            action @ (4 | 5) => {
                let to = if action == 4 { group_start } else { group_end };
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
                let to_close: Vec<usize> = {
                    let tabs = self.tabs.borrow();
                    ((index + 1)..count)
                        .rev()
                        .filter(|&i| !tabs[i].pinned)
                        .collect()
                };
                if to_close.contains(&self.active.get()) {
                    self.select_tab(index);
                }
                for tab in to_close {
                    self.record_closed_tab(tab);
                }
                self.refresh_tab_strip();
            }
            11 => {
                let active = self.active.get();
                let to_close: Vec<usize> = {
                    let tabs = self.tabs.borrow();
                    (0..index).rev().filter(|&i| !tabs[i].pinned).collect()
                };
                let closed_before_active = to_close.iter().filter(|&&i| i < active).count();
                if to_close.contains(&active) {
                    self.select_tab(index);
                }
                for tab in to_close {
                    self.record_closed_tab(tab);
                }
                let new_active = if active < index {
                    index.saturating_sub(closed_before_active)
                } else {
                    active.saturating_sub(closed_before_active)
                };
                let max_idx = self.tabs.borrow().len().saturating_sub(1);
                self.active.set(new_active.min(max_idx));
                self.refresh_tab_strip();
            }
            7 => {
                let to_close: Vec<usize> = {
                    let tabs = self.tabs.borrow();
                    (0..count)
                        .rev()
                        .filter(|&i| i != index && !tabs[i].pinned)
                        .collect()
                };
                if to_close.contains(&self.active.get()) {
                    self.select_tab(index);
                }
                let kept_before = (0..index)
                    .filter(|i| !to_close.contains(i))
                    .count();
                for tab in to_close {
                    self.record_closed_tab(tab);
                }
                let max_idx = self.tabs.borrow().len().saturating_sub(1);
                self.active.set(kept_before.min(max_idx));
                self.refresh_tab_strip();
            }
            8 => self.reopen_tab(),
            _ => {}
        }
        true
    }
}
