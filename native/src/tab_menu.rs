use crate::{chrome, private_window, Browser};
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
        let has_closable_left = (0..index).any(|i| !tabs[i].pinned);
        let has_closable_right = ((index + 1)..count).any(|i| !tabs[i].pinned);
        let has_closable_other = (0..count).any(|i| i != index && !tabs[i].pinned);
        let tab_url_at = |i: usize| -> Option<url::Url> {
            tabs.get(i).and_then(|t| {
                t.web
                    .as_ref()
                    .and_then(|w| url::Url::parse(&w.state().0).ok())
                    .or_else(|| t.state.history.get(t.state.position).cloned())
            })
        };
        let tab_url = tab_url_at(index);
        let has_duplicates = {
            let mut seen = std::collections::HashSet::new();
            let mut dup = false;
            for i in 0..count {
                if let Some(u) = tab_url_at(i) {
                    if !seen.insert(u.as_str().to_owned()) && !tabs[i].pinned {
                        dup = true;
                        break;
                    }
                }
            }
            dup
        };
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
        let mute = web.as_ref().and_then(|web| web.muted());
        let is_active = index == self.active.get();
        let can_unload = idle
            && !is_active
            && !pinned
            && web
                .as_ref()
                .is_some_and(|w| !w.is_suspended() && !w.is_playing_audio());
        let mut options: Vec<(usize, String, bool)> = vec![
            (1, "New Tab".into(), idle),
            (0, String::new(), false),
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
            (
                12,
                if pinned { "Unpin Tab" } else { "Pin Tab" }.into(),
                idle,
            ),
            (9, "Duplicate Tab".into(), idle && tab_url.is_some()),
            (13, "Unload Tab".into(), can_unload),
            (0, String::new(), false),
            (14, "Bookmark Tab…".into(), idle && tab_url.is_some()),
            (501, "Move to Start".into(), idle && index > group_start),
            (502, "Move to End".into(), idle && index < group_end),
            (
                503,
                "Move to New Window".into(),
                idle && tab_url.is_some() && count > 1,
            ),
            (0, String::new(), false),
            (6, "Close Tab".into(), idle),
            (15, "Close Duplicate Tabs".into(), idle && has_duplicates),
            (511, "Close Tabs to Left".into(), idle && has_closable_left),
            (512, "Close Tabs to Right".into(), idle && has_closable_right),
            (519, String::new(), false),
            (513, "Close Other Tabs".into(), idle && has_closable_other),
            (
                8,
                "Reopen Closed Tab".into(),
                idle && !self.closed_tabs.borrow().is_empty(),
            ),
        ];
        if self.fullscreen.get().is_some() {
            options.push((0, String::new(), false));
            options.push((16, "Exit Full Screen Mode".into(), true));
        }
        match unsafe {
            chrome::grouped_context_menu(self.window.handle.hwnd().unwrap() as _, &options, point)
        } {
            1 => self.add_tab_after(index),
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
            13 => {
                if let Some(web) = web {
                    web.suspend();
                    if let Some(tab) = self.tabs.borrow().get(index) {
                        chrome::invalidate_tab(&tab.button);
                    }
                    self.push_internal_pages_state();
                }
            }
            14 => {
                if let Some(url) = tab_url {
                    if !is_active {
                        self.switch_tab(index);
                    }
                    self.toggle_bookmark_for(url);
                }
            }
            action @ (501 | 502) => {
                let to = if action == 501 { group_start } else { group_end };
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
            503 => {
                if let Some(url) = tab_url {
                    if let Ok(exe) = std::env::current_exe() {
                        let mut command = std::process::Command::new(exe);
                        if private_window() {
                            command.arg("--private-window");
                        }
                        if silentfox::proxy::enabled() {
                            command.arg(crate::proxy_switch::VPN_WINDOW);
                        }
                        command.arg(url.as_str());
                        if command.spawn().is_ok() && count > 1 {
                            self.close_at(index);
                        }
                    }
                }
            }
            6 => self.close_at(index),
            15 => {
                let active = self.active.get();
                let to_close: Vec<usize> = {
                    let tabs = self.tabs.borrow();
                    let mut seen = std::collections::HashSet::new();
                    let mut dups = Vec::new();
                    // Keep the active tab first if it is part of a duplicate pair
                    if let Some(u) = tabs.get(active).and_then(|t| {
                        t.web
                            .as_ref()
                            .and_then(|w| url::Url::parse(&w.state().0).ok())
                            .or_else(|| t.state.history.get(t.state.position).cloned())
                    }) {
                        seen.insert(u.as_str().to_owned());
                    }
                    for (i, t) in tabs.iter().enumerate() {
                        if i == active {
                            continue;
                        }
                        let u = t
                            .web
                            .as_ref()
                            .and_then(|w| url::Url::parse(&w.state().0).ok())
                            .or_else(|| t.state.history.get(t.state.position).cloned());
                        if let Some(u) = u {
                            if !seen.insert(u.as_str().to_owned()) && !t.pinned {
                                dups.push(i);
                            }
                        }
                    }
                    dups.sort_unstable();
                    dups.reverse();
                    dups
                };
                let closed_before_active = to_close.iter().filter(|&&i| i < active).count();
                for tab in to_close {
                    self.record_closed_tab(tab);
                }
                let max_idx = self.tabs.borrow().len().saturating_sub(1);
                self.active
                    .set(active.saturating_sub(closed_before_active).min(max_idx));
                self.refresh_tab_strip();
            }
            512 => {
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
            511 => {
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
            513 => {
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
                let kept_before = (0..index).filter(|i| !to_close.contains(i)).count();
                for tab in to_close {
                    self.record_closed_tab(tab);
                }
                let max_idx = self.tabs.borrow().len().saturating_sub(1);
                self.active.set(kept_before.min(max_idx));
                self.refresh_tab_strip();
            }
            8 => self.reopen_tab(),
            16 => self.toggle_fullscreen(),
            _ => {}
        }
        true
    }
}
