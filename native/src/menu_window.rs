use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::{
        Dwm::{
            DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMNCRP_USEWINDOWSTYLE,
            DWMWA_NCRENDERING_POLICY,
        },
        Gdi::*,
    },
    UI::{
        Controls::SetWindowTheme,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const SUBCLASS: usize = 0x534d;
const BORDER_COLOR: u32 = 34; // DWMWA_BORDER_COLOR
const STAGED_MENU: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxStagedMenu");

struct MenuStyle {
    menus: Vec<HMENU>,
    windows: Vec<HWND>,
    color: u32,
    anchor: HWND,
}

thread_local! {
    static ACTIVE: RefCell<Option<MenuStyle>> = const { RefCell::new(None) };
}

pub unsafe fn track(
    owner: HWND,
    anchor: HWND,
    menus: Vec<HMENU>,
    color: u32,
    show: impl FnOnce() -> i32,
) -> i32 {
    let previous = ACTIVE.replace(Some(MenuStyle {
        menus,
        windows: Vec::new(),
        color,
        anchor,
    }));
    let thread = GetWindowThreadProcessId(owner, ptr::null_mut());
    let hook = SetWindowsHookExW(WH_CALLWNDPROC, Some(find_menu), 0, thread);
    let click_hook = if anchor != 0 {
        SetWindowsHookExW(WH_MSGFILTER, Some(close_on_anchor_click), 0, thread)
    } else {
        0
    };
    let result = show();
    if hook != 0 {
        UnhookWindowsHookEx(hook);
    }
    if click_hook != 0 {
        UnhookWindowsHookEx(click_hook);
    }
    if let Some(style) = ACTIVE.replace(previous) {
        for window in style.windows {
            if RemoveWindowSubclass(window, Some(menu_proc), SUBCLASS) != 0 {
                if IsWindowVisible(window) != 0 {
                    ShowWindow(window, SW_HIDE);
                }
                SetWindowRgn(window, 0, 0);
                remove_popup_layer(window);
                system_frame(window, true);
            }
        }
    }
    result
}

unsafe extern "system" fn close_on_anchor_click(code: i32, w: usize, l: isize) -> isize {
    if code == MSGF_MENU as i32 && l != 0 {
        let message = &*(l as *const MSG);
        if matches!(message.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
            let anchor =
                ACTIVE.with(|active| active.borrow().as_ref().map_or(0, |style| style.anchor));
            let mut bounds: RECT = zeroed();
            if anchor != 0
                && GetWindowRect(anchor, &mut bounds) != 0
                && PtInRect(&bounds, message.pt) != 0
                && EndMenu() != 0
            {
                return 1;
            }
        }
    }
    CallNextHookEx(0, code, w, l)
}

pub(crate) unsafe fn stage_popup(window: HWND) {
    if GetPropW(window, STAGED_MENU) == 1 {
        return;
    }
    let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
    let layered = WS_EX_LAYERED as isize;
    let managed = GetPropW(window, STAGED_MENU) != 0;
    if !managed && style & layered != 0 {
        return;
    }
    if !managed {
        SetWindowLongPtrW(window, GWL_EXSTYLE, style | layered);
    }
    if SetLayeredWindowAttributes(window, 0, 0, LWA_ALPHA) != 0
        && SetPropW(window, STAGED_MENU, 1) != 0
    {
        return;
    }
    RemovePropW(window, STAGED_MENU);
    SetWindowLongPtrW(window, GWL_EXSTYLE, style & !layered);
}

pub(crate) unsafe fn reveal_popup(window: HWND) {
    if GetPropW(window, STAGED_MENU) != 1 || IsWindowVisible(window) == 0 {
        return;
    }
    SetPropW(window, STAGED_MENU, 2);
    RedrawWindow(
        window,
        ptr::null(),
        0,
        RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_UPDATENOW,
    );
    GdiFlush();
    if SetLayeredWindowAttributes(window, 0, 255, LWA_ALPHA) == 0 {
        remove_popup_layer(window);
    }
}

unsafe fn remove_popup_layer(window: HWND) {
    if RemovePropW(window, STAGED_MENU) != 0 {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        SetWindowLongPtrW(window, GWL_EXSTYLE, style & !(WS_EX_LAYERED as isize));
    }
}

unsafe fn system_frame(window: HWND, restore: bool) {
    let policy = if restore {
        DWMNCRP_USEWINDOWSTYLE
    } else {
        DWMNCRP_DISABLED
    };
    let border: u32 = if restore { 0xffffffff } else { 0xfffffffe }; // DEFAULT / NONE
    DwmSetWindowAttribute(
        window,
        DWMWA_NCRENDERING_POLICY as u32,
        (&policy as *const i32).cast(),
        4,
    );
    DwmSetWindowAttribute(window, BORDER_COLOR, (&border as *const u32).cast(), 4);
    let style = if restore {
        ptr::null()
    } else {
        windows_sys::w!("")
    };
    SetWindowTheme(window, style, style);
}

unsafe fn popup_menu(window: HWND) -> Option<HMENU> {
    let mut info = MENUBARINFO {
        cbSize: size_of::<MENUBARINFO>() as u32,
        ..zeroed()
    };
    // OBJID_CLIENT
    (GetMenuBarInfo(window, -4, 0, &mut info) != 0).then_some(info.hMenu)
}

fn is_root_popup(menu: HMENU) -> bool {
    ACTIVE.with(|active| {
        active
            .borrow()
            .as_ref()
            .is_some_and(|style| style.menus.first() == Some(&menu))
    })
}

unsafe extern "system" fn find_menu(code: i32, w: usize, l: isize) -> isize {
    if code == HC_ACTION as i32 {
        let message = &*(l as *const CWPSTRUCT);
        if message.message == WM_WINDOWPOSCHANGING {
            let window = message.hwnd;
            if let Some(menu) = popup_menu(window) {
                let attached = ACTIVE.with(|active| {
                    let mut active = active.borrow_mut();
                    let Some(style) = active.as_mut() else {
                        return false;
                    };
                    if style.menus.contains(&menu)
                        && !style.windows.contains(&window)
                        && SetWindowSubclass(window, Some(menu_proc), SUBCLASS, 0) != 0
                    {
                        style.windows.push(window);
                        return true;
                    }
                    false
                });
                if attached {
                    // Native cascades can fail to restore opacity after being layered.
                    if is_root_popup(menu) {
                        stage_popup(window);
                    }
                    system_frame(window, false);
                }
            }
        }
    }
    CallNextHookEx(0, code, w, l)
}

pub(crate) unsafe fn rounded_region(width: i32, height: i32, diameter: i32) -> HRGN {
    let diameter = diameter.min(width).min(height);
    CreateRoundRectRgn(0, 0, width, height, diameter, diameter)
}

unsafe fn menu_region(window: HWND, bounds: RECT) -> HRGN {
    let dc = GetDC(window);
    let diameter = if dc == 0 {
        16
    } else {
        let diameter = 16 * GetDeviceCaps(dc, LOGPIXELSX as i32).max(96) / 96;
        ReleaseDC(window, dc);
        diameter
    };
    rounded_region(
        bounds.right - bounds.left,
        bounds.bottom - bounds.top,
        diameter,
    )
}

unsafe fn paint_edges(window: HWND, dc: HDC) -> bool {
    let Some(color) = ACTIVE.with(|active| active.borrow().as_ref().map(|style| style.color))
    else {
        return false;
    };
    let mut bounds = zeroed();
    let mut client: RECT = zeroed();
    if GetWindowRect(window, &mut bounds) == 0 || GetClientRect(window, &mut client) == 0 {
        return false;
    }
    let saved = SaveDC(dc);
    if saved == 0 {
        return false;
    }
    MapWindowPoints(window, 0, (&mut client as *mut RECT).cast(), 2);
    OffsetRect(&mut client, -bounds.left, -bounds.top);
    ExcludeClipRect(dc, client.left, client.top, client.right, client.bottom);
    let region = menu_region(window, bounds);
    let brush = CreateSolidBrush(color);
    let painted = region != 0 && brush != 0 && FillRgn(dc, region, brush) != 0;
    DeleteObject(brush);
    DeleteObject(region);
    RestoreDC(dc, saved);
    painted
}

unsafe extern "system" fn menu_proc(
    window: HWND,
    message: u32,
    w: usize,
    l: isize,
    id: usize,
    previous_size: usize,
) -> isize {
    match message {
        WM_WINDOWPOSCHANGING if l != 0 => {
            let position = &*(l as *const WINDOWPOS);
            let showing = position.flags & SWP_SHOWWINDOW != 0;
            if showing
                && (GetPropW(window, STAGED_MENU) == 0 || IsWindowVisible(window) == 0)
                && popup_menu(window).is_some_and(is_root_popup)
            {
                stage_popup(window);
            }
            let mut bounds: RECT = zeroed();
            if position.flags & SWP_NOSIZE == 0 {
                bounds.right = position.cx;
                bounds.bottom = position.cy;
            } else if showing {
                GetWindowRect(window, &mut bounds);
            }
            let width = bounds.right - bounds.left;
            let height = bounds.bottom - bounds.top;
            let size = ((width as usize) << 16) | height as usize;
            if width > 0 && height > 0 && size != previous_size {
                let region = menu_region(window, bounds);
                if region != 0 {
                    // SetWindowRgn sends nested position messages.
                    if SetWindowSubclass(window, Some(menu_proc), id, size) == 0 {
                        DeleteObject(region);
                    } else if SetWindowRgn(window, region, 0) == 0 {
                        DeleteObject(region);
                        SetWindowSubclass(window, Some(menu_proc), id, previous_size);
                    }
                }
            }
        }
        WM_WINDOWPOSCHANGED | WM_PAINT if GetPropW(window, STAGED_MENU) == 1 => {
            let result = DefSubclassProc(window, message, w, l);
            reveal_popup(window);
            return result;
        }
        WM_NCPAINT => {
            let dc = GetWindowDC(window);
            if dc != 0 {
                let painted = paint_edges(window, dc);
                ReleaseDC(window, dc);
                if painted {
                    return 0;
                }
            }
        }
        WM_PRINT if w != 0 && l & PRF_NONCLIENT as isize != 0 && paint_edges(window, w as HDC) => {
            let remaining = l & !(PRF_NONCLIENT as isize);
            return if remaining == 0 {
                0
            } else {
                DefSubclassProc(window, message, w, remaining)
            };
        }
        WM_NCDESTROY => {
            RemovePropW(window, STAGED_MENU);
            RemoveWindowSubclass(window, Some(menu_proc), id);
            ACTIVE.with(|active| {
                if let Some(style) = active.borrow_mut().as_mut() {
                    style.windows.retain(|&entry| entry != window);
                }
            });
        }
        _ => {}
    }
    DefSubclassProc(window, message, w, l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static CASCADE: Cell<HMENU> = const { Cell::new(0) };
        static TICKS: Cell<u32> = const { Cell::new(0) };
        static OPAQUE: Cell<bool> = const { Cell::new(false) };
    }

    unsafe extern "system" fn open_cascade(owner: HWND, _: u32, _: usize, _: u32) {
        let tick = TICKS.get();
        TICKS.set(tick + 1);
        let thread = GetWindowThreadProcessId(owner, ptr::null_mut());
        let cascade = CASCADE.get();
        if tick > 20 {
            EndMenu();
            KillTimer(owner, 1);
        } else if let Some(key) = [0x28, 0x27].get(tick as usize) {
            PostThreadMessageW(thread, WM_KEYDOWN, *key, 0);
        } else if !OPAQUE.get() {
            let window = ACTIVE.with(|active| {
                active
                    .borrow()
                    .as_ref()?
                    .windows
                    .iter()
                    .copied()
                    .find(|&window| {
                        popup_menu(window) == Some(cascade) && IsWindowVisible(window) != 0
                    })
            });
            if let Some(window) = window {
                OPAQUE.set(
                    GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_LAYERED as isize == 0
                        && GetPropW(window, STAGED_MENU) == 0,
                );
                PostThreadMessageW(thread, WM_KEYDOWN, 0x0d, 0);
            }
        }
    }

    #[test]
    fn submenu_stays_opaque_and_can_be_selected() {
        unsafe {
            let owner = CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                32,
                32,
                0,
                0,
                0,
                ptr::null(),
            );
            let menu = CreatePopupMenu();
            let submenu = CreatePopupMenu();
            assert!(owner != 0 && menu != 0 && submenu != 0);
            assert_ne!(
                AppendMenuW(submenu, MF_STRING, 42, windows_sys::w!("Manage extensions")),
                0
            );
            assert_ne!(
                AppendMenuW(
                    menu,
                    MF_POPUP,
                    submenu as usize,
                    windows_sys::w!("Extensions")
                ),
                0
            );
            CASCADE.set(submenu);
            TICKS.set(0);
            OPAQUE.set(false);
            assert_ne!(SetTimer(owner, 1, 40, Some(open_cascade)), 0);
            let selected = track(owner, 0, vec![menu, submenu], 0x202020, || {
                TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_NOANIMATION,
                    GetSystemMetrics(SM_CXSCREEN) / 2,
                    GetSystemMetrics(SM_CYSCREEN) / 2,
                    0,
                    owner,
                    ptr::null(),
                )
            });
            KillTimer(owner, 1);
            DestroyMenu(menu);
            DestroyWindow(owner);
            assert!(
                OPAQUE.get(),
                "the visible cascade must use native opaque painting"
            );
            assert_eq!(selected, 42);
        }
    }
}
