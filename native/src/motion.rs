use crate::chrome::Face;
use crate::drag_preview::Preview;
use crate::home_page::Bitmap;
use native_windows_gui as nwg;
use std::{mem::zeroed, rc::Rc, time::Instant};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub const TAB_TIMER: usize = 0xC076;
const POPUP_FADE_TIMER: usize = 0xC078;
pub type Slot = (isize, i32, i32, u32);

pub fn enabled() -> bool {
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        );
    }
    enabled != 0
}

pub fn ease(t: f32) -> f32 {
    let remaining = 1. - t.clamp(0., 1.);
    1. - remaining * remaining * remaining
}

pub unsafe fn show_popup(window: isize, activate: bool) {
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    let show = if activate { SW_SHOW } else { SW_SHOWNOACTIVATE };
    if IsWindowVisible(window) != 0 || !enabled() {
        ShowWindow(window, show);
        return;
    }
    SetWindowLongPtrW(
        window,
        GWL_EXSTYLE,
        GetWindowLongPtrW(window, GWL_EXSTYLE) | WS_EX_LAYERED as isize,
    );
    if SetWindowSubclass(
        window,
        Some(popup_fade),
        POPUP_FADE_TIMER,
        GetTickCount() as usize,
    ) != 0
        && SetTimer(window, POPUP_FADE_TIMER, 15, None) != 0
    {
        SetLayeredWindowAttributes(window, 0, 110, LWA_ALPHA);
    } else {
        SetLayeredWindowAttributes(window, 0, 255, LWA_ALPHA);
    }
    ShowWindow(window, show);
}

#[link(name = "kernel32")]
extern "system" {
    fn GetTickCount() -> u32;
}

unsafe extern "system" fn popup_fade(
    window: isize,
    msg: u32,
    w: usize,
    l: isize,
    id: usize,
    started: usize,
) -> isize {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    if msg == WM_TIMER && w == POPUP_FADE_TIMER {
        let elapsed = GetTickCount().wrapping_sub(started as u32);
        let alpha = (110. + 145. * ease(elapsed as f32 / 120.)).round() as u8;
        SetLayeredWindowAttributes(window, 0, alpha, LWA_ALPHA);
        if elapsed >= 120 || IsWindowVisible(window) == 0 {
            KillTimer(window, POPUP_FADE_TIMER);
            RemoveWindowSubclass(window, Some(popup_fade), id);
        }
        return 0;
    }
    if msg == WM_NCDESTROY {
        KillTimer(window, POPUP_FADE_TIMER);
        RemoveWindowSubclass(window, Some(popup_fade), id);
    }
    DefSubclassProc(window, msg, w, l)
}

struct Retiring {
    tab: nwg::Button,
    close: nwg::Button,
    label: String,
    favicon: Option<Rc<Bitmap>>,
}
struct Transition {
    started: Instant,
    from: Vec<Slot>,
    to: Vec<Slot>,
}

#[derive(Default)]
pub struct TabStrip {
    width: i32,
    height: i32,
    targets: Vec<Slot>,
    retired: Vec<Retiring>,
    transition: Option<Transition>,
    dragged: Option<(isize, isize, usize)>,
    settling_drag: Option<(isize, isize, Option<Preview>)>,
    restart_transition: bool,
}

impl TabStrip {
    pub fn drag_order(&self) -> Option<(isize, usize)> {
        self.dragged.map(|(tab, _, index)| (tab, index))
    }

    pub fn grab(&mut self, tab: isize, close: isize, index: usize) {
        self.clear_drag_clip();
        self.dragged = Some((tab, close, index));
    }

    pub fn move_drop_index(&mut self, center: i32) -> Option<usize> {
        let (_, _, target) = self.dragged.as_mut()?;
        let slot_center = |pair: &[Slot]| pair[0].1 + (pair[0].2 + pair[1].2) / 2;
        let (index, pair) = self
            .targets
            .chunks_exact(2)
            .enumerate()
            .filter(|(_, pair)| pair[0].3 & SWP_SHOWWINDOW != 0)
            .min_by_key(|(_, pair)| slot_center(pair).abs_diff(center))?;
        if *target == index {
            return None;
        }
        if let Some(current) = self.targets.chunks_exact(2).nth(*target) {
            // A neighbor has to be clearly closer before the reordering reverses.
            let margin = (self.height / 5).max(2) as u32 * 2;
            if slot_center(current).abs_diff(center) <= slot_center(pair).abs_diff(center) + margin
            {
                return None;
            }
        }
        *target = index;
        Some(index)
    }

