use native_windows_gui as nwg;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, FillRect,
        InvalidateRect, RoundRect, SelectObject, SetBkMode, SetTextColor, DT_END_ELLIPSIS,
        DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FW_NORMAL, HDC, PS_SOLID, TRANSPARENT,
    },
};

use crate::{chrome, theme};

pub const HEIGHT: u32 = 48;

pub fn format_match_status(active: i32, total: i32, has_query: bool) -> String {
    if !has_query {
        return String::new();
    }
    if total <= 0 {
        return "Phrase not found".to_string();
    }
    let current = active.clamp(1, total);
    if total == 1 {
        "1 of 1 match".to_string()
    } else {
        format!("{current} of {total} matches")
    }
}

pub struct FindBar {
    open: Cell<bool>,
    pub case_sensitive: Cell<bool>,
    pub whole_words: Cell<bool>,
    pub highlight_all: Cell<bool>,
    status_text: RefCell<String>,
    input_box: Cell<RECT>,
    status_box: Cell<RECT>,
    input_clip: chrome::SearchClip,
    pub input: nwg::TextInput,
    pub prev: nwg::Button,
    pub next: nwg::Button,
    pub match_case: nwg::Button,
    pub whole_word: nwg::Button,
    pub highlight: nwg::Button,
    pub close: nwg::Button,
}

