use crate::personalize::Shortcut;
use native_windows_gui as nwg;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn modal(owner: &nwg::Window, win: &nwg::Window, done: &Cell<bool>) {
    unsafe {
        let parent = owner.handle.hwnd().unwrap() as isize;
        let h = win.handle.hwnd().unwrap() as isize;
        windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(parent, 0);
        win.set_visible(true);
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
    let w = window(owner, title, (490, 144))?;
    let mut input = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(&w)
        .position((16, 18))
        .size((448, 30))
        .placeholder_text(Some(hint))
        .text(current)
        .build(&mut input)?;
    let save = button(&w, action, 376, 66)?;
    let cancel = button(&w, "Cancel", 276, 66)?;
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
    modal(owner, &w, &done);
    nwg::unbind_event_handler(&handler);
    Ok(result.take())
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
    let value = result.borrow_mut().take();
    Ok(value)
}
