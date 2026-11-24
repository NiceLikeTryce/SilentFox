use serde::{Deserialize, Serialize};
use std::mem::{size_of, zeroed};
use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    bounds: [i32; 4],
    maximized: bool,
    pub fullscreen: bool,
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
            maximized: placement.showCmd == SW_SHOWMAXIMIZED as u32
                || (placement.showCmd == SW_SHOWMINIMIZED as u32
                    && placement.flags & WPF_RESTORETOMAXIMIZED != 0),
            fullscreen: before_fullscreen.is_some(),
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
            placement.showCmd = SW_SHOWNORMAL as u32;
            placement.rcNormalPosition = RECT {
                left,
                top,
                right,
                bottom,
            };
            if SetWindowPlacement(hwnd, &placement) == 0 {
                return false;
            }
            // Cove computes the maximized frame from the window's current monitor.
            if self.maximized {
                ShowWindow(hwnd, SW_MAXIMIZE);
            }
        }
        true
    }
}
