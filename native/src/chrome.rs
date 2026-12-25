use native_windows_gui as nwg;
use std::{cell::RefCell, collections::HashMap, mem::zeroed, ptr, time::Instant};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*, GdiPlus::*},
    UI::{
        Controls::{
            SetWindowTheme, DRAWITEMSTRUCT, EM_REPLACESEL, EM_SETSEL, MEASUREITEMSTRUCT,
            ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED, ODT_MENU,
        },
        Input::KeyboardAndMouse::{GetFocus, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub const PRIVATE_BADGE_WIDTH: u32 = 38;
const PRIVATE_PURPLE: u32 = 0x00f987bd;

pub unsafe fn paint_private_outline(hwnd: HWND, width: i32) {
    let mut rect: RECT = zeroed();
    if GetWindowRect(hwnd, &mut rect) == 0 {
        return;
    }
    rect = RECT {
        left: 0,
        top: 0,
        right: rect.right - rect.left,
        bottom: rect.bottom - rect.top,
    };
    let dc = GetWindowDC(hwnd);
    if dc == 0 {
        return;
    }
    for edge in [
        RECT {
            bottom: width,
            ..rect
        },
        RECT {
            top: rect.bottom - width,
            ..rect
        },
        RECT {
            right: width,
            ..rect
        },
        RECT {
            left: rect.right - width,
            ..rect
        },
    ] {
        fill(dc, &edge, PRIVATE_PURPLE);
    }
    ReleaseDC(hwnd, dc);
}

pub unsafe fn paint_private_badge(dc: HDC, controls: RECT, scale: f32) {
    let x = controls.left as f32 - 35. * scale;
    let y = (controls.top + controls.bottom) as f32 * 0.5 - 12. * scale;
    let purple = 0x009e3977;
    rounded_fill(
        dc,
        (x, y, 28. * scale, 24. * scale),
        Some(10. * scale),
        purple,
        255,
    );
    let mut graphics = ptr::null_mut();
    if GdipCreateFromHDC(dc, &mut graphics) != 0 {
        return;
    }
    GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
    let mut path = ptr::null_mut();
    let mut brush = ptr::null_mut();
    if GdipCreatePath(FillModeAlternate, &mut path) == 0 {
        for points in [
            [(5., 8.), (8., 6.), (11., 7.), (14., 9.)],
            [(14., 9.), (17., 7.), (20., 6.), (23., 8.)],
            [(23., 8.), (23., 16.), (19., 19.), (14., 13.)],
            [(14., 13.), (9., 19.), (5., 16.), (5., 8.)],
        ] {
            let [(a, b), (c, d), (e, f), (g, h)] = points;
            GdipAddPathBezier(
                path,
                x + a * scale,
                y + b * scale,
                x + c * scale,
                y + d * scale,
                x + e * scale,
                y + f * scale,
                x + g * scale,
                y + h * scale,
            );
        }
        GdipClosePathFigure(path);
        for eye in [8., 15.5] {
            GdipAddPathEllipse(
                path,
                x + eye * scale,
                y + 10. * scale,
                4.5 * scale,
                2.8 * scale,
            );
        }
        if GdipCreateSolidFill(0xffffffff, &mut brush) == 0 {
            GdipFillPath(graphics, brush, path);
            GdipDeleteBrush(brush);
        }
        GdipDeletePath(path);
    }
    GdipDeleteGraphics(graphics);
}

unsafe fn is_text_field(hwnd: HWND) -> bool {
    let mut name = [0u16; 32];
    let count = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
    if count <= 0 {
        return false;
    }
    let name = String::from_utf16_lossy(&name[..count as usize]);
    name.eq_ignore_ascii_case("edit")
        || name
            .get(..8)
            .is_some_and(|name| name.eq_ignore_ascii_case("richedit"))
}

pub unsafe fn blur_text_on_click(window: HWND, msg: &MSG) {
    if !matches!(
        msg.message,
        WM_LBUTTONDOWN
            | WM_RBUTTONDOWN
            | WM_MBUTTONDOWN
            | WM_XBUTTONDOWN
            | WM_NCLBUTTONDOWN
            | WM_NCRBUTTONDOWN
            | WM_NCMBUTTONDOWN
            | WM_NCXBUTTONDOWN
    ) || is_text_field(msg.hwnd)
    {
        return;
    }
    let focused = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus();
    if focused != 0 && GetAncestor(focused, GA_ROOT) == window && is_text_field(focused) {
        SetFocus(window);
    }
}
pub fn button(
    parent: impl Into<nwg::ControlHandle>,
    name: &str,
) -> Result<nwg::Button, nwg::NwgError> {
    build_button(
        parent.into(),
        name,
        nwg::ButtonFlags::VISIBLE | nwg::ButtonFlags::TAB_STOP,
    )
}
pub fn hidden_button(window: &nwg::Window, name: &str) -> Result<nwg::Button, nwg::NwgError> {
    build_button(window.handle, name, nwg::ButtonFlags::TAB_STOP)
}
pub fn shortcut_button(
    parent: impl Into<nwg::ControlHandle>,
    name: &str,
) -> Result<nwg::Button, nwg::NwgError> {
    let button = button(parent, name)?;
    unsafe {
        SetPropW(button.handle.hwnd().unwrap() as isize, SHORTCUT_CURSOR, 1);
    }
    Result::Ok(button)
}
fn build_button(
    parent: nwg::ControlHandle,
    name: &str,
    flags: nwg::ButtonFlags,
) -> Result<nwg::Button, nwg::NwgError> {
    let mut b = nwg::Button::default();
    nwg::Button::builder()
        .parent(parent)
        .text(name)
        .flags(flags)
        .build(&mut b)?;
    unsafe {
        let h = b.handle.hwnd().unwrap() as isize;
        SendMessageW(h, BM_SETSTYLE, BS_OWNERDRAW as usize, 1);
        SetWindowSubclass(h, Some(hover_button), 1, 0);
    }
    Result::Ok(b)
}
const HOVER_PEER: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxHoverPeer");
const SHORTCUT_CURSOR: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxShortcutCursor");
const TAB_HIGHLIGHTED: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxTabHighlighted");
const CLOSE_HOVER_STATE: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxTabCloseHover");
const AUDIO_HOVER_STATE: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxTabAudioHover");
const AUDIO_PRESSED: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxTabAudioPressed");
const DRAGGED_TAB: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxDraggedTab");
const HOVER_TIMER: usize = 0xC077;
const TRANSLATE_DISMISSED: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxTranslateDismissed");

pub unsafe fn finish_translation_menu(hwnd: HWND) {
    let mut cursor: POINT = zeroed();
    if GetCursorPos(&mut cursor) != 0 && WindowFromPoint(cursor) == hwnd {
        let mut event = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as _,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        if TrackMouseEvent(&mut event) != 0 {
            SetPropW(hwnd, TRANSLATE_DISMISSED, 1);
        }
    }
    KillTimer(hwnd, HOVER_TIMER);
    HOVER_FADES.with(|states| states.borrow_mut().remove(&hwnd));
    repaint_hover(hwnd);
}
struct HoverFade {
    start: Instant,
    from: u32,
    target: u32,
    duration_seconds: f32,
}
impl HoverFade {
    fn value(&self) -> u32 {
        let t = crate::motion::ease(self.start.elapsed().as_secs_f32() / self.duration_seconds);
        (self.from as f32 + (self.target as f32 - self.from as f32) * t).round() as u32
    }
}
thread_local! {
    static HOVER_FADES: RefCell<HashMap<HWND, HoverFade>> = RefCell::new(HashMap::new());
}
unsafe fn hover_strength(hwnd: HWND, hovering: bool, animate: bool) -> u32 {
    let target = if hovering { 100 } else { 0 };
    HOVER_FADES.with(|states| {
        let mut states = states.borrow_mut();
        if !animate {
            if states.remove(&hwnd).is_some() {
                KillTimer(hwnd, HOVER_TIMER);
            }
            return target;
        }
        if let Some(fade) = states.get(&hwnd).filter(|fade| fade.target == target) {
            return fade.value();
        }
        let from = states.get(&hwnd).map_or(0, HoverFade::value);
        if from == target || !crate::motion::enabled() || SetTimer(hwnd, HOVER_TIMER, 15, None) == 0
        {
            states.remove(&hwnd);
            return target;
        }
        states.insert(
            hwnd,
            HoverFade {
                start: Instant::now(),
                from,
                target,
                duration_seconds: if GetPropW(hwnd, SHORTCUT_CURSOR) != 0 {
                    0.15
                } else {
                    0.12
                },
            },
        );
        from
    })
}
pub unsafe fn set_tab_drag(root: HWND, tab: HWND, height: i32) {
    if GetPropW(root, DRAGGED_TAB) == tab {
        return;
    }
    if tab == 0 {
        RemovePropW(root, DRAGGED_TAB);
    } else {
        SetPropW(root, DRAGGED_TAB, tab);
    }
    let mut strip: RECT = zeroed();
    GetClientRect(root, &mut strip);
    strip.bottom = height;
    RedrawWindow(
        root,
        &strip,
        0,
        RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
    );
}
pub fn pair_hover(tab: &nwg::Button, close: &nwg::Button) {
    clip_tab_siblings(tab);
    clip_tab_siblings(close);
    let tab = tab.handle.hwnd().unwrap() as HWND;
    let close = close.handle.hwnd().unwrap() as HWND;
    unsafe {
        SetPropW(tab, HOVER_PEER, close);
        SetPropW(close, HOVER_PEER, tab);
        SetPropW(close, CLOSE_HOVER_STATE, 1);
    }
}

pub fn clip_tab_siblings(button: &nwg::Button) {
    let hwnd = button.handle.hwnd().unwrap() as HWND;
    // Moving and stationary tabs can overlap. Clip every lower window to
    // the visible part of its bounds before it draws into the shared strip.
    unsafe {
        SetWindowLongW(
            hwnd,
            GWL_STYLE,
            GetWindowLongW(hwnd, GWL_STYLE) | WS_CLIPSIBLINGS as i32,
        );
    }
}
pub fn invalidate_tab(tab: &nwg::Button) {
    unsafe { repaint_hover(tab.handle.hwnd().unwrap() as HWND) }
}
unsafe fn repaint_hover(hwnd: HWND) {
    InvalidateRect(hwnd, ptr::null(), 0);
    let peer = GetPropW(hwnd, HOVER_PEER);
    if peer != 0 {
        InvalidateRect(peer, ptr::null(), 0);
    }
}
unsafe extern "system" fn hover_button(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    tracking: usize,
) -> LRESULT {
    // The X and its tab share a highlight, but entering the X has its own fill.
    // Give that fill one immediate paint even if the tab pair is already hovered.
    let close_transition = match message {
        WM_MOUSEMOVE if w & 1 == 0 => GetPropW(hwnd, CLOSE_HOVER_STATE) == 1,
        0x02A3 => GetPropW(hwnd, CLOSE_HOVER_STATE) == 2, // WM_MOUSELEAVE
        _ => false,
    };
    let audio_transition = match message {
        WM_MOUSEMOVE if w & 1 == 0 => {
            let state = GetPropW(hwnd, AUDIO_HOVER_STATE);
            if state != 0 {
                let mut client: RECT = zeroed();
                GetClientRect(hwnd, &mut client);
                let pt = POINT {
                    x: l as i16 as i32,
                    y: (l >> 16) as i16 as i32,
                };
                let inside = tab_audio_rect(client).is_some_and(|r| PtInRect(&r, pt) != 0);
                (inside && state == 1) || (!inside && state == 2)
            } else {
                false
            }
        }
        0x02A3 => GetPropW(hwnd, AUDIO_HOVER_STATE) == 2, // WM_MOUSELEAVE
        _ => false,
    };
    if close_transition || audio_transition {
        RedrawWindow(
            hwnd,
            ptr::null(),
            0,
            RDW_INVALIDATE | RDW_NOERASE | RDW_UPDATENOW,
        );
    }
    match message {
        WM_SETCURSOR if l as u16 as u32 == HTCLIENT && GetPropW(hwnd, SHORTCUT_CURSOR) != 0 => {
            SetCursor(LoadCursorW(0, IDC_HAND));
            return 1;
        }
        WM_MOUSEMOVE if tracking == 0 => {
            let mut event = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as _,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            if TrackMouseEvent(&mut event) != 0 {
                SetWindowSubclass(hwnd, Some(hover_button), id, 1);
            }
            repaint_hover(hwnd);
            if w & 1 == 0 {
                return 0;
            }
        }
        WM_MOUSEMOVE if w & 1 == 0 => {
            // Moving a tab can leave a pending mouse tracker. Repaint the pair
            // if its last rendered frame did not include the hover highlight.
            let peer = GetPropW(hwnd, HOVER_PEER);
            if peer != 0
                && (GetPropW(hwnd, TAB_HIGHLIGHTED) == 0 || GetPropW(peer, TAB_HIGHLIGHTED) == 0)
            {
                repaint_hover(hwnd);
            }
            return 0;
        }
        0x02A3 => {
            // WM_MOUSELEAVE
            RemovePropW(hwnd, TRANSLATE_DISMISSED);
            SetWindowSubclass(hwnd, Some(hover_button), id, 0);
            repaint_hover(hwnd);
        }
        WM_TIMER if w == HOVER_TIMER => {
            let done = HOVER_FADES.with(|states| {
                let mut states = states.borrow_mut();
                let done = states
                    .get(&hwnd)
                    .is_none_or(|fade| fade.value() == fade.target);
                if done && states.get(&hwnd).is_some_and(|fade| fade.target == 0) {
                    states.remove(&hwnd);
                }
                done
            });
            if done {
                KillTimer(hwnd, HOVER_TIMER);
            }
            repaint_hover(hwnd);
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_NCDESTROY => {
            RemovePropW(hwnd, TRANSLATE_DISMISSED);
            KillTimer(hwnd, HOVER_TIMER);
            HOVER_FADES.with(|states| {
                states.borrow_mut().remove(&hwnd);
            });
            RemovePropW(hwnd, TAB_HIGHLIGHTED);
            RemovePropW(hwnd, CLOSE_HOVER_STATE);
            RemovePropW(hwnd, AUDIO_HOVER_STATE);
            RemovePropW(hwnd, AUDIO_PRESSED);
            RemovePropW(hwnd, SHORTCUT_CURSOR);
            let peer = RemovePropW(hwnd, HOVER_PEER);
            if peer != 0 {
                RemovePropW(peer, HOVER_PEER);
            }
            RemoveWindowSubclass(hwnd, Some(hover_button), id);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, message, w, l)
}
#[allow(clippy::manual_dangling_ptr)]
const APP_ICON_RESOURCE_ID: *const u16 = 1usize as *const u16;

pub unsafe fn apply_app_icon_hwnd(hwnd: HWND) {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
    }
    if hwnd == 0 {
        return;
    }
    let module = GetModuleHandleW(ptr::null());
    let fallback = LoadIconW(module, APP_ICON_RESOURCE_ID);
    let load = |cx, cy| {
        let icon = LoadImageW(
            module,
            APP_ICON_RESOURCE_ID,
            IMAGE_ICON,
            GetSystemMetrics(cx).max(16),
            GetSystemMetrics(cy).max(16),
            LR_SHARED,
        );
        if icon != 0 { icon } else { fallback }
    };
    let small = load(SM_CXSMICON, SM_CYSMICON);
    let big = load(SM_CXICON, SM_CYICON);
    if big != 0 {
        SetClassLongPtrW(hwnd, GCLP_HICON, big);
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big);
    }
    if small != 0 {
        SetClassLongPtrW(hwnd, GCLP_HICONSM, small);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small);
    }
}

pub fn apply_app_icon(window: &nwg::Window) {
    if let Some(hwnd) = window.handle.hwnd() {
        unsafe { apply_app_icon_hwnd(hwnd as isize) };
    }
}

pub fn style_window(window: &nwg::Window, address: &nwg::TextInput) {
    unsafe {
        let h = window.handle.hwnd().unwrap() as isize;
        let on = 1i32;
        DwmSetWindowAttribute(h, 20, &on as *const _ as _, 4);
        // Disable DWM's own non-client frame painting so it never draws discolored bars
        // behind the taskbar, while keeping WS_CAPTION + WS_THICKFRAME + WS_MAXIMIZEBOX
        // so native Windows 10 Aero Snap works on all edges.
        DwmSetWindowAttribute(h, 2, &on as *const _ as _, 4); // DWMNCRP_DISABLED
        SetWindowLongW(
            h,
            GWL_STYLE,
            GetWindowLongW(h, GWL_STYLE)
                | (WS_CAPTION
                    | WS_THICKFRAME
                    | WS_MAXIMIZEBOX
                    | WS_MINIMIZEBOX
                    | WS_SYSMENU
                    | WS_CLIPCHILDREN) as i32,
        );
        SetWindowPos(
            h,
            0,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
    style_blended_edit(address, 10);
}
#[derive(Clone, Copy)]
enum EditStyle {
    Plain,
    CenteredHint,
    Blended,
    HistorySearch,
}
pub fn style_edit(edit: &nwg::TextInput, margin: usize) {
    style_edit_as(edit, margin, EditStyle::Plain);
}
pub fn style_centered_edit(edit: &nwg::TextInput, margin: usize) {
    style_edit_as(edit, margin, EditStyle::CenteredHint);
}
pub(super) fn style_history_search(edit: &nwg::TextInput) {
    style_edit_as(edit, 9, EditStyle::HistorySearch);
}
pub fn style_blended_edit(edit: &nwg::TextInput, margin: usize) {
    style_edit_as(edit, margin, EditStyle::Blended);
}
fn style_edit_as(edit: &nwg::TextInput, margin: usize, style: EditStyle) {
    unsafe {
        let addr = edit.handle.hwnd().unwrap() as isize;
        let unthemed = [0u16];
        let _ = SetWindowTheme(addr, unthemed.as_ptr(), unthemed.as_ptr());
        SetWindowLongW(
            addr,
            GWL_EXSTYLE,
            GetWindowLongW(addr, GWL_EXSTYLE)
                & !((WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_WINDOWEDGE) as i32),
        );
        SetWindowLongW(
            addr,
            GWL_STYLE,
            GetWindowLongW(addr, GWL_STYLE) & !(WS_BORDER as i32),
        );
        SetWindowSubclass(addr, Some(flat_edit), 2, style as usize);
        SetWindowPos(
            addr,
            0,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
        SendMessageW(addr, 0x00d3, 3, (margin | (margin << 16)) as _); // EM_SETMARGINS
    }
}
pub fn edit_background() -> u32 {
    white_text_background(crate::theme::current().field)
}
pub(super) fn settings_palette() -> crate::theme::Palette {
    use crate::theme::{mix, Palette};
    let theme = crate::theme::current();
    let selected = mix(theme.panel, theme.panel_ink, 12);
    let accent = relative_luminance(theme.accent);
    let background = relative_luminance(selected);
    let selected_ink = if (accent.max(background) + 0.05) / (accent.min(background) + 0.05) >= 4.5 {
        theme.accent
    } else {
        theme.panel_ink
    };
    Palette {
        toolbar: mix(theme.panel, theme.panel_ink, 6),
        field: mix(theme.panel, theme.panel_ink, 9),
        ink: theme.panel_ink,
        field_ink: theme.panel_ink,
        selected,
        selected_ink,
        ..theme
    }
}

pub(super) unsafe fn settings_edit_color(dc: HDC) -> HBRUSH {
    let palette = settings_palette();
    SetTextColor(dc, palette.field_ink);
    SetBkColor(dc, palette.field);
    SetDCBrushColor(dc, palette.field);
    GetStockObject(DC_BRUSH)
}
fn address_background() -> u32 {
    let palette = crate::theme::current();
    crate::theme::mix(palette.toolbar, palette.field, 50)
}
fn address_ink() -> u32 {
    let palette = crate::theme::current();
    let ink = if palette.field_ink == crate::theme::SILENTFOX.field_ink {
        0x00ffffff
    } else {
        palette.field_ink
    };
    let background = relative_luminance(address_background());
    let text = relative_luminance(ink);
    if (background.max(text) + 0.05) / (background.min(text) + 0.05) >= 4.5 {
        ink
    } else if background > 0.179 {
        0
    } else {
        0x00ffffff
    }
}
pub const EDIT_VIEWPORT_HEIGHT: u32 = 24;
pub struct SearchClip {
    clip: nwg::ExternCanvas,
    frame: Option<(nwg::ExternCanvas, nwg::RawEventHandler)>,
    paint: nwg::RawEventHandler,
}
impl SearchClip {
    pub fn new(
        owner: impl Into<nwg::ControlHandle>,
        draw_frame: bool,
    ) -> Result<Self, nwg::NwgError> {
        let owner = owner.into();
        let frame = if draw_frame {
            let mut frame = nwg::ExternCanvas::default();
            nwg::ExternCanvas::builder()
                .parent(Some(owner))
                .ex_flags(WS_EX_CONTROLPARENT)
                .build(&mut frame)?;
            Some(frame)
        } else {
            None
        };
        let mut clip = nwg::ExternCanvas::default();
        let parent = frame.as_ref().map_or(owner, |frame| frame.handle);
        nwg::ExternCanvas::builder()
            .parent(Some(parent))
            .ex_flags(WS_EX_CONTROLPARENT)
            .build(&mut clip)?;
        let paint =
            nwg::bind_raw_event_handler(&clip.handle, 0x10021, move |raw, msg, w, l| unsafe {
                match msg {
                    // The EDIT covers this clip and supplies its own background.
                    WM_ERASEBKGND => Some(1),
                    WM_CTLCOLOREDIT if !draw_frame => {
                        Some(SendMessageW(GetParent(raw as _), msg, w, l))
                    }
                    WM_CTLCOLOREDIT => Some(crate::paint_edit(w as isize)),
                    WM_COMMAND if !draw_frame => {
                        // Main-window input events are bound to the browser HWND.
                        SendMessageW(GetParent(raw as _), msg, w, l);
                        Some(0)
                    }
                    _ => None,
                }
            })?;
        let frame = if let Some(frame) = frame {
            let clip_hwnd = clip.handle.hwnd().unwrap() as isize;
            let paint = nwg::bind_raw_event_handler(
                &frame.handle,
                0x10020,
                move |raw, msg, w, _| unsafe {
                    match msg {
                        WM_ERASEBKGND => Some(1),
                        WM_PAINT | WM_PRINTCLIENT => {
                            let hwnd = raw as isize;
                            let mut paint = zeroed();
                            let dc = if msg == WM_PAINT {
                                BeginPaint(hwnd, &mut paint)
                            } else {
                                w as isize
                            };
                            let mut rect: RECT = zeroed();
                            GetClientRect(hwnd, &mut rect);
                            fill(dc, &rect, crate::theme::current().panel);
                            capsule(dc, 0, 0, rect.right, rect.bottom, edit_background());
                            if msg == WM_PAINT {
                                EndPaint(hwnd, &paint);
                            }
                            Some(0)
                        }
                        WM_LBUTTONDOWN => {
                            SetFocus(GetWindow(clip_hwnd, GW_CHILD));
                            Some(0)
                        }
                        _ => None,
                    }
                },
            )?;
            Some((frame, paint))
        } else {
            None
        };
        Result::Ok(Self { clip, frame, paint })
    }
    pub fn handle(&self) -> nwg::ControlHandle {
        self.clip.handle
    }
    pub fn place(&self, edit: &nwg::TextInput, rect: RECT) {
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let (x, y) = if let Some((frame, _)) = &self.frame {
            frame.set_position(rect.left, rect.top);
            frame.set_size(width as u32, height as u32);
            (0, 0)
        } else {
            (rect.left, rect.top)
        };
        let clip_width = (width - 24).max(1) as u32;
        self.clip
            .set_position(x + 12, y + (height - EDIT_VIEWPORT_HEIGHT as i32) / 2);
        self.clip.set_size(clip_width, EDIT_VIEWPORT_HEIGHT);
        // Clip the native EDIT's left and right focus edges.
        edit.set_position(-5, -3);
        edit.set_size(clip_width + 10, 30);
    }
    pub fn set_visible(&self, visible: bool) {
        if let Some((frame, _)) = &self.frame {
            frame.set_visible(visible);
        }
        self.clip.set_visible(visible);
    }
}
impl Drop for SearchClip {
    fn drop(&mut self) {
        let _ = nwg::unbind_raw_event_handler(&self.paint);
        if let Some((_, paint)) = &self.frame {
            let _ = nwg::unbind_raw_event_handler(paint);
        }
    }
}
pub(crate) fn relative_luminance(color: u32) -> f32 {
    let channel = |shift: u32| {
        let srgb = ((color >> shift) & 255) as f32 / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    };
    channel(0) * 0.2126 + channel(8) * 0.7152 + channel(16) * 0.0722
}
fn white_text_background(color: u32) -> u32 {
    let luminance = relative_luminance(color);
    if luminance <= 0.179 {
        return color;
    }
    // Keep the theme's hue while reserving enough contrast for white text.
    let darken = (100.0 * (1.0 - (0.179 / luminance).powf(1.0 / 2.4)) + 2.0).ceil() as u32;
    crate::theme::mix(color, 0, darken)
}
unsafe fn fill_edit(hwnd: HWND, dc: HDC, rect: &RECT) {
    let brush = SendMessageW(GetParent(hwnd), WM_CTLCOLOREDIT, dc as usize, hwnd);
    if brush == 0 {
        fill(dc, rect, edit_background());
    } else {
        FillRect(dc, rect, brush);
    }
}
unsafe fn centered_edit_client(hwnd: HWND, area: &mut RECT, blended: bool) {
    let dc = GetDC(hwnd);
    if dc == 0 {
        return;
    }
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
    let old = if font != 0 { SelectObject(dc, font) } else { 0 };
    let mut metrics: TEXTMETRICW = zeroed();
    if GetTextMetricsW(dc, &mut metrics) != 0 {
        let mut height = metrics.tmHeight;
        if blended {
            // The stock EDIT paints focus lines on its client edges even during
            // incremental typing. Give those lines a row outside the viewport.
            let mut clip: RECT = zeroed();
            GetClientRect(GetParent(hwnd), &mut clip);
            height = height.max(clip.bottom - clip.top + 2);
        }
        let extra = (area.bottom - area.top - height).max(0);
        let top = (extra + 1) / 2;
        area.top += top;
        area.bottom -= extra - top;
    }
    if old != 0 {
        SelectObject(dc, old);
    }
    ReleaseDC(hwnd, dc);
}
unsafe fn edit_margins(hwnd: HWND) {
    let dc = GetWindowDC(hwnd);
    if dc == 0 {
        return;
    }
    let mut outer: RECT = zeroed();
    let mut inner: RECT = zeroed();
    GetWindowRect(hwnd, &mut outer);
    GetClientRect(hwnd, &mut inner);
    MapWindowPoints(hwnd, 0, (&mut inner as *mut RECT).cast(), 2);
    let x = inner.left - outer.left;
    let y = inner.top - outer.top;
    ExcludeClipRect(dc, x, y, inner.right - outer.left, inner.bottom - outer.top);
    OffsetViewportOrgEx(dc, x, y, ptr::null_mut());
    fill_edit(
        hwnd,
        dc,
        &RECT {
            left: -x,
            top: -y,
            right: outer.right - outer.left - x,
            bottom: outer.bottom - outer.top - y,
        },
    );
    ReleaseDC(hwnd, dc);
}
unsafe fn print_edit(hwnd: HWND, dc: HDC, flags: LPARAM) {
    let saved = SaveDC(dc);
    let region = CreateRectRgn(0, 0, 0, 0);
    if region != 0 {
        if GetWindowRgn(hwnd, region) != 0 {
            let mut offset: POINT = zeroed();
            GetViewportOrgEx(dc, &mut offset);
            OffsetRgn(region, offset.x, offset.y);
            ExtSelectClipRgn(dc, region, RGN_AND);
        }
        DeleteObject(region);
    }
    let mut bounds: RECT = zeroed();
    GetWindowRect(hwnd, &mut bounds);
    let mut client: POINT = zeroed();
    ClientToScreen(hwnd, &mut client);
    let x = client.x - bounds.left;
    let y = client.y - bounds.top;
    OffsetViewportOrgEx(dc, x, y, ptr::null_mut());
    fill_edit(
        hwnd,
        dc,
        &RECT {
            left: -x,
            top: -y,
            right: bounds.right - bounds.left - x,
            bottom: bounds.bottom - bounds.top - y,
        },
    );
    SendMessageW(hwnd, WM_PRINTCLIENT, dc as usize, flags);
    RestoreDC(dc, saved);
}
unsafe fn draw_edit_text(hwnd: HWND, message: u32, w: WPARAM, style: usize) -> bool {
    let length = GetWindowTextLengthW(hwnd).clamp(0, 8192);
    let focused = GetFocus() == hwnd;
    if length != 0 && focused {
        return false;
    }
    let mut text = vec![
        0u16;
        if length == 0 {
            256
        } else {
            length as usize + 1
        }
    ];
    if length != 0 {
        GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32);
    } else if !focused || style != EditStyle::CenteredHint as usize {
        SendMessageW(
            hwnd,
            windows_sys::Win32::UI::Controls::EM_GETCUEBANNER,
            text.as_mut_ptr() as _,
            text.len() as _,
        );
    }
    let mut paint = zeroed();
    let dc = if message == WM_PAINT {
        BeginPaint(hwnd, &mut paint)
    } else {
        w as isize
    };
    if dc == 0 {
        return false;
    }
    let mut rect: RECT = zeroed();
    GetClientRect(hwnd, &mut rect);
    fill_edit(hwnd, dc, &rect);
    let mut formatting = rect;
    SendMessageW(hwnd, 0x00b2, 0, (&mut formatting as *mut RECT) as _); // EM_GETRECT
    rect.left = formatting.left;
    rect.right = formatting.right;
    let address_hint = length == 0 && style == EditStyle::Blended as usize;
    if address_hint {
        OffsetRect(&mut rect, 0, 1);
    }
    let saved = SaveDC(dc);
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
    if font != 0 {
        SelectObject(dc, font);
    }
    SetTextColor(
        dc,
        if address_hint {
            crate::theme::mix(address_background(), address_ink(), 75)
        } else if style == EditStyle::Blended as usize {
            address_ink()
        } else if style == EditStyle::CenteredHint as usize {
            settings_palette().field_ink
        } else {
            0x00ffffff
        },
    );
    SetBkMode(dc, TRANSPARENT as i32);
    DrawTextW(
        dc,
        text.as_ptr(),
        -1,
        &mut rect,
        (if length == 0
            && (style == EditStyle::CenteredHint as usize || style == EditStyle::HistorySearch as usize)
        {
            DT_CENTER
        } else {
            DT_LEFT
        }) | DT_VCENTER
            | DT_SINGLELINE
            | DT_END_ELLIPSIS
            | DT_NOPREFIX,
    );
    RestoreDC(dc, saved);
    if message == WM_PAINT {
        EndPaint(hwnd, &paint);
    }
    true
}

unsafe fn center_empty_caret(hwnd: HWND) {
    if GetFocus() != hwnd || GetWindowTextLengthW(hwnd) != 0 {
        return;
    }
    let mut caret: POINT = zeroed();
    let mut bounds: RECT = zeroed();
    if GetCaretPos(&mut caret) != 0 && GetClientRect(hwnd, &mut bounds) != 0 {
        SetCaretPos((bounds.left + bounds.right) / 2, caret.y);
    }
}

#[cfg(test)]
#[test]
fn settings_search_centers_an_empty_caret_and_hides_the_focused_cue() {
    nwg::init().unwrap();
    let mut owner = nwg::Window::default();
    nwg::Window::builder()
        .position((-10000, -10000))
        .size((340, 160))
        .build(&mut owner)
        .unwrap();
    let paint = nwg::bind_raw_event_handler(&owner.handle, 0x10071, |_, msg, w, _| {
        (msg == WM_CTLCOLOREDIT).then(|| unsafe { crate::paint_edit(w as isize) })
    }).unwrap();
    let mut edit = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(&owner)
        .size((220, 30))
        .placeholder_text(Some("Find in Settings"))
        .build(&mut edit)
        .unwrap();
    style_centered_edit(&edit, 9);
    unsafe {
        let hwnd = edit.handle.hwnd().unwrap() as HWND;
        let owner_hwnd = owner.handle.hwnd().unwrap() as HWND;
        let mut bounds: RECT = zeroed();
        GetClientRect(hwnd, &mut bounds);
        let screen = GetDC(hwnd);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, bounds.right, bounds.bottom);
        let previous = SelectObject(dc, bitmap);
        let contrast = || {
            SendMessageW(hwnd, WM_PRINTCLIENT, dc as usize, PRF_CLIENT as isize);
            let background = GetPixel(dc, 1, 1);
            (0..bounds.bottom)
                .any(|y| (0..bounds.right).any(|x| GetPixel(dc, x, y) != background))
        };
        let centered = || {
            let mut caret: POINT = zeroed();
            assert_ne!(GetCaretPos(&mut caret), 0);
            assert_eq!(caret.x, bounds.right / 2);
        };
        SetFocus(owner_hwnd);
        assert!(contrast());
        SetFocus(hwnd);
        assert_eq!(GetFocus(), hwnd);
        centered();
        assert!(!contrast());
        SendMessageW(hwnd, WM_CHAR, 'x' as usize, 1);
        assert_eq!(edit.text(), "x");
        SendMessageW(hwnd, WM_CHAR, 8, 1);
        assert!(edit.text().is_empty());
        centered();
        SelectObject(dc, previous);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(hwnd, screen);
    }
    nwg::unbind_raw_event_handler(&paint).unwrap();
}

const ADDRESS_CARET_TIMER: usize = 0xC0CA;
const ADDRESS_CARET: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxAddressCaret");

unsafe fn edit_caret_rect(hwnd: HWND, offset: i32) -> Option<RECT> {
    let mut state: GUITHREADINFO = zeroed();
    state.cbSize = size_of::<GUITHREADINFO>() as u32;
    if GetGUIThreadInfo(0, &mut state) != 0 && state.hwndFocus == hwnd && state.hwndCaret == hwnd {
        OffsetRect(&mut state.rcCaret, 0, offset);
        Some(state.rcCaret)
    } else {
        None
    }
}

unsafe fn restart_edit_caret(hwnd: HWND, offset: i32) {
    if edit_caret_rect(hwnd, offset).is_none() {
        return;
    }
    if GetPropW(hwnd, ADDRESS_CARET) == 0 && HideCaret(hwnd) == 0 {
        return;
    }
    SetPropW(hwnd, ADDRESS_CARET, 2);
    let interval = GetCaretBlinkTime();
    if interval != 0 && interval != u32::MAX {
        SetTimer(hwnd, ADDRESS_CARET_TIMER, interval, None);
    } else {
        KillTimer(hwnd, ADDRESS_CARET_TIMER);
    }
    InvalidateRect(hwnd, ptr::null(), 0);
}

unsafe fn stop_edit_caret(hwnd: HWND) {
    KillTimer(hwnd, ADDRESS_CARET_TIMER);
    if RemovePropW(hwnd, ADDRESS_CARET) != 0 {
        ShowCaret(hwnd);
    }
}

unsafe extern "system" fn flat_edit(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    style: usize,
) -> LRESULT {
    let blended = style == EditStyle::Blended as usize;
    let history_search = style == EditStyle::HistorySearch as usize;
    let center_caret = style == EditStyle::CenteredHint as usize;
    let custom_caret = blended || history_search;
    let caret_offset = if history_search { 1 } else { 2 };
    match message {
        WM_CHAR if w == 1 => {
            SendMessageW(hwnd, 0x00b1, 0, -1); // EM_SETSEL
            0
        }
        WM_NCCALCSIZE if l != 0 => {
            // Both forms of WM_NCCALCSIZE start with the proposed client RECT.
            centered_edit_client(hwnd, &mut *(l as *mut RECT), blended);
            0
        }
        WM_NCPAINT => {
            edit_margins(hwnd);
            0
        }
        WM_PRINT if w != 0 => {
            print_edit(hwnd, w as isize, l);
            0
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            if custom_caret && message == WM_KILLFOCUS {
                stop_edit_caret(hwnd);
            }
            let result = DefSubclassProc(hwnd, message, w, l);
            if custom_caret && message == WM_SETFOCUS {
                restart_edit_caret(hwnd, caret_offset);
            }
            if center_caret && message == WM_SETFOCUS {
                center_empty_caret(hwnd);
            }
            edit_margins(hwnd);
            InvalidateRect(hwnd, ptr::null(), 0);
            result
        }
        WM_TIMER if custom_caret && w == ADDRESS_CARET_TIMER => {
            let phase = GetPropW(hwnd, ADDRESS_CARET);
            if phase != 0 {
                if let Some(rect) = edit_caret_rect(hwnd, caret_offset) {
                    SetPropW(hwnd, ADDRESS_CARET, if phase == 2 { 1 } else { 2 });
                    InvalidateRect(hwnd, &rect, 0);
                }
            }
            0
        }
        WM_NCHITTEST => HTCLIENT as isize,
        WM_PAINT if custom_caret => {
            // Give the native text and selection painter a full client buffer.
            // After a tab switch its clipped display DC can have a different origin.
            // BeginPaint and EndPaint manage the system caret's visibility.
            let mut paint = zeroed();
            let dc = BeginPaint(hwnd, &mut paint);
            if dc != 0 {
                let mut rect: RECT = zeroed();
                GetClientRect(hwnd, &mut rect);
                buffered(dc, rect, |buffer| {
                    fill_edit(hwnd, buffer, &rect);
                    SendMessageW(hwnd, WM_PRINTCLIENT, buffer as usize, PRF_CLIENT as isize);
                    // Blinking is independent of theme repaint frequency.
                    if GetPropW(hwnd, ADDRESS_CARET) == 2 {
                        if let Some(caret) = edit_caret_rect(hwnd, caret_offset) {
                            fill(buffer, &caret, if blended { address_ink() } else { 0x00ffffff });
                        }
                    }
                });
            }
            EndPaint(hwnd, &paint);
            0
        }
        WM_PAINT | WM_PRINTCLIENT if draw_edit_text(hwnd, message, w, style) => 0,
        WM_SIZE | WM_MOUSEMOVE if center_caret && (message == WM_SIZE || w & 1 != 0) => {
            let result = DefSubclassProc(hwnd, message, w, l);
            center_empty_caret(hwnd);
            result
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_MOUSEMOVE
            if custom_caret && (message != WM_MOUSEMOVE || w & 1 != 0) && IsWindowVisible(hwnd) != 0 =>
        {
            // An empty EDIT has nothing to select. Running its mouse handler
            // would paint over SilentFox's cue before the next buffered frame.
            let result = if GetWindowTextLengthW(hwnd) == 0 {
                if message == WM_LBUTTONDOWN {
                    SetFocus(hwnd);
                }
                0
            } else {
                DefSubclassProc(hwnd, message, w, l)
            };
            restart_edit_caret(hwnd, caret_offset);
            RedrawWindow(
                hwnd,
                ptr::null(),
                0,
                RDW_INVALIDATE | RDW_NOERASE | RDW_UPDATENOW,
            );
            result
        }
        WM_CHAR | WM_KEYDOWN | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_PASTE
        | WM_CUT | WM_CLEAR | WM_UNDO | WM_IME_COMPOSITION | WM_SETTEXT | EM_SETSEL
        | EM_REPLACESEL => {
            let was_empty = GetWindowTextLengthW(hwnd) == 0;
            let result = DefSubclassProc(hwnd, message, w, l);
            if custom_caret {
                restart_edit_caret(hwnd, caret_offset);
            }
            if center_caret {
                center_empty_caret(hwnd);
            }
            // Native input can paint directly over the hint. Restore it when the field is empty.
            if message == WM_SETTEXT || was_empty || GetWindowTextLengthW(hwnd) == 0 {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            result
        }
        WM_SETFONT => {
            if custom_caret {
                stop_edit_caret(hwnd);
            }
            let result = DefSubclassProc(hwnd, message, w, l);
            SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
            if custom_caret {
                restart_edit_caret(hwnd, caret_offset);
            }
            if center_caret {
                center_empty_caret(hwnd);
            }
            result
        }
        WM_ERASEBKGND if custom_caret => 1,
        WM_ERASEBKGND => {
            let mut area: RECT = zeroed();
            GetClientRect(hwnd, &mut area);
            fill_edit(hwnd, w as isize, &area);
            1
        }
        WM_NCDESTROY => {
            if custom_caret {
                stop_edit_caret(hwnd);
            }
            RemoveWindowSubclass(hwnd, Some(flat_edit), id);
            DefSubclassProc(hwnd, message, w, l)
        }
        _ => DefSubclassProc(hwnd, message, w, l),
    }
}
const TAB_TOP_PADDING: u32 = 6;
pub const TAB_CONTROL_HEIGHT: u32 = 36 + TAB_TOP_PADDING;

fn tab_top_padding(height: i32) -> i32 {
    (height * TAB_TOP_PADDING as i32 + TAB_CONTROL_HEIGHT as i32 / 2) / TAB_CONTROL_HEIGHT as i32
}

fn tab_body(mut rect: RECT) -> RECT {
    rect.top += tab_top_padding(rect.bottom - rect.top);
    rect
}

pub fn tab_pill(r: RECT) -> RECT {
    RECT {
        left: r.left + 1,
        top: r.top + tab_top_padding(r.bottom - r.top) + 2,
        right: r.right - 1,
        bottom: r.bottom - 2,
    }
}

pub unsafe fn clip_to_tab_pill(hwnd: HWND, pill: RECT) {
    let mut window: RECT = zeroed();
    if GetWindowRect(hwnd, &mut window) == 0 {
        return;
    }
    let diameter = (pill.bottom - pill.top).min(pill.right - pill.left);
    // Give the antialiased curve room outside GDI's integer-rounded mask.
    let margin = 3;
    let shape = CreateRoundRectRgn(
        pill.left - margin,
        pill.top - margin,
        pill.right + margin + 1,
        pill.bottom + margin + 1,
        diameter + 2 * margin,
        diameter + 2 * margin,
    );
    let part = CreateRectRgn(0, 0, window.right - window.left, window.bottom - window.top);
    if shape != 0 && part != 0 && CombineRgn(shape, shape, part, RGN_AND) > NULLREGION as i32 {
        if SetWindowRgn(hwnd, shape, 0) != 0 {
            DeleteObject(part);
            return;
        }
    }
    DeleteObject(shape);
    DeleteObject(part);
}

pub fn tab_audio_rect(rect: RECT) -> Option<RECT> {
    let height = rect.bottom - rect.top;
    let width = rect.right - rect.left;
    if height <= 0 || width <= 0 {
        return None;
    }
    let pixels = |n| (height * n + TAB_CONTROL_HEIGHT as i32 / 2) / TAB_CONTROL_HEIGHT as i32;
    let body = tab_body(rect);
    let side = pixels(20).clamp(12, (body.bottom - body.top).max(12));
    if width < side + pixels(4) {
        return None;
    }
    let right = rect.right - pixels(2);
    let left = right - side;
    let top = (body.top + body.bottom - side) / 2;
    Some(RECT {
        left,
        top,
        right,
        bottom: top + side,
    })
}

pub unsafe fn point_in_tab_audio(hwnd: HWND, lparam: LPARAM) -> bool {
    let mut client: RECT = zeroed();
    if GetClientRect(hwnd, &mut client) == 0 {
        return false;
    }
    let pt = POINT {
        x: lparam as i16 as i32,
        y: (lparam >> 16) as i16 as i32,
    };
    tab_audio_rect(client).is_some_and(|r| PtInRect(&r, pt) != 0)
}

pub unsafe fn set_tab_audio_pressed(hwnd: HWND, pressed: bool) {
    let prev = GetPropW(hwnd, AUDIO_PRESSED) != 0;
    if prev == pressed {
        return;
    }
    if pressed {
        SetPropW(hwnd, AUDIO_PRESSED, 1);
    } else {
        RemovePropW(hwnd, AUDIO_PRESSED);
    }
    RedrawWindow(
        hwnd,
        ptr::null(),
        0,
        RDW_INVALIDATE | RDW_NOERASE | RDW_UPDATENOW,
    );
}

pub enum Face<'a> {
    Preference(&'a str),
    Category(&'a str, bool),
    SettingsAction(&'a str),
    AddonCategory(&'a str, bool),
    PillToggle(&'a str, bool),
    Tile(&'a str, Option<&'a crate::home_page::Bitmap>),
    Action(&'a str),
    Tab(&'a str, bool, HWND, Option<&'a crate::home_page::Bitmap>, Option<bool>),
    Glyph(&'a str),
    ToolbarIcon(Option<&'a crate::home_page::Bitmap>),
    Navigation(&'a str),
    NewTab,
    CloseTab(bool, HWND),
    Bookmark(&'a str, Option<&'a crate::home_page::Bitmap>),
    BookmarkFolder(&'a str),
    FieldGlyph(&'a str),
    Caption(&'a str, bool),
    More,
    CenteredAction(&'a str),
    Vpn(bool),
    Weather(&'a str),
    Customize,
}
pub unsafe fn fill(dc: HDC, r: &RECT, color: u32) {
    let b = CreateSolidBrush(color);
    FillRect(dc, r, b);
    DeleteObject(b);
}
pub unsafe fn address_surface(dc: HDC, hwnd: HWND, rect: RECT) {
    let palette = crate::theme::current();
    fill(dc, &rect, palette.toolbar);
    crate::theme::paint_header(dc, hwnd, rect);
    translucent_field(dc, rect, false);
}
pub unsafe fn translucent_field(dc: HDC, rect: RECT, rounded: bool) {
    let w = (rect.right - rect.left) as f32;
    let h = (rect.bottom - rect.top) as f32;
    if rounded {
        rounded_fill(
            dc,
            (rect.left as f32, rect.top as f32, w, h),
            Some(22.0_f32.min(h)),
            crate::theme::current().field,
            190,
        );
    } else {
        capsule_alpha(
            dc,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            crate::theme::current().field,
            190,
            false,
        );
    }
}
pub struct EditBackdrop {
    brush: HBRUSH,
    geometry: [i32; 7],
}
impl EditBackdrop {
    pub unsafe fn paint(
        cached: &mut Option<Self>,
        edit: HWND,
        backdrop: HWND,
        dc: HDC,
        background: impl FnOnce(HDC, RECT),
    ) -> HBRUSH {
        let mut rect: RECT = zeroed();
        if GetClientRect(edit, &mut rect) == 0 || rect.right <= 0 || rect.bottom <= 0 {
            return crate::paint_edit(dc);
        }
        let root = GetAncestor(edit, GA_ROOT);
        let mut frame: RECT = zeroed();
        let mut origin: POINT = zeroed();
        GetClientRect(backdrop, &mut frame);
        MapWindowPoints(edit, backdrop, &mut origin, 1);
        let geometry = [
            rect.right,
            rect.bottom,
            origin.x,
            origin.y,
            frame.right,
            frame.bottom,
            crate::theme::toolbar_bottom(root),
        ];
        if cached
            .as_ref()
            .is_none_or(|current| current.geometry != geometry)
        {
            *cached = Self::build(dc, rect, geometry, background);
        }
        let Some(cached) = cached else {
            return crate::paint_edit(dc);
        };
        // The native edit can paint through either its full client DC or the
        // parent-clipped portion. Align the brush to the same screen pixel in both.
        let mut brush_origin: POINT = zeroed();
        let mut device_origin: POINT = zeroed();
        if GetObjectType(dc) == OBJ_DC as u32 && GetDCOrgEx(dc, &mut device_origin) != 0 {
            ClientToScreen(edit, &mut brush_origin);
            brush_origin.x -= device_origin.x;
            brush_origin.y -= device_origin.y;
        } else {
            GetViewportOrgEx(dc, &mut brush_origin);
        }
        SetBrushOrgEx(dc, brush_origin.x, brush_origin.y, ptr::null_mut());
        SetTextColor(dc, address_ink());
        SetBkColor(dc, address_background());
        SetBkMode(dc, TRANSPARENT as i32);
        cached.brush
    }
    unsafe fn build(
        dc: HDC,
        rect: RECT,
        geometry: [i32; 7],
        background: impl FnOnce(HDC, RECT),
    ) -> Option<Self> {
        let buffer = CreateCompatibleDC(dc);
        if buffer == 0 {
            return None;
        }
        let bitmap = CreateCompatibleBitmap(dc, rect.right, rect.bottom);
        let mut brush = 0;
        if bitmap != 0 {
            let old = SelectObject(buffer, bitmap);
            if old != 0 {
                background(buffer, rect);
                SelectObject(buffer, old);
                brush = CreatePatternBrush(bitmap);
            }
            DeleteObject(bitmap);
        }
        DeleteDC(buffer);
        (brush != 0).then(|| Self { brush, geometry })
    }
}
impl Drop for EditBackdrop {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.brush) };
    }
}
pub unsafe fn draw_switch(item: &DRAWITEMSTRUCT, position: f32) {
    let dc = item.hDC;
    let palette = crate::theme::current();
    let dark = relative_luminance(palette.panel) < 0.3;
    let card = crate::theme::mix(palette.panel, palette.panel_ink, 7);
    let saved = SaveDC(dc);
    let r = item.rcItem;
    fill(dc, &r, card);
    let height = ((r.bottom - r.top) * 9 / 16).clamp(16, 20);
    let width = height * 2;
    let left = (r.right + r.left - width) / 2;
    let top = (r.top + r.bottom - height) / 2;
    let on_color = if dark { 0x00ff99b9 } else { palette.accent };
    let off_fill = crate::theme::mix(card, palette.panel_ink, 4);
    let track = crate::theme::mix(
        off_fill,
        on_color,
        (position * 100.0).round() as u32,
    );
    capsule(dc, left, top, width, height, track);
    if position < 0.5 {
        rounded_stroke(
            dc,
            (left as f32 + 0.5, top as f32 + 0.5, (width - 1) as f32, (height - 1) as f32),
            height as f32,
            1.25,
            crate::theme::mix(card, palette.panel_ink, 42),
            255,
        );
    }
    let x = left + ((width - height) as f32 * position).round() as i32;
    let pad = (height / 6).max(3);
    let knob = if position >= 0.5 {
        if dark { 0x001b1626 } else { 0x00ffffff }
    } else {
        crate::theme::mix(card, palette.panel_ink, 58)
    };
    capsule(
        dc,
        x + pad,
        top + pad,
        height - 2 * pad,
        height - 2 * pad,
        knob,
    );
    RestoreDC(dc, saved);
}
pub unsafe fn capsule(dc: HDC, x: i32, y: i32, width: i32, height: i32, color: u32) {
    capsule_alpha(dc, x, y, width, height, color, 255, true);
}
unsafe fn capsule_alpha(
    dc: HDC,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    color: u32,
    alpha: u8,
    rounded: bool,
) {
    rounded_fill(
        dc,
        (x as f32, y as f32, width as f32, height as f32),
        rounded.then_some(height as f32),
        color,
        alpha,
    );
}
pub(super) unsafe fn rounded_fill(
    dc: HDC,
    (x, y, width, height): (f32, f32, f32, f32),
    corner_diameter: Option<f32>,
    color: u32,
    alpha: u8,
) {
    let mut graphics = ptr::null_mut();
    if GdipCreateFromHDC(dc, &mut graphics) != 0 {
        return;
    }
    if corner_diameter.is_some() {
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
    }
    let argb = (u32::from(alpha) << 24) | (color & 255) << 16 | color & 0xff00 | color >> 16;
    let mut brush = ptr::null_mut();
    if GdipCreateSolidFill(argb, &mut brush) == 0 {
        match corner_diameter {
            None => {
                GdipFillRectangle(graphics, brush, x, y, width, height);
            }
            Some(diameter) if diameter >= width && diameter >= height => {
                GdipFillEllipse(graphics, brush, x, y, width, height);
            }
            Some(diameter) => {
                let path = rounded_path(x, y, width, height, diameter);
                if !path.is_null() {
                    GdipFillPath(graphics, brush, path);
                    GdipDeletePath(path);
                }
            }
        }
        GdipDeleteBrush(brush);
    }
    GdipDeleteGraphics(graphics);
}
unsafe fn rounded_path(x: f32, y: f32, width: f32, height: f32, diameter: f32) -> *mut GpPath {
    let d = diameter.min(width).min(height);
    let mut path = ptr::null_mut();
    if d <= 0. || GdipCreatePath(FillModeWinding, &mut path) != 0 {
        return ptr::null_mut();
    }
    GdipAddPathArc(path, x, y, d, d, 180., 90.);
    GdipAddPathArc(path, x + width - d, y, d, d, 270., 90.);
    GdipAddPathArc(path, x + width - d, y + height - d, d, d, 0., 90.);
    GdipAddPathArc(path, x, y + height - d, d, d, 90., 90.);
    GdipClosePathFigure(path);
    path
}
pub(super) unsafe fn rounded_stroke(
    dc: HDC,
    (x, y, width, height): (f32, f32, f32, f32),
    corner_diameter: f32,
    stroke_width: f32,
    color: u32,
    alpha: u8,
) {
    let mut graphics = ptr::null_mut();
    if GdipCreateFromHDC(dc, &mut graphics) != 0 {
        return;
    }
    GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
    let inset = stroke_width * 0.5;
    let path = rounded_path(
        x + inset,
        y + inset,
        (width - stroke_width).max(1.),
        (height - stroke_width).max(1.),
        (corner_diameter - stroke_width).max(1.),
    );
    if !path.is_null() {
        let argb = (u32::from(alpha) << 24) | (color & 255) << 16 | color & 0xff00 | color >> 16;
        let mut pen = ptr::null_mut();
        if GdipCreatePen1(argb, stroke_width, UnitPixel, &mut pen) == 0 {
            GdipDrawPath(graphics, pen, path);
            GdipDeletePen(pen);
        }
        GdipDeletePath(path);
    }
    GdipDeleteGraphics(graphics);
}

pub(super) unsafe fn draw_checkmark(dc: HDC, (x, y, size): (f32, f32, f32), color: u32) {
    let mut graphics = ptr::null_mut();
    if GdipCreateFromHDC(dc, &mut graphics) != 0 {
        return;
    }
    GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
    let argb = 0xff000000 | (color & 255) << 16 | color & 0xff00 | color >> 16;
    let mut pen = ptr::null_mut();
    if GdipCreatePen1(argb, (size * 0.12).max(1.8), UnitPixel, &mut pen) == 0 {
        GdipSetPenStartCap(pen, LineCapRound);
        GdipSetPenEndCap(pen, LineCapRound);
        GdipSetPenLineJoin(pen, LineJoinRound);
        let points = [
            PointF {
                X: x + size * 0.24,
                Y: y + size * 0.53,
            },
            PointF {
                X: x + size * 0.43,
                Y: y + size * 0.72,
            },
            PointF {
                X: x + size * 0.77,
                Y: y + size * 0.31,
            },
        ];
        GdipDrawLines(graphics, pen, points.as_ptr(), points.len() as i32);
        GdipDeletePen(pen);
    }
    GdipDeleteGraphics(graphics);
}

unsafe fn tab_outline(dc: HDC, (x, y, width, height): (f32, f32, f32, f32), color: u32) {
    let mut graphics = ptr::null_mut();
    if GdipCreateFromHDC(dc, &mut graphics) != 0 {
        return;
    }
    GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
    let path = rounded_path(x + 0.5, y + 0.5, width - 1., height - 1., height - 1.);
    if !path.is_null() {
        let argb = 0xff000000 | (color & 255) << 16 | color & 0xff00 | color >> 16;
        let mut pen = ptr::null_mut();
        if GdipCreatePen1(argb, 1., UnitPixel, &mut pen) == 0 {
            GdipDrawPath(graphics, pen, path);
            GdipDeletePen(pen);
        }
        GdipDeletePath(path);
    }
    GdipDeleteGraphics(graphics);
}

unsafe fn paint_tab_pill(
    dc: HDC,
    rect: RECT,
    base: u32,
    selected: bool,
    hover: u32,
    artwork: bool,
) {
    let palette = crate::theme::current();
    let pill = tab_pill(rect);
    let height = (pill.bottom - pill.top) as f32;
    let width = (pill.right - pill.left) as f32;
    let bounds = (pill.left as f32, pill.top as f32, width, height);
    let corner_d = 18.0_f32.min(height);
    let surface = tab_color(palette, base, selected, hover);
    let alpha = if selected {
        if artwork { 205 } else { 242 }
    } else if artwork {
        168 * hover / 100
    } else {
        220 * hover / 100
    };
    rounded_fill(dc, bounds, Some(corner_d), surface, alpha as u8);
    if selected {
        let rim = crate::theme::mix(surface, palette.selected_ink, 16);
        rounded_stroke(
            dc,
            (bounds.0 + 0.5, bounds.1 + 0.5, (width - 1.).max(1.), (height - 1.).max(1.)),
            corner_d,
            1.0,
            rim,
            165,
        );
        // Sleek modern minimalist bottom accent bar on active tab
        let bar_w = (width * 0.36).clamp(18., 54.);
        let bar_x = bounds.0 + (width - bar_w) * 0.5;
        let bar_y = bounds.1 + height - 2.5;
        rounded_fill(dc, (bar_x, bar_y, bar_w, 2.5), Some(2.5), palette.accent, 255);
    }
}

fn tab_color(palette: crate::theme::Palette, base: u32, selected: bool, hover: u32) -> u32 {
    let ink = palette.tab_ink;
    let light_ink =
        (ink & 255) * 54 + ((ink >> 8) & 255) * 183 + ((ink >> 16) & 255) * 19 >= 128 * 256;
    let neutral = if light_ink { 0x00e0e1e4 } else { 0x00232220 };
    if selected {
        crate::theme::mix(palette.selected, neutral, 12 * hover / 100)
    } else {
        crate::theme::mix(base, neutral, 22)
    }
}

pub fn tab_preview_colors(selected: bool) -> (u32, u32, u32) {
    let palette = crate::theme::current();
    let color = tab_color(palette, palette.frame, selected, 100);
    let color = if selected {
        crate::theme::mix(palette.frame, color, 50)
    } else {
        color
    };
    let edge = if selected {
        crate::theme::mix(palette.frame, palette.accent, 86)
    } else {
        crate::theme::mix(color, palette.tab_ink, 16)
    };
    let ink = if selected {
        palette.selected_ink
    } else {
        palette.tab_ink
    };
    (color, edge, ink)
}

pub unsafe fn draw_tab_preview(
    dc: HDC,
    rect: RECT,
    close_left: i32,
    title: &str,
    favicon: Option<&crate::home_page::Bitmap>,
    audio: Option<bool>,
    color: u32,
    ink: u32,
) {
    fill(dc, &rect, color);
    draw_tab_label(
        dc,
        RECT {
            right: close_left,
            ..rect
        },
        title,
        favicon,
        audio,
        false,
        ink,
    );
    let mut close = tab_body(RECT {
        left: close_left,
        ..rect
    });
    OffsetRect(&mut close, -2, 0);
    crate::icons::Icon::Close.paint(dc, close, ink);
}

unsafe fn draw_tab_label(
    dc: HDC,
    rect: RECT,
    text: &str,
    favicon: Option<&crate::home_page::Bitmap>,
    audio: Option<bool>,
    audio_hot: bool,
    ink: u32,
) {
    let pixels = |n| {
        ((rect.bottom - rect.top) * n + TAB_CONTROL_HEIGHT as i32 / 2) / TAB_CONTROL_HEIGHT as i32
    };
    let mut text_bounds = tab_body(rect);
    let audio_slot = audio.and_then(|muted| tab_audio_rect(rect).map(|bounds| (muted, bounds)));
    let left = rect.left + pixels(8);
    let size = pixels(16).min((rect.right - left).max(0));
    let top = (text_bounds.top + text_bounds.bottom - size) / 2;
    let slot = RECT {
        left,
        top,
        right: left + size,
        bottom: top + size,
    };
    let show_favicon = audio_slot.is_none_or(|(_, bounds)| slot.right + pixels(2) <= bounds.left);
    if show_favicon && size > 0 && !favicon.is_some_and(|icon| icon.paint_icon(dc, slot)) {
        crate::icons::Icon::Globe.paint(dc, slot, ink);
    }
    if show_favicon {
        text_bounds.left = slot.right + pixels(5);
        text_bounds.right = match audio_slot {
            Some((_, bounds)) => (bounds.left - pixels(4)).max(text_bounds.left),
            None => rect.right - pixels(1),
        };
        let font = chrome_font(-pixels(12).max(1));
        let saved = SaveDC(dc);
        SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, ink);
        let title = tab_title(dc, text, text_bounds.right - text_bounds.left);
        DrawTextW(
            dc,
            title.as_ptr(),
            -1,
            &mut text_bounds,
            DT_LEFT | DT_NOPREFIX | DT_VCENTER | DT_SINGLELINE,
        );
        RestoreDC(dc, saved);
    }
    if let Some((muted, bounds)) = audio_slot {
        let mut icon_ink = ink;
        if audio_hot {
            let palette = crate::theme::current();
            let side = (bounds.right - bounds.left) as f32;
            let highlight = crate::theme::mix(palette.selected, palette.selected_ink, 35);
            rounded_fill(
                dc,
                (bounds.left as f32, bounds.top as f32, side, side),
                Some(side),
                white_text_background(highlight),
                255,
            );
            icon_ink = 0x00ffffff;
        }
        let icon = if muted {
            crate::icons::Icon::AudioMuted
        } else {
            crate::icons::Icon::AudioOn
        };
        icon.paint(dc, bounds, icon_ink);
    }
}

thread_local! {
    static FONT_CACHE: RefCell<HashMap<(i32, i32), HFONT>> = RefCell::new(HashMap::new());
}

pub(super) unsafe fn cached_font(height: i32, weight: i32) -> HFONT {
    FONT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(&font) = cache.get(&(height, weight)) {
            return font;
        }
        let font = CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            windows_sys::w!("Segoe UI"),
        );
        if font != 0 {
            cache.insert((height, weight), font);
        }
        font
    })
}

unsafe fn chrome_font(height: i32) -> HFONT {
    cached_font(height, 400)
}

unsafe fn chrome_font_weight(height: i32, weight: i32) -> HFONT {
    cached_font(height, weight)
}

unsafe fn tab_title(dc: HDC, title: &str, width: i32) -> Vec<u16> {
    if width <= 0 {
        return vec![0];
    }
    let mut title = wide(title);
    let len = title.len() - 1;
    let fit = |width| {
        let mut size: SIZE = zeroed();
        let mut count = 0;
        GetTextExtentExPointW(
            dc,
            title.as_ptr(),
            len as i32,
            width,
            &mut count,
            ptr::null_mut(),
            &mut size,
        );
        count as usize
    };
    if len == 0 || fit(width) == len {
        return title;
    }
    let dots = [0x2e, 0x2e];
    let mut trailing: SIZE = zeroed();
    GetTextExtentPoint32W(dc, dots.as_ptr(), 2, &mut trailing);
    if trailing.cx > width {
        return vec![0];
    }
    let count = fit(width - trailing.cx);
    title.truncate(count);
    // Do not split a surrogate pair or stack the cutoff on existing dots.
    while matches!(title.last(), Some(0x20 | 0x2e | 0x2026 | 0xd800..=0xdbff)) {
        title.pop();
    }
    title.extend_from_slice(&dots);
    title.push(0);
    title
}

#[test]
fn tab_titles_use_two_dots_only_when_truncated() {
    unsafe {
        let dc = CreateCompatibleDC(0);
        assert_ne!(dc, 0);
        SelectObject(dc, GetStockObject(SYSTEM_FIXED_FONT));
        let mut extent: SIZE = zeroed();
        let sample = wide("Page...");
        GetTextExtentPoint32W(dc, sample.as_ptr(), 7, &mut extent);
        let short = tab_title(dc, "Page", extent.cx);
        let long = tab_title(dc, "Page... next words", extent.cx);
        let unicode = tab_title(dc, "📖📖📖📖📖 next words", extent.cx);
        DeleteDC(dc);
        assert_eq!(short, wide("Page"));
        assert_eq!(long, wide("Page.."));
        assert!(String::from_utf16(&unicode).is_ok());
    }
}

#[test]
fn tab_audio_button_fits_before_close_and_hides_when_too_narrow() {
    let normal = RECT {
        left: 0,
        top: 0,
        right: 192,
        bottom: TAB_CONTROL_HEIGHT as i32,
    };
    let audio = tab_audio_rect(normal).expect("audio button fits in normal tab");
    assert_eq!(audio.right - audio.left, 20);
    assert_eq!(audio.bottom - audio.top, 20);
    assert_eq!(audio.right, 190);

    let tiny = RECT {
        left: 0,
        top: 0,
        right: 19,
        bottom: TAB_CONTROL_HEIGHT as i32,
    };
    assert!(tab_audio_rect(tiny).is_none());
}

struct ScratchBuffer {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    width: i32,
    height: i32,
    in_use: bool,
}

impl ScratchBuffer {
    const fn new() -> Self {
        Self {
            dc: 0,
            bitmap: 0,
            previous: 0,
            width: 0,
            height: 0,
            in_use: false,
        }
    }

    unsafe fn release(&mut self) {
        if self.dc != 0 {
            if self.previous != 0 {
                SelectObject(self.dc, self.previous);
                self.previous = 0;
            }
            if self.bitmap != 0 {
                DeleteObject(self.bitmap);
                self.bitmap = 0;
            }
            DeleteDC(self.dc);
            self.dc = 0;
        }
        self.width = 0;
        self.height = 0;
    }

    unsafe fn prepare(&mut self, dc: HDC, width: i32, height: i32) -> Option<HDC> {
        if self.in_use || width > 2560 || height > 1440 {
            return None;
        }
        if self.dc == 0 {
            let created = CreateCompatibleDC(dc);
            if created == 0 {
                return None;
            }
            self.dc = created;
        }
        if self.bitmap == 0 || width > self.width || height > self.height {
            let new_w = width.max(self.width).min(2560);
            let new_h = height.max(self.height).min(1440);
            let new_bmp = CreateCompatibleBitmap(dc, new_w, new_h);
            if new_bmp == 0 {
                return None;
            }
            if self.previous != 0 {
                SelectObject(self.dc, self.previous);
            }
            if self.bitmap != 0 {
                DeleteObject(self.bitmap);
            }
            let prev = SelectObject(self.dc, new_bmp);
            if prev == 0 {
                DeleteObject(new_bmp);
                self.bitmap = 0;
                self.previous = 0;
                self.width = 0;
                self.height = 0;
                return None;
            }
            self.bitmap = new_bmp;
            self.previous = prev;
            self.width = new_w;
            self.height = new_h;
        }
        self.in_use = true;
        Some(self.dc)
    }
}

impl Drop for ScratchBuffer {
    fn drop(&mut self) {
        unsafe {
            self.release();
        }
    }
}

thread_local! {
    static SCRATCH_BUFFER: std::cell::RefCell<ScratchBuffer> =
        const { std::cell::RefCell::new(ScratchBuffer::new()) };
}

pub unsafe fn buffered(dc: HDC, rect: RECT, paint: impl FnOnce(HDC)) {
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return;
    }
    let reused = SCRATCH_BUFFER.with(|slot| {
        slot.try_borrow_mut()
            .ok()
            .and_then(|mut s| s.prepare(dc, width, height))
    });
    if let Some(buffer) = reused {
        let saved = SaveDC(buffer);
        SetViewportOrgEx(buffer, -rect.left, -rect.top, ptr::null_mut());
        IntersectClipRect(buffer, rect.left, rect.top, rect.right, rect.bottom);
        paint(buffer);
        BitBlt(
            dc, rect.left, rect.top, width, height, buffer, rect.left, rect.top, SRCCOPY,
        );
        if saved != 0 {
            RestoreDC(buffer, saved);
        } else {
            SetViewportOrgEx(buffer, 0, 0, ptr::null_mut());
        }
        SCRATCH_BUFFER.with(|slot| {
            if let std::result::Result::Ok(mut s) = slot.try_borrow_mut() {
                s.in_use = false;
            }
        });
        return;
    }
    let buffer = CreateCompatibleDC(dc);
    if buffer != 0 {
        let bitmap = CreateCompatibleBitmap(dc, width, height);
        if bitmap != 0 {
            let old = SelectObject(buffer, bitmap);
            if old != 0 {
                SetViewportOrgEx(buffer, -rect.left, -rect.top, ptr::null_mut());
                paint(buffer);
                BitBlt(
                    dc, rect.left, rect.top, width, height, buffer, rect.left, rect.top, SRCCOPY,
                );
                SelectObject(buffer, old);
                DeleteObject(bitmap);
                DeleteDC(buffer);
                return;
            }
            DeleteObject(bitmap);
        }
        DeleteDC(buffer);
    }
    paint(dc);
}
pub const SHORTCUT_WIDTH: u32 = 100;
pub const SHORTCUT_HEIGHT: u32 = 128;

fn shortcut_pixels(r: RECT, size: i32) -> i32 {
    (size * (r.right - r.left) + SHORTCUT_WIDTH as i32 / 2) / SHORTCUT_WIDTH as i32
}

fn shortcut_square(r: RECT, size: i32) -> RECT {
    let side = shortcut_pixels(r, size);
    let left = (r.left + r.right - side) / 2;
    let top = r.top + shortcut_pixels(r, 45) - side / 2;
    RECT {
        left,
        top,
        right: left + side,
        bottom: top + side,
    }
}

pub fn shortcut_menu_bounds(r: RECT) -> RECT {
    let hover = shortcut_square(r, 88);
    RECT {
        left: hover.right - shortcut_pixels(r, 28),
        top: hover.top + shortcut_pixels(r, 4),
        right: hover.right - shortcut_pixels(r, 4),
        bottom: hover.top + shortcut_pixels(r, 25),
    }
}

pub unsafe fn draw_shortcut_preview(
    dc: HDC,
    r: RECT,
    name: &str,
    icon: Option<&crate::home_page::Bitmap>,
) {
    draw_shortcut(dc, r, name, icon, 100, true, true);
}

fn shortcut_highlight(r: RECT, progress: u32) -> (f32, f32, f32, f32) {
    let side = shortcut_pixels(r, 76) as f32
        + (shortcut_pixels(r, 88) - shortcut_pixels(r, 76)) as f32 * progress as f32 / 100.;
    let x = (r.left + r.right) as f32 / 2.;
    let y = (r.top + shortcut_pixels(r, 45)) as f32;
    (x - side / 2., y - side / 2., side, side)
}

fn shortcut_label_has_shadow(ink: u32) -> bool {
    // Treat the near-white label colors in the built-in dark themes as white.
    [0, 8, 16].into_iter().all(|shift| (ink >> shift) & 255 >= 232)
}

#[test]
fn shortcut_label_shadows_follow_the_actual_text_color() {
    assert!(shortcut_label_has_shadow(0x00ffffff));
    assert!(shortcut_label_has_shadow(crate::theme::SILENTFOX.panel_ink));
    assert!(shortcut_label_has_shadow(crate::theme::DARK.panel_ink));
    assert!(!shortcut_label_has_shadow(crate::theme::LIGHT.panel_ink));
    assert!(!shortcut_label_has_shadow(0x0000ffff));
}

#[test]
fn shortcut_hover_grows_from_the_center() {
    let tile = RECT {
        left: 0,
        top: 0,
        right: 100,
        bottom: 128,
    };
    assert_eq!(shortcut_highlight(tile, 0), (12., 7., 76., 76.));
    assert_eq!(shortcut_highlight(tile, 50), (9., 4., 82., 82.));
    assert_eq!(shortcut_highlight(tile, 100), (6., 1., 88., 88.));
}

unsafe fn draw_shortcut(
    dc: HDC,
    r: RECT,
    name: &str,
    icon: Option<&crate::home_page::Bitmap>,
    hover_progress: u32,
    hover: bool,
    floating: bool,
) {
    let saved = SaveDC(dc);
    SetBkMode(dc, TRANSPARENT as i32);
    let hl = shortcut_highlight(r, hover_progress);
    let tile_d = shortcut_pixels(r, 32) as f32;
    rounded_fill(
        dc,
        hl,
        Some(tile_d),
        crate::theme::mix(0x001b1b1e, 0x002c2d34, hover_progress),
        if hover { 196 } else { 148 },
    );
    rounded_stroke(
        dc,
        (hl.0 + 0.5, hl.1 + 0.5, (hl.2 - 1.).max(1.), (hl.3 - 1.).max(1.)),
        tile_d,
        1.0,
        if hover {
            crate::theme::mix(0x00ffffff, crate::theme::current().accent, 45)
        } else {
            0x00ffffff
        },
        if hover { 115 } else { 42 },
    );
    let mut picture = shortcut_square(r, 48);
    let tile_ink = 0x00f5f4f3;
    let add = name == "Add shortcut";
    let pictured = if add {
        crate::icons::Icon::Plus.paint(dc, picture, tile_ink)
    } else {
        icon.is_some_and(|image| image.paint_icon(dc, picture))
    };
    let quality = if floating { 4 } else { 5 };
    let font = |size, weight| {
        CreateFontW(
            size,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            quality,
            0,
            wide("Segoe UI").as_ptr(),
        )
    };
    let centered = DT_CENTER | DT_SINGLELINE | DT_VCENTER;
    SetTextColor(dc, tile_ink);
    if !pictured {
        let glyph = font(-shortcut_pixels(r, 28), 600);
        let previous = SelectObject(dc, glyph);
        let text = name
            .chars()
            .next()
            .unwrap_or('+')
            .to_uppercase()
            .to_string();
        let text = if add { "+" } else { &text };
        DrawTextW(dc, wide(text).as_ptr(), -1, &mut picture, centered);
        SelectObject(dc, previous);
        DeleteObject(glyph);
    }
    let label = font(-13, 400);
    SelectObject(dc, label);
    if hover && !add && !floating {
        DrawTextW(
            dc,
            wide("⋯").as_ptr(),
            -1,
            &mut shortcut_menu_bounds(r),
            centered,
        );
    }
    let mut text = RECT {
        left: r.left + shortcut_pixels(r, 2),
        right: r.right - shortcut_pixels(r, 2),
        top: r.top + shortcut_pixels(r, 93),
        ..r
    };
    let format = DT_CENTER | DT_NOPREFIX | DT_END_ELLIPSIS | DT_WORDBREAK | DT_EDITCONTROL;
    let name = wide(name);
    let ink = crate::theme::current().panel_ink;
    if shortcut_label_has_shadow(ink) {
        let mut shadow = text;
        OffsetRect(&mut shadow, 1, 2);
        SetTextColor(dc, 0x00070503);
        DrawTextW(dc, name.as_ptr(), -1, &mut shadow, format);
    }
    SetTextColor(dc, ink);
    DrawTextW(dc, name.as_ptr(), -1, &mut text, format);
    RestoreDC(dc, saved);
    DeleteObject(label);
}

pub unsafe fn draw(item: &DRAWITEMSTRUCT, face: Face<'_>) {
    if matches!(
        face,
        Face::Tab(..)
            | Face::Preference(_)
            | Face::Category(..)
            | Face::SettingsAction(_)
            | Face::More
            | Face::CloseTab(..)
            | Face::NewTab
            | Face::FieldGlyph(_)
            | Face::Bookmark(..)
            | Face::BookmarkFolder(_)
            | Face::Glyph(_)
            | Face::ToolbarIcon(_)
            | Face::Navigation(_)
            | Face::Vpn(_)
    ) {
        buffered(item.hDC, item.rcItem, |dc| {
            draw_button(&DRAWITEMSTRUCT { hDC: dc, ..*item }, face, false);
        });
    } else {
        draw_button(item, face, false);
    }
}
pub unsafe fn draw_home(item: &DRAWITEMSTRUCT, face: Face<'_>, background: impl FnOnce(HDC, RECT)) {
    buffered(item.hDC, item.rcItem, |dc| {
        background(dc, item.rcItem);
        draw_button(&DRAWITEMSTRUCT { hDC: dc, ..*item }, face, true);
    });
}

#[cfg(test)]
#[test]
fn address_buttons_have_light_theme_contrast_and_translate_clears_its_highlight() {
    unsafe {
        let _graphics = crate::icons::GraphicsRuntime::start();
        let hwnd = CreateWindowExW(0, windows_sys::w!("BUTTON"), ptr::null(), WS_POPUP,
            -30000, -30000, 28, 28, 0, 0, 0, ptr::null());
        assert_ne!(hwnd, 0);
        let screen = GetDC(hwnd);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, 28, 28);
        let previous = SelectObject(dc, bitmap);
        let render = |glyph, state| {
            let item = DRAWITEMSTRUCT {
                hDC: dc, hwndItem: hwnd, itemState: state,
                rcItem: RECT { left: 0, top: 0, right: 28, bottom: 28 }, ..zeroed()
            };
            draw(&item, Face::FieldGlyph(glyph));
            (0..784).map(|i| GetPixel(dc, i % 28, i / 28)).collect::<Vec<_>>()
        };
        let idle = render("文", 0);
        let pressed = render("文", ODS_SELECTED | ODS_FOCUS | ODS_NOFOCUSRECT);
        finish_translation_menu(hwnd);
        let dismissed = render("文", ODS_FOCUS | ODS_NOFOCUSRECT);
        let prefs = crate::personalize::Prefs {
            toolbar_theme: 2,
            ..Default::default()
        };
        crate::theme::apply(&prefs);
        for glyph in ["→", "文", "☆", "★"] {
            let pixels = render(glyph, 0);
            let background = relative_luminance(pixels[0]);
            let ink = pixels.into_iter().map(relative_luminance).fold(1.0, f32::min);
            assert!((background + 0.05) / (ink + 0.05) >= 4.5, "{glyph} needs a darker glyph");
        }
        SelectObject(dc, previous);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(hwnd, screen);
        DestroyWindow(hwnd);
        assert_ne!(pressed, idle);
        assert_eq!(dismissed, idle);
    }
}
unsafe fn draw_button(item: &DRAWITEMSTRUCT, face: Face<'_>, over_home: bool) {
    let dc = item.hDC;
    let settings = matches!(face, Face::Preference(_) | Face::Category(..) | Face::SettingsAction(_));
    let palette = if settings { settings_palette() } else { crate::theme::current() };
    let saved = SaveDC(dc);
    let r = item.rcItem;
    let strip = matches!(
        face,
        Face::Tab(..) | Face::NewTab | Face::CloseTab(..) | Face::Caption(..)
    );
    let closing = matches!(face, Face::CloseTab(..));
    let navigation = matches!(face, Face::Navigation(_));
    let home = matches!(face, Face::Glyph("⌂"));
    let bookmark = matches!(face, Face::FieldGlyph("★" | "☆"));
    let translate = matches!(face, Face::FieldGlyph("文"));
    let extensions = matches!(face, Face::Glyph("⊞"));
    let field_glyph = matches!(face, Face::FieldGlyph(_));
    let light_field = field_glyph && relative_luminance(address_background()) > 0.179;
    let base = if matches!(face, Face::More) {
        crate::theme::mix(palette.panel, palette.panel_ink, 7)
    } else if matches!(face, Face::AddonCategory(..)) {
        palette.panel
    } else if matches!(
        face,
        Face::Action(_)
            | Face::SettingsAction(_)
            | Face::Category(..)
            | Face::Tile(..)
            | Face::Preference(_)
            | Face::CenteredAction(_)
            | Face::Weather(_)
            | Face::Customize
    ) {
        palette.panel
    } else if strip {
        if GetForegroundWindow() == GetAncestor(item.hwndItem, GA_ROOT) {
            palette.frame
        } else {
            palette.inactive
        }
    } else if field_glyph {
        if light_field { address_background() } else { edit_background() }
    } else {
        palette.toolbar
    };
    let field_ink = field_glyph.then(|| {
        if light_field {
            address_ink()
        } else if base == palette.field {
            palette.field_ink
        } else {
            0x00ffffff
        }
    });
    if field_glyph {
        address_surface(dc, item.hwndItem, r);
    } else if !over_home {
        fill(dc, &r, base);
    }
    let artwork = (strip
        || matches!(
            face,
            Face::Glyph(_)
                | Face::ToolbarIcon(_)
                | Face::Navigation(_)
                | Face::Vpn(_)
                | Face::Bookmark(..)
                | Face::BookmarkFolder(_)
        ))
        && crate::theme::paint_header(dc, item.hwndItem, r);
    let (text, label, selected) = match face {
        Face::Tab(s, a, ..) => (s, true, a),
        Face::Action(s) | Face::CenteredAction(s) => (s, true, true),
        Face::SettingsAction(s) => (s, true, true),
        Face::Vpn(_) => ("VPN", true, false),
        Face::Weather(s) => (s, true, true),
        Face::Customize => ("", false, true),
        Face::Preference(s) => (s, true, false),
        Face::Category(s, active) | Face::AddonCategory(s, active) | Face::PillToggle(s, active) => {
            (s, true, active)
        }
        Face::Tile(s, _) => (s, true, false),
        Face::Glyph(s) | Face::Navigation(s) | Face::FieldGlyph(s) => (s, false, false),
        Face::ToolbarIcon(_) => ("", false, false),
        Face::NewTab => ("+", false, false),
        Face::CloseTab(active, _) => ("×", false, active),
        Face::Bookmark(s, _) | Face::BookmarkFolder(s) => (s, true, false),
        Face::Caption(s, _) => (s, false, false),
        Face::More => ("", false, false),
    };
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
    ScreenToClient(item.hwndItem, &mut point);
    let disabled = item.itemState & ODS_DISABLED != 0;
    let hover = !disabled
        && point.x >= r.left
        && point.x < r.right
        && point.y >= r.top
        && point.y < r.bottom;
    if let Face::Tile(name, icon) = face {
        let progress = hover_strength(item.hwndItem, hover, true);
        draw_shortcut(dc, r, name, icon, progress, hover, false);
        RestoreDC(dc, saved);
        return;
    }
    let hit_top = r.top;
    let r = if matches!(face, Face::Tab(..) | Face::CloseTab(..) | Face::NewTab) {
        tab_body(r)
    } else {
        r
    };
    let tab = match face {
        Face::Tab(_, _, peer, _, _) | Face::CloseTab(_, peer) => {
            let mut other: RECT = zeroed();
            GetWindowRect(peer, &mut other);
            MapWindowPoints(0, item.hwndItem, (&mut other as *mut RECT).cast(), 2);
            Some(RECT {
                left: r.left.min(other.left),
                right: r.right.max(other.right),
                ..r
            })
        }
        _ => None,
    };
    let drag = if tab.is_some() {
        GetPropW(GetAncestor(item.hwndItem, GA_ROOT), DRAGGED_TAB)
    } else {
        0
    };
    let hover = hover && drag == 0 && (!translate || GetPropW(item.hwndItem, TRANSLATE_DISMISSED) == 0);
    let tab_hover = if drag != 0 {
        match face {
            Face::Tab(..) => item.hwndItem == drag,
            Face::CloseTab(_, tab) => tab == drag,
            _ => false,
        }
    } else {
        tab.is_some_and(|tab| {
            PtInRect(
                &RECT {
                    top: hit_top,
                    ..tab
                },
                point,
            ) != 0
        })
    };
    let hover_fade = hover_strength(
        item.hwndItem,
        if tab.is_some() {
            tab_hover && !disabled
        } else {
            hover
        },
        drag == 0,
    );
    if matches!(face, Face::More) {
        let pressed = item.itemState & ODS_SELECTED != 0;
        if hover || pressed {
            let side = 26.0f32;
            rounded_fill(
                dc,
                (
                    ((r.left + r.right) as f32 - side) * 0.5,
                    ((r.top + r.bottom) as f32 - side) * 0.5,
                    side,
                    side,
                ),
                Some(side),
                crate::theme::mix(palette.panel, palette.panel_ink, if pressed { 18 } else { 13 }),
                255,
            );
        }
        let x = (r.left + r.right) / 2 - 1;
        let y = (r.top + r.bottom) / 2 - 1;
        let dot_ink = if hover {
            palette.panel_ink
        } else {
            crate::theme::mix(palette.panel, palette.panel_ink, 68)
        };
        for offset in [-5, 0, 5] {
            capsule(dc, x + offset, y, 3, 3, dot_ink);
        }
        RestoreDC(dc, saved);
        return;
    }
    if let Face::Caption(glyph, close) = face {
        let pressed = item.itemState & ODS_SELECTED != 0;
        let shade = match (close, pressed, hover) {
            (true, true, _) => 0x001122a9,
            (true, _, true) => 0x001623e8,
            (_, true, _) => crate::theme::mix(base, palette.tab_ink, 30),
            _ => crate::theme::mix(base, palette.tab_ink, 17 * hover_fade / 100),
        };
        if !artwork || pressed || hover_fade != 0 {
            let shade = if pressed || hover {
                white_text_background(shade)
            } else {
                shade
            };
            let pad_x = 4.;
            let pad_y = 5.;
            rounded_fill(
                dc,
                (
                    r.left as f32 + pad_x,
                    r.top as f32 + pad_y,
                    ((r.right - r.left) as f32 - pad_x * 2.).max(1.),
                    ((r.bottom - r.top) as f32 - pad_y * 2.).max(1.),
                ),
                Some(14.),
                shade,
                if hover || pressed { 235 } else { 0 },
            );
        }
        let ink = if pressed || hover {
            0x00ffffff
        } else {
            palette.tab_ink
        };
        if close && crate::icons::Icon::CloseWindow.paint(dc, r, ink) {
            RestoreDC(dc, saved);
            return;
        }
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, ink);
        let font = CreateFontW(
            if close { -17 } else { -15 },
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            wide("Segoe UI").as_ptr(),
        );
        SelectObject(dc, font);
        DrawTextW(
            dc,
            wide(glyph).as_ptr(),
            -1,
            &mut r.clone(),
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        RestoreDC(dc, saved);
        DeleteObject(font);
        return;
    }
    let pressed = item.itemState & ODS_SELECTED != 0;
    // Mouse clicks leave the native button focused after the tab strip moves it.
    let focused = !matches!(face, Face::NewTab) && !translate && item.itemState & ODS_FOCUS != 0;
    let shade = if pressed {
        crate::theme::mix(base, palette.accent, 24)
    } else if matches!(face, Face::Action(_) | Face::SettingsAction(_)) {
        crate::theme::mix(palette.selected, palette.selected_ink, 17 * hover_fade / 100)
    } else if selected {
        palette.selected
    } else if !matches!(face, Face::Category(..)) && focused {
        crate::theme::mix(base, palette.ink, 17)
    } else {
        crate::theme::mix(base, palette.ink, 17 * hover_fade / 100)
    };
    if let Face::BookmarkFolder(name) = face {
        let font = chrome_font(-13);
        SelectObject(dc, font);
        let label = wide(name);
        let mut text = RECT {
            left: r.left + 29,
            right: r.right - 7,
            ..r
        };
        if hover_fade != 0 || pressed || focused {
            let mut size: SIZE = zeroed();
            GetTextExtentPoint32W(dc, label.as_ptr(), (label.len() - 1) as i32, &mut size);
            let left = r.left + 2;
            let right = ((text.left + size.cx).min(text.right) + 5).min(r.right - 2);
            capsule_alpha(
                dc,
                left,
                r.top + 2,
                (right - left).max(1),
                r.bottom - r.top - 4,
                if artwork { palette.ink } else { shade },
                if artwork { 30 } else { 255 },
                true,
            );
        }
        let ink = if disabled {
            crate::theme::mix(base, palette.ink, 44)
        } else {
            palette.ink
        };
        crate::icons::Icon::Folder.paint(dc, r, ink);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, ink);
        DrawTextW(
            dc,
            label.as_ptr(),
            -1,
            &mut text,
            DT_LEFT | DT_NOPREFIX | DT_END_ELLIPSIS | DT_VCENTER | DT_SINGLELINE,
        );
        RestoreDC(dc, saved);
        return;
    }
    SetDCBrushColor(dc, shade);
    SelectObject(dc, GetStockObject(DC_BRUSH));
    SetDCPenColor(dc, if selected && !settings { 0x004e3e31 } else { shade });
    SelectObject(dc, GetStockObject(DC_PEN));
    let interacted = hover_fade != 0 || pressed || focused;
    if over_home {
        if !matches!(face, Face::Tile(..)) {
            let radius = if matches!(face, Face::Customize) {
                20.0_f32
            } else {
                (r.bottom - r.top - 2).max(1) as f32
            };
            let box_rect = (
                (r.left + 1) as f32,
                (r.top + 1) as f32,
                (r.right - r.left - 2).max(1) as f32,
                (r.bottom - r.top - 2).max(1) as f32,
            );
            let bg = if interacted {
                crate::theme::mix(0x001b1b1e, palette.accent, 22)
            } else {
                0x0019191d
            };
            rounded_fill(dc, box_rect, Some(radius), bg, if interacted { 210 } else { 172 });
            rounded_stroke(
                dc,
                (box_rect.0 + 0.5, box_rect.1 + 0.5, (box_rect.2 - 1.).max(1.), (box_rect.3 - 1.).max(1.)),
                radius,
                1.0,
                if interacted { palette.accent } else { 0x00ffffff },
                if interacted { 145 } else { 52 },
            );
        }
    } else if matches!(face, Face::NewTab) {
        if interacted {
            let side = 26.;
            rounded_fill(
                dc,
                (((r.left + r.right) as f32 - side) * 0.5, ((r.top + r.bottom) as f32 - side) * 0.5, side, side),
                Some(14.),
                shade,
                220,
            );
        }
    } else if let Some(tab) = tab {
        if tab_hover {
            SetPropW(item.hwndItem, TAB_HIGHLIGHTED, 1);
        } else {
            RemovePropW(item.hwndItem, TAB_HIGHLIGHTED);
        }
        if selected || hover_fade != 0 {
            paint_tab_pill(
                dc,
                RECT {
                    top: hit_top,
                    ..tab
                },
                base,
                selected,
                hover_fade,
                artwork,
            );
        }
    } else if matches!(face, Face::Category(..) | Face::AddonCategory(..)) {
        let dark = relative_luminance(palette.panel) < 0.3;
        let pill_bg = if dark { 0x00ff99b9 } else { palette.accent };
        let cr = (
            (r.left + 2) as f32,
            (r.top + 2) as f32,
            (r.right - r.left - 4).max(1) as f32,
            (r.bottom - r.top - 4).max(1) as f32,
        );
        if selected {
            rounded_fill(dc, cr, Some(cr.3), pill_bg, 255);
        } else if hover_fade != 0 || pressed {
            let bg = crate::theme::mix(
                palette.panel,
                palette.panel_ink,
                if pressed { 12 } else { 8 * hover_fade / 100 },
            );
            rounded_fill(dc, cr, Some(cr.3), bg, 255);
        }
    } else if matches!(face, Face::Preference(_)) {
        if hover_fade != 0 || pressed {
            let rr = (
                r.left as f32,
                (r.top + 1) as f32,
                (r.right - r.left).max(1) as f32,
                (r.bottom - r.top - 3).max(1) as f32,
            );
            let bg = crate::theme::mix(
                palette.panel,
                palette.panel_ink,
                if pressed { 11 } else { 6 * hover_fade / 100 },
            );
            rounded_fill(dc, rr, Some(16.), bg, 255);
        }
        // Minimalist 1px bottom hairline divider (Serra style)
        fill(
            dc,
            &RECT {
                left: r.left + 6,
                top: r.bottom - 1,
                right: r.right - 6,
                bottom: r.bottom,
            },
            crate::theme::mix(palette.panel, palette.panel_ink, 10),
        );
    } else if matches!(face, Face::SettingsAction(_) | Face::Action(_) | Face::CenteredAction(_)) {
        let cr = (
            (r.left + 1) as f32,
            (r.top + 1) as f32,
            (r.right - r.left - 2).max(1) as f32,
            (r.bottom - r.top - 2).max(1) as f32,
        );
        rounded_fill(dc, cr, Some(16.), shade, 255);
        rounded_stroke(
            dc,
            (cr.0 + 0.5, cr.1 + 0.5, (cr.2 - 1.).max(1.), (cr.3 - 1.).max(1.)),
            16.,
            1.0,
            crate::theme::mix(palette.panel, palette.panel_ink, if hover { 22 } else { 14 }),
            255,
        );
    } else if let Face::Vpn(on) = face {
        let (color, alpha) = if on {
            (crate::theme::mix(0x00407217, 0x00ffffff, hover_fade / 16), 255)
        } else {
            (crate::theme::mix(palette.panel, palette.ink, if pressed { 28 } else { 12 + hover_fade / 5 }), 128)
        };
        capsule_alpha(dc, r.left + 1, r.top + 1, r.right - r.left - 2, r.bottom - r.top - 2, color, alpha, true);
    } else if navigation {
        if !disabled && (hover_fade != 0 || pressed) {
            let side = ((r.right - r.left).min(r.bottom - r.top) - 4).max(0) as f32;
            rounded_fill(
                dc,
                (((r.left + r.right) as f32 - side) / 2., ((r.top + r.bottom) as f32 - side) / 2., side, side),
                Some(12.),
                palette.ink,
                if pressed { 63 } else { (48 * hover_fade / 100) as u8 },
            );
        }
    } else if home || bookmark || translate {
        if interacted && !disabled {
            let side = ((r.right - r.left).min(r.bottom - r.top) - 2).max(0) as f32;
            let (color, alpha) = if let Some(ink) = field_ink {
                let strength = if pressed {
                    62
                } else if focused {
                    46
                } else {
                    58 * hover_fade / 100
                };
                (ink, strength as u8)
            } else if artwork {
                (palette.ink, 30)
            } else {
                (shade, 255)
            };
            rounded_fill(
                dc,
                (
                    ((r.left + r.right) as f32 - side) / 2.,
                    ((r.top + r.bottom) as f32 - side) / 2.,
                    side,
                    side,
                ),
                Some(side * 6. / 7.),
                color,
                alpha,
            );
        }
    } else if extensions || matches!(face, Face::ToolbarIcon(_)) {
        if interacted {
            let diameter = ((r.right - r.left).min(r.bottom - r.top) - 4).max(0) as f32;
            let shift_x = if extensions { -1.5 } else { 0.0 };
            let left = (r.left + r.right) as f32 / 2.0 - diameter / 2.0 + shift_x;
            let top = (r.top + r.bottom) as f32 / 2.0 - diameter / 2.0;
            rounded_fill(
                dc,
                (left, top, diameter, diameter),
                Some(diameter),
                if artwork { palette.ink } else { shade },
                if artwork { 30 } else { 255 },
            );
        }
    } else if artwork || field_glyph {
        if interacted {
            capsule_alpha(
                dc,
                r.left + 1,
                r.top + 2,
                r.right - r.left - 2,
                r.bottom - r.top - 4,
                palette.ink,
                30,
                true,
            );
        }
    } else if matches!(face, Face::Bookmark(..)) {
        if interacted {
            rounded_fill(
                dc,
                ((r.left + 1) as f32, (r.top + 2) as f32, (r.right - r.left - 2).max(1) as f32, (r.bottom - r.top - 4).max(1) as f32),
                Some(14.),
                if artwork { palette.ink } else { shade },
                if artwork { 38 } else { 225 },
            );
        }
    } else {
        rounded_fill(
            dc,
            ((r.left + 1) as f32, (r.top + 1) as f32, (r.right - r.left - 2).max(1) as f32, (r.bottom - r.top - 2).max(1) as f32),
            Some(16.),
            shade,
            255,
        );
    }
    if let Face::Weather(label) = face {
        if let Some((temperature, rest)) = label.split_once("  ·  ") {
            if let Some((conditions, location)) = rest.split_once("  ·  ") {
                let city = location.split(',').next().unwrap_or(location);
                draw_weather_text(dc, r, city, temperature, conditions, palette.panel_ink);
                RestoreDC(dc, saved);
                return;
            }
        }
    }
    let ink = if matches!(face, Face::Vpn(true)) {
        0x00ffffff
    } else if selected && strip && !artwork {
        palette.selected_ink
    } else if strip {
        palette.tab_ink
    } else if let Some(ink) = field_ink {
        ink
    } else if matches!(face, Face::Category(..) | Face::AddonCategory(..)) && selected {
        if relative_luminance(palette.panel) < 0.3 {
            0x001b1626
        } else {
            0x00ffffff
        }
    } else if matches!(
        face,
        Face::Category(..) | Face::AddonCategory(..) | Face::Preference(_) | Face::Tile(..)
    ) {
        palette.panel_ink
    } else {
        palette.ink
    };
    let mut ink = if disabled {
        crate::theme::mix(base, ink, 44)
    } else {
        ink
    };
    if let Face::ToolbarIcon(bitmap) = face {
        let side = 20;
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        let slot = RECT {
            left: cx - side / 2,
            top: cy - side / 2,
            right: cx + side / 2,
            bottom: cy + side / 2,
        };
        if !bitmap.is_some_and(|img| img.paint_icon(dc, slot)) {
            crate::icons::Icon::Extensions.paint(dc, r, ink);
        }
        RestoreDC(dc, saved);
        return;
    }
    if let Face::Tab(title, _, _, favicon, audio) = face {
        let audio_hot = if audio.is_some() {
            let over_audio = drag == 0
                && !disabled
                && tab_audio_rect(item.rcItem).is_some_and(|bounds| PtInRect(&bounds, point) != 0);
            SetPropW(item.hwndItem, AUDIO_HOVER_STATE, if over_audio { 2 } else { 1 });
            over_audio || GetPropW(item.hwndItem, AUDIO_PRESSED) != 0
        } else {
            RemovePropW(item.hwndItem, AUDIO_HOVER_STATE);
            false
        };
        draw_tab_label(dc, item.rcItem, title, favicon, audio, audio_hot, ink);
        RestoreDC(dc, saved);
        return;
    }
    let font_height = match face {
        Face::AddonCategory(..) => -16,
        Face::Category(..) => -15,
        Face::CenteredAction(_) | Face::Vpn(_) => -14,
        _ if label => -13,
        _ => -19,
    };
    let vpn_label = matches!(face, Face::Vpn(_));
    let font = chrome_font_weight(font_height, if vpn_label { 600 } else { 400 });
    SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    let mut glyph_bounds = r;
    if vpn_label {
        OffsetRect(&mut glyph_bounds, 0, 1);
    }
    if extensions {
        // Keep the glyph aligned with the menu in the taller click target.
        OffsetRect(&mut glyph_bounds, 0, -2);
    }
    if closing {
        OffsetRect(&mut glyph_bounds, -2, 0);
        SetPropW(item.hwndItem, CLOSE_HOVER_STATE, if hover { 2 } else { 1 });
    }
    if closing && drag == 0 && (hover || item.itemState & ODS_SELECTED != 0) {
        let side = (r.right - r.left - 7).clamp(12, 22) as f32;
        let x = ((glyph_bounds.left + glyph_bounds.right) as f32 - side) / 2.;
        let y = ((glyph_bounds.top + glyph_bounds.bottom) as f32 - side) / 2.;
        let highlight = crate::theme::mix(palette.selected, palette.selected_ink, 35);
        rounded_fill(
            dc,
            (x, y, side, side),
            Some(side),
            white_text_background(highlight),
            255,
        );
        ink = 0x00ffffff;
    }
    SetTextColor(dc, ink);
    let mut content = glyph_bounds;
    use crate::icons::Icon;
    let icon = match face {
        Face::Glyph("←") | Face::Navigation("←") => Some(Icon::Back),
        Face::Glyph("→") | Face::Navigation("→") => Some(Icon::Forward),
        Face::FieldGlyph("→") => Some(Icon::Go),
        Face::FieldGlyph("文") => Some(Icon::Translate),
        Face::Glyph("↻") | Face::Navigation("↻") => Some(Icon::Reload),
        Face::Navigation("×") => Some(Icon::StopLoading),
        Face::Glyph("⌂") => Some(Icon::Home),
        Face::Glyph("↓") | Face::Glyph("⭳") => Some(Icon::Downloads),
        Face::Glyph("⊞") => Some(Icon::Extensions),
        Face::FieldGlyph("★") => Some(Icon::Saved),
        Face::FieldGlyph("☆") => Some(Icon::Star),
        Face::CloseTab(..) => Some(Icon::Close),
        Face::NewTab => Some(Icon::Plus),
        Face::Customize => Some(Icon::Pencil),
        Face::Bookmark(..) => Some(Icon::Globe),
        _ => None,
    };
    let favicon = if let Face::Bookmark(_, Some(image)) = face {
        let side = (r.bottom - r.top) * 2 / 3;
        let top = (r.top + r.bottom - side) / 2;
        image.paint_bookmark_icon(
            dc,
            RECT {
                left: r.left + 7,
                top,
                right: r.left + 7 + side,
                bottom: top + side,
            },
        )
    } else {
        false
    };
    let drawn = favicon
        || icon.is_some_and(|shape| {
            let mut bounds = glyph_bounds;
            if matches!(face, Face::NewTab) {
                InflateRect(&mut bounds, -3, -6);
            } else if matches!(face, Face::Customize) {
                InflateRect(&mut bounds, -3, -5);
            } else if matches!(face, Face::Navigation("←" | "→" | "↻" | "×")) {
                let height = bounds.bottom - bounds.top;
                let smaller = (height * 9 + 5) / 10;
                bounds.top += (height - smaller) / 2
                    + (2.0 * nwg::scale_factor()).round() as i32;
                bounds.bottom = bounds.top + smaller;
            }
            shape.paint(dc, bounds, ink)
        });
    let mut text = text;
    if let Face::Preference(s) = face {
        if let Some((label, value)) = s.split_once(crate::personalize::CHOICE_SEPARATOR) {
            text = label;
            let mut value_rect = r;
            let width = ((r.right - r.left) / 2).clamp(84, 184);
            value_rect.left = (r.right - width).max(r.left);
            value_rect.right -= 6;
            value_rect.top += 5;
            value_rect.bottom -= 6;
            let is_active_val = matches!(value, "On" | "Enabled" | "Show")
                || value.starts_with("On (");
            let pill_fill = if is_active_val {
                crate::theme::mix(palette.panel, palette.accent, if hover { 28 } else { 20 })
            } else {
                crate::theme::mix(palette.panel, palette.panel_ink, if hover { 16 } else { 9 })
            };
            let pill_stroke = if is_active_val {
                crate::theme::mix(palette.panel, palette.accent, 52)
            } else {
                crate::theme::mix(palette.panel, palette.panel_ink, 18)
            };
            let pr = (
                value_rect.left as f32,
                value_rect.top as f32,
                (value_rect.right - value_rect.left).max(1) as f32,
                (value_rect.bottom - value_rect.top).max(1) as f32,
            );
            rounded_fill(dc, pr, Some(14.), pill_fill, 255);
            rounded_stroke(
                dc,
                (pr.0 + 0.5, pr.1 + 0.5, (pr.2 - 1.).max(1.), (pr.3 - 1.).max(1.)),
                14.,
                1.0,
                pill_stroke,
                255,
            );
            content.right = value_rect.left - 8;
            value_rect.left += 10;
            value_rect.right -= 8;
            SetTextColor(
                dc,
                if is_active_val {
                    crate::theme::mix(palette.panel_ink, palette.accent, 35)
                } else {
                    palette.panel_ink
                },
            );
            DrawTextW(
                dc,
                wide(value).as_ptr(),
                -1,
                &mut value_rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            DrawTextW(
                dc,
                wide("⌄").as_ptr(),
                -1,
                &mut value_rect,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }
    let text = if drawn && !label { "" } else { text };
    let left_aligned = label
        && !matches!(
            face,
            Face::Tile(..)
        | Face::CenteredAction(_)
        | Face::Vpn(_)
        | Face::Weather(_)
        | Face::PillToggle(..)
        );
    if left_aligned {
        content.left += if drawn { 29 } else { 11 };
        content.right -= 7;
    }
    let align = if left_aligned { DT_LEFT } else { DT_CENTER };
    let format = align | DT_NOPREFIX | DT_END_ELLIPSIS | DT_VCENTER | DT_SINGLELINE;
    let text = wide(text);
    DrawTextW(dc, text.as_ptr(), -1, &mut content, format);
    if translate && item.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS
        && SendMessageW(item.hwndItem, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS as u32 == 0
    {
        let mut cue = r;
        InflateRect(&mut cue, -2, -2);
        DrawFocusRect(dc, &cue);
    }
    RestoreDC(dc, saved);
}
unsafe fn draw_weather_text(dc: HDC, r: RECT, city: &str, temperature: &str, details: &str, ink: u32) {
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, ink);
    let font = cached_font(-13, 600);
    let previous = SelectObject(dc, font);
    let summary = wide(&format!("{temperature}  ·  {details}  ·  {city}"));
    let mut area = RECT {
        left: r.left + 12,
        top: r.top,
        right: r.right - 12,
        bottom: r.bottom,
    };
    DrawTextW(
        dc,
        summary.as_ptr(),
        -1,
        &mut area,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    SelectObject(dc, previous);
}
const MENU_TAG: usize = 0x436f7665;
const MENU_SEP_TAG: usize = MENU_TAG + 100;
const SETTINGS_MENU_TAG: usize = MENU_TAG + 101;
const SETTINGS_SEP_TAG: usize = MENU_TAG + 102;
const BROWSER_MENU_TAG: usize = MENU_TAG + 103;
type MenuIconEntry = (usize, Option<std::rc::Rc<crate::home_page::Bitmap>>);
thread_local! {
    static MENU_ICONS: std::cell::RefCell<Vec<MenuIconEntry>> = const { std::cell::RefCell::new(Vec::new()) };
}
const MENU_GROUPS: [(&str, &[usize]); 8] = [
    ("Bookmarks", &[90, 91, 92, 93, 99]),
    ("History", &[80, 81, 82, 83, 88, 89]),
    ("Zoom", &[44, 45, 46]),
    ("More Tools", &[43, 20, 21, 26, 28, 29, 5, 6, 48, 49]),
    ("Help", &[40, 41, 42, 47]),
    ("Move Tab", &[501, 502, 503]),
    ("Close Multiple Tabs", &[511, 512, 513, 519]),
    ("Bookmarks Toolbar", &[901, 902, 903]),
];

fn themed_menu_item(kind: u32, tag: usize) -> bool {
    kind == ODT_MENU
        && (matches!(
            tag,
            MENU_TAG | MENU_SEP_TAG | SETTINGS_MENU_TAG | SETTINGS_SEP_TAG | BROWSER_MENU_TAG
        ) || (MENU_TAG + 1..=MENU_TAG + MENU_GROUPS.len()).contains(&tag))
}

unsafe fn style_menu_item(menu: HMENU, item: u32, by_position: bool, tag: usize) {
    let info = MENUITEMINFOW {
        cbSize: std::mem::size_of::<MENUITEMINFOW>() as _,
        fMask: MIIM_FTYPE | MIIM_DATA,
        fType: MFT_OWNERDRAW,
        dwItemData: tag,
        ..zeroed()
    };
    SetMenuItemInfoW(menu, item, i32::from(by_position), &info);
}

unsafe fn style_menu_separator(menu: HMENU, position: u32, settings: bool) {
    let info = MENUITEMINFOW {
        cbSize: std::mem::size_of::<MENUITEMINFOW>() as _,
        fMask: MIIM_FTYPE | MIIM_DATA,
        fType: MFT_SEPARATOR | MFT_OWNERDRAW,
        dwItemData: if settings {
            SETTINGS_SEP_TAG
        } else {
            MENU_SEP_TAG
        },
        ..zeroed()
    };
    SetMenuItemInfoW(menu, position, 1, &info);
}

pub unsafe fn measure_menu(l: isize) -> bool {
    let Some(item) = (l as *mut MEASUREITEMSTRUCT).as_mut() else {
        return false;
    };
    if !themed_menu_item(item.CtlType, item.itemData) {
        return false;
    }
    if matches!(item.itemData, MENU_SEP_TAG | SETTINGS_SEP_TAG) {
        item.itemWidth = 0;
        item.itemHeight = 9;
        return true;
    }
    item.itemWidth = match item.itemData {
        SETTINGS_MENU_TAG => 208,
        BROWSER_MENU_TAG => 272,
        _ => 232,
    };
    item.itemHeight = 30;
    true
}
pub unsafe fn draw_menu(item: &DRAWITEMSTRUCT) -> bool {
    if !themed_menu_item(item.CtlType, item.itemData) {
        return false;
    }
    if matches!(item.itemData, MENU_SEP_TAG | SETTINGS_SEP_TAG) {
        let settings = item.itemData == SETTINGS_SEP_TAG;
        let palette = if settings {
            settings_palette()
        } else {
            crate::theme::current()
        };
        let surface = if settings {
            palette.toolbar
        } else {
            crate::theme::mix(palette.panel, palette.panel_ink, 8)
        };
        let divider_color = crate::theme::mix(surface, palette.panel_ink, 16);
        buffered(item.hDC, item.rcItem, |dc| {
            fill(dc, &item.rcItem, surface);
            let y = (item.rcItem.top + item.rcItem.bottom) / 2;
            let left = item.rcItem.left + 10;
            let right = (item.rcItem.right - 10).max(left);
            fill(
                dc,
                &RECT {
                    left,
                    top: y,
                    right,
                    bottom: y + 1,
                },
                divider_color,
            );
        });
        crate::menu_window::repaint_outlines();
        return true;
    }
    let mut label = [0u16; 512];
    let len = if matches!(
        item.itemData,
        MENU_TAG | SETTINGS_MENU_TAG | BROWSER_MENU_TAG
    ) {
        GetMenuStringW(
            item.hwndItem,
            item.itemID,
            label.as_mut_ptr(),
            label.len() as _,
            MF_BYCOMMAND,
        )
    } else {
        let title = wide(MENU_GROUPS[item.itemData - MENU_TAG - 1].0);
        label[..title.len()].copy_from_slice(&title);
        title.len() as i32 - 1
    };
    let selected = item.itemState & ODS_SELECTED != 0;
    let disabled = item.itemState & ODS_DISABLED != 0;
    let settings = item.itemData == SETTINGS_MENU_TAG;
    let palette = if settings { settings_palette() } else { crate::theme::current() };
    let surface = if settings { palette.toolbar } else { crate::theme::mix(palette.panel, palette.panel_ink, 8) };
    let text_ink = if disabled {
        crate::theme::mix(surface, palette.panel_ink, 42)
    } else {
        palette.panel_ink
    };
    let shortcut_ink = if disabled {
        crate::theme::mix(surface, palette.panel_ink, 32)
    } else {
        crate::theme::mix(surface, palette.panel_ink, 58)
    };
    let font = cached_font(-14, 400);
    buffered(item.hDC, item.rcItem, |dc| {
        let saved = SaveDC(dc);
        fill(dc, &item.rcItem, surface);
        if selected && !disabled {
            let hover = crate::theme::mix(surface, palette.panel_ink, 14);
            let inset_x = 5.0;
            let inset_y = 1.0;
            let w = (item.rcItem.right - item.rcItem.left) as f32 - inset_x * 2.0;
            let h = (item.rcItem.bottom - item.rcItem.top) as f32 - inset_y * 2.0;
            if w > 0.0 && h > 0.0 {
                rounded_fill(
                    dc,
                    (
                        item.rcItem.left as f32 + inset_x,
                        item.rcItem.top as f32 + inset_y,
                        w,
                        h,
                    ),
                    Some(10.0),
                    hover,
                    255,
                );
            }
        }
        if font != 0 {
            SelectObject(dc, font);
        }
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, text_ink);
        let mut r = item.rcItem;
        let has_icons = MENU_ICONS.with(|icons| !icons.borrow().is_empty());
        if has_icons && matches!(item.itemData, MENU_TAG | BROWSER_MENU_TAG) {
            let side = ((r.bottom - r.top) - 14).clamp(14, 18);
            let top = (r.top + r.bottom - side) / 2;
            let icon_rect = RECT {
                left: r.left + 12,
                top,
                right: r.left + 12 + side,
                bottom: top + side,
            };
            MENU_ICONS.with(|icons| {
                if let Some((_, entry)) = icons
                    .borrow()
                    .iter()
                    .find(|(id, _)| *id == item.itemID as usize)
                {
                    let painted = entry
                        .as_ref()
                        .is_some_and(|bmp| bmp.paint_bookmark_icon(dc, icon_rect));
                    if !painted {
                        crate::icons::Icon::Globe.paint(dc, icon_rect, text_ink);
                    }
                }
            });
            r.left += 12 + side + 8;
        } else {
            r.left += if settings { 12 } else { 15 };
        }
        r.right -= 14;
        let slice_len = len.max(0) as usize;
        if let Some(tab_pos) = label[..slice_len].iter().position(|&c| c == b'\t' as u16) {
            let right_slice = &label[tab_pos + 1..slice_len];
            let mut right_size: SIZE = zeroed();
            if !right_slice.is_empty() {
                GetTextExtentPoint32W(
                    dc,
                    right_slice.as_ptr(),
                    right_slice.len() as i32,
                    &mut right_size,
                );
            }
            let mut left_rect = r;
            if right_size.cx > 0 {
                left_rect.right = (r.right - right_size.cx - 12).max(left_rect.left);
            }
            DrawTextW(
                dc,
                label.as_ptr(),
                tab_pos as i32,
                &mut left_rect,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            if !right_slice.is_empty() {
                SetTextColor(dc, shortcut_ink);
                let mut right_rect = r;
                DrawTextW(
                    dc,
                    right_slice.as_ptr(),
                    right_slice.len() as i32,
                    &mut right_rect,
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            }
        } else {
            DrawTextW(
                dc,
                label.as_ptr(),
                len,
                &mut r,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        }
        RestoreDC(dc, saved);
    });
    crate::menu_window::repaint_outlines();
    true
}
pub unsafe fn menu(anchor: isize, owner: isize, items: &[(usize, String, bool)]) -> usize {
    anchored_menu(anchor, owner, items, false, false)
}
pub unsafe fn menu_with_icons(
    anchor: isize,
    owner: isize,
    items: &[(usize, String, bool)],
    icons: Vec<MenuIconEntry>,
) -> (usize, bool) {
    crate::folder_menu::show(anchor, owner, items, icons)
}
pub unsafe fn settings_menu(anchor: HWND, owner: HWND, items: &[(usize, String, bool)]) -> usize {
    let mut rect: RECT = zeroed();
    GetWindowRect(anchor, &mut rect);
    popup(owner, anchor, items, false, (rect.right - 7, rect.bottom + 4), TPM_RIGHTALIGN, true, false)
}
pub unsafe fn browser_menu(anchor: isize, owner: isize, items: &[(usize, String, bool)]) -> usize {
    anchored_menu(anchor, owner, items, true, true)
}
unsafe fn anchored_menu(
    anchor: isize,
    owner: isize,
    items: &[(usize, String, bool)],
    grouped: bool,
    wide_menu: bool,
) -> usize {
    let mut rect: RECT = zeroed();
    GetWindowRect(anchor, &mut rect);
    popup(
        owner,
        anchor,
        items,
        grouped,
        (rect.right, rect.bottom),
        TPM_RIGHTALIGN,
        false,
        wide_menu,
    )
}
pub unsafe fn context_menu(
    owner: isize,
    items: &[(usize, String, bool)],
    point: (i32, i32),
) -> usize {
    popup(owner, 0, items, false, point, TPM_RIGHTBUTTON | TPM_LEFTALIGN, false, false)
}
pub unsafe fn grouped_context_menu(
    owner: isize,
    items: &[(usize, String, bool)],
    point: (i32, i32),
) -> usize {
    popup(owner, 0, items, true, point, TPM_RIGHTBUTTON | TPM_LEFTALIGN, false, false)
}
#[allow(clippy::too_many_arguments)]
unsafe fn popup(
    owner: isize,
    anchor: HWND,
    items: &[(usize, String, bool)],
    grouped: bool,
    point: (i32, i32),
    flags: u32,
    settings: bool,
    wide_menu: bool,
) -> usize {
    popup_ex(owner, anchor, items, grouped, point, flags, settings, wide_menu, false).0
}
#[allow(clippy::too_many_arguments)]
unsafe fn popup_ex(
    owner: isize,
    anchor: HWND,
    items: &[(usize, String, bool)],
    grouped: bool,
    point: (i32, i32),
    flags: u32,
    settings: bool,
    wide_menu: bool,
    allow_middle: bool,
) -> (usize, bool) {
    let m = CreatePopupMenu();
    if m == 0 {
        return (0, false);
    }
    let palette = crate::theme::current();
    let color = if settings { settings_palette().toolbar } else { crate::theme::mix(palette.panel, palette.panel_ink, 8) };
    let background = CreateSolidBrush(color);
    let mut fmask = MIM_BACKGROUND;
    let mut cy_max = 0u32;
    if anchor != 0 {
        let mon = MonitorFromPoint(POINT { x: point.0, y: point.1 }, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if mon != 0 && GetMonitorInfoW(mon, &mut mi) != 0 {
            let below = (mi.rcWork.bottom - point.1 - 12).max(260);
            let work_h = (mi.rcWork.bottom - mi.rcWork.top - 16).max(260);
            cy_max = below.min(work_h) as u32;
            fmask |= MIM_MAXHEIGHT;
        }
    }
    let info = MENUINFO {
        cbSize: std::mem::size_of::<MENUINFO>() as _,
        fMask: fmask,
        cyMax: cy_max,
        hbrBack: background,
        ..zeroed()
    };
    SetMenuInfo(m, &info);
    let mut groups = Vec::new();
    if grouped {
        for (index, (_, ids)) in MENU_GROUPS.iter().enumerate() {
            if ids.iter().any(|id| items.iter().any(|i| i.0 == *id)) {
                let sub = CreatePopupMenu();
                if sub != 0 {
                    SetMenuInfo(sub, &info);
                    groups.push((index, ids, sub, false));
                }
            }
        }
    }
    let item_tag = if settings {
        SETTINGS_MENU_TAG
    } else if wide_menu {
        BROWSER_MENU_TAG
    } else {
        MENU_TAG
    };
    for (id, label, enabled) in items {
        let parent = if let Some((index, _, sub, inserted)) =
            groups.iter_mut().find(|(_, ids, _, _)| ids.contains(id))
        {
            if !*inserted {
                let position = GetMenuItemCount(m);
                let title = wide(MENU_GROUPS[*index].0);
                AppendMenuW(m, MF_POPUP, *sub as usize, title.as_ptr());
                style_menu_item(m, position as u32, true, MENU_TAG + *index + 1);
                *inserted = true;
            }
            *sub
        } else {
            m
        };
        if *id == 0 || (label.is_empty() && !*enabled) {
            let position = GetMenuItemCount(parent);
            AppendMenuW(parent, MF_SEPARATOR, 0, ptr::null());
            style_menu_separator(parent, position as u32, settings);
        } else {
            AppendMenuW(
                parent,
                if *enabled { MF_STRING } else { MF_GRAYED },
                *id,
                wide(label).as_ptr(),
            );
            style_menu_item(parent, *id as u32, false, item_tag);
        }
    }
    let menus = std::iter::once(m).chain(groups.iter().filter(|group| group.3).map(|group| group.2)).collect();
    let (result, middle) = crate::menu_window::track_ex(owner, anchor, menus, color, allow_middle, || TrackPopupMenu(
        m, TPM_RETURNCMD | TPM_NOANIMATION | flags, point.0, point.1, 0, owner, ptr::null(),
    ));
    DestroyMenu(m);
    DeleteObject(background);
    (result as usize, middle)
}

#[test]
fn app_icon_resource_id_matches_embedded_icon() {
    assert_eq!(APP_ICON_RESOURCE_ID as usize, 1);
}
