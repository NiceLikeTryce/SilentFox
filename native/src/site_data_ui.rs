use crate::{chrome, cookies::CookieRecord, dialogs, history, theme};
use native_windows_gui as nwg;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    mem::zeroed,
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
    UI::{
        Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED, ODT_BUTTON, ODT_LISTBOX},
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Debug)]
pub struct SiteSummary {
    pub site: String,
    pub cookies: usize,
    pub visits: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct ClearOnCloseConfig {
    pub enabled: bool,
    pub history: bool,
    pub cookies: bool,
    pub cache: bool,
    pub downloads: bool,
}

#[derive(Clone, Debug)]
pub enum ManageAction {
    Done,
    OpenClearAll,
}

pub fn summarize_sites(
    cookies: &[CookieRecord],
    visit_counts: &BTreeMap<String, usize>,
) -> Vec<SiteSummary> {
    let mut map: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for c in cookies {
        let site = history::normalize_site(&c.domain);
        if !site.is_empty() {
            map.entry(site).or_insert((0, 0)).0 += 1;
        }
    }
    for (site, &count) in visit_counts {
        if !site.is_empty() && count > 0 {
            map.entry(site.clone()).or_insert((0, 0)).1 += count;
        }
    }
    let mut list: Vec<SiteSummary> = map
        .into_iter()
        .map(|(site, (cookies, visits))| SiteSummary {
            site,
            cookies,
            visits,
        })
        .collect();
    list.sort_by(|a, b| {
        (b.cookies + b.visits)
            .cmp(&(a.cookies + a.visits))
            .then_with(|| a.site.cmp(&b.site))
    });
    list
}

fn site_meta_label(item: &SiteSummary) -> String {
    match (item.cookies, item.visits) {
        (0, v) => format!("{v} {}", if v == 1 { "visit" } else { "visits" }),
        (c, 0) => format!("{c} {}", if c == 1 { "cookie" } else { "cookies" }),
        (c, v) => format!(
            "{c} {} · {v} {}",
            if c == 1 { "cookie" } else { "cookies" },
            if v == 1 { "visit" } else { "visits" }
        ),
    }
}

/// Minimalist Firefox-style "Manage Cookies & Site Data" dialog with per-site clearing
/// of Cookies, Cache & site storage, and Browsing history, plus individual cookie inspection.
pub fn manage_sites<FLoad, FClearSite, FListCookies, FDeleteCookie>(
    owner: &nwg::Window,
    load_sites: FLoad,
    clear_site: FClearSite,
    list_site_cookies: FListCookies,
    delete_cookie: FDeleteCookie,
) -> Result<ManageAction, nwg::NwgError>
where
    FLoad: Fn() -> Vec<SiteSummary> + 'static,
    FClearSite: Fn(&str, bool, bool, bool) -> Result<String, String> + 'static,
    FListCookies: Fn(&str) -> Vec<CookieRecord> + 'static,
    FDeleteCookie: Fn(&CookieRecord) -> Result<(), String> + 'static,
{
    const WIDTH: u32 = 590;
    const HEIGHT: u32 = 536;
    const MARGIN: i32 = 20;
    const ROW_HEIGHT: i32 = 38;
    const LIST_TOP: i32 = 84;
    const LIST_H: i32 = 286;
    const CHIP_TOP: i32 = 398;
    const CHIP_H: i32 = 32;

    let w = dialogs::window(owner, "Manage Cookies & Site Data", (WIDTH as i32, HEIGHT as i32))?;
    w.set_size(WIDTH, HEIGHT);
    dialogs::round_window(&w);
    dialogs::outline_window(&w);
    let (client_w, client_h) = w.size();
    let content_w = (client_w as i32 - MARGIN * 2).max(260);
    let footer_y = (client_h as i32 - 48).max(456);

    let clip = chrome::SearchClip::new(&w, true)?;
    let mut search = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(clip.handle())
        .placeholder_text(Some("Search websites (e.g. youtube.com)"))
        .build(&mut search)?;
    chrome::style_edit(&search, 9);
    clip.place(
        &search,
        RECT {
            left: MARGIN,
            top: 40,
            right: client_w as i32 - MARGIN,
            bottom: 72,
        },
    );

    let initial_sites = load_sites();
    let sites = Rc::new(RefCell::new(initial_sites));
    let filtered = Rc::new(RefCell::new((0..sites.borrow().len()).collect::<Vec<_>>()));

    let mut list = nwg::ListBox::<String>::default();
    nwg::ListBox::builder()
        .parent(&w)
        .position((MARGIN + 6, LIST_TOP + 6))
        .size((content_w - 12, LIST_H - 12))
        .flags(dialogs::owner_draw_listbox_flags())
        .collection(sites.borrow().iter().map(|s| s.site.clone()).collect())
        .build(&mut list)?;
    let list_hwnd = list.handle.hwnd().unwrap() as isize;
    let init_pal = theme::current();
    let list_bg = theme::mix(init_pal.panel, init_pal.panel_ink, 4);
    unsafe {
        dialogs::install_modern_list(list_hwnd, ROW_HEIGHT, list_bg);
    }

    // Minimalist toggle chips: Cookies | Cache & storage | History
    const CHIPS: [&str; 3] = ["Cookies", "Cache & storage", "Browsing history"];
    let chip_w = ((content_w - 16) / 3).max(90) as u32;
    let mut chip_btns = Vec::with_capacity(3);
    let mut chip_hwnds = [0isize; 3];
    for (i, label) in CHIPS.iter().enumerate() {
        let btn = chrome::shortcut_button(&w, label)?;
        btn.set_position(MARGIN + i as i32 * (chip_w as i32 + 8), CHIP_TOP);
        btn.set_size(chip_w, CHIP_H as u32);
        let h = btn.handle.hwnd().unwrap() as isize;
        unsafe {
            dialogs::mark_custom_button(h);
        }
        chip_hwnds[i] = h;
        chip_btns.push(btn);
    }

    let inspect_btn = dialogs::button(&w, "Inspect cookies", MARGIN, footer_y)?;
    inspect_btn.set_size(124, 32);
    let clear_all_btn = dialogs::button(&w, "Clear all sites...", MARGIN + 132, footer_y)?;
    clear_all_btn.set_size(122, 32);
    let close_btn = dialogs::button(&w, "Close", client_w as i32 - MARGIN - 226, footer_y)?;
    close_btn.set_size(76, 32);
    let clear_site_btn =
        dialogs::button(&w, "Clear selected site", client_w as i32 - MARGIN - 142, footer_y)?;
    clear_site_btn.set_size(142, 32);

    let primary = clear_site_btn.handle.hwnd().unwrap() as isize;
    let win_hwnd = w.handle.hwnd().unwrap() as isize;
    let inspect_hwnd = inspect_btn.handle.hwnd().unwrap() as isize;

    let toggles = Rc::new(Cell::new([true, true, true]));
    let status_text = Rc::new(RefCell::new(String::new()));
    let done = Rc::new(Cell::new(false));
    let outcome = Rc::new(RefCell::new(ManageAction::Done));

    if !sites.borrow().is_empty() {
        list.set_selection(Some(0));
    } else {
        clear_site_btn.set_enabled(false);
        inspect_btn.set_enabled(false);
    }

    let paint_sites = sites.clone();
    let paint_filtered = filtered.clone();
    let paint_toggles = toggles.clone();
    let paint_status = status_text.clone();
    let paint_handler =
        nwg::bind_raw_event_handler(&w.handle, 0x10131, move |raw, message, _, l| unsafe {
            let hwnd = raw as isize;
            let palette = theme::current();
            let card_bg = theme::mix(palette.panel, palette.panel_ink, 4);
            let card_border = theme::mix(palette.panel, palette.panel_ink, 14);
            let muted = theme::mix(palette.panel, palette.panel_ink, 60);
            match message {
                WM_PAINT => {
                    let mut ps: PAINTSTRUCT = zeroed();
                    let dc = BeginPaint(hwnd, &mut ps);
                    if dc != 0 {
                        let mut client: RECT = zeroed();
                        GetClientRect(hwnd, &mut client);
                        let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
                        let px = |v: i32| (v as f32 * scale).round() as i32;
                        chrome::buffered(dc, ps.rcPaint, |buffer| {
                            chrome::fill(buffer, &client, palette.panel);
                            SetBkMode(buffer, TRANSPARENT as i32);
                            let sub_font = chrome::cached_font(-(13.0 * scale).round() as i32, 400);
                            let old = SelectObject(buffer, sub_font);
                            SetTextColor(buffer, muted);
                            let mut sub_r = RECT {
                                left: px(MARGIN),
                                top: px(11),
                                right: client.right - px(MARGIN),
                                bottom: px(34),
                            };
                            DrawTextW(
                                buffer,
                                chrome::wide(
                                    "Pick a website to clear only its cookies, cache, or history.",
                                )
                                .as_ptr(),
                                -1,
                                &mut sub_r,
                                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                            );

                            // List container card
                            let card = (
                                px(MARGIN) as f32,
                                px(LIST_TOP) as f32,
                                (client.right - px(MARGIN * 2)) as f32,
                                px(LIST_H) as f32,
                            );
                            chrome::rounded_fill(buffer, card, Some(18.0 * scale), card_bg, 255);
                            chrome::rounded_stroke(
                                buffer,
                                card,
                                18.0 * scale,
                                (1.0 * scale).max(1.0),
                                card_border,
                                255,
                            );

                            // Section label above chips
                            let lbl_font =
                                chrome::cached_font(-(12.5 * scale).round() as i32, 600);
                            SelectObject(buffer, lbl_font);
                            SetTextColor(buffer, muted);
                            let mut lbl_r = RECT {
                                left: px(MARGIN),
                                top: px(LIST_TOP + LIST_H + 8),
                                right: client.right - px(MARGIN),
                                bottom: px(CHIP_TOP - 2),
                            };
                            DrawTextW(
                                buffer,
                                chrome::wide("What to clear for the selected site:").as_ptr(),
                                -1,
                                &mut lbl_r,
                                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                            );

                            // Subtle status feedback line
                            let msg = paint_status.borrow().clone();
                            if !msg.is_empty() {
                                SelectObject(buffer, sub_font);
                                SetTextColor(buffer, theme::mix(palette.panel_ink, palette.accent, 38));
                                let mut msg_r = RECT {
                                    left: px(MARGIN),
                                    top: px(CHIP_TOP + CHIP_H + 6),
                                    right: client.right - px(MARGIN),
                                    bottom: px(footer_y - 12),
                                };
                                DrawTextW(
                                    buffer,
                                    chrome::wide(&msg).as_ptr(),
                                    -1,
                                    &mut msg_r,
                                    DT_LEFT
                                        | DT_VCENTER
                                        | DT_SINGLELINE
                                        | DT_NOPREFIX
                                        | DT_END_ELLIPSIS,
                                );
                            }
                            SelectObject(buffer, old);

                            let divider_y = px(footer_y - 10);
                            chrome::fill(
                                buffer,
                                &RECT {
                                    left: px(MARGIN),
                                    top: divider_y,
                                    right: client.right - px(MARGIN),
                                    bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                                },
                                theme::mix(palette.panel, palette.panel_ink, 12),
                            );
                        });
                        EndPaint(hwnd, &ps);
                    }
                    Some(0)
                }
                WM_DRAWITEM if l != 0 => {
                    let item = &*(l as *const DRAWITEMSTRUCT);
                    if item.CtlType == ODT_BUTTON {
                        if let Some(idx) = chip_hwnds.iter().position(|&h| h == item.hwndItem) {
                            let rect = item.rcItem;
                            let checked = paint_toggles.get()[idx];
                            let mut pt: POINT = zeroed();
                            GetCursorPos(&mut pt);
                            ScreenToClient(item.hwndItem, &mut pt);
                            let hover = PtInRect(&rect, pt) != 0 || item.itemState & ODS_FOCUS != 0;
                            let pressed = item.itemState & ODS_SELECTED != 0;
                            let scale = ((rect.bottom - rect.top) as f32 / CHIP_H as f32).max(0.75);
                            chrome::buffered(item.hDC, rect, |dc| {
                                chrome::fill(dc, &rect, palette.panel);
                                let base = if pressed {
                                    theme::mix(palette.panel, palette.panel_ink, 14)
                                } else if hover {
                                    theme::mix(palette.panel, palette.panel_ink, 10)
                                } else {
                                    theme::mix(palette.panel, palette.panel_ink, 5)
                                };
                                let fill = if checked {
                                    theme::mix(base, palette.accent, 14)
                                } else {
                                    base
                                };
                                let border = if checked {
                                    theme::mix(palette.panel, palette.accent, 60)
                                } else {
                                    theme::mix(palette.panel, palette.panel_ink, 16)
                                };
                                let pill = (
                                    rect.left as f32,
                                    rect.top as f32,
                                    (rect.right - rect.left) as f32,
                                    (rect.bottom - rect.top) as f32,
                                );
                                chrome::rounded_fill(dc, pill, Some(14.0 * scale), fill, 255);
                                chrome::rounded_stroke(
                                    dc,
                                    pill,
                                    14.0 * scale,
                                    (1.0 * scale).max(1.0),
                                    border,
                                    255,
                                );
                                let bsz = 15.0 * scale;
                                let bx = pill.0 + 10.0 * scale;
                                let by = pill.1 + (pill.3 - bsz) * 0.5;
                                if checked {
                                    chrome::rounded_fill(
                                        dc,
                                        (bx, by, bsz, bsz),
                                        Some(7.0 * scale),
                                        palette.accent,
                                        255,
                                    );
                                    let lum = (palette.accent & 255) * 3
                                        + ((palette.accent >> 8) & 255) * 6
                                        + (palette.accent >> 16);
                                    let ink = if lum >= 1450 { 0x00141414 } else { 0x00ffffff };
                                    chrome::draw_checkmark(dc, (bx, by, bsz), ink);
                                } else {
                                    chrome::rounded_stroke(
                                        dc,
                                        (bx, by, bsz, bsz),
                                        7.0 * scale,
                                        (1.2 * scale).max(1.0),
                                        theme::mix(palette.panel, palette.panel_ink, 45),
                                        255,
                                    );
                                }
                                SetBkMode(dc, TRANSPARENT as i32);
                                let font =
                                    chrome::cached_font(-(12.5 * scale).round() as i32, if checked { 600 } else { 400 });
                                let old = SelectObject(dc, font);
                                SetTextColor(dc, palette.panel_ink);
                                let mut tr = RECT {
                                    left: (bx + bsz + 7.0 * scale).round() as i32,
                                    top: rect.top,
                                    right: rect.right - (8.0 * scale).round() as i32,
                                    bottom: rect.bottom,
                                };
                                DrawTextW(
                                    dc,
                                    chrome::wide(CHIPS[idx]).as_ptr(),
                                    -1,
                                    &mut tr,
                                    DT_LEFT
                                        | DT_VCENTER
                                        | DT_SINGLELINE
                                        | DT_NOPREFIX
                                        | DT_END_ELLIPSIS,
                                );
                                SelectObject(dc, old);
                            });
                            return Some(1);
                        }
                    }
                    if item.CtlType == ODT_LISTBOX && item.hwndItem == list_hwnd {
                        if item.itemID == u32::MAX {
                            return Some(1);
                        }
                        let rect = item.rcItem;
                        let pos = item.itemID as usize;
                        let selected = item.itemState & ODS_SELECTED != 0;
                        let hovered = dialogs::list_hovered_index(list_hwnd) == Some(pos);
                        let scale =
                            ((rect.bottom - rect.top) as f32 / ROW_HEIGHT as f32).max(0.75);
                        let entry = paint_filtered
                            .borrow()
                            .get(pos)
                            .and_then(|&idx| paint_sites.borrow().get(idx).cloned());
                        chrome::buffered(item.hDC, rect, |dc| {
                            chrome::fill(dc, &rect, card_bg);
                            let px_pad = (4.0 * scale).round();
                            let py_pad = (3.0 * scale).round();
                            let pill = (
                                rect.left as f32 + px_pad,
                                rect.top as f32 + py_pad,
                                ((rect.right - rect.left) as f32 - px_pad * 2.).max(1.),
                                ((rect.bottom - rect.top) as f32 - py_pad * 2.).max(1.),
                            );
                            if selected {
                                chrome::rounded_fill(
                                    dc,
                                    pill,
                                    Some(13.0 * scale),
                                    theme::mix(card_bg, palette.accent, 18),
                                    255,
                                );
                                chrome::rounded_stroke(
                                    dc,
                                    pill,
                                    13.0 * scale,
                                    (1.0 * scale).max(1.0),
                                    theme::mix(card_bg, palette.accent, 52),
                                    255,
                                );
                            } else if hovered {
                                chrome::rounded_fill(
                                    dc,
                                    pill,
                                    Some(13.0 * scale),
                                    theme::mix(card_bg, palette.panel_ink, 8),
                                    255,
                                );
                            }
                            if let Some(entry) = entry {
                                SetBkMode(dc, TRANSPARENT as i32);
                                let meta = site_meta_label(&entry);
                                let meta_w = (168.0 * scale).round() as i32;
                                let name_font = chrome::cached_font(
                                    -(13.5 * scale).round() as i32,
                                    if selected { 600 } else { 500 },
                                );
                                let old = SelectObject(dc, name_font);
                                SetTextColor(dc, palette.panel_ink);
                                let mut left_r = RECT {
                                    left: rect.left + (14.0 * scale).round() as i32,
                                    top: rect.top,
                                    right: (rect.right - meta_w - (14.0 * scale).round() as i32)
                                        .max(rect.left + 80),
                                    bottom: rect.bottom,
                                };
                                DrawTextW(
                                    dc,
                                    chrome::wide(&entry.site).as_ptr(),
                                    -1,
                                    &mut left_r,
                                    DT_LEFT
                                        | DT_VCENTER
                                        | DT_SINGLELINE
                                        | DT_NOPREFIX
                                        | DT_END_ELLIPSIS,
                                );
                                let meta_font =
                                    chrome::cached_font(-(12.0 * scale).round() as i32, 400);
                                SelectObject(dc, meta_font);
                                SetTextColor(dc, muted);
                                let mut right_r = RECT {
                                    left: left_r.right + 4,
                                    top: rect.top,
                                    right: rect.right - (14.0 * scale).round() as i32,
                                    bottom: rect.bottom,
                                };
                                DrawTextW(
                                    dc,
                                    chrome::wide(&meta).as_ptr(),
                                    -1,
                                    &mut right_r,
                                    DT_RIGHT
                                        | DT_VCENTER
                                        | DT_SINGLELINE
                                        | DT_NOPREFIX
                                        | DT_END_ELLIPSIS,
                                );
                                SelectObject(dc, old);
                            }
                        });
                        return Some(1);
                    }
                    None
                }
                _ => None,
            }
        })?;

    let w_ref = Rc::new(w);
    let w_for_ev = w_ref.clone();
    let sites_ev = sites.clone();
    let filtered_ev = filtered.clone();
    let toggles_ev = toggles.clone();
    let status_ev = status_text.clone();
    let done_ev = done.clone();
    let out_ev = outcome.clone();
    let delete_cookie_rc = Rc::new(delete_cookie);
    let list_cookies_rc = Rc::new(list_site_cookies);

    let handler = nwg::full_bind_event_handler(&w_ref.handle, move |ev, _, control| {
        let repaint = |h: isize| unsafe {
            InvalidateRect(h, std::ptr::null(), 0);
        };
        let selected_site = |list_ctl: &nwg::ListBox<String>| -> Option<SiteSummary> {
            let pos = list_ctl.selection()?;
            let idx = *filtered_ev.borrow().get(pos)?;
            sites_ev.borrow().get(idx).cloned()
        };
        let sync_buttons = |list_ctl: &nwg::ListBox<String>| {
            let sel = selected_site(list_ctl);
            let bits = toggles_ev.get();
            clear_site_btn.set_enabled(sel.is_some() && bits.iter().any(|&b| b));
            inspect_btn.set_enabled(sel.as_ref().is_some_and(|s| s.cookies > 0));
            repaint(primary);
            repaint(inspect_hwnd);
        };
        let refill = |reload: bool, list_ctl: &nwg::ListBox<String>| {
            if reload {
                sites_ev.replace(load_sites());
            }
            let term = search.text().trim().to_lowercase();
            let all = sites_ev.borrow();
            let ix: Vec<usize> = all
                .iter()
                .enumerate()
                .filter(|(_, s)| term.is_empty() || s.site.to_lowercase().contains(&term))
                .map(|(i, _)| i)
                .collect();
            list_ctl.set_collection(ix.iter().map(|&i| all[i].site.clone()).collect());
            let has_any = !ix.is_empty();
            filtered_ev.replace(ix);
            if has_any {
                list_ctl.set_selection(Some(0));
            }
            sync_buttons(list_ctl);
            repaint(list_hwnd);
        };
        match ev {
            nwg::Event::OnWindowClose => done_ev.set(true),
            nwg::Event::OnButtonClick if control == close_btn => done_ev.set(true),
            nwg::Event::OnButtonClick if control == clear_all_btn => {
                *out_ev.borrow_mut() = ManageAction::OpenClearAll;
                done_ev.set(true);
            }
            nwg::Event::OnTextInput if control == search => refill(false, &list),
            nwg::Event::OnListBoxSelect if control == list => sync_buttons(&list),
            nwg::Event::OnButtonClick if control == clear_site_btn => {
                if let Some(entry) = selected_site(&list) {
                    let bits = toggles_ev.get();
                    if bits.iter().any(|&b| b) {
                        match clear_site(&entry.site, bits[0], bits[1], bits[2]) {
                            Ok(msg) => {
                                *status_ev.borrow_mut() = msg;
                                refill(true, &list);
                                repaint(win_hwnd);
                            }
                            Err(err) => {
                                *status_ev.borrow_mut() = err;
                                repaint(win_hwnd);
                            }
                        }
                    }
                }
            }
            nwg::Event::OnButtonClick | nwg::Event::OnListBoxDoubleClick
                if control == inspect_btn || control == list =>
            {
                if let Some(entry) = selected_site(&list) {
                    if entry.cookies > 0 {
                        let site_name = entry.site.clone();
                        let site_for_cb = site_name.clone();
                        let lc = list_cookies_rc.clone();
                        let dc = delete_cookie_rc.clone();
                        let changed = inspect_site_cookies(
                            &w_for_ev,
                            &site_name,
                            move || lc(&site_for_cb),
                            move |cookie| dc(cookie),
                        )
                        .unwrap_or(false);
                        if changed {
                            *status_ev.borrow_mut() =
                                format!("Updated cookies for {}.", entry.site);
                            refill(true, &list);
                            repaint(win_hwnd);
                        }
                    }
                }
            }
            nwg::Event::OnButtonClick => {
                if let Some(idx) = chip_btns.iter().position(|b| control == *b) {
                    let mut bits = toggles_ev.get();
                    bits[idx] = !bits[idx];
                    toggles_ev.set(bits);
                    repaint(chip_hwnds[idx]);
                    sync_buttons(&list);
                }
            }
            _ => {}
        }
    });

    dialogs::modal_public(owner, &w_ref, &done, primary);
    nwg::unbind_event_handler(&handler);
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
    let res = outcome.borrow().clone();
    Ok(res)
}

/// Minimalist per-cookie inspector for a specific website: lets the user delete
/// one individual cookie without wiping the rest of the site's cookies.
fn inspect_site_cookies<FList, FDelete>(
    owner: &nwg::Window,
    site: &str,
    load_cookies: FList,
    delete_cookie: FDelete,
) -> Result<bool, nwg::NwgError>
where
    FList: Fn() -> Vec<CookieRecord> + 'static,
    FDelete: Fn(&CookieRecord) -> Result<(), String> + 'static,
{
    const WIDTH: u32 = 520;
    const HEIGHT: u32 = 460;
    const MARGIN: i32 = 20;
    const ROW_HEIGHT: i32 = 42;
    const LIST_TOP: i32 = 64;
    const LIST_H: i32 = 312;

    let title = format!("Cookies · {site}");
    let w = dialogs::window(owner, &title, (WIDTH as i32, HEIGHT as i32))?;
    w.set_size(WIDTH, HEIGHT);
    dialogs::round_window(&w);
    dialogs::outline_window(&w);
    let (client_w, client_h) = w.size();
    let content_w = (client_w as i32 - MARGIN * 2).max(240);
    let footer_y = (client_h as i32 - 46).max(380);

    let clip = chrome::SearchClip::new(&w, true)?;
    let mut search = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(clip.handle())
        .placeholder_text(Some("Filter cookies by name"))
        .build(&mut search)?;
    chrome::style_edit(&search, 9);
    clip.place(
        &search,
        RECT {
            left: MARGIN,
            top: 16,
            right: client_w as i32 - MARGIN,
            bottom: 48,
        },
    );

    let rows = Rc::new(RefCell::new(load_cookies()));
    let filtered = Rc::new(RefCell::new((0..rows.borrow().len()).collect::<Vec<_>>()));

    let mut list = nwg::ListBox::<String>::default();
    nwg::ListBox::builder()
        .parent(&w)
        .position((MARGIN + 6, LIST_TOP + 6))
        .size((content_w - 12, LIST_H - 12))
        .flags(dialogs::owner_draw_listbox_flags())
        .collection(rows.borrow().iter().map(|c| c.name.clone()).collect())
        .build(&mut list)?;
    let list_hwnd = list.handle.hwnd().unwrap() as isize;
    let init_pal = theme::current();
    let list_bg = theme::mix(init_pal.panel, init_pal.panel_ink, 4);
    unsafe {
        dialogs::install_modern_list(list_hwnd, ROW_HEIGHT, list_bg);
    }

    let del_one = dialogs::button(&w, "Delete cookie", MARGIN, footer_y)?;
    del_one.set_size(124, 32);
    let close = dialogs::button(&w, "Done", client_w as i32 - MARGIN - 86, footer_y)?;
    close.set_size(86, 32);

    let del_hwnd = del_one.handle.hwnd().unwrap() as isize;
    let primary = close.handle.hwnd().unwrap() as isize;
    if !rows.borrow().is_empty() {
        list.set_selection(Some(0));
    } else {
        del_one.set_enabled(false);
    }

    let paint_rows = rows.clone();
    let paint_filtered = filtered.clone();
    let paint_handler =
        nwg::bind_raw_event_handler(&w.handle, 0x10132, move |raw, message, _, l| unsafe {
            let hwnd = raw as isize;
            let palette = theme::current();
            let card_bg = theme::mix(palette.panel, palette.panel_ink, 4);
            let card_border = theme::mix(palette.panel, palette.panel_ink, 14);
            let muted = theme::mix(palette.panel, palette.panel_ink, 60);
            match message {
                WM_PAINT => {
                    let mut ps: PAINTSTRUCT = zeroed();
                    let dc = BeginPaint(hwnd, &mut ps);
                    if dc != 0 {
                        let mut client: RECT = zeroed();
                        GetClientRect(hwnd, &mut client);
                        let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
                        let px = |v: i32| (v as f32 * scale).round() as i32;
                        chrome::buffered(dc, ps.rcPaint, |buffer| {
                            chrome::fill(buffer, &client, palette.panel);
                            let card = (
                                px(MARGIN) as f32,
                                px(LIST_TOP) as f32,
                                (client.right - px(MARGIN * 2)) as f32,
                                px(LIST_H) as f32,
                            );
                            chrome::rounded_fill(buffer, card, Some(18.0 * scale), card_bg, 255);
                            chrome::rounded_stroke(
                                buffer,
                                card,
                                18.0 * scale,
                                (1.0 * scale).max(1.0),
                                card_border,
                                255,
                            );
                        });
                        EndPaint(hwnd, &ps);
                    }
                    Some(0)
                }
                WM_DRAWITEM if l != 0 => {
                    let item = &*(l as *const DRAWITEMSTRUCT);
                    if item.CtlType != ODT_LISTBOX || item.hwndItem != list_hwnd {
                        return None;
                    }
                    if item.itemID == u32::MAX {
                        return Some(1);
                    }
                    let rect = item.rcItem;
                    let pos = item.itemID as usize;
                    let selected = item.itemState & ODS_SELECTED != 0;
                    let hovered = dialogs::list_hovered_index(list_hwnd) == Some(pos);
                    let scale = ((rect.bottom - rect.top) as f32 / ROW_HEIGHT as f32).max(0.75);
                    let cookie = paint_filtered
                        .borrow()
                        .get(pos)
                        .and_then(|&idx| paint_rows.borrow().get(idx).cloned());
                    chrome::buffered(item.hDC, rect, |dc| {
                        chrome::fill(dc, &rect, card_bg);
                        let px_pad = (4.0 * scale).round();
                        let py_pad = (3.0 * scale).round();
                        let pill = (
                            rect.left as f32 + px_pad,
                            rect.top as f32 + py_pad,
                            ((rect.right - rect.left) as f32 - px_pad * 2.).max(1.),
                            ((rect.bottom - rect.top) as f32 - py_pad * 2.).max(1.),
                        );
                        if selected {
                            chrome::rounded_fill(
                                dc,
                                pill,
                                Some(12.0 * scale),
                                theme::mix(card_bg, palette.accent, 18),
                                255,
                            );
                            chrome::rounded_stroke(
                                dc,
                                pill,
                                12.0 * scale,
                                (1.0 * scale).max(1.0),
                                theme::mix(card_bg, palette.accent, 52),
                                255,
                            );
                        } else if hovered {
                            chrome::rounded_fill(
                                dc,
                                pill,
                                Some(12.0 * scale),
                                theme::mix(card_bg, palette.panel_ink, 8),
                                255,
                            );
                        }
                        if let Some(cookie) = cookie {
                            SetBkMode(dc, TRANSPARENT as i32);
                            let name_font =
                                chrome::cached_font(-(13.0 * scale).round() as i32, 600);
                            let old = SelectObject(dc, name_font);
                            SetTextColor(dc, palette.panel_ink);
                            let mut top_r = RECT {
                                left: rect.left + (14.0 * scale).round() as i32,
                                top: rect.top + (5.0 * scale).round() as i32,
                                right: rect.right - (14.0 * scale).round() as i32,
                                bottom: rect.top + (22.0 * scale).round() as i32,
                            };
                            DrawTextW(
                                dc,
                                chrome::wide(&cookie.name).as_ptr(),
                                -1,
                                &mut top_r,
                                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                            );
                            let sub_font =
                                chrome::cached_font(-(11.5 * scale).round() as i32, 400);
                            SelectObject(dc, sub_font);
                            SetTextColor(dc, muted);
                            let kind = if cookie.is_session {
                                "Session"
                            } else {
                                "Saved"
                            };
                            let detail = format!("{} · {} · {kind}", cookie.domain, cookie.path);
                            let mut bot_r = RECT {
                                left: top_r.left,
                                top: rect.top + (22.0 * scale).round() as i32,
                                right: top_r.right,
                                bottom: rect.bottom - (4.0 * scale).round() as i32,
                            };
                            DrawTextW(
                                dc,
                                chrome::wide(&detail).as_ptr(),
                                -1,
                                &mut bot_r,
                                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                            );
                            SelectObject(dc, old);
                        }
                    });
                    Some(1)
                }
                _ => None,
            }
        })?;

    let done = Rc::new(Cell::new(false));
    let changed = Rc::new(Cell::new(false));
    let done_ev = done.clone();
    let changed_ev = changed.clone();
    let rows_ev = rows.clone();
    let filtered_ev = filtered.clone();

    let handler = nwg::full_bind_event_handler(&w.handle, move |ev, _, control| {
        let repaint = |h: isize| unsafe {
            InvalidateRect(h, std::ptr::null(), 0);
        };
        let refill = |reload: bool| {
            if reload {
                rows_ev.replace(load_cookies());
            }
            let term = search.text().trim().to_lowercase();
            let all = rows_ev.borrow();
            let ix: Vec<usize> = all
                .iter()
                .enumerate()
                .filter(|(_, c)| {
                    term.is_empty()
                        || c.name.to_lowercase().contains(&term)
                        || c.domain.to_lowercase().contains(&term)
                })
                .map(|(i, _)| i)
                .collect();
            list.set_collection(ix.iter().map(|&i| all[i].name.clone()).collect());
            let has_any = !ix.is_empty();
            filtered_ev.replace(ix);
            if has_any {
                list.set_selection(Some(0));
            }
            del_one.set_enabled(has_any);
            repaint(del_hwnd);
            repaint(list_hwnd);
        };
        match ev {
            nwg::Event::OnWindowClose => done_ev.set(true),
            nwg::Event::OnButtonClick if control == close => done_ev.set(true),
            nwg::Event::OnTextInput if control == search => refill(false),
            nwg::Event::OnListBoxSelect if control == list => {
                del_one.set_enabled(list.selection().is_some());
                repaint(del_hwnd);
            }
            nwg::Event::OnButtonClick if control == del_one => {
                if let Some(pos) = list.selection() {
                    if let Some(&idx) = filtered_ev.borrow().get(pos) {
                        if let Some(cookie) = rows_ev.borrow().get(idx).cloned() {
                            if delete_cookie(&cookie).is_ok() {
                                changed_ev.set(true);
                                refill(true);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    });

    dialogs::modal_public(owner, &w, &done, primary);
    nwg::unbind_event_handler(&handler);
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
    Ok(changed.get())
}

/// Minimalist Firefox-style "Clear History When SilentFox Closes" settings dialog.
pub fn clear_on_close_dialog(
    owner: &nwg::Window,
    initial: ClearOnCloseConfig,
) -> Result<Option<ClearOnCloseConfig>, nwg::NwgError> {
    const OPTIONS: [(&str, &str); 4] = [
        ("Browsing history", "Visited pages and recent sites"),
        ("Cookies and site data", "Website logins and preferences"),
        ("Cached files", "Temporary images and page files"),
        ("Download history", "List of completed downloads"),
    ];
    const WIDTH: u32 = 452;
    const HEIGHT: u32 = 434;
    const MARGIN: i32 = 20;
    const CARD_TOP: i32 = 46;
    const CARD_H: i32 = 62;
    const CARD_GAP: i32 = 9;

    let w = dialogs::window(
        owner,
        "Clear when SilentFox closes",
        (WIDTH as i32, HEIGHT as i32),
    )?;
    w.set_size(WIDTH, HEIGHT);
    dialogs::round_window(&w);
    dialogs::outline_window(&w);
    let (client_w, client_h) = w.size();
    let card_w = (client_w as i32 - MARGIN * 2).max(200) as u32;
    let footer_y = (client_h as i32 - 46).max(348);

    let mut cards = Vec::with_capacity(4);
    let mut card_hwnds = [0isize; 4];
    for (i, (title, _)) in OPTIONS.iter().enumerate() {
        let card = chrome::shortcut_button(&w, title)?;
        card.set_position(MARGIN, CARD_TOP + i as i32 * (CARD_H + CARD_GAP));
        card.set_size(card_w, CARD_H as u32);
        let h = card.handle.hwnd().unwrap() as isize;
        unsafe {
            dialogs::mark_custom_button(h);
        }
        card_hwnds[i] = h;
        cards.push(card);
    }

    let turn_off = dialogs::button(&w, "Turn off", MARGIN, footer_y)?;
    turn_off.set_size(94, 32);
    let cancel = dialogs::button(&w, "Cancel", client_w as i32 - MARGIN - 188, footer_y)?;
    cancel.set_size(88, 32);
    let save = dialogs::button(&w, "Save", client_w as i32 - MARGIN - 92, footer_y)?;
    save.set_size(92, 32);

    let primary = save.handle.hwnd().unwrap() as isize;
    let state = Rc::new(Cell::new([
        if initial.enabled { initial.history } else { true },
        if initial.enabled { initial.cookies } else { false },
        if initial.enabled { initial.cache } else { true },
        if initial.enabled { initial.downloads } else { false },
    ]));
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));

    let paint_state = state.clone();
    let paint_handler =
        nwg::bind_raw_event_handler(&w.handle, 0x10133, move |raw, message, _, l| unsafe {
            let hwnd = raw as isize;
            let palette = theme::current();
            let muted = theme::mix(palette.panel, palette.panel_ink, 62);
            match message {
                WM_PAINT => {
                    let mut ps: PAINTSTRUCT = zeroed();
                    let dc = BeginPaint(hwnd, &mut ps);
                    if dc != 0 {
                        let mut client: RECT = zeroed();
                        GetClientRect(hwnd, &mut client);
                        let scale = (client.right as f32 / client_w.max(1) as f32).max(0.75);
                        let px = |v: i32| (v as f32 * scale).round() as i32;
                        chrome::buffered(dc, ps.rcPaint, |buffer| {
                            chrome::fill(buffer, &client, palette.panel);
                            SetBkMode(buffer, TRANSPARENT as i32);
                            let font = chrome::cached_font(-(13.0 * scale).round() as i32, 400);
                            let old = SelectObject(buffer, font);
                            SetTextColor(buffer, muted);
                            let mut sub_r = RECT {
                                left: px(MARGIN),
                                top: px(12),
                                right: client.right - px(MARGIN),
                                bottom: px(36),
                            };
                            DrawTextW(
                                buffer,
                                chrome::wide("Choose what to clear automatically when you exit:")
                                    .as_ptr(),
                                -1,
                                &mut sub_r,
                                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                            );
                            SelectObject(buffer, old);
                            let divider_y = px(footer_y - 10);
                            chrome::fill(
                                buffer,
                                &RECT {
                                    left: px(MARGIN),
                                    top: divider_y,
                                    right: client.right - px(MARGIN),
                                    bottom: divider_y + (1.0 * scale).round().max(1.0) as i32,
                                },
                                theme::mix(palette.panel, palette.panel_ink, 12),
                            );
                        });
                        EndPaint(hwnd, &ps);
                    }
                    Some(0)
                }
                WM_DRAWITEM if l != 0 => {
                    let item = &*(l as *const DRAWITEMSTRUCT);
                    if item.CtlType != ODT_BUTTON {
                        return None;
                    }
                    let Some(idx) = card_hwnds.iter().position(|&h| h == item.hwndItem) else {
                        return None;
                    };
                    let rect = item.rcItem;
                    let checked = paint_state.get()[idx];
                    let mut pt: POINT = zeroed();
                    GetCursorPos(&mut pt);
                    ScreenToClient(item.hwndItem, &mut pt);
                    let hover = PtInRect(&rect, pt) != 0 || item.itemState & ODS_FOCUS != 0;
                    let pressed = item.itemState & ODS_SELECTED != 0;
                    let scale = ((rect.bottom - rect.top) as f32 / CARD_H as f32).max(0.75);
                    chrome::buffered(item.hDC, rect, |dc| {
                        chrome::fill(dc, &rect, palette.panel);
                        let base = if pressed {
                            theme::mix(palette.panel, palette.panel_ink, 14)
                        } else if hover {
                            theme::mix(palette.panel, palette.panel_ink, 10)
                        } else {
                            theme::mix(palette.panel, palette.panel_ink, 5)
                        };
                        let fill = if checked {
                            theme::mix(base, palette.accent, 12)
                        } else {
                            base
                        };
                        let border = if checked {
                            theme::mix(palette.panel, palette.accent, 56)
                        } else {
                            theme::mix(palette.panel, palette.panel_ink, 14)
                        };
                        let box_r = (
                            rect.left as f32,
                            rect.top as f32,
                            (rect.right - rect.left) as f32,
                            (rect.bottom - rect.top) as f32,
                        );
                        chrome::rounded_fill(dc, box_r, Some(18.0 * scale), fill, 255);
                        chrome::rounded_stroke(
                            dc,
                            box_r,
                            18.0 * scale,
                            (1.0 * scale).max(1.0),
                            border,
                            255,
                        );
                        let bsz = 19.0 * scale;
                        let bx = box_r.0 + 15.0 * scale;
                        let by = box_r.1 + (box_r.3 - bsz) * 0.5;
                        if checked {
                            chrome::rounded_fill(
                                dc,
                                (bx, by, bsz, bsz),
                                Some(9.0 * scale),
                                palette.accent,
                                255,
                            );
                            let lum = (palette.accent & 255) * 3
                                + ((palette.accent >> 8) & 255) * 6
                                + (palette.accent >> 16);
                            let ink = if lum >= 1450 { 0x00141414 } else { 0x00ffffff };
                            chrome::draw_checkmark(dc, (bx, by, bsz), ink);
                        } else {
                            chrome::rounded_stroke(
                                dc,
                                (bx, by, bsz, bsz),
                                9.0 * scale,
                                (1.4 * scale).max(1.1),
                                theme::mix(palette.panel, palette.panel_ink, 45),
                                255,
                            );
                        }
                        let (title, desc) = OPTIONS[idx];
                        let tleft = rect.left + (48.0 * scale).round() as i32;
                        let tright = rect.right - (14.0 * scale).round() as i32;
                        SetBkMode(dc, TRANSPARENT as i32);
                        let tfont = chrome::cached_font(-(14.0 * scale).round() as i32, 600);
                        let old = SelectObject(dc, tfont);
                        SetTextColor(dc, palette.panel_ink);
                        let mut tr = RECT {
                            left: tleft,
                            top: rect.top + (10.0 * scale).round() as i32,
                            right: tright,
                            bottom: rect.top + (30.0 * scale).round() as i32,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(title).as_ptr(),
                            -1,
                            &mut tr,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        let dfont = chrome::cached_font(-(12.0 * scale).round() as i32, 400);
                        SelectObject(dc, dfont);
                        SetTextColor(dc, muted);
                        let mut dr = RECT {
                            left: tleft,
                            top: rect.top + (32.0 * scale).round() as i32,
                            right: tright,
                            bottom: rect.bottom - (8.0 * scale).round() as i32,
                        };
                        DrawTextW(
                            dc,
                            chrome::wide(desc).as_ptr(),
                            -1,
                            &mut dr,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                        );
                        SelectObject(dc, old);
                    });
                    Some(1)
                }
                _ => None,
            }
        })?;

    let done_ev = done.clone();
    let res_ev = result.clone();
    let st_ev = state.clone();
    let handler = nwg::full_bind_event_handler(&w.handle, move |ev, _, control| match ev {
        nwg::Event::OnWindowClose => done_ev.set(true),
        nwg::Event::OnButtonClick if control == cancel => done_ev.set(true),
        nwg::Event::OnButtonClick if control == turn_off => {
            *res_ev.borrow_mut() = Some(ClearOnCloseConfig {
                enabled: false,
                history: false,
                cookies: false,
                cache: false,
                downloads: false,
            });
            done_ev.set(true);
        }
        nwg::Event::OnButtonClick if control == save => {
            let b = st_ev.get();
            let any = b.iter().any(|&v| v);
            *res_ev.borrow_mut() = Some(ClearOnCloseConfig {
                enabled: any,
                history: b[0],
                cookies: b[1],
                cache: b[2],
                downloads: b[3],
            });
            done_ev.set(true);
        }
        nwg::Event::OnButtonClick => {
            if let Some(i) = cards.iter().position(|c| control == *c) {
                let mut b = st_ev.get();
                b[i] = !b[i];
                st_ev.set(b);
                unsafe {
                    InvalidateRect(card_hwnds[i], std::ptr::null(), 0);
                }
            }
        }
        _ => {}
    });

    dialogs::modal_public(owner, &w, &done, primary);
    nwg::unbind_event_handler(&handler);
    let _ = nwg::unbind_raw_event_handler(&paint_handler);
    let out = result.borrow_mut().take();
    Ok(out)
}

#[cfg(test)]
#[test]
fn summarizes_and_groups_site_cookies_and_visits() {
    let cookies = vec![
        CookieRecord {
            domain: ".www.youtube.com".into(),
            name: "PREF".into(),
            path: "/".into(),
            is_session: false,
            is_secure: true,
            is_http_only: false,
            expires_unix: None,
        },
        CookieRecord {
            domain: "music.youtube.com".into(),
            name: "SID".into(),
            path: "/".into(),
            is_session: false,
            is_secure: true,
            is_http_only: true,
            expires_unix: None,
        },
    ];
    let mut visits = BTreeMap::new();
    visits.insert("youtube.com".into(), 5);
    visits.insert("mozilla.org".into(), 2);
    let list = summarize_sites(&cookies, &visits);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].site, "youtube.com");
    assert_eq!(list[0].cookies, 2);
    assert_eq!(list[0].visits, 5);
    assert_eq!(list[1].site, "mozilla.org");
    assert_eq!(list[1].cookies, 0);
    assert_eq!(list[1].visits, 2);
}
