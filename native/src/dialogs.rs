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
