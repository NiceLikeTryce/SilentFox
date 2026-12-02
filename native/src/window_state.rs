use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::HashMap,
    mem::{size_of, zeroed},
    path::PathBuf,
    sync::mpsc,
    thread,
};
use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};

fn was_maximized(placement: WINDOWPLACEMENT) -> bool {
    placement.showCmd == SW_SHOWMAXIMIZED as u32
        || (placement.showCmd == SW_SHOWMINIMIZED as u32
            && placement.flags & WPF_RESTORETOMAXIMIZED != 0)
}

pub unsafe fn restore_placement(hwnd: isize, mut placement: WINDOWPLACEMENT) -> bool {
    let maximized = was_maximized(placement);
    placement.showCmd = SW_SHOWNORMAL as u32;
    placement.flags &= !WPF_RESTORETOMAXIMIZED;
    if SetWindowPlacement(hwnd, &placement) == 0 {
        return false;
    }
    // The windowed rectangle selects the monitor before maximize calculates its work area.
    if maximized {
        ShowWindow(hwnd, SW_MAXIMIZE);
    }
    true
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    bounds: [i32; 4],
    maximized: bool,
}

struct WindowSave {
    folder: PathBuf,
    state: WindowState,
    titles: HashMap<String, String>,
}

struct Saver {
    sender: mpsc::Sender<WindowSave>,
    worker: thread::JoinHandle<()>,
}

thread_local! {
    static SAVER: RefCell<Option<Saver>> = const { RefCell::new(None) };
}

pub(super) fn save(folder: PathBuf, state: WindowState, titles: HashMap<String, String>) {
    SAVER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let (sender, queue) = mpsc::channel::<WindowSave>();
            let worker = thread::Builder::new()
                .name("SilentFox window settings".into())
                .spawn(move || {
                    for save in queue {
                        let _ = crate::personalize::Prefs::update(&save.folder, |prefs| {
                            if !silentfox::proxy::enabled() {
                                prefs.window_state = Some(save.state);
                            }
                            for (url, _) in &prefs.address_choices {
                                if let Some(title) = save.titles.get(url) {
                                    prefs.address_titles.insert(url.clone(), title.clone());
                                }
                            }
                        });
                    }
                });
            if let Ok(worker) = worker {
                *slot = Some(Saver { sender, worker });
            }
        }
        if let Some(saver) = slot.as_ref() {
            let _ = saver.sender.send(WindowSave { folder, state, titles });
        }
    });
}

pub(super) fn flush_saves() {
    if let Some(Saver { sender, worker }) = SAVER.with(|slot| slot.borrow_mut().take()) {
        drop(sender);
        let _ = worker.join();
    }
}

impl WindowState {
    pub fn capture(hwnd: isize, before_fullscreen: Option<WINDOWPLACEMENT>) -> Option<Self> {
        let mut placement: WINDOWPLACEMENT = unsafe { zeroed() };
        placement.length = size_of::<WINDOWPLACEMENT>() as u32;
        if let Some(previous) = before_fullscreen {
            placement = previous;
        } else if unsafe { GetWindowPlacement(hwnd, &mut placement) } == 0 {
            return None;
        }
        let RECT {
            left,
            top,
            right,
            bottom,
        } = placement.rcNormalPosition;
        Some(Self {
            bounds: [left, top, right, bottom],
            maximized: was_maximized(placement),
        })
    }

    pub fn show(self, hwnd: isize) -> bool {
        let [left, top, right, bottom] = self.bounds;
        if right <= left || bottom <= top {
            return false;
        }
        let mut placement: WINDOWPLACEMENT = unsafe { zeroed() };
        placement.length = size_of::<WINDOWPLACEMENT>() as u32;
        // Use the same workspace coordinate system on both sides of the round trip.
        unsafe {
            if GetWindowPlacement(hwnd, &mut placement) == 0 {
                return false;
            }
            placement.showCmd = if self.maximized {
                SW_SHOWMAXIMIZED
            } else {
                SW_SHOWNORMAL
            } as u32;
            placement.rcNormalPosition = RECT {
                left,
                top,
                right,
                bottom,
            };
            restore_placement(hwnd, placement)
        }
    }
}
