use crate::personalize::Shortcut;
use native_windows_gui as nwg;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn modal(owner: &nwg::Window, win: &nwg::Window, done: &Cell<bool>) {
    modal_with_entry(owner, win, done, None);
}
fn modal_with_entry(
    owner: &nwg::Window,
    win: &nwg::Window,
    done: &Cell<bool>,
    entry: Option<(isize, isize)>,
) {
    unsafe {
        let parent = owner.handle.hwnd().unwrap() as isize;
        let h = win.handle.hwnd().unwrap() as isize;
        windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(parent, 0);
        win.set_visible(true);
        if let Some((input, _)) = entry {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(input);
        }
        let mut msg: MSG = std::mem::zeroed();
        while !done.get() {
            let r = GetMessageW(&mut msg, 0, 0, 0);
            if r <= 0 {
                if r == 0 {
                    PostQuitMessage(msg.wParam as i32)
                }
                break;
            }
            if msg.message == WM_KEYDOWN && msg.wParam == 27 {
                break;
            }
            if msg.message == WM_KEYDOWN && msg.wParam == 13 {
                if let Some((input, button)) = entry {
                    if msg.hwnd == input {
                        SendMessageW(button, BM_CLICK, 0, 0);
                        continue;
                    }
                }
            }
            if IsDialogMessageW(h, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(parent, 1);
        win.set_visible(false);
        SetForegroundWindow(parent);
    }
}
fn window(
    owner: &nwg::Window,
    title: &str,
    size: (i32, i32),
) -> Result<nwg::Window, nwg::NwgError> {
    let mut w = nwg::Window::default();
    nwg::Window::builder()
        .parent(Some(owner))
        .title(title)
        .size(size)
        .center(true)
        .flags(nwg::WindowFlags::WINDOW)
        .build(&mut w)?;
    Ok(w)
}
fn button(w: &nwg::Window, label: &str, x: i32, y: i32) -> Result<nwg::Button, nwg::NwgError> {
    let mut b = Default::default();
    nwg::Button::builder()
        .parent(w)
        .text(label)
        .size((92, 30))
        .position((x, y))
        .build(&mut b)?;
    Ok(b)
}
pub fn install(
    owner: &nwg::Window,
    name: &str,
    build: &str,
    permissions: &[String],
    appearance: usize,
) -> Result<bool, nwg::NwgError> {
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
        UI::Controls::DRAWITEMSTRUCT,
    };
    let light = appearance == 1;
    let (bg, fg, button_bg): (u32, u32, u32) = if light {
        (0xf7f7f7, 0x202020, 0xe7e7e7)
    } else {
        (0x001a1715, 0x00eeebe9, 0x003a322c)
    };
    const WIDTH: u32 = 480;
    const COLLAPSED_HEIGHT: u32 = 146;
    const DETAILS_HEIGHT: u32 = 105;
    const FOOTER_SPACE: i32 = 30 + 14;
    let w = window(
        owner,
        "Add to Cove",
        (WIDTH as i32, COLLAPSED_HEIGHT as i32),
    )?;
    // The builder sizes the outer frame; the controls use client-area coordinates.
    w.set_size(WIDTH, COLLAPSED_HEIGHT);
    let footer_y = w.size().1 as i32 - FOOTER_SPACE;
    let mut question = nwg::Label::default();
    nwg::Label::builder()
        .parent(&w)
        .position((18, 15))
        .size((444, 45))
        .text(&format!("Add {name} to Cove web tabs?\r\n{build}"))
        .build(&mut question)?;
    let mut details = nwg::TextBox::default();
    nwg::TextBox::builder()
        .readonly(true)
        .flags(
            nwg::TextBoxFlags::VISIBLE | nwg::TextBoxFlags::VSCROLL | nwg::TextBoxFlags::TAB_STOP,
        )
        .parent(&w)
        .position((18, 61))
        .size((444, 97))
        .text(&permissions.join("\r\n"))
        .build(&mut details)?;
    details.set_visible(false);
    let cancel = button(&w, "Cancel", 367, footer_y)?;
    let primary = button(&w, "Add to Cove", 226, footer_y)?;
    primary.set_size(130, 30);
    let more = button(&w, "Permissions", 18, 62)?;
    more.set_visible(!permissions.is_empty());
    let colors = unsafe { CreateSolidBrush(bg) };
    more.set_size(134, 30);
    let height = Cell::new(false);
    let result = Cell::new(false);
    let done = Cell::new(false);
    let h = w.handle.hwnd().unwrap() as isize;
    unsafe {
        let dark = (!light) as i32;
        DwmSetWindowAttribute(h, 20, &dark as *const _ as _, 4);
        for b in [&cancel, &primary, &more] {
            SendMessageW(
                b.handle.hwnd().unwrap() as _,
                BM_SETSTYLE,
                BS_OWNERDRAW as _,
                1,
            );
        }
    }
    let primary_hwnd = primary.handle.hwnd().unwrap() as isize;
    let paint = nwg::bind_raw_event_handler(&w.handle, 0x10008, move |hwnd, msg, wp, lp| unsafe {
        match msg {
            WM_ERASEBKGND => {
                let mut r = std::mem::zeroed();
                GetClientRect(hwnd as _, &mut r);
                FillRect(wp as _, &r, colors);
                Some(1)
            }
            WM_CTLCOLORSTATIC => {
                SetTextColor(wp as _, fg);
                SetBkColor(wp as _, bg);
                Some(colors)
            }
            WM_DRAWITEM if lp != 0 => {
                let item = &*(lp as *const DRAWITEMSTRUCT);
                let dc = item.hDC;
                let saved = SaveDC(dc);
                FillRect(dc, &item.rcItem, colors);
                let is_primary = item.hwndItem == primary_hwnd;
                let shade = CreateSolidBrush(if is_primary {
                    if item.itemState & 1 != 0 {
                        0x00cc9c32
                    } else {
                        crate::chrome::CYAN
                    }
                } else if item.itemState & 1 != 0 {
                    if light {
                        0xd7d7d7
                    } else {
                        0x004c4139
                    }
                } else {
                    button_bg
                });
                SelectObject(dc, shade);
                SelectObject(dc, GetStockObject(NULL_PEN));
                let mut r: RECT = item.rcItem;
                RoundRect(dc, r.left, r.top, r.right, r.bottom, 10, 10);
                let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0);
                if font != 0 {
                    SelectObject(dc, font);
                }
                SetBkMode(dc, TRANSPARENT as _);
                SetTextColor(dc, if is_primary { 0x0020190f } else { fg });
                let mut label = [0u16; 80];
                let n = GetWindowTextW(item.hwndItem, label.as_mut_ptr(), 80);
                DrawTextW(
                    dc,
                    label.as_ptr(),
                    n,
                    &mut r,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                if item.itemState & 16 != 0 {
                    InflateRect(&mut r, -4, -4);
                    DrawFocusRect(dc, &r);
                }
                RestoreDC(dc, saved);
                DeleteObject(shade);
                Some(1)
            }
            _ => None,
        }
    })?;
    let result = Rc::new(result);
    let done = Rc::new(done);
    let outcome = result.clone();
    let finished = done.clone();
    let w = Rc::new(w);
    let dialog = Rc::clone(&w);
    let events = nwg::full_bind_event_handler(&w.handle, move |ev, _, id| {
        if ev == nwg::Event::OnWindowClose || (ev == nwg::Event::OnButtonClick && id == cancel) {
            finished.set(true)
        } else if ev == nwg::Event::OnButtonClick && id == primary {
            outcome.set(true);
            finished.set(true)
        } else if ev == nwg::Event::OnButtonClick && id == more {
            let open = !height.get();
            height.set(open);
            dialog.set_size(
                WIDTH,
                COLLAPSED_HEIGHT + if open { DETAILS_HEIGHT } else { 0 },
            );
            let footer_y = dialog.size().1 as i32 - FOOTER_SPACE;
            details.set_position(18, 99);
            details.set_visible(open);
            for b in [&primary, &cancel] {
                let (x, _) = b.position();
                b.set_position(x, footer_y);
            }
            more.set_text(if open {
                "Hide permissions"
            } else {
                "Permissions"
            });
        }
    });
    modal(owner, &w, &done);
    nwg::unbind_event_handler(&events);
    let _ = nwg::unbind_raw_event_handler(&paint);
    drop(question);
    unsafe {
        DeleteObject(colors);
    }
    Ok(result.get())
}
pub fn shortcut(
    owner: &nwg::Window,
    old: Option<&Shortcut>,
) -> Result<Option<Shortcut>, nwg::NwgError> {
    let w = window(owner, "Edit shortcut", (420, 186))?;
    let mut name = nwg::TextInput::default();
    let mut url = nwg::TextInput::default();
    let mut labels = Vec::new();
    for (i, (caption, field, value)) in [
        (
            "Title",
            &mut name,
            old.map(|s| s.name.as_str()).unwrap_or(""),
        ),
        (
            "Address",
            &mut url,
            old.map(|s| s.url.as_str()).unwrap_or(""),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 8 + i as i32 * 54;
        let mut label = nwg::Label::default();
        nwg::Label::builder()
            .parent(&w)
            .position((16, y))
            .size((380, 20))
            .text(caption)
            .build(&mut label)?;
        labels.push(label);
        nwg::TextInput::builder()
            .parent(&w)
            .position((16, y + 20))
            .size((385, 26))
            .text(value)
            .build(field)?;
    }
    let ok = button(&w, "Save", 308, 138)?;
    let cancel = button(&w, "Cancel", 208, 138)?;
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let d = done.clone();
    let r = result.clone();
    let h = nwg::full_bind_event_handler(&w.handle, move |ev, _, c| match ev {
        nwg::Event::OnWindowClose => d.set(true),
        nwg::Event::OnButtonClick if c == cancel => d.set(true),
        nwg::Event::OnButtonClick if c == ok => match cove_native::destination(&url.text(), None) {
            Ok(u) => {
                let n = name.text();
                *r.borrow_mut() = Some(Shortcut {
                    name: if n.trim().is_empty() {
                        u.host_str().unwrap_or("").to_owned()
                    } else {
                        n.trim().chars().take(100).collect()
                    },
                    url: u.to_string(),
                });
                d.set(true)
            }
            Err(e) => {
                nwg::error_message("Shortcut", e);
            }
        },
        _ => {}
    });
    modal(owner, &w, &done);
    nwg::unbind_event_handler(&h);
    let value = result.borrow_mut().take();
    Ok(value)
}
pub fn homepage(owner: &nwg::Window, current: &str) -> Result<Option<url::Url>, nwg::NwgError> {
    text_entry(owner, "Homepage URL", "https://", current, "Save", |text| {
        crate::url_drop::parse(text).ok_or("Enter a valid HTTPS URL.")
    })
}
pub fn text_entry<T: 'static>(
    owner: &nwg::Window,
    title: &str,
    hint: &str,
    current: &str,
    action: &str,
    validate: impl Fn(&str) -> Result<T, &'static str> + 'static,
) -> Result<Option<T>, nwg::NwgError> {
    text_entry_impl(owner, title, hint, current, action, false, validate)
}
pub fn theme_search(owner: &nwg::Window) -> Result<Option<String>, nwg::NwgError> {
    text_entry_impl(
        owner,
        "Search Firefox themes",
        "Search themes",
        "",
        "Search",
        true,
        |text| Ok(text.chars().take(100).collect()),
    )
}
fn text_entry_impl<T: 'static>(
    owner: &nwg::Window,
    title: &str,
    hint: &str,
    current: &str,
    action: &str,
    themed: bool,
    validate: impl Fn(&str) -> Result<T, &'static str> + 'static,
) -> Result<Option<T>, nwg::NwgError> {
    let w = window(owner, title, (490, 144))?;
    let mut input = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(&w)
        .position((16, if themed { 48 } else { 18 }))
        .size((458, 30))
        .placeholder_text(Some(hint))
        .text(current)
        .build(&mut input)?;
    let make_button = |label, x| {
        if !themed {
            return button(&w, label, x, 66);
        }
        let b = crate::chrome::button(&w, label)?;
        b.set_position(x, 96);
        b.set_size(98, 32);
        Ok(b)
    };
    let save = make_button(action, 376)?;
    let cancel = make_button("Cancel", 267)?;
    let controls = (
        input.handle.hwnd().unwrap() as isize,
        save.handle.hwnd().unwrap() as isize,
    );
    let paint = if themed {
        Some(style_text_dialog(&w, &input, controls.1, title, action)?)
    } else {
        None
    };
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let finished = done.clone();
    let output = result.clone();
    let handler = nwg::full_bind_event_handler(&w.handle, move |event, _, control| match event {
        nwg::Event::OnWindowClose => finished.set(true),
        nwg::Event::OnButtonClick if control == cancel => finished.set(true),
        nwg::Event::OnButtonClick if control == save => match validate(input.text().trim()) {
            Ok(value) => {
                output.replace(Some(value));
                finished.set(true);
            }
            Err(message) => {
                nwg::error_message("Invalid entry", message);
            }
        },
        _ => {}
    });
    modal_with_entry(owner, &w, &done, Some(controls));
    nwg::unbind_event_handler(&handler);
    if let Some(paint) = paint {
        let _ = nwg::unbind_raw_event_handler(&paint);
    }
    Ok(result.take())
}
fn style_text_dialog(
    window: &nwg::Window,
    input: &nwg::TextInput,
    primary: isize,
    title: &str,
    action: &str,
) -> Result<nwg::RawEventHandler, nwg::NwgError> {
    use crate::{chrome, theme};
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
        UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED},
    };
    chrome::style_window(window, input);
    let title = chrome::wide(title);
    let submit = chrome::wide(action);
    let cancel = chrome::wide("Cancel");
    let handle = window.handle.hwnd().unwrap() as isize;
    let on = 1i32;
    unsafe {
        let _ = DwmSetWindowAttribute(handle, 2, (&on as *const i32).cast(), 4);
    }
    let painter =
        nwg::bind_raw_event_handler(&window.handle, 0x10010, move |raw, msg, w, l| unsafe {
            let hwnd = raw as isize;
            let palette = theme::current();
            match msg {
                WM_NCCALCSIZE | WM_NCPAINT => Some(0),
                WM_NCACTIVATE => Some(DefWindowProcW(hwnd, msg, w, -1)),
                WM_ERASEBKGND => Some(1),
                WM_CTLCOLORDLG | WM_CTLCOLOREDIT => Some(crate::paint_edit(w as isize)),
                WM_PAINT | WM_PRINTCLIENT => {
                    let mut rect: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rect);
                    let mut paint = std::mem::zeroed();
                    let dc = if msg == WM_PAINT {
                        BeginPaint(hwnd, &mut paint)
                    } else {
                        w as _
                    };
                    chrome::fill(dc, &rect, palette.panel);
                    let mut heading = RECT {
                        left: 16,
                        top: 9,
                        right: rect.right - 16,
                        bottom: 40,
                    };
                    let font = CreateFontW(
                        -20,
                        0,
                        0,
                        0,
                        600,
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        5,
                        0,
                        chrome::wide("Segoe UI").as_ptr(),
                    );
                    let old = SelectObject(dc, font);
                    SetBkMode(dc, TRANSPARENT as i32);
                    SetTextColor(dc, palette.panel_ink);
                    DrawTextW(
                        dc,
                        title.as_ptr(),
                        -1,
                        &mut heading,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    SelectObject(dc, old);
                    DeleteObject(font);
                    if msg == WM_PAINT {
                        EndPaint(hwnd, &paint);
                    }
                    Some(0)
                }
                WM_DRAWITEM if l != 0 => {
                    let item = &*(l as *const DRAWITEMSTRUCT);
                    let primary = item.hwndItem == primary;
                    let mut rect = item.rcItem;
                    let dc = item.hDC;
                    let mut point: POINT = std::mem::zeroed();
                    GetCursorPos(&mut point);
                    ScreenToClient(item.hwndItem, &mut point);
                    let hover = PtInRect(&rect, point) != 0 || item.itemState & ODS_FOCUS != 0;
                    let pressed = item.itemState & ODS_SELECTED != 0;
                    let strength = if pressed {
                        34
                    } else if hover {
                        24
                    } else {
                        12
                    };
                    let base = if primary {
                        palette.accent
                    } else {
                        palette.panel
                    };
                    let ink = if primary {
                        let light = (base & 255) * 3 + ((base >> 8) & 255) * 6 + (base >> 16);
                        if light >= 1450 {
                            0x00141414
                        } else {
                            0x00ffffff
                        }
                    } else {
                        palette.panel_ink
                    };
                    let saved = SaveDC(dc);
                    chrome::fill(dc, &rect, palette.panel);
                    let surface =
                        theme::mix(base, if primary { palette.panel } else { ink }, strength);
                    chrome::capsule(
                        dc,
                        rect.left,
                        rect.top + 1,
                        rect.right - rect.left,
                        rect.bottom - rect.top - 2,
                        surface,
                    );
                    SetBkMode(dc, TRANSPARENT as i32);
                    SetTextColor(dc, ink);
                    let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0);
                    if font != 0 {
                        SelectObject(dc, font);
                    }
                    let text = if primary { &submit } else { &cancel };
                    DrawTextW(
                        dc,
                        text.as_ptr(),
                        -1,
                        &mut rect,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    RestoreDC(dc, saved);
                    Some(1)
                }
                _ => None,
            }
        })?;
    unsafe {
        SetWindowPos(
            handle,
            0,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER,
        );
    }
    Ok(painter)
}
pub fn library(
    owner: &nwg::Window,
    title: &str,
    items: Vec<(String, String)>,
) -> Result<Option<String>, nwg::NwgError> {
    choose(owner, title, items, "Open")
}
pub fn choose(
    owner: &nwg::Window,
    title: &str,
    items: Vec<(String, String)>,
    action: &str,
) -> Result<Option<String>, nwg::NwgError> {
    let w = window(owner, title, (700, 460))?;
    w.set_size(700, 460);
    let mut search = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(&w)
        .position((16, 16))
        .size((666, 30))
        .placeholder_text(Some(if action == "Select" {
            "Filter these results"
        } else {
            "Search"
        }))
        .build(&mut search)?;
    crate::chrome::style_edit(&search, 9);
    let search_handle = search.handle.hwnd().unwrap() as isize;
    let paint_search = nwg::bind_raw_event_handler(&w.handle, 0x10011, move |_, msg, w, l| {
        (msg == WM_CTLCOLOREDIT && l == search_handle)
            .then(|| unsafe { crate::paint_edit(w as isize) })
    })?;
    let mut list = nwg::ListBox::<String>::default();
    nwg::ListBox::builder()
        .parent(&w)
        .position((16, 55))
        .size((666, 344))
        .collection(items.iter().map(|(label, _)| label.clone()).collect())
        .build(&mut list)?;
    let open = button(&w, action, 590, 411)?;
    let cancel = button(&w, "Close", 490, 411)?;
    let indices = RefCell::new((0..items.len()).collect::<Vec<_>>());
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let d = done.clone();
    let r = result.clone();
    let h = nwg::full_bind_event_handler(&w.handle, move |ev, _, c| match ev {
        nwg::Event::OnTextInput if c == search => {
            let term = search.text().to_lowercase();
            let ix: Vec<_> = items
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    item.0.to_lowercase().contains(&term) || item.1.to_lowercase().contains(&term)
                })
                .map(|(i, _)| i)
                .collect();
            list.set_collection(ix.iter().map(|i| items[*i].0.clone()).collect());
            indices.replace(ix);
        }
        nwg::Event::OnWindowClose => d.set(true),
        nwg::Event::OnButtonClick if c == cancel => d.set(true),
        nwg::Event::OnButtonClick | nwg::Event::OnListBoxDoubleClick if c == open || c == list => {
            if let Some(i) = list.selection() {
                *r.borrow_mut() = Some(items[indices.borrow()[i]].1.clone());
                d.set(true)
            }
        }
        _ => {}
    });
    modal(owner, &w, &done);
    nwg::unbind_event_handler(&h);
    let _ = nwg::unbind_raw_event_handler(&paint_search);
    let value = result.borrow_mut().take();
    Ok(value)
}