    pub fn release(&mut self, preview: Option<Preview>) {
        if let Some((tab, close, _)) = self.dragged.take() {
            if preview.is_none() {
                unsafe {
                    SetWindowRgn(tab, 0, 0);
                    SetWindowRgn(close, 0, 0);
                }
            }
            self.settling_drag = Some((tab, close, preview));
            self.restart_transition = true;
        }
    }

    fn clear_drag_clip(&mut self) {
        if let Some((tab, close, _)) = self.settling_drag.take() {
            unsafe {
                SetWindowRgn(tab, 0, 0);
                SetWindowRgn(close, 0, 0);
            }
        }
    }

    pub fn retire(
        &mut self,
        tab: nwg::Button,
        close: nwg::Button,
        label: String,
        favicon: Option<Rc<Bitmap>>,
    ) {
        if enabled() && tab.visible() {
            tab.set_enabled(false);
            close.set_enabled(false);
            self.retired.push(Retiring {
                tab,
                close,
                label,
                favicon,
            });
        }
    }

    pub fn retired_face(&self, hwnd: isize) -> Option<Face<'_>> {
        self.retired.iter().find_map(|item| {
            let tab = item.tab.handle.hwnd().unwrap() as isize;
            let close = item.close.handle.hwnd().unwrap() as isize;
            if hwnd == tab {
                Some(Face::Tab(
                    &item.label,
                    false,
                    close,
                    item.favicon.as_deref(),
                    None,
                ))
            } else if hwnd == close {
                Some(Face::CloseTab(false, tab))
            } else {
                None
            }
        })
    }

    pub unsafe fn layout(&mut self, root: isize, width: i32, height: i32, slots: Vec<Slot>) {
        if !std::mem::take(&mut self.restart_transition)
            && self.width == width
            && self.height == height
            && self.targets == slots
        {
            return;
        }
        let animate = self.width == width
            && self.height == height
            && !self.targets.is_empty()
            && enabled()
            && IsWindowVisible(root) != 0
            && IsIconic(root) == 0;
        self.width = width;
        self.height = height;
        self.targets = slots;
        if animate && SetTimer(root, TAB_TIMER, 15, None) != 0 {
            let mut from = Vec::with_capacity(self.targets.len() + self.retired.len() * 2);
            let mut to = self.targets.clone();
            for (i, &(hwnd, x, _, flags)) in self.targets.iter().enumerate() {
                let fallback = if i % 2 == 1 && i + 1 < self.targets.len() {
                    self.targets[i - 1].1
                } else {
                    x
                };
                from.push(read_slot(root, hwnd).unwrap_or((hwnd, fallback, 0, flags)));
            }
            for item in &self.retired {
                let tab = item.tab.handle.hwnd().unwrap() as isize;
                let close = item.close.handle.hwnd().unwrap() as isize;
                if let Some(tab_slot) = read_slot(root, tab) {
                    from.push(tab_slot);
                    to.push((tab, tab_slot.1, 0, SWP_HIDEWINDOW));
                    if let Some(close_slot) = read_slot(root, close) {
                        from.push(close_slot);
                        to.push((close, tab_slot.1, 0, SWP_HIDEWINDOW));
                    }
                }
            }
            self.transition = Some(Transition {
                started: Instant::now(),
                from,
                to,
            });
            self.tick(root);
        } else {
            self.finish(root);
        }
    }

    pub unsafe fn tick(&mut self, root: isize) {
        let Some(motion) = &self.transition else {
            return;
        };
        let t = motion.started.elapsed().as_secs_f32() / 0.20;
        if t >= 1. || IsIconic(root) != 0 {
            self.finish(root);
            return;
        }
        let t = if self.dragged.is_some() || self.settling_drag.is_some() {
            t * t * (3. - 2. * t)
        } else {
            ease(t)
        };
        let positions: Vec<_> = motion
            .from
            .iter()
            .zip(&motion.to)
            .map(|(from, to)| {
                let lerp = |a: i32, b: i32| (a as f32 + (b - a) as f32 * t).round() as i32;
                let x = lerp(from.1, to.1);
                let width = lerp(from.2, if to.3 & SWP_HIDEWINDOW != 0 { 0 } else { to.2 });
                let visibility = if width > 0 {
                    SWP_SHOWWINDOW
                } else {
                    SWP_HIDEWINDOW
                };
                (to.0, x, width, visibility)
            })
            .collect();
        self.arrange(root, &positions);
    }

    unsafe fn finish(&mut self, root: isize) {
        KillTimer(root, TAB_TIMER);
        self.transition = None;
        self.retired.clear();
        self.arrange(root, &self.targets);
        if let Some((tab, close, preview)) = self.settling_drag.take() {
            SetWindowRgn(tab, 0, 0);
            SetWindowRgn(close, 0, 0);
            if preview.is_some() {
                let strip = RECT {
                    left: 0,
                    top: 0,
                    right: self.width,
                    bottom: self.height,
                };
                RedrawWindow(
                    root,
                    &strip,
                    0,
                    RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
                );
            }
            drop(preview);
        }
    }

    unsafe fn arrange(&self, root: isize, slots: &[Slot]) {
        let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOREDRAW;
        let mut batch = BeginDeferWindowPos(slots.len() as i32);
        for &(hwnd, x, width, visible) in slots {
            if self
                .dragged
                .is_some_and(|(tab, close, _)| hwnd == tab || hwnd == close)
            {
                continue;
            }
            if batch == 0 {
                break;
            }
            batch = DeferWindowPos(batch, hwnd, 0, x, 0, width, self.height, flags | visible);
        }
        if batch == 0 || EndDeferWindowPos(batch) == 0 {
            for &(hwnd, x, width, visible) in slots {
                if !self
                    .dragged
                    .is_some_and(|(tab, close, _)| hwnd == tab || hwnd == close)
                {
                    SetWindowPos(hwnd, 0, x, 0, width, self.height, flags | visible);
                }
            }
        }
        if let Some((tab, _, Some(preview))) = &self.settling_drag {
            let mut bounds: RECT = zeroed();
            if GetWindowRect(*tab, &mut bounds) != 0 {
                preview.move_to(bounds.left, bounds.top);
            }
        }
        RedrawWindow(
            root,
            &RECT {
                left: 0,
                top: 0,
                right: self.width,
                bottom: self.height,
            },
            0,
            RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
        );
    }
}