impl FindBar {
    pub fn new(window: &nwg::Window) -> Result<Self, nwg::NwgError> {
        let input_clip = chrome::SearchClip::new(window, false)?;
        let mut input = Default::default();
        nwg::TextInput::builder()
            .placeholder_text(Some("Find in page"))
            .flags(nwg::TextInputFlags::VISIBLE | nwg::TextInputFlags::TAB_STOP)
            .parent(&input_clip.handle())
            .build(&mut input)?;
        chrome::style_blended_edit(&input, 4);

        let prev = chrome::button(window, "\u{25B2}")?;
        let next = chrome::button(window, "\u{25BC}")?;
        let match_case = chrome::button(window, "Match case")?;
        let whole_word = chrome::button(window, "Whole words")?;
        let highlight = chrome::button(window, "Highlight all")?;
        let close = chrome::button(window, "\u{2715}")?;

        let bar = Self {
            open: Cell::new(false),
            case_sensitive: Cell::new(false),
            whole_words: Cell::new(false),
            highlight_all: Cell::new(true),
            status_text: RefCell::new(String::new()),
            input_box: Cell::new(RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            }),
            status_box: Cell::new(RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            }),
            input_clip,
            input,
            prev,
            next,
            match_case,
            whole_word,
            highlight,
            close,
        };
        bar.set_controls_visible(false);
        Ok(bar)
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn height(&self) -> u32 {
        if self.open.get() {
            HEIGHT
        } else {
            0
        }
    }

    pub fn open(&self) {
        self.open.set(true);
        self.set_controls_visible(true);
        self.input.set_focus();
        self.input.set_selection(0..u32::MAX);
    }

    pub fn close(&self) {
        self.open.set(false);
        self.set_controls_visible(false);
    }

    fn set_controls_visible(&self, visible: bool) {
        self.input_clip.set_visible(visible);
        self.input.set_visible(visible);
        self.prev.set_visible(visible);
        self.next.set_visible(visible);
        self.match_case.set_visible(visible);
        self.whole_word.set_visible(visible);
        self.highlight.set_visible(visible);
        self.close.set_visible(visible);
    }

    pub fn set_matches(&self, window: HWND, active: i32, total: i32, has_query: bool) {
        *self.status_text.borrow_mut() = format_match_status(active, total, has_query);
        let box_rect = self.status_box.get();
        if box_rect.right > box_rect.left {
            unsafe {
                InvalidateRect(window, &box_rect, 0);
            }
        }
    }

    pub fn layout(&self, w: u32, h: u32) {
        if !self.open.get() || h < HEIGHT {
            self.set_controls_visible(false);
            return;
        }
        self.set_controls_visible(true);
        let top = h as i32 - HEIGHT as i32;
        let row_y = top + 8;
        let input_w = (w as i32 / 3).clamp(180, 300);
        let pill = RECT {
            left: 14,
            top: row_y,
            right: 14 + input_w,
            bottom: row_y + 32,
        };
        self.input_box.set(pill);
        self.input_clip.place(&self.input, pill);

        let mut x = 14 + input_w + 8;
        self.prev.set_position(x, row_y + 1);
        self.prev.set_size(30, 30);
        x += 34;
        self.next.set_position(x, row_y + 1);
        self.next.set_size(30, 30);
        x += 38;
        self.match_case.set_position(x, row_y + 1);
        self.match_case.set_size(94, 30);
        x += 100;
        self.whole_word.set_position(x, row_y + 1);
        self.whole_word.set_size(104, 30);
        x += 110;
        self.highlight.set_position(x, row_y + 1);
        self.highlight.set_size(104, 30);
        x += 114;

        let close_x = w as i32 - 42;
        self.status_box.set(RECT {
            left: x,
            top: row_y,
            right: (close_x - 8).max(x),
            bottom: row_y + 32,
        });
        self.close.set_position(close_x, row_y + 1);
        self.close.set_size(30, 30);
    }

    pub unsafe fn paint(&self, dc: HDC, w: i32, h: i32) {
        if !self.open.get() || h < HEIGHT as i32 {
            return;
        }
        let palette = theme::current();
        let top = h - HEIGHT as i32;
        let bg = CreateSolidBrush(palette.toolbar);
        FillRect(
            dc,
            &RECT {
                left: 0,
                top,
                right: w,
                bottom: h,
            },
            bg,
        );
        DeleteObject(bg as _);
        let sep = CreateSolidBrush(palette.field);
        FillRect(
            dc,
            &RECT {
                left: 0,
                top,
                right: w,
                bottom: top + 1,
            },
            sep,
        );
        DeleteObject(sep as _);

        let pill = self.input_box.get();
        if pill.right > pill.left {
            let pill_brush = CreateSolidBrush(chrome::edit_background());
            let pill_pen = CreatePen(PS_SOLID, 1, palette.selected);
            let old_b = SelectObject(dc, pill_brush as _);
            let old_p = SelectObject(dc, pill_pen as _);
            RoundRect(dc, pill.left, pill.top, pill.right, pill.bottom, 16, 16);
            SelectObject(dc, old_p);
            SelectObject(dc, old_b);
            DeleteObject(pill_pen as _);
            DeleteObject(pill_brush as _);
        }

        let mut status_rect = self.status_box.get();
        let status = self.status_text.borrow();
        if !status.is_empty() && status_rect.right > status_rect.left {
            let font = CreateFontW(
                -13,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                chrome::wide("Segoe UI").as_ptr(),
            );
            let old_font = SelectObject(dc, font as _);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, palette.panel_ink);
            let mut wide = chrome::wide(&status);
            DrawTextW(
                dc,
                wide.as_mut_ptr(),
                -1,
                &mut status_rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(dc, old_font);
            DeleteObject(font as _);
        }
    }

    pub fn owns_hwnd(&self, hwnd: HWND) -> bool {
        self.open.get()
            && [
                self.input.handle.hwnd(),
                self.prev.handle.hwnd(),
                self.next.handle.hwnd(),
                self.match_case.handle.hwnd(),
                self.whole_word.handle.hwnd(),
                self.highlight.handle.hwnd(),
                self.close.handle.hwnd(),
            ]
            .into_iter()
            .flatten()
            .any(|h| h as isize == hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::format_match_status;

    #[test]
    fn match_status_formats_zero_one_and_many() {
        assert_eq!(format_match_status(0, 0, false), "");
        assert_eq!(format_match_status(0, 0, true), "Phrase not found");
        assert_eq!(format_match_status(1, 1, true), "1 of 1 match");
        assert_eq!(format_match_status(2, 5, true), "2 of 5 matches");
    }
}