unsafe fn read_slot(root: isize, hwnd: isize) -> Option<Slot> {
    if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE == 0 {
        return None;
    }
    let mut rect: RECT = zeroed();
    if GetWindowRect(hwnd, &mut rect) == 0 {
        return None;
    }
    MapWindowPoints(0, root, (&mut rect as *mut RECT).cast(), 2);
    Some((hwnd, rect.left, rect.right - rect.left, SWP_SHOWWINDOW))
}

#[test]
fn drag_target_stays_put_during_small_movement_across_a_boundary() {
    let mut strip = TabStrip {
        height: 42,
        targets: vec![
            (1, 0, 73, SWP_SHOWWINDOW),
            (2, 73, 27, SWP_SHOWWINDOW),
            (3, 102, 73, SWP_SHOWWINDOW),
            (4, 175, 27, SWP_SHOWWINDOW),
        ],
        ..Default::default()
    };
    strip.grab(1, 2, 0);
    for center in [100, 102, 99, 103, 101] {
        assert_eq!(strip.move_drop_index(center), None);
    }
    assert_eq!(strip.move_drop_index(110), Some(1));
    for center in [102, 98, 102, 97, 101] {
        assert_eq!(strip.move_drop_index(center), None);
    }
    assert_eq!(strip.move_drop_index(92), Some(0));
}
